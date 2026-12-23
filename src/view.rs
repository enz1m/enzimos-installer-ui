// SPDX-License-Identifier: MIT
//! Focused installer pages with a quiet identity panel and persistent navigation.

use enzui_widgets::app_shell::enz_app_shell;
use enzui_widgets::button::ButtonKind;
use enzui_widgets::icon::IconTone;
use enzui_widgets::modal_host::{enz_modal_host, presentation_scope_id};
use enzui_widgets::modal_surface::enz_modal_surface;
use enzui_widgets::notice_stack::{EnzNotice, enz_notice_stack};
use enzui_widgets::toast::ToastTone;
use enzui_widgets::toast_host::{ToastOverlayPlacement, enz_toast_layer};
use enzui_widgets::{
    BannerTone, ClampSize, TextSize, TextTone, enz_banner, enz_button as native_button, enz_clamp,
    enz_divider, enz_icon, enz_preferences_group, enz_preferences_row, enz_progress_bar,
    enz_scroll_view, enz_search_field, enz_secure_field, enz_sidebar_row, enz_text, enz_text_field,
};
use iced::widget::{Space, column, container, responsive, row, scrollable, text};
use iced::{Alignment, Element, Length};

use crate::system;
use crate::{Field, Installer, LAYOUT, Message, Outcome, Step};

const PAGE_WIDTH: f32 = 960.0;

mod forms;
mod frame;
mod remote_help;
use forms::{account, disk, encryption, recovery_key, region, timezone, welcome};

fn enz_button<'a>(
    label: impl Into<String>,
    message: Message,
) -> enzui_widgets::button::EnzButton<'a, Message> {
    let id = crate::keyboard_nav::choice_id(&message).unwrap_or_else(|| {
        iced::advanced::widget::Id::from(format!("installer-button-{message:?}"))
    });
    native_button(label, message).id(id)
}

pub(crate) fn view(app: &Installer) -> Element<'_, Message> {
    app.localizer.view(|| localized_view(app))
}

fn localized_view(app: &Installer) -> Element<'_, Message> {
    let shell = enz_toast_layer(
        frame::shell(app),
        network_notice(app),
        ToastOverlayPlacement::default().bottom_inset(frame::FOOTER_HEIGHT),
    );
    enz_modal_host(
        shell,
        if app.log_transfer.is_some() {
            Some(
                responsive(move |size| {
                    container(qr_dialog(app, size.height))
                        .center_x(Length::Fill)
                        .center_y(Length::Fill)
                })
                .into(),
            )
        } else {
            app.exit_menu
                .then(|| exit_dialog(app))
                .or_else(|| app.remote.dialog.map(|kind| remote_help::dialog(app, kind)))
        },
        Message::Modal,
    )
    .scope(presentation_scope_id("installer-exit"))
    .label(if app.log_transfer.is_some() {
        app.tr("Copy installation logs")
    } else if !app.exit_menu && app.remote.dialog.is_some() {
        app.tr("Remote help")
    } else {
        app.tr("Installation options")
    })
    .into_element()
}

// The notice persists until dismissal or the next network request.
fn network_notice(app: &Installer) -> Option<Element<'_, Message>> {
    (app.step == Step::Network && !app.network_error.is_empty() && app.network_selection.is_none())
        .then(|| {
            enz_notice_stack(vec![
                EnzNotice::new(
                    "installer-network-error",
                    app.tr("Could not connect"),
                    ToastTone::Warning,
                )
                .description(crate::i18n::translate(&app.localizer, &app.network_error))
                .on_dismiss(Message::DismissNetworkError),
            ])
            .into_element()
        })
}

fn theme_toggle(app: &Installer) -> Element<'_, Message> {
    enzui_widgets::switch::switch(app.dark, Message::Theme)
        .id(iced::advanced::widget::Id::new("installer-theme"))
        .geometry(enzui_widgets::switch::SwitchGeometry::LG)
        .thumb_icon(if app.dark { "moon" } else { "sun" })
        .label(app.tr("Dark appearance"))
        .colors(|theme, state| {
            let mut colors = enzui_widgets::switch::default_colors(theme, state);
            let palette = enzui_widgets::theme_lookup::palette(theme);
            colors.thumb = palette.surface_elevated;
            if !state.on {
                colors.track = if state.hovered {
                    palette.control_border_strong
                } else {
                    palette.control_border
                };
            }
            colors
        })
        .into()
}

fn exit_dialog(app: &Installer) -> Element<'_, Message> {
    let busy = (app.step == Step::Installing && app.outcome == Outcome::Running) || app.disks_busy;
    let mut body = column![
        header(
            "power",
            app.tr("Installation options"),
            if busy {
                app.tr("Please wait for installation to finish before restarting or shutting down.")
            } else {
                app.tr("Start over, or turn off this computer.")
            }
        ),
        enz_button(app.tr("Restart installation"), Message::Reset)
            .icon("rotate-ccw")
            .kind(ButtonKind::Secondary)
            .enabled(
                !busy
                    && app.step != Step::Finished
                    && !(matches!(app.outcome, Outcome::Failed(_)) && !app.demo)
            )
            .into_element(),
        enz_button(app.tr("Reboot computer"), Message::Restart)
            .icon("refresh-cw")
            .kind(ButtonKind::Secondary)
            .enabled(!busy && !app.power_pending)
            .into_element(),
        enz_button(app.tr("Shut down"), Message::PowerOff)
            .icon("power")
            .kind(ButtonKind::Secondary)
            .enabled(!busy && !app.power_pending)
            .into_element(),
        enz_divider().into_element(),
        row![
            Space::new().width(Length::Fill),
            enz_button(app.tr("Cancel"), Message::DismissExit)
                .kind(ButtonKind::Accent)
                .into_element()
        ],
    ]
    .spacing(16.0);
    if !app.power_error.is_empty() {
        body = body.push(power_error(app));
    }
    enz_modal_surface(body.into())
        .width(520.0)
        .padding(24.0)
        .into_element()
}

/// The current page's content without its title, or the full Review page.
fn page_form(
    app: &Installer,
    compact: bool,
    list_height: f32,
    headers: bool,
) -> Element<'_, Message> {
    match app.step {
        Step::Welcome => welcome(app, list_height),
        Step::Region => region(app, compact, list_height),
        Step::Timezone => timezone(app, list_height),
        Step::Network => network(app),
        Step::Encryption if app.recovery_page => recovery_key(app, compact),
        Step::Encryption => encryption(app),
        Step::Disk => disk(app),
        Step::Account => account(app),
        Step::Review => review(app, compact, headers),
        Step::Installing => installing(app, compact, headers),
        Step::Finished => finished(app, compact),
    }
}

/// The position of the current page among the listed steps.
fn step_index(app: &Installer) -> usize {
    (app.step as usize).min(Step::LISTED.len() - 1)
}

/// The primary action for the current page; installing pages have none.
fn next_button(app: &Installer) -> Option<Element<'_, Message>> {
    use enzui_widgets::button::ButtonIconPosition;
    let (next, label, icon, position) = match app.step {
        Step::Welcome => (
            Message::Next,
            app.tr("Get Started"),
            "arrow-right",
            ButtonIconPosition::Trailing,
        ),
        Step::Network if !app.network.connected() => (
            Message::Next,
            app.tr("Continue offline"),
            "arrow-right",
            ButtonIconPosition::Trailing,
        ),
        Step::Review => (
            Message::Install,
            if app.partition_choice.is_some() {
                app.tr("Install Alongside")
            } else {
                app.tr("Erase Disk & Install")
            },
            "hard-drive-download",
            ButtonIconPosition::Leading,
        ),
        Step::Installing | Step::Finished => return None,
        _ => (
            Message::Next,
            app.tr("Continue"),
            "arrow-right",
            ButtonIconPosition::Trailing,
        ),
    };
    Some(
        enz_button(label, next)
            .icon(icon)
            .icon_position(position)
            .kind(
                if app.step == Step::Review && app.partition_choice.is_none() {
                    ButtonKind::Destructive
                } else {
                    ButtonKind::Accent
                },
            )
            .enabled(app.blocker().is_none())
            .into_element(),
    )
}

fn back_button(app: &Installer) -> Option<Element<'_, Message>> {
    (app.step != Step::Welcome && app.step < Step::Installing).then(|| {
        enz_button(app.tr("Back"), Message::Back)
            .icon("arrow-left")
            .kind(ButtonKind::Secondary)
            .into_element()
    })
}

fn blocker_text(app: &Installer) -> Option<Element<'_, Message>> {
    app.blocker()
        .filter(|_| !app.recovery_key_hidden())
        .map(|label| note("info", app.tr(label)))
}

/// A quiet one-line remark with a leading icon.
fn note<'a>(icon: &'a str, label: impl Into<String>) -> Element<'a, Message> {
    row![
        enz_icon(icon).size(16.0).tint_theme_tone(IconTone::Muted),
        enz_text(label.into())
            .size(TextSize::Callout)
            .tone(TextTone::Muted)
    ]
    .spacing(8.0)
    .align_y(Alignment::Center)
    .into()
}

/// Every page's heading: what the step is, and one line on why.
fn page_heading(app: &Installer) -> (&str, &str) {
    match app.step {
        Step::Welcome => (
            app.tr("Welcome to enzimOS"),
            app.tr("Choose the language for the installer and your new system."),
        ),
        Step::Region => (
            app.tr("Keyboard layout"),
            app.tr("Pick the layout that matches your keyboard, then try it out."),
        ),
        Step::Timezone => (
            app.tr("Time zone"),
            app.tr("Set where you are so the clock and calendar are right."),
        ),
        Step::Network => (
            app.tr("Network"),
            app.tr("Connect now, or finish setup offline."),
        ),
        Step::Disk => (
            app.tr("Where to install"),
            app.tr("Choose the disk for enzimOS and how to use it."),
        ),
        Step::Encryption if app.recovery_page => (
            app.tr("Recovery key"),
            app.tr("It opens the disk if you forget the passphrase. You see it only now."),
        ),
        Step::Encryption => (
            app.tr("Encryption"),
            app.tr("Protect your files if the computer is lost or stolen."),
        ),
        Step::Account => (
            app.tr("Your account"),
            app.tr(
                "You sign in with this account. It can install apps and change system settings.",
            ),
        ),
        Step::Review => (
            app.tr("Ready to install"),
            app.tr("Check your choices. Nothing has been changed yet."),
        ),
        Step::Installing => (installing_title(app), installing_subtitle(app)),
        Step::Finished => (
            app.tr("enzimOS is installed"),
            app.tr("Restart to start using your new system."),
        ),
    }
}

/// A raised group, as cards are drawn across enzUI.
fn card_style(theme: &iced::Theme) -> container::Style {
    let palette = enzui_widgets::theme_lookup::palette(theme);
    container::Style::default()
        .background(palette.surface_elevated)
        .border(iced::Border {
            color: palette.border,
            width: 1.0,
            radius: 12.0.into(),
        })
}

/// A selectable row with an icon, two lines, a trailing value and a check
/// when selected: the same selection language as the language list.
fn choice_row<'a>(
    icon: &'a str,
    title: String,
    subtitle: String,
    trailing: String,
    selected: bool,
    enabled: bool,
    message: Message,
) -> Element<'a, Message> {
    let id = crate::keyboard_nav::choice_id(&message);
    let check: Element<'a, Message> = if selected {
        enz_icon("circle-check")
            .size(18.0)
            .tint_theme_accent()
            .into()
    } else {
        Space::new().width(18.0).into()
    };
    let title = enz_text(title).tone(if !enabled {
        TextTone::Disabled
    } else if selected {
        TextTone::Accent
    } else {
        TextTone::Default
    });
    let content = row![
        enz_icon(icon).size(20.0).tint_theme_tone(if selected {
            IconTone::Accent
        } else {
            IconTone::Muted
        }),
        column![
            title,
            enz_text(subtitle)
                .size(TextSize::Caption)
                .tone(TextTone::Muted)
        ]
        .spacing(2.0)
        .width(Length::Fill),
        enz_text(trailing).tone(TextTone::Muted),
        check
    ]
    .spacing(12.0)
    .align_y(Alignment::Center);
    let mut button =
        enzui_widgets::focus_button::focus_button_maybe(content, enabled.then_some(message))
            .padding([9.0, 12.0])
            .width(Length::Fill)
            .style_focus(move |theme: &iced::Theme, status| {
                use enzui_widgets::focus_button::FocusStatus;
                let p = enzui_widgets::theme_lookup::palette(theme);
                let hover = matches!(status, FocusStatus::Hovered | FocusStatus::Pressed);
                iced::widget::button::Style {
                    background: if selected {
                        Some(p.surface_selected.into())
                    } else if hover && enabled {
                        Some(p.overlay_hover().into())
                    } else {
                        None
                    },
                    text_color: p.text,
                    border: iced::Border {
                        color: if status == FocusStatus::Focused {
                            p.focus_ring
                        } else {
                            iced::Color::TRANSPARENT
                        },
                        width: 2.0,
                        radius: 8.0.into(),
                    },
                    ..Default::default()
                }
            });
    if let Some(id) = id {
        button = button.id(id);
    }
    button.into()
}

/// An inline warning or notice: an icon and two lines, no box.
fn install_warning<'a>(title: String, body: String, danger: bool) -> Element<'a, Message> {
    let icon = enz_icon(if danger { "triangle-alert" } else { "info" })
        .size(18.0)
        .tint_theme_tone(if danger {
            IconTone::Danger
        } else {
            IconTone::Accent
        });
    let text = column![
        enz_text(title).tone(if danger {
            TextTone::Danger
        } else {
            TextTone::Default
        }),
        enz_text(body).size(TextSize::Callout).tone(TextTone::Muted)
    ]
    .spacing(2.0);
    container(row![icon, text].spacing(12.0).align_y(Alignment::Start))
        .padding([4.0, 2.0])
        .into()
}

fn header<'a>(icon: &str, title: &'a str, subtitle: &'a str) -> Element<'a, Message> {
    row![
        container(
            enz_icon(icon)
                .size(30.0)
                .tint_resolved(|theme| enzui_widgets::theme_lookup::palette(theme).text),
        )
        .padding(12.0),
        column![
            enz_text(title).size(TextSize::Title1),
            enz_text(subtitle)
                .size(TextSize::Body)
                .tone(TextTone::Muted)
        ]
        .spacing(4.0),
    ]
    .spacing(12.0)
    .align_y(Alignment::Center)
    .into()
}

fn selected_row<'a>(
    label: impl Into<String>,
    message: Message,
    selected: bool,
) -> Element<'a, Message> {
    let id = crate::keyboard_nav::choice_id(&message);
    let mut row = enz_sidebar_row(label, message).selected(selected);
    if let Some(id) = id {
        row = row.id(id);
    }
    if selected {
        row.trailing(enz_icon("circle-check").size(18.0).tint_theme_accent())
            .into()
    } else {
        row.trailing(Space::new().width(18.0)).into()
    }
}
fn review(app: &Installer, compact: bool, headers: bool) -> Element<'_, Message> {
    let plan = app.plan();
    let disk = app.disk.map(|i| &app.disks[i]);
    let (city, region) = app.zone_parts(&plan.timezone);
    let uefi = app.demo || std::path::Path::new("/sys/firmware/efi").is_dir();
    let rows = column![
        enz_preferences_row(app.tr("Language"))
            .icon("languages")
            .action(
                system::LANGUAGES[app.language].0,
                Message::Go(Step::Welcome)
            )
            .into_element(),
        enz_preferences_row(app.tr("Keyboard"))
            .icon("keyboard")
            .action(
                system::KEYBOARDS[app.keyboard].label,
                Message::Go(Step::Region)
            )
            .into_element(),
        enz_preferences_row(app.tr("Time zone"))
            .icon("clock")
            .action(format!("{city}, {region}"), Message::Go(Step::Timezone))
            .into_element(),
    ];
    let mut storage = column![
        enz_preferences_row(disk.map_or_else(String::new, |d| app.disk_title(d)))
            .icon("hard-drive")
            .subtitle(disk.map(|d| app.disk_detail(d)).unwrap_or_default())
            .action(
                disk.map(|d| system::human_size(d.bytes))
                    .unwrap_or_default(),
                Message::Go(Step::Disk)
            )
            .into_element(),
        enz_preferences_row(app.tr("Encryption"))
            .icon("lock")
            .action(
                if plan.encrypt {
                    app.tr("On")
                } else {
                    app.tr("Off")
                },
                Message::Go(Step::Encryption)
            )
            .into_element(),
    ];
    if app.secure_boot {
        storage = storage.push(
            enz_preferences_row(app.tr("Secure Boot"))
                .icon("shield")
                .subtitle(app.tr("Enroll the machine key at the first restart"))
                .action(app.tr("On"), Message::Go(Step::Encryption))
                .into_element(),
        );
    }
    if uefi {
        storage = storage.push(
            enz_preferences_row(app.tr("Startup"))
                .icon("power")
                .subtitle(if app.disk_mode == Some(false) {
                    app.tr("enzimOS becomes the default boot entry.")
                } else {
                    app.tr("enzimOS becomes the default. Its boot menu still offers other available systems.")
                })
                .subtitle_wrap(true)
                .into_element(),
        );
    }
    let account = column![
        enz_preferences_row(plan.full_name.clone())
            .icon("user")
            .subtitle(app.trf("Administrator · {0}", &[&plan.user]))
            .action("", Message::Go(Step::Account))
            .into_element(),
        enz_preferences_row(app.tr("Computer name"))
            .icon("monitor")
            .action(plan.hostname.clone(), Message::Go(Step::Account))
            .into_element(),
    ];
    let mut page = column![];
    if headers {
        page = page.push(header(
            "list-checks",
            app.tr("Ready to install"),
            app.tr("Check your choices. Nothing has been changed yet."),
        ));
    }
    // The erase warning sits beside the install button; installing alongside
    // gets a notice here.
    if let Some(i) = app.partition_choice {
        page = page.push(install_warning(
            app.tr("Install alongside the existing system").to_owned(),
            app.trf(
                "{0} for enzimOS. Existing partitions stay in place. enzimOS gets its own boot and system partitions.",
                &[&system::human_size(app.partition_choices[i].bytes)],
            ),
            false,
        ));
    }
    if app.secure_boot && app.partition_choice.is_some() {
        page = page.push(
            enz_banner(app.tr("Before installing alongside Windows"))
                .body(app.tr("If Windows uses BitLocker, have its recovery key ready. Windows updates that change the Secure Boot key lists can make enzimOS ask for its disk passphrase or recovery key. After signing in, set up TPM unlock again in Settings › Privacy & Security › Disk unlock."))
                .tone(BannerTone::Warning)
                .into_element(),
        );
    }
    let region = enz_preferences_group(rows)
        .title(app.tr("Region"))
        .into_element();
    let storage = enz_preferences_group(storage)
        .title(app.tr("Storage"))
        .into_element();
    let account = enz_preferences_group(account)
        .title(app.tr("Account"))
        .into_element();
    page = if compact {
        page.extend([region, storage, account])
    } else {
        page.push(region).push(
            row![
                container(storage).width(Length::Fill),
                container(account).width(Length::Fill)
            ]
            .spacing(24.0),
        )
    };
    page = page.push(
        enz_preferences_group(
            enz_preferences_row(app.tr("Check the installation medium first"))
                .subtitle(app.tr("Reads every package on the install drive before the disk is changed; adds a few minutes on slow USB drives. Each package is still signature-checked as it installs."))
                .subtitle_wrap(true)
                .icon("shield-check")
                .control(enzui_widgets::switch::switch(app.check_media, Message::CheckMedia)
                    .id(iced::advanced::widget::Id::new("installer-check-media"))
                    .label(app.tr("Check the installation medium first")))
                .into_element(),
        )
        .title(app.tr("Before installing"))
        .into_element(),
    );
    if app.offers_updates() {
        let label = app.tr("Install the latest updates");
        page = page.push(
            enz_preferences_group(
                enz_preferences_row(label)
                    .subtitle(app.tr(
                        "Downloads updates after installing. This can take a while on a slow connection.",
                    ))
                    .subtitle_wrap(true)
                    .icon("refresh-cw")
                    .control(
                        enzui_widgets::switch::switch(app.updates(), Message::Update)
                            .id(iced::advanced::widget::Id::new("installer-update"))
                            .label(label),
                    )
                    .into_element(),
            )
            .title(app.tr("After installation"))
            .into_element(),
        );
    }
    page.spacing(18.0).into()
}

pub(crate) fn activity_text(app: &Installer) -> Option<String> {
    use system::{Activity, UpdateStep};
    let count = |n: u64| crate::i18n::decimal(&n.to_string());
    let text = match app.activity? {
        Activity::MediaBytes { done, total } => app.trf(
            "Checked {0} of {1}",
            &[&system::human_size(done), &system::human_size(total)],
        ),
        Activity::MediaFiles { done, total } => {
            app.trf("Checked {0} of {1} files", &[&count(done), &count(total)])
        }
        Activity::Signatures { done, total } => app.trf(
            "Checked {0} of {1} package signatures",
            &[&count(done), &count(total)],
        ),
        Activity::AppSources => app.tr("Adding app sources").to_owned(),
        Activity::Apps {
            count: n,
            enzimos: false,
        } => app.trn("Installing {0} apps from Flathub", n),
        Activity::Apps {
            count: n,
            enzimos: true,
        } => app.trn("Installing {0} enzimOS apps", n),
        Activity::CheckingApps => app.tr("Checking the installed apps").to_owned(),
        Activity::AppGraphics => app.tr("Adding graphics support for apps").to_owned(),
        Activity::Store => app.tr("Setting up the Store").to_owned(),
        Activity::DefaultApps => app.tr("Setting default apps").to_owned(),
        Activity::Written(_) => return None,
        Activity::Update(_) if app.update_skipped => app.tr("Skipping the update…").to_owned(),
        Activity::Update(step) => match step {
            UpdateStep::Checking => app.tr("Checking for updates").to_owned(),
            UpdateStep::Downloading { done, total } => app.trf(
                "Downloaded {0} of {1}",
                &[&system::human_size(done), &system::human_size(total)],
            ),
            UpdateStep::Installing => app.tr("Installing packages").to_owned(),
            UpdateStep::Finishing | UpdateStep::Switching => {
                app.tr("Preparing the new version").to_owned()
            }
            UpdateStep::Apps => app.tr("Updating apps").to_owned(),
        },
    };
    Some(match app.written_mb {
        // Sized like the disks elsewhere in the installer: "822 MB", "2.9 GB".
        Some(megabytes) => app.trf(
            "{0} · {1} written",
            &[
                &text,
                &system::human_size(megabytes.saturating_mul(1_000_000)),
            ],
        ),
        None => text,
    })
}

fn installing(app: &Installer, compact: bool, headers: bool) -> Element<'_, Message> {
    let failed = matches!(app.outcome, Outcome::Failed(_));
    let progress = enz_progress_bar(app.install_fraction)
        .busy(app.outcome == Outcome::Running)
        .bar_height(10.0)
        .bar_radius(5.0)
        .into_element();
    let mut page = column![].spacing(if compact { 14.0 } else { 18.0 });
    if headers {
        page = page.push(header(
            if failed { "circle-alert" } else { "download" },
            installing_title(app),
            installing_subtitle(app),
        ));
    }
    let shown = &system::STAGES[..system::stages(app.updating)];
    let stage = app.stage.min(shown.len() - 1);
    let stages = shown
        .iter()
        .enumerate()
        .map(|(i, _)| {
            let label = system::stage_label(i, app.check_media);
            let marker: Element<'_, Message> = if i < stage {
                enz_icon("circle-check")
                    .size(18.0)
                    .tint_theme_tone(IconTone::Success)
                    .into()
            } else if i > stage {
                enz_icon("circle")
                    .size(18.0)
                    .tint_theme_tone(IconTone::Subtle)
                    .into()
            } else if failed {
                enz_icon("circle-x")
                    .size(18.0)
                    .tint_theme_tone(IconTone::Danger)
                    .into()
            } else {
                enzui_widgets::enz_spinner().size(18.0).into_element()
            };
            row![
                container(marker).width(22.0).center_x(22.0),
                enz_text(app.tr(label)).tone(if i < app.stage {
                    TextTone::Muted
                } else if i == app.stage {
                    TextTone::Default
                } else {
                    TextTone::Subtle
                })
            ]
            .spacing(12.0)
            .align_y(Alignment::Center)
            .into()
        })
        .collect::<Vec<Element<'_, Message>>>();
    let stages = column(stages).spacing(if compact { 6.0 } else { 10.0 });
    // A failed run keeps only the stage list: the banner below says why, and
    // a stopped bar or percentage adds nothing.
    page = page.push(if failed {
        Element::from(stages)
    } else {
        column![
            row![
                enz_text(app.tr(system::stage_label(stage, app.check_media)))
                    .size(TextSize::Headline),
                Space::new().width(Length::Fill),
                enz_text(format!("{:.0}%", app.install_fraction * 100.0)).tone(TextTone::Muted)
            ]
            .align_y(Alignment::Center),
            progress,
            // A blank line keeps the stage list still while the activity appears.
            enz_text(activity_text(app).unwrap_or_else(|| " ".into())).tone(TextTone::Muted),
            Space::new().height(4.0),
            stages,
        ]
        .spacing(12.0)
        .into()
    });
    if let Outcome::Failed(error) = &app.outcome {
        let uncertain = error.restart_required;
        let mut detail = if uncertain {
            format!(
                "{}\n{}",
                app.tr(RESTART_BODY),
                failure_reason(&error.detail)
            )
        } else {
            failure_reason(&error.detail)
        };
        if !app.demo && system::log_path().is_file() {
            detail.push('\n');
            detail.push_str(&app.trf(
                "The full log is in {0}.",
                &[&system::log_path().display().to_string()],
            ));
        }
        page = page.push(
            enz_banner(app.tr(if uncertain {
                "Restart before trying again"
            } else {
                "The installer stopped"
            }))
            .body(detail)
            .tone(BannerTone::Danger)
            .into_element(),
        );
    }
    let skip = matches!(app.activity, Some(system::Activity::Update(step)) if step != system::UpdateStep::Switching)
        .then(|| {
            enz_button(app.tr("Skip Update"), Message::SkipUpdate)
                .id("installer-skip-update".into())
                .kind(ButtonKind::Secondary)
                .enabled(!app.update_skipped)
                .into_element()
        });
    if !app.show_log {
        let toggle = enz_button(app.tr("Show Details"), Message::ToggleLog)
            .kind(ButtonKind::Plain)
            .icon("chevron-down")
            .into_element();
        page = page.push(
            row![]
                .push(skip)
                .push(Space::new().width(Length::Fill))
                .push(toggle)
                .align_y(Alignment::Center),
        );
        return page.into();
    }
    page = page.push(skip);
    let ink = iced::Color::from_rgb8(196, 206, 214);
    let last: Vec<Element<'_, Message>> = app
        .lines
        .iter()
        .rev()
        .take(400)
        .rev()
        .map(|line| {
            text(line.as_str())
                .size(11.5)
                .font(iced::Font::MONOSPACE)
                .color(ink)
                .into()
        })
        .collect();
    let live = !failed && app.outcome == Outcome::Running;
    let bar = container(
        row![
            text("●").size(10.0).color(if failed {
                iced::Color::from_rgb8(232, 98, 92)
            } else if live {
                iced::Color::from_rgb8(88, 190, 138)
            } else {
                iced::Color::from_rgb8(120, 130, 140)
            }),
            text(app.tr("Installation output"))
                .size(12.0)
                .color(iced::Color::from_rgb8(214, 222, 228)),
            Space::new().width(Length::Fill),
            terminal_button("qr-code", app.tr("Copy logs with QR"), Message::ShowQr),
            terminal_button("chevron-up", app.tr("Hide Details"), Message::ToggleLog),
        ]
        .spacing(10.0)
        .align_y(Alignment::Center),
    )
    .padding(iced::Padding {
        top: 4.0,
        right: 8.0,
        bottom: 4.0,
        left: 14.0,
    })
    .style(|_| {
        container::Style::default()
            .background(iced::Color::from_rgb8(36, 41, 48))
            .border(iced::Border {
                radius: iced::border::Radius::default().top(10.0),
                ..Default::default()
            })
    });
    let body = container(
        scrollable(container(column(last).spacing(2.0)).padding([10.0, 14.0]))
            .width(Length::Fill)
            .id("install-terminal")
            .style(|theme, status| {
                let mut style = iced::widget::scrollable::default(theme, status);
                for rail in [&mut style.vertical_rail, &mut style.horizontal_rail] {
                    rail.background = None;
                    rail.border = iced::Border::default();
                    rail.scroller.background = iced::Color::from_rgba8(255, 255, 255, 0.22).into();
                    rail.scroller.border = iced::Border::default().rounded(3.0);
                }
                style
            })
            .height(if compact { 150.0 } else { 200.0 }),
    )
    .style(|_| {
        container::Style::default()
            .background(iced::Color::from_rgb8(22, 26, 31))
            .border(iced::Border {
                radius: iced::border::Radius::default().bottom(10.0),
                ..Default::default()
            })
    });
    page = page.push(
        // In dark mode the output is close to the window colour; a hairline
        // keeps its edge.
        container(column![bar, body])
            .width(Length::Fill)
            .padding(if app.dark { 1.0 } else { 0.0 })
            .style(|theme| {
                let p = enzui_widgets::theme_lookup::palette(theme);
                if p.is_dark() {
                    container::Style::default()
                        .background(p.border)
                        .border(iced::Border::default().rounded(11.0))
                } else {
                    container::Style::default()
                }
            }),
    );
    page.into()
}

fn installing_title(app: &Installer) -> &str {
    if matches!(app.outcome, Outcome::Failed(_)) {
        app.tr("Installation failed")
    } else {
        app.tr("Installing enzimOS")
    }
}

fn installing_subtitle(app: &Installer) -> &str {
    if matches!(app.outcome, Outcome::Failed(_)) {
        app.tr("Your other disks were not changed.")
    } else if matches!(app.activity, Some(system::Activity::Update(_))) {
        app.tr("enzimOS is installed. Now it gets the latest updates.")
    } else {
        app.tr("This takes a few minutes. You can leave the computer on its own.")
    }
}

// The worker's failure line without its "stopped" prefix, which the banner
// title already says.
fn failure_reason(error: &str) -> String {
    let reason = ["Installation failed: ", "Googlebook installation stopped: "]
        .iter()
        .find_map(|prefix| error.strip_prefix(prefix))
        .unwrap_or(error)
        .trim();
    let mut chars = reason.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn terminal_button<'a>(icon: &'a str, label: &'a str, message: Message) -> Element<'a, Message> {
    let ink = iced::Color::from_rgb8(214, 222, 228);
    iced::widget::button(
        row![
            enz_icon(icon).size(14.0).tint(ink),
            text(label).size(12.0).color(ink)
        ]
        .spacing(6.0)
        .align_y(Alignment::Center),
    )
    .padding([5.0, 9.0])
    .style(move |_, status| iced::widget::button::Style {
        background: matches!(
            status,
            iced::widget::button::Status::Hovered | iced::widget::button::Status::Pressed
        )
        .then(|| iced::Color::from_rgba8(255, 255, 255, 0.10).into()),
        text_color: ink,
        border: iced::Border::default().rounded(6.0),
        ..Default::default()
    })
    .on_press(message)
    .into()
}

fn finished(app: &Installer, _compact: bool) -> Element<'_, Message> {
    use system::UpdateResult;
    let mut steps = column![].spacing(12.0);
    let step = |n: &str, label: &'static str| -> Element<'_, Message> {
        row![
            container(
                enz_text(n.to_owned())
                    .size(TextSize::Callout)
                    .tone(TextTone::Accent)
            )
            .width(26.0)
            .height(26.0)
            .center_x(26.0)
            .center_y(26.0)
            .style(|theme| {
                let p = enzui_widgets::theme_lookup::palette(theme);
                container::Style::default()
                    .background(p.accent_soft)
                    .border(iced::Border::default().rounded(13.0))
            }),
            enz_text(app.tr(label))
        ]
        .spacing(12.0)
        .align_y(Alignment::Center)
        .into()
    };
    if app.mok_fingerprint.is_some() {
        steps = steps
            .push(step("1", "Remove the install medium and restart."))
            .push(step(
                "2",
                "In MokManager, choose Enroll key from disk and select ENROLL_THIS_KEY.cer.",
            ))
            .push(step(
                "3",
                "Unlock the disk with your passphrase, then sign in.",
            ));
    } else {
        steps = steps
            .push(step("1", "Remove the installation medium."))
            .push(step("2", "Restart the computer."))
            .push(step("3", "Sign in with the account you created."));
    }
    let mut page = column![
        container(
            column![
                enz_text(app.tr("Next steps")).size(TextSize::Headline),
                steps
            ]
            .spacing(14.0)
        )
        .padding([18.0, 20.0])
        .width(Length::Fill)
        .style(card_style)
    ]
    .spacing(18.0);
    if let Some(fingerprint) = &app.mok_fingerprint {
        page = page.push(note(
            "key-round",
            format!("{} {fingerprint}", app.tr("Key fingerprint:")),
        ));
    }
    page = match app.update_result {
        Some(UpdateResult::Current) => {
            page.push(note("circle-check", app.tr("enzimOS is up to date.")))
        }
        Some(UpdateResult::AppsLater) => page.push(note(
            "info",
            format!(
                "{} {}",
                app.tr("enzimOS is up to date."),
                app.tr("Some apps will update after the first start.")
            ),
        )),
        Some(UpdateResult::Later(reason)) => page.push(
            enz_banner(app.tr("Updates will come after the first start"))
                .body(app.tr(reason).to_owned())
                .tone(BannerTone::Info)
                .into_element(),
        ),
        None => page,
    };
    if app.cleanup_incomplete {
        page = page.push(enz_banner(app.tr("Sensitive installation inputs need cleanup"))
            .body(app.tr("Installation succeeded. Restart or shut down to clear the live environment. Do not reinstall.").to_owned())
            .tone(BannerTone::Warning).into_element());
    }
    page.into()
}

fn power_error(app: &Installer) -> Element<'_, Message> {
    enz_banner(app.tr("Power command failed"))
        .body(app.power_error.clone())
        .tone(BannerTone::Danger)
        .into_element()
}

const RESTART_BODY: &str = "The installer stopped while it was changing this disk, so the disk may be partly changed. It won't write to the disk again until the computer restarts. Restart from the installation medium, then choose the disk and review the plan again.";

fn retry_actions(app: &Installer) -> Element<'_, Message> {
    if matches!(&app.outcome, Outcome::Failed(error) if error.restart_required) {
        return finished_actions(app);
    }
    row![
        Space::new().width(Length::Fill),
        enz_button(app.tr("Quit Installer"), Message::Quit)
            .icon("log-out")
            .kind(ButtonKind::Secondary)
            .into_element(),
        enz_button(app.tr("Try Again"), Message::TryAgain)
            .id("installer-try-again".into())
            .enabled(!app.power_pending)
            .icon("rotate-ccw")
            .kind(ButtonKind::Accent)
            .into_element()
    ]
    .spacing(12.0)
    .align_y(Alignment::Center)
    .into()
}

/// The finished page's actions.
fn finished_actions(app: &Installer) -> Element<'_, Message> {
    let actions = row![
        Space::new().width(Length::Fill),
        enz_button(app.tr("Shut Down"), Message::PowerOff)
            .id("installer-finish-poweroff".into())
            .icon("power")
            .kind(ButtonKind::Secondary)
            .enabled(!app.power_pending)
            .into_element(),
        enz_button(app.tr("Restart Now"), Message::Restart)
            .id("installer-finish-reboot".into())
            .icon("rotate-ccw")
            .kind(ButtonKind::Accent)
            .enabled(!app.power_pending)
            .into_element()
    ]
    .spacing(12.0)
    .align_y(Alignment::Center);
    let mut footer = column![].spacing(12.0);
    if !app.power_error.is_empty() {
        footer = footer.push(power_error(app));
    }
    footer.push(actions).into()
}

fn qr_dialog(app: &Installer, height: f32) -> Element<'_, Message> {
    let transfer = app.log_transfer.as_ref().expect("QR modal state");
    let body = column![
        row![
            enz_text(app.tr("Latest installation output")).size(TextSize::Title2),
            Space::new().width(Length::Fill),
            enz_button(app.tr("Close"), Message::CloseQr)
                .kind(ButtonKind::Secondary)
                .into_element()
        ]
        .align_y(Alignment::Center),
        container(
            iced::widget::qr_code(&transfer.code)
                .total_size((height - 180.0).clamp(180.0, 360.0))
                .style(|_| iced::widget::qr_code::Style {
                    cell: iced::Color::BLACK,
                    background: iced::Color::WHITE,
                })
        )
        .padding(16.0)
        .style(|_| container::Style::default().background(iced::Color::WHITE))
        .center_x(Length::Fill),
        enz_text(app.tr("Scan to copy · updates every second"))
            .size(TextSize::Caption)
            .tone(TextTone::Muted),
    ]
    .spacing(16.0);
    enz_modal_surface(body.into())
        .width(540.0)
        .padding(20.0)
        .into_element()
}

/// A list's title beside the button that reads the list again.
fn refresh_header<'a>(
    app: &'a Installer,
    title: &'a str,
    refresh: Message,
    enabled: bool,
) -> Element<'a, Message> {
    row![
        enz_text(title).size(TextSize::Headline),
        Space::new().width(Length::Fill),
        enz_button(app.tr("Refresh"), refresh)
            .icon("refresh-cw")
            .kind(ButtonKind::Secondary)
            .enabled(enabled)
            .into_element()
    ]
    .align_y(Alignment::Center)
    .into()
}

fn network(app: &Installer) -> Element<'_, Message> {
    let mut body = column![refresh_header(
        app,
        app.tr("Connections"),
        Message::NetworkRefresh,
        !app.network_busy
    ),]
    .spacing(18.0);
    for device in &app.network.devices {
        if device.kind == "ethernet" {
            let connected = device.state == "connected";
            let mut wired = enz_preferences_row(app.tr("Wired connection"))
                .icon("network")
                .subtitle(if connected {
                    app.tr("Connected")
                } else {
                    app.tr("Connect an Ethernet cable")
                });
            if !connected {
                wired = wired
                    .action(
                        app.tr("Connect"),
                        Message::NetworkWired(device.device.clone()),
                    )
                    .enabled(!app.network_busy);
            }
            body = body.push(enz_preferences_group(wired.into_element()).into_element());
        }
    }
    if app.network.wifi_driver_after_setup && !app.network.connected() {
        body = body.push(
            enz_preferences_group(
                enz_preferences_row(app.tr("Wi-Fi needs a driver after setup"))
                    .icon("wifi-off")
                    .subtitle(app.tr("Setup doesn't need internet. After setup, connect once with an Ethernet cable or your phone's USB tethering so the Wi-Fi driver can download."))
                    .subtitle_wrap(true)
                    .into_element(),
            )
            .into_element(),
        );
    }
    if app.network.devices.iter().any(|d| d.kind == "wifi") {
        body = body.push(
            enz_preferences_row(app.tr("Wi-Fi"))
                .icon("wifi")
                .control(
                    enzui_widgets::switch::switch(app.network.radio, Message::NetworkRadio)
                        .id(iced::advanced::widget::Id::new("installer-wifi"))
                        .label(app.tr("Wi-Fi")),
                )
                .enabled(!app.network_busy)
                .into_element(),
        );
        let mut networks = column![].spacing(2.0);
        for (i, ap) in app.network.wifi.iter().enumerate() {
            let secure = !ap.security.is_empty() && ap.security != "--";
            let detail = if ap.active {
                app.tr("Connected").to_owned()
            } else if !ap.supported {
                app.tr("Requires enterprise or legacy settings").into()
            } else {
                let security = if secure {
                    &ap.security
                } else {
                    app.tr("Open network")
                };
                crate::i18n::format(
                    &app.localizer,
                    "{0} · {1}% signal",
                    &[("arg0", &security), ("arg1", &ap.signal)],
                )
            };
            let icon = if ap.signal >= 67 {
                "wifi-high"
            } else if ap.signal >= 34 {
                "wifi"
            } else {
                "wifi-low"
            };
            if app.network_selection == Some(i) && !ap.active {
                networks = networks.push(join_network(app, ap, icon, detail, secure));
            } else {
                networks = networks.push(choice_row(
                    icon,
                    ap.ssid.clone(),
                    detail,
                    String::new(),
                    ap.active,
                    !app.network_busy && ap.supported && !ap.active,
                    Message::NetworkSelect(i),
                ));
            }
        }
        if !app.network.wifi.is_empty() {
            body = body.push(enz_preferences_group(networks).into_element());
        } else if app.network.radio && !app.network_busy {
            body = body.push(
                enz_text(app.tr("No nearby networks found. Try Refresh.")).tone(TextTone::Muted),
            );
        }
    }
    if app.network_busy {
        body = body.push(enz_progress_bar(app.loading_fraction).into_element());
    } else if app.network.devices.is_empty() && app.network_error.is_empty() {
        body = body.push(
            enz_banner(app.tr("No network adapter found"))
                .body(app.tr("You can connect later from the desktop."))
                .tone(BannerTone::Info)
                .into_element(),
        );
    }
    let sources = if system::update_available(app.demo) {
        "enzimOS installs from this drive. With a connection, it can also get the latest updates."
    } else {
        "Setup uses the packages on this installation drive. No updates are downloaded."
    };
    body.push(note("package", app.tr(sources))).into()
}

/// The chosen network, opened in place to join it: a password field with its
/// show toggle and any error, then Cancel and Connect.
fn join_network<'a>(
    app: &'a Installer,
    ap: &'a crate::network::AccessPoint,
    icon: &'a str,
    detail: String,
    secure: bool,
) -> Element<'a, Message> {
    let mut body = column![
        row![
            enz_icon(icon).size(20.0).tint_theme_accent(),
            column![
                enz_text(ap.ssid.as_str()).tone(TextTone::Accent),
                enz_text(detail)
                    .size(TextSize::Caption)
                    .tone(TextTone::Muted)
            ]
            .spacing(2.0)
        ]
        .spacing(12.0)
        .align_y(Alignment::Center)
    ]
    .spacing(14.0);
    if secure {
        let field = enz_secure_field(
            &app.network_password,
            Message::NetworkPassword,
            app.network_revealed,
            Message::NetworkReveal,
        )
        .id(iced::advanced::widget::Id::new(
            "installer-network-password",
        ))
        .label(crate::i18n::translate(&app.localizer, "Password"))
        .placeholder(crate::i18n::translate(&app.localizer, "Wi-Fi password"))
        .on_submit(Message::NetworkConnect);
        let error = crate::i18n::translate(&app.localizer, &app.network_error);
        body = body.push(if app.network_error.is_empty() {
            field.into_element()
        } else {
            field.error(error).into_element()
        });
    }
    body = body.push(
        row![
            Space::new().width(Length::Fill),
            enz_button(app.tr("Cancel"), Message::NetworkCancel)
                .kind(ButtonKind::Secondary)
                .enabled(!app.network_busy)
                .into_element(),
            enz_button(
                if app.network_busy {
                    app.tr("Connecting…")
                } else if secure {
                    app.tr("Connect")
                } else {
                    app.tr("Join network")
                },
                Message::NetworkConnect
            )
            .icon("wifi")
            .kind(ButtonKind::Accent)
            .enabled(!app.network_busy && (!secure || !app.network_password.is_empty()))
            .into_element()
        ]
        .spacing(10.0)
        .align_y(Alignment::Center),
    );
    container(body)
        .padding([14.0, 14.0])
        .width(Length::Fill)
        .style(|theme| {
            let p = enzui_widgets::theme_lookup::palette(theme);
            container::Style::default()
                .background(p.surface_selected)
                .border(iced::Border::default().rounded(10.0))
        })
        .into()
}

const ENZIMOS_MARK: &[u8] = include_bytes!("../assets/enzimos-mark.svg");
