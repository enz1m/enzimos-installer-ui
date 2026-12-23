//! Installer selection, disk and account forms.

use super::*;
use crate::phone_page::PhonePage;
use enzimos_key_page::Unavailable;
use iced::widget::column;

pub(super) fn welcome(app: &Installer, list_height: f32) -> Element<'_, Message> {
    let languages = system::LANGUAGES
        .iter()
        .enumerate()
        .map(|(i, (label, ..))| selected_row(*label, Message::Language(i), app.language == i))
        .collect();
    list(languages, list_height, "")
}

pub(super) fn region(app: &Installer, compact: bool, list_height: f32) -> Element<'_, Message> {
    let keyboards = system::matching_keyboards(&app.keyboard_search)
        .map(|(i, k)| selected_row(k.label, Message::Keyboard(i), app.keyboard == i))
        .collect();
    let choices = column![
        enz_search_field(&app.keyboard_search, |v| Message::Edit(
            Field::KeyboardSearch,
            v
        ))
        .id(iced::advanced::widget::Id::new("installer-keyboard-search"))
        .placeholder(crate::i18n::translate(&app.localizer, "Search layouts"))
        .on_submit(Message::Next)
        .into_element(),
        list(
            keyboards,
            if compact {
                list_height.min(180.0)
            } else {
                list_height - 10.0
            },
            app.tr("No layout matches.")
        )
    ]
    .spacing(12.0);
    let test = container(
        column![
            enz_text(app.tr("Try your layout")).size(TextSize::Headline),
            enz_text(system::KEYBOARDS[app.keyboard].label).tone(TextTone::Muted),
            enz_text(system::KEYBOARDS[app.keyboard].note(app)).wrap(true),
            enz_text_field(
                crate::i18n::translate(&app.localizer, "Test your keyboard"),
                crate::i18n::translate(&app.localizer, "Type here to try the layout"),
                &app.keyboard_test,
                |v| Message::Edit(Field::KeyboardTest, v)
            )
            .id(iced::advanced::widget::Id::new("installer-keyboard-test"))
            .on_submit(Message::Next)
            .into_element()
        ]
        .spacing(10.0),
    )
    .padding([18.0, 20.0])
    .style(card_style);
    if compact {
        column![choices, test].spacing(20.0).into()
    } else {
        row![
            container(choices).width(Length::FillPortion(3)),
            container(test).width(Length::FillPortion(2))
        ]
        .spacing(24.0)
        .into()
    }
}

pub(super) fn timezone(app: &Installer, list_height: f32) -> Element<'_, Message> {
    let zones = app
        .zones
        .iter()
        .filter(|z| app.zone_matches(z))
        .map(|zone| {
            let (city, region) = app.zone_parts(zone);
            let row = enz_sidebar_row(city, Message::Zone(zone.clone()))
                .id(crate::keyboard_nav::choice_id(&Message::Zone(zone.clone())).unwrap())
                .count(region)
                .selected(&app.zone == zone);
            if &app.zone == zone {
                row.trailing(enz_icon("circle-check").size(18.0).tint_theme_accent())
                    .into()
            } else {
                row.into()
            }
        })
        .collect();
    column![
        enz_search_field(&app.zone_search, |v| Message::Edit(Field::ZoneSearch, v))
            .id(iced::advanced::widget::Id::new("installer-zone-search"))
            .placeholder(crate::i18n::translate(
                &app.localizer,
                "Search cities or countries"
            ))
            .on_submit(Message::Next)
            .into_element(),
        list(zones, list_height - 10.0, app.tr("No time zone matches.")),
    ]
    .spacing(16.0)
    .into()
}

pub(super) fn list<'a>(
    rows: Vec<Element<'a, Message>>,
    height: f32,
    empty: &'a str,
) -> Element<'a, Message> {
    let inner: Element<'a, Message> = if rows.is_empty() {
        container(enz_text(empty).tone(TextTone::Muted))
            .padding(12.0)
            .into()
    } else {
        column(rows).spacing(2.0).into()
    };
    enz_scroll_view(container(inner).padding(6.0))
        .id("installer-choices".into())
        .height(Length::Fixed(height))
        .into()
}

pub(super) fn disk(app: &Installer) -> Element<'_, Message> {
    let rows: Vec<Element<'_, Message>> = if app.disks.is_empty() {
        vec![
            enz_preferences_row(app.tr("No disks found"))
                .subtitle(app.tr("Connect an installation disk, then refresh."))
                .icon("shield-alert")
                .into_element(),
        ]
    } else {
        app.disks
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let mut detail = app.disk_detail(d);
                if !d.large_enough() {
                    let reason = app.trf("Needs at least {0} GiB", &[&d.minimum_gib()]);
                    detail = format!("{detail} · {reason}");
                } else if d.removable {
                    detail = format!("{detail} · {}", app.tr("removable"));
                }
                choice_row(
                    if d.transport == "usb" {
                        "usb"
                    } else {
                        "hard-drive"
                    },
                    app.disk_title(d),
                    detail,
                    system::human_size(d.bytes),
                    app.disk == Some(i),
                    d.large_enough(),
                    Message::Disk(i),
                )
            })
            .collect()
    };
    let mut page = column![
        column![
            refresh_header(app, app.tr("Disks"), Message::RefreshDisks, true),
            enz_preferences_group(column(rows)).into_element(),
        ]
        .spacing(10.0),
    ]
    .spacing(20.0);
    if let Some(d) = app.disk.map(|i| &app.disks[i]).filter(|d| d.large_enough()) {
        let alongside_available = app.alongside_available();
        let option = |alongside: bool, icon, title: &str, detail: &str| -> Element<'_, Message> {
            let enabled = !alongside || alongside_available;
            let selected = app.disk_mode == Some(alongside);
            let mut top = row![
                enz_icon(icon).size(24.0).tint_theme_tone(if enabled {
                    IconTone::Accent
                } else {
                    IconTone::Muted
                }),
                Space::new().width(Length::Fill)
            ]
            .height(26.0)
            .align_y(Alignment::Center);
            if selected {
                top = top.push(enz_icon("circle-check").size(20.0).tint_theme_accent());
            }
            enzui_widgets::focus_button::focus_button_maybe(
                column![
                    top,
                    enz_text(title).size(TextSize::Title3),
                    enz_text(detail).tone(TextTone::Muted),
                ]
                .spacing(12.0),
                enabled.then_some(Message::DiskMode(alongside)),
            )
            .padding(20.0)
            .width(Length::Fill)
            .id(crate::keyboard_nav::choice_id(&Message::DiskMode(alongside)).unwrap())
            .style_focus(move |theme: &iced::Theme, status| {
                let p = enzui_widgets::theme_lookup::palette(theme);
                let hover = matches!(
                    status,
                    enzui_widgets::focus_button::FocusStatus::Hovered
                        | enzui_widgets::focus_button::FocusStatus::Pressed
                );
                iced::widget::button::Style {
                    background: Some(
                        (if selected {
                            p.surface_selected
                        } else if hover {
                            p.surface_hover
                        } else {
                            p.surface_elevated
                        })
                        .into(),
                    ),
                    text_color: p.text,
                    border: iced::Border {
                        color: if selected
                            || status == enzui_widgets::focus_button::FocusStatus::Focused
                        {
                            p.accent
                        } else {
                            p.border
                        },
                        width: 1.0,
                        radius: 12.0.into(),
                    },
                    ..Default::default()
                }
            })
            .into()
        };
        let choices = vec![
            option(
                true,
                "columns-2",
                app.tr("Keep existing systems"),
                if alongside_available {
                    app.tr("Install in available space and choose your system at startup.")
                } else {
                    app.tr("No existing partitions were found on this disk.")
                },
            ),
            option(
                false,
                "hard-drive",
                app.tr("Use the entire disk"),
                app.tr("Replace everything on this disk with a fresh enzimOS installation."),
            ),
        ];
        page = page.push(
            enzui_widgets::grid::enz_grid(2, choices)
                .gap(16.0)
                .stretch_cells(true)
                .stretch_rows(true),
        );
        if app.disk_mode == Some(true) {
            if app.inspecting {
                page = page.push(enz_progress_bar(app.loading_fraction).into_element());
            } else if !app.partition_status.is_empty() {
                page = page.push(
                    enz_banner(app.tr("Space could not be prepared"))
                        .body(crate::i18n::translate(
                            &app.localizer,
                            &app.partition_status,
                        ))
                        .tone(BannerTone::Info)
                        .into_element(),
                );
                page = page.push(
                    enz_button(app.tr("Check again"), Message::InspectDisk)
                        .icon("refresh-cw")
                        .kind(ButtonKind::Secondary)
                        .into_element(),
                );
            }
            for (i, p) in app.partition_choices.iter().enumerate() {
                let description = crate::i18n::format(
                    &app.localizer,
                    "Use {} of unallocated space",
                    &[("arg0", &(system::human_size(p.bytes)))],
                );
                page = page.push(selected_row(
                    description,
                    Message::Partition(Some(i)),
                    app.partition_choice == Some(i),
                ));
            }
            if let Some(i) = app.partition_choice {
                let p = &app.partition_choices[i];
                let used = (d.bytes.saturating_sub(p.bytes) as f32 / d.bytes.max(1) as f32)
                    .clamp(0.02, 0.98);
                page = page.push(
                    column![
                        enz_text(app.tr("After installation")).size(TextSize::Callout),
                        row![
                            container(Space::new().height(10.0))
                                .width(Length::FillPortion((used * 100.0) as u16))
                                .style(|_| container::Style::default()
                                    .background(iced::Color::from_rgb8(142, 151, 170))
                                    .border(iced::Border::default().rounded(5.0))),
                            container(Space::new().height(10.0))
                                .width(Length::FillPortion(((1.0 - used) * 100.0) as u16))
                                .style(|_| container::Style::default()
                                    .background(iced::Color::from_rgb8(43, 96, 241))
                                    .border(iced::Border::default().rounded(5.0)))
                        ]
                        .spacing(4.0),
                        row![
                            enz_text(app.tr("Existing partitions kept")).tone(TextTone::Muted),
                            Space::new().width(Length::Fill),
                            enz_text(format!("enzimOS · {}", system::human_size(p.bytes)))
                                .tone(TextTone::Muted)
                        ],
                        enz_text(app.tr(
                            "Existing partitions and files stay in place. No resizing is needed."
                        ))
                        .size(TextSize::Callout)
                        .tone(TextTone::Muted),
                    ]
                    .spacing(10.0),
                );
            }
        } else if app.disk_mode == Some(false) {
            page = page.push(install_warning(
                app.tr("This disk will be erased").to_owned(),
                crate::i18n::format(
                    &app.localizer,
                    "All systems, partitions and files on {} ({}) will be removed. The disk is reformatted, not securely erased. Systems on other disks may depend on boot files here.",
                    &[("arg0", &app.disk_title(d)), ("arg1", &d.path)],
                ),
                true,
            ));
        }
    }
    page.into()
}

pub(super) fn encryption(app: &Installer) -> Element<'_, Message> {
    let passphrase = app.revealed.contains(&"passphrase");
    let mut encryption = column![
        enz_preferences_row(app.tr("Encrypt enzimOS"))
            .subtitle(app.tr("Your files stay private if the computer is lost or stolen. You type the passphrase each time it starts."))
            .icon("lock")
            .control(enzui_widgets::switch::switch(app.encrypt, Message::Encrypt)
                .id(iced::advanced::widget::Id::new("installer-encryption"))
                .label(app.tr("Encrypt enzimOS")))
            .into_element()
    ]
    .spacing(18.0);
    if app.encrypt {
        let mismatch = (!app.passphrase_confirm.is_empty()
            && app.passphrase != app.passphrase_confirm)
            .then_some(app.tr("Does not match"));
        encryption =
            encryption.push(enz_text(system::KEYBOARDS[app.keyboard].note(app)).wrap(true));
        encryption = encryption.push(container(
            column![
                secret(
                    crate::i18n::translate(&app.localizer, "Passphrase"),
                    crate::i18n::translate(&app.localizer, "Choose a passphrase"),
                    &app.passphrase,
                    passphrase,
                    || Field::Passphrase,
                    None
                ),
                secret(
                    crate::i18n::translate(&app.localizer, "Confirm passphrase"),
                    crate::i18n::translate(&app.localizer, "Type it again"),
                    &app.passphrase_confirm,
                    passphrase,
                    || Field::PassphraseConfirm,
                    mismatch
                ),
            ]
            .spacing(16.0),
        ));
        if app.secure_boot_available && app.disk_mode.is_some() {
            encryption = encryption.push(
                enz_preferences_row(app.tr("Secure Boot"))
                    .subtitle(app.tr("Use a machine key to verify enzimOS at startup. Enroll it at the first restart."))
                    .icon("shield")
                    .control(enzui_widgets::switch::switch(app.secure_boot, Message::SecureBoot)
                        .label(app.tr("Secure Boot")))
                    .into_element(),
            );
        }
    }
    column![
        encryption,
        note(
            if app.encrypt {
                "key-round"
            } else {
                "triangle-alert"
            },
            if app.encrypt {
                app.tr("Next you get a recovery key, in case you forget the passphrase.")
            } else {
                app.tr("Without encryption, anyone with the disk can read your files.")
            }
        )
    ]
    .spacing(24.0)
    .into()
}

pub(super) fn recovery_key(app: &Installer, compact: bool) -> Element<'_, Message> {
    if app.recovery_key_hidden() {
        return container(
            column![
                enz_text(app.tr("Screen sharing is on. Turn it off to see your recovery key."))
                    .wrap(true),
                enz_button(
                    app.tr("Turn off screen sharing"),
                    Message::RemoteSwitch(crate::remote::Kind::Vnc, false)
                )
                .kind(ButtonKind::Secondary)
                .enabled(app.remote.busy.is_none()),
            ]
            .spacing(18.0)
            .align_x(Alignment::Center),
        )
        .padding([28.0, 24.0])
        .center_x(Length::Fill)
        .style(card_style)
        .into();
    }
    let mut groups = column![].spacing(14.0);
    let mut line = row![].spacing(28.0);
    for (index, group) in app.recovery_key.split('-').enumerate() {
        if index == 3 {
            groups = groups.push(std::mem::replace(&mut line, row![].spacing(28.0)));
        }
        line = line.push(text(group).size(30.0).font(iced::Font::MONOSPACE));
    }
    let key = container(groups.push(line).align_x(Alignment::Center)).center_x(Length::Fill);
    column![
        container::<Message, _, _>(if compact {
            Element::from(
                column![key]
                    .push(phone_code(app))
                    .spacing(24.0)
                    .align_x(Alignment::Center),
            )
        } else {
            row![key]
                .push(phone_code(app))
                .spacing(24.0)
                .align_y(Alignment::Center)
                .into()
        })
        .padding([28.0, 24.0])
        .width(Length::Fill)
        .style(card_style),
        note(
            "info",
            app.tr("Write down this recovery key and store it away from this computer.")
        ),
    ]
    .spacing(18.0)
    .into()
}

/// The code that saves the key on a phone, or nothing while no phone can reach this computer.
fn phone_code(app: &Installer) -> Option<Element<'_, Message>> {
    let caption = |label| {
        enz_text(app.tr(label))
            .size(TextSize::Callout)
            .tone(TextTone::Muted)
            .wrap(true)
            .align(enzui_widgets::text::TextAlign::Center)
    };
    let name = enz_text(app.trf("Name on your phone: {0}", &[&app.phone_name().replace(' ', "\u{a0}")]))
        .size(TextSize::Callout)
        .wrap(true)
        .align(enzui_widgets::text::TextAlign::Center);
    let content = match &app.phone_page {
        PhonePage::Closed
        | PhonePage::Starting(_)
        | PhonePage::Unavailable(Unavailable::Unreachable) => return None,
        PhonePage::Unavailable(Unavailable::OpenWifi) => column![caption(
            "No QR code for your phone here, because this Wi-Fi has no password."
        )],
        PhonePage::Open(page, code) => column![
            container(iced::widget::qr_code(code).total_size(180.0).style(|_| {
                iced::widget::qr_code::Style {
                    cell: iced::Color::BLACK,
                    background: iced::Color::WHITE,
                }
            }))
            .padding(8.0)
            .style(|_| container::Style::default()
                .background(iced::Color::WHITE)
                .border(iced::Border::default().rounded(8.0))),
            caption(
                "Scan to save it in your phone’s passwords. Your phone must be on the same Wi-Fi."
            ),
            caption("Then enter this code on your phone:"),
            text(page.code().split_at(3).0.to_owned() + "\u{2009}" + page.code().split_at(3).1)
                .size(28.0)
                .font(iced::Font::MONOSPACE),
            name,
        ],
        PhonePage::Ended { sent } => column![name]
            .push(sent.then(|| caption("Check that your phone saved it.")))
            .push(
                enz_button(app.tr("Show a new code"), Message::PhonePageAgain)
                    .kind(ButtonKind::Secondary),
            ),
    };
    Some(
        content
            .spacing(10.0)
            .width(250.0)
            .align_x(Alignment::Center)
            .into(),
    )
}

/// A titled card holding a page's fields.
pub(super) fn section<'a>(title: &'a str, body: Element<'a, Message>) -> Element<'a, Message> {
    column![
        enz_text(title).size(TextSize::Headline),
        container(body)
            .padding([18.0, 20.0])
            .width(Length::Fill)
            .style(card_style)
    ]
    .spacing(10.0)
    .into()
}

pub(super) fn secret<'a>(
    label: impl Into<std::borrow::Cow<'a, str>>,
    placeholder: impl Into<std::borrow::Cow<'a, str>>,
    value: &'a str,
    revealed: bool,
    field: fn() -> Field,
    error: Option<&'a str>,
) -> Element<'a, Message> {
    let id = match field() {
        Field::Passphrase => "installer-passphrase",
        Field::PassphraseConfirm => "installer-passphrase-confirm",
        Field::Password => "installer-password",
        _ => "installer-password-confirm",
    };
    let input = enz_secure_field(
        value,
        move |v| Message::Edit(field(), v),
        revealed,
        Message::Reveal(field()),
    )
    .id(iced::advanced::widget::Id::new(id))
    .label(label)
    .placeholder(placeholder)
    .on_submit(Message::Next);
    match error {
        Some(e) => input.error(e),
        None => input,
    }
    .into_element()
}

pub(super) fn account(app: &Installer) -> Element<'_, Message> {
    let revealed = app.revealed.contains(&"password");
    let user_error = (!app.user.is_empty() && !system::valid_user(&app.user))
        .then_some(app.tr("Lowercase letters, digits, - and _"));
    let host_error = (!app.host.is_empty() && !system::valid_host(&app.host))
        .then_some(app.tr("Letters, digits and - only"));
    let user = enz_text_field(
        crate::i18n::translate(&app.localizer, "User name"),
        crate::i18n::translate(&app.localizer, "User name"),
        &app.user,
        |v| Message::Edit(Field::User, v),
    )
    .id(iced::advanced::widget::Id::new("installer-user"))
    .select_all_on_focus(!app.user_edited)
    .on_submit(Message::Next)
    .description(app.trf(
        "Your home folder is /home/{0}",
        &[if app.user.is_empty() {
            "…"
        } else {
            &app.user
        }],
    ));
    let host = enz_text_field(
        crate::i18n::translate(&app.localizer, "Computer name"),
        crate::i18n::translate(&app.localizer, "Computer name"),
        &app.host,
        |v| Message::Edit(Field::Host, v),
    )
    .id(iced::advanced::widget::Id::new("installer-host"))
    .select_all_on_focus(!app.host_edited)
    .on_submit(Message::Next)
    .description(app.tr("How this computer appears on your network"));
    let about = column![
        enz_text_field(
            crate::i18n::translate(&app.localizer, "Your name"),
            crate::i18n::translate(&app.localizer, "Your name"),
            &app.full_name,
            |v| Message::Edit(Field::FullName, v)
        )
        .id(iced::advanced::widget::Id::new("installer-name"))
        .on_submit(Message::Next)
        .into_element(),
        row![
            match user_error {
                Some(e) => user.error(e),
                None => user,
            }
            .into_element(),
            match host_error {
                Some(e) => host.error(e),
                None => host,
            }
            .into_element(),
        ]
        .spacing(16.0),
    ]
    .spacing(16.0);
    let mismatch = (!app.confirm.is_empty() && app.confirm != app.password)
        .then_some(app.tr("Does not match"));
    let mut password = column![
        row![
            secret(
                crate::i18n::translate(&app.localizer, "Password"),
                crate::i18n::translate(&app.localizer, "Choose a password"),
                &app.password,
                revealed,
                || Field::Password,
                None
            ),
            secret(
                crate::i18n::translate(&app.localizer, "Confirm password"),
                crate::i18n::translate(&app.localizer, "Type it again"),
                &app.confirm,
                revealed,
                || Field::Confirm,
                mismatch
            ),
        ]
        .spacing(16.0)
    ]
    .spacing(14.0);
    if !app.password.is_empty() {
        let (label, value) = system::strength(&app.password);
        let tone = match label {
            "Weak" => enzui_widgets::ProgressTone::Danger,
            "Fair" => enzui_widgets::ProgressTone::Warning,
            _ => enzui_widgets::ProgressTone::Success,
        };
        password = password.push(
            enz_progress_bar(value)
                .tone(tone)
                .label(app.tr("Strength"))
                .value_text(app.tr(label))
                .into_element(),
        );
    }
    column![
        section(app.tr("About you"), about.into()),
        section(app.tr("Password"), password.into()),
    ]
    .spacing(22.0)
    .into()
}
