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
fn secure_boot_requires_a_saved_recovery_key_on_both_layouts() {
    let (mut app, _) = Installer::new(true);
    app.secure_boot_available = true;
    let _ = app.update(Message::Disk(0));
    app.passphrase = "disk passphrase".into();
    app.passphrase_confirm = "disk passphrase".into();
    app.host = "enzimos-test".into();
    app.user = "admin".into();
    app.full_name = "Test Admin".into();
    app.password = "account password".into();
    let _ = app.update(Message::DiskMode(false));
    assert!(app.secure_boot && app.recovery_key.len() == 71);
    assert_eq!(
        app.step_blocker(Step::Encryption),
        Some("Save the recovery key before continuing.")
    );
    let _ = app.update(Message::RecoveryKeySaved);
    assert_eq!(app.step_blocker(Step::Encryption), None);
    let key = app.recovery_key.clone();
    let answers = app.plan().answers().unwrap();
    assert!(answers.contains("ENZIMOS_SECURE_BOOT=yes\n"));
    assert!(answers.contains(&format!("ENZIMOS_RECOVERY_KEY={}\n", key.as_str())));
    assert!(!format!("{:?}", app.plan()).contains(key.as_str()));

    let _ = app.update(Message::DiskMode(true));
    assert!(app.secure_boot && app.recovery_key_saved);
    assert_eq!(app.recovery_key, key);
    assert_eq!(app.step_blocker(Step::Encryption), None);
    let _ = app.update(Message::SecureBoot(false));
    assert_eq!(
        app.step_blocker(Step::Encryption),
        Some("Enable Secure Boot to continue installing from this boot session.")
    );
    let _ = app.update(Message::SecureBoot(true));
    assert!(app.secure_boot && app.recovery_key.len() == 71);
    assert_eq!(
        app.step_blocker(Step::Encryption),
        Some("Save the recovery key before continuing.")
    );
}

#[test]
fn warsaw_matches_its_polish_and_iana_names() {
    let (mut app, _) = Installer::new(true);
    let language = system::LANGUAGES
        .iter()
        .position(|(_, locale, ..)| locale.starts_with("pl_"))
        .unwrap();
    let _ = app.update(Message::Language(language));
    for query in ["warszawa", "Warsaw"] {
        app.zone_search = query.into();
        assert!(app.zone_matches("Europe/Warsaw"));
        assert!(!app.zone_matches("Europe/Berlin"));
    }
    assert_eq!(app.zone_parts("Europe/Warsaw").0, "Warszawa");
    assert_eq!(app.plan().timezone, "Europe/Warsaw");
}

#[test]
fn retry_keeps_reviewed_answers_and_hides_secrets() {
    let (mut app, _) = Installer::new(true);
    app.password = "account password".into();
    app.passphrase = "disk phrase".into();
    app.recovery_key = "recovery key".into();
    app.revealed.push("password");
    let reviewed = app.plan();
    let _ = app.begin_install();
    let _ = app.update(Message::Progress(system::Progress::Failed(
        "test failure".into(),
    )));
    assert!(app.revealed.is_empty());
    let _ = app.update(Message::TryAgain);
    assert_eq!(app.step, Step::Review);
    assert_eq!(app.reached, Step::Review);
    assert_eq!(app.plan(), reviewed);
    assert!(!app.show_log);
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

#[test]
fn worker_detail_lines_name_the_current_operation() {
    use system::{Activity, activity_of};
    assert_eq!(
        activity_of("    checked 41000/53548 files on the medium"),
        Some(Activity::MediaFiles {
            done: 41000,
            total: 53548
        })
    );
    assert_eq!(
        activity_of("==> verifying 455 package signatures"),
        Some(Activity::Signatures { done: 0, total: 455 })
    );
    assert_eq!(
        activity_of("    installing 14 apps from Flathub"),
        Some(Activity::Apps {
            count: 14,
            enzimos: false
        })
    );
    assert_eq!(
        activity_of("    still installing: 893 MB written after 30 s"),
        Some(Activity::Written(893))
    );
    assert_eq!(activity_of("    checked 9/3 files on the medium"), None);
    assert_eq!(
        activity_of("    checked 53500/53548 files, 1200000000/2900000000 bytes on the medium"),
        Some(Activity::MediaBytes {
            done: 1_200_000_000,
            total: 2_900_000_000
        })
    );
    assert_eq!(
        activity_of("    checked 5/9 files, 9/3 bytes on the medium"),
        None
    );
    assert_eq!(activity_of("installing linux"), None);
    assert_eq!(system::stage_of("==> checking the installation medium"), Some(0));
    assert_eq!(system::stage_of("==> installing apps"), Some(4));

    let (mut app, _) = Installer::new(true);
    let _ = app.begin_install();
    assert_eq!(system::stage_label(app.stage, true), "Checking the installer media");
    assert_eq!(system::stage_label(app.stage, false), "Getting ready");
    let _ = app.update(Message::Progress(system::Progress::Line(
        "    checked 1000/2000 files on the medium".into(),
    )));
    let _ = app.update(Message::LoadingTick);
    assert!((app.install_fraction - 0.4 * 30.0 / 370.0).abs() < 0.001);
    let _ = app.update(Message::Progress(system::Progress::Stage(4)));
    assert_eq!(app.activity, None);
    let _ = app.update(Message::Progress(system::Progress::Line(
        "    installing 14 apps from Flathub".into(),
    )));
    let _ = app.update(Message::Progress(system::Progress::Line(
        "    still installing: 412 MB written after 15 s".into(),
    )));
    assert_eq!(app.written_mb, Some(412));
    let shown = |app: &Installer| {
        view::activity_text(app).map(|text| text.replace(['\u{2068}', '\u{2069}'], ""))
    };
    assert_eq!(
        shown(&app).as_deref(),
        Some("Installing 14 apps from Flathub · 412 MB written")
    );
    let _ = app.update(Message::Progress(system::Progress::Line(
        "    still installing: 2932 MB written after 90 s".into(),
    )));
    assert_eq!(
        shown(&app).as_deref(),
        Some("Installing 14 apps from Flathub · 2.9 GB written")
    );
    let _ = app.update(Message::Progress(system::Progress::Line(
        "    checking the installed apps".into(),
    )));
    assert_eq!(app.activity, Some(Activity::CheckingApps));
    assert_eq!(app.written_mb, None);
}
