use super::*;
#[test]
fn exit_menu_preserves_edits_and_reset_clears_secrets() {
    let (mut app, _) = Installer::new(true);
    app.password = "test secret".into();
    let _ = app.update(Message::Theme(true));
    let window = iced::window::Id::unique();
    let _ = app.update(Message::WindowState(ShellWindowEvent::Opened(window)));
    let _ = app.update(Message::WindowState(ShellWindowEvent::MaximizedChanged {
        window,
        maximized: true,
    }));
    let _ = app.update(Message::ExitMenu);
    assert!(app.exit_menu);
    let _ = app.update(Message::DismissExit);
    assert_eq!(app.password, "test secret");
    let _ = app.network_request(serde_json::json!({"action":"status"}));
    let generation = app.network_generation;
    let _ = app.update(Message::Reset);
    let _ = app.network_request(serde_json::json!({"action":"status"}));
    app.network_password = "new-network-secret".into();
    let _ = app.update(Message::NetworkResult(
        generation,
        Ok(network::State::default()),
    ));
    assert!(app.network_busy && app.network_password == "new-network-secret");
    let current = app.network_generation;
    let _ = app.update(Message::NetworkResult(
        current,
        Ok(network::State::default()),
    ));
    assert!(!app.network_busy && app.network_password.is_empty());
    let _ = app.network_request(serde_json::json!({"action":"status"}));
    let failed = app.network_generation;
    let _ = app.update(Message::NetworkResult(failed, Err("offline".into())));
    assert_eq!(app.network_error, "offline");
    let _ = app.update(Message::DismissNetworkError);
    assert!(app.network_error.is_empty());
    assert_eq!(app.step, Step::Welcome);
    assert_eq!(app.chrome.window_id(), Some(window));
    assert!(app.chrome.maximized());
    assert!(app.password.is_empty() && app.passphrase.is_empty());
    assert!(app.dark && app.encrypt);
    app.password = "canary-password".into();
    app.passphrase = "canary-passphrase".into();
    let plan = app.plan();
    assert!(!format!("{plan:?}").contains("canary"));
    assert!(
        !format!(
            "{:?}",
            Message::Edit(Field::Password, "canary-password".into())
        )
        .contains("canary")
    );
    let _ = app.push_line("canary-password canary-passphrase".into());
    assert!(!app.full_log.contains("canary") && !app.lines[0].contains("canary"));
    for _ in 0..200 {
        let _ = app.push_line("x".repeat(16 * 1024));
    }
    assert!(app.full_log.len() <= 2 * 1024 * 1024);
    assert!(
        app.full_log
            .starts_with("[older installation output omitted]")
    );
    let _ = app.update(Message::Progress(system::Progress::CleanupIncomplete));
    assert_eq!(app.outcome, Outcome::Done);
    assert!(app.cleanup_incomplete && app.password.is_empty() && app.passphrase.is_empty());
}
#[test]
fn active_installation_cannot_be_reset() {
    let (mut app, _) = Installer::new(true);
    let _ = app.begin_install();
    let _ = app.update(Message::Reset);
    assert_eq!(app.step, Step::Installing);
    let _ = app.update(Message::Window(WindowCommand::Close));
    assert!(app.exit_menu);
    assert_eq!(app.step, Step::Installing);
    assert!(matches!(app.outcome, Outcome::Running));
    app.outcome = Outcome::Failed("test failure".into());
    let _ = app.update(Message::Reset);
    assert_eq!(app.step, Step::Welcome);
}

#[test]
fn every_encrypted_install_shows_and_sends_a_recovery_key() {
    let (mut app, _) = Installer::new(true);
    let _ = app.update(Message::Disk(0));
    let _ = app.update(Message::DiskMode(false));
    app.passphrase = "disk passphrase".into();
    app.passphrase_confirm = "disk passphrase".into();
    app.host = "enzimos-test".into();
    app.user = "admin".into();
    app.full_name = "Test Admin".into();
    app.password = "account password".into();
    app.confirm = "account password".into();
    app.step = Step::Review;
    assert_eq!(
        app.blocker(),
        Some("Save the recovery key before continuing.")
    );
    app.step = Step::Encryption;
    let _ = app.update(Message::Next);
    assert!(app.recovery_page && app.step == Step::Encryption);
    let key = app.recovery_key.clone();
    assert_eq!(key.split('-').map(str::len).collect::<Vec<_>>(), [4; 6]);
    app.remote.busy = Some(remote::Kind::Vnc);
    let _ = app.update(Message::Next);
    assert!(app.recovery_key_hidden() && app.recovery_page);
    app.remote.busy = None;
    let _ = app.update(Message::Next);
    let _ = app.update(Message::Back);
    assert!(app.recovery_page && app.recovery_key == key);
    let _ = app.update(Message::Back);
    assert!(!app.recovery_page && app.step == Step::Encryption);

    app.step = Step::Review;
    assert_eq!(app.blocker(), None);
    let answers = app.plan().answers().unwrap();
    assert!(!answers.contains("ENZIMOS_SECURE_BOOT"));
    assert!(answers.contains(&format!("ENZIMOS_RECOVERY_KEY={}\n", key.as_str())));
    let mut log = Vec::new();
    system::log_answers(&answers, &[], &mut log).unwrap();
    assert!(!String::from_utf8(log).unwrap().contains(key.as_str()));
    let _ = app.update(Message::Encrypt(false));
    assert!(app.recovery_key.is_empty());
}

#[test]
fn retry_is_unavailable_after_a_storage_write_started() {
    let (mut app, _) = Installer::new(true);
    let _ = app.begin_install();
    let _ = app.update(Message::Progress(system::Progress::Failed(
        system::InstallFailure {
            detail: "operation failed".into(),
            restart_required: true,
        },
    )));
    let _ = app.update(Message::TryAgain);
    assert_eq!(app.step, Step::Installing);
    assert!(matches!(app.outcome, Outcome::Failed(_)));
}
