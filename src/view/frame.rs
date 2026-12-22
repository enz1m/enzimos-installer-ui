//! The window frame around installer pages: a sidebar with the enzimOS mark,
//! the steps and the appearance switch, beside the page with its heading and
//! actions. There is no title bar; the shell floats the close button.

use super::*;
use enzui_widgets::scroll_fade_edge::{ScrollFadeEdges, scroll_fade_edges};
use enzui_widgets::sidebar_content::enz_sidebar_content;
use enzui_widgets::titlebar_drag_region::titlebar_drag_region;
use iced::widget::column;

pub(super) const FOOTER_HEIGHT: f32 = 76.0;
const SIDEBAR_WIDTH: f32 = 264.0;
const ROW_HEIGHT: f32 = 38.0;
/// The logo card's distance from the window edges.
const INSET: f32 = 10.0;

pub(super) fn shell(app: &Installer) -> Element<'_, Message> {
    enz_app_shell(move || responsive(move |size| frame(app, size)).into())
        .layout(LAYOUT)
        .tokens(Installer::tokens())
        .on_window_gesture(Message::Window)
        .maximized(app.chrome.maximized())
        .fullscreen(app.chrome.fullscreen())
        .breakpoints(app.theme_tokens().breakpoints)
        .into_element()
}

fn frame(app: &Installer, size: iced::Size) -> Element<'_, Message> {
    let pane = iced::Size::new((size.width - SIDEBAR_WIDTH - 1.0).max(0.0), size.height);
    let window = row![
        container(sidebar(app, size.height))
            .width(SIDEBAR_WIDTH)
            .height(Length::Fill)
            .style(|theme| {
                container::Style::default()
                    .background(enzui_widgets::theme_lookup::palette(theme).surface_alt)
            }),
        container(Space::new())
            .width(1.0)
            .height(Length::Fill)
            .style(|theme| {
                container::Style::default()
                    .background(enzui_widgets::theme_lookup::palette(theme).border)
            }),
        container(iced::widget::stack![
            content_sized(app, pane),
            container(remote_help::menu_button(app))
                .width(Length::Fill)
                .align_x(iced::alignment::Horizontal::Right)
                .padding(iced::Padding {
                    top: 8.0,
                    right: 44.0,
                    bottom: 0.0,
                    left: 0.0
                })
        ])
        .width(Length::Fill)
        .height(Length::Fill)
    ];
    remote_help::menu_layer(app, window.into())
}

fn sidebar(app: &Installer, height: f32) -> Element<'_, Message> {
    let short = height < 620.0;
    let badges = app.demo || app.dev_access.is_some();
    let used = if short { 168.0 } else { 232.0 } + if badges { 96.0 } else { 64.0 };
    let room = ((height - used) / ROW_HEIGHT).floor().max(3.0) as usize;
    let mut bottom = column![].spacing(12.0);
    if app.demo {
        bottom = bottom.push(
            enzui_widgets::enz_badge(app.tr("Preview · no disks are changed"))
                .tone(enzui_widgets::BadgeTone::Warning)
                .into_element(),
        );
    }
    if let Some(line) = &app.dev_access {
        bottom = bottom.push(
            enzui_widgets::enz_badge(line.as_str())
                .tone(enzui_widgets::BadgeTone::Accent)
                .into_element(),
        );
    }
    bottom = bottom.push(
        container(theme_toggle(app))
            .width(Length::Fill)
            .align_x(iced::alignment::Horizontal::Right),
    );
    column![
        titlebar_drag_region(brand(app, short)).on_gesture(Message::Window),
        steps(app, room),
        Space::new().height(Length::Fill),
        // Level with the step rows' edges.
        container(bottom).padding(16.0),
    ]
    .spacing(10.0)
    .height(Length::Fill)
    .into()
}

/// The mark, wordmark and caption on a raised card whose corners follow the
/// window's corner at the card's inset.
fn brand(app: &Installer, short: bool) -> Element<'_, Message> {
    let theme = app.theme_tokens();
    let radius = (theme.window_radius - INSET).max(6.0);
    let mark = enzui_widgets::icon::enz_icon_from_handle(iced::widget::svg::Handle::from_memory(
        ENZIMOS_MARK,
    ))
    .size(if short { 56.0 } else { 84.0 })
    .tint_resolved(|theme| enzui_widgets::theme_lookup::palette(theme).text);
    let card = container(
        column![
            mark,
            column![
                wordmark(if short { 11.0 } else { 13.0 }),
                enz_text(app.tr("Installer").to_uppercase())
                    .size(TextSize::Caption)
                    .tone(TextTone::Muted)
            ]
            .spacing(6.0)
            .align_x(Alignment::Center)
        ]
        .spacing(if short { 12.0 } else { 18.0 })
        .align_x(Alignment::Center),
    )
    .center_x(Length::Fill)
    .padding(if short { [16.0, 12.0] } else { [26.0, 12.0] })
    .style(move |theme| {
        let p = enzui_widgets::theme_lookup::palette(theme);
        container::Style::default()
            .background(p.surface_elevated)
            .border(iced::Border {
                color: p.border,
                // Dark mode reads the card from its lighter plane alone.
                width: if p.is_dark() { 0.0 } else { 1.0 },
                radius: radius.into(),
            })
    });
    container(card)
        .padding(iced::Padding {
            top: INSET,
            right: INSET,
            bottom: 0.0,
            left: INSET,
        })
        .into()
}

/// The visible run of steps: all of them, or a window around the current
/// step whose clipped ends fade into the sidebar when the window is short.
fn steps(app: &Installer, room: usize) -> Element<'_, Message> {
    let total = Step::LISTED.len();
    let current = step_index(app);
    let finished = app.step == Step::Finished;
    let count = room.min(total);
    let start = current.saturating_sub(count / 2).min(total - count);
    let end = start + count;
    let installing = app.step >= Step::Installing;
    let mut list = enz_sidebar_content();
    for (i, step) in Step::LISTED.into_iter().enumerate().take(end).skip(start) {
        let done = i < current || finished;
        let now = i == current && !finished;
        let mut row = enz_sidebar_row(app.tr(step.label()), Message::Go(step))
            .icon(step.icon())
            .selected(now)
            .enabled(!installing && step <= app.reached || now);
        row = if done {
            row.trailing(enz_icon("circle-check").size(16.0).tint_theme_accent())
        } else if now && matches!(app.outcome, Outcome::Failed(_)) {
            row.trailing(
                enz_icon("circle-x")
                    .size(16.0)
                    .tint_theme_tone(IconTone::Danger),
            )
        } else if now && installing && app.outcome == Outcome::Running {
            row.trailing(enzui_widgets::enz_spinner().size(16.0).into_element())
        } else if now {
            row.trailing(enz_icon("circle").size(16.0).tint_theme_accent())
        } else {
            row.trailing(Space::new().width(16.0))
        };
        list = list.push(row.into_element());
    }
    let fades = ScrollFadeEdges {
        top: start > 0,
        bottom: end < total,
        ..ScrollFadeEdges::NONE
    };
    container(
        scroll_fade_edges(list.into_element(), fades)
            .width(36.0)
            .color(app.theme_tokens().palette.surface_alt),
    )
    .padding([0.0, 4.0])
    .height(count as f32 * ROW_HEIGHT + 8.0)
    .clip(true)
    .into()
}

const WORDMARK: &[u8] = include_bytes!("../../assets/enzimos-wordmark.svg");

fn wordmark<'a>(height: f32) -> Element<'a, Message> {
    iced::widget::svg(iced::widget::svg::Handle::from_memory(WORDMARK))
        .width(height * 9.83)
        .height(height)
        .style(|theme, _| iced::widget::svg::Style {
            color: Some(enzui_widgets::theme_lookup::palette(theme).text),
        })
        .into()
}

fn content_sized(app: &Installer, size: iced::Size) -> Element<'_, Message> {
    let compact = size.width < 680.0 || size.height < 560.0;
    let list_height = (size.height - 230.0).max(140.0);
    let (title, blurb) = page_heading(app);
    let heading = column![
        row![
            enz_icon(if matches!(app.outcome, Outcome::Failed(_)) {
                "circle-alert"
            } else if app.recovery_page {
                "key-round"
            } else {
                app.step.icon()
            })
            .size(28.0)
            .tint_resolved(|theme| enzui_widgets::theme_lookup::palette(theme).text),
            enz_text(title).size(TextSize::Title1)
        ]
        .spacing(12.0)
        .align_y(Alignment::Center),
        enz_text(blurb).tone(TextTone::Muted)
    ]
    .spacing(6.0);
    let body = page_form(app, compact, list_height, false);
    let page = container(
        enz_clamp(
            Element::from(column![heading, body].spacing(if compact { 16.0 } else { 24.0 })),
            ClampSize::Default,
        )
        .max_width(PAGE_WIDTH)
        .into_element(),
    )
    .padding(iced::Padding {
        top: if compact { 18.0 } else { 26.0 },
        right: if compact { 20.0 } else { 32.0 },
        bottom: 12.0,
        left: if compact { 20.0 } else { 32.0 },
    });
    let mut layout = column![
        enz_scroll_view(page)
            .id("installer-page".into())
            .height(Length::Fill)
    ];
    if app.step == Step::Finished {
        layout = layout.push(container(finished_actions(app)).padding([16.0, 32.0]));
    } else if matches!(app.outcome, Outcome::Failed(_)) {
        layout = layout.push(container(retry_actions(app)).padding([16.0, 32.0]));
    } else if let Some(bar) = actions(app) {
        layout = layout.push(bar);
    }
    layout.height(Length::Fill).into()
}

fn actions(app: &Installer) -> Option<Element<'_, Message>> {
    if app.log_transfer.is_some() {
        return None;
    }
    let next = next_button(app)?;
    let mut bar = row![].spacing(12.0).align_y(Alignment::Center);
    let erase = app.step == Step::Review && app.partition_choice.is_none();
    if erase && app.blocker().is_none() {
        let disk = app.disk.map_or_else(
            || app.tr("The disk").into(),
            |i| app.disk_title(&app.disks[i]),
        );
        bar = bar.push(
            row![
                enz_icon("triangle-alert")
                    .size(16.0)
                    .tint_theme_tone(IconTone::Danger),
                enz_text(app.trf("Everything on {0} will be erased", &[&disk]))
                    .size(TextSize::Callout)
                    .tone(TextTone::Danger)
                    .width(Length::Fill)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
            ]
            .spacing(8.0)
            .align_y(Alignment::Center)
            .width(Length::Fill),
        );
    } else {
        if let Some(blocker) = blocker_text(app) {
            bar = bar.push(blocker);
        }
        bar = bar.push(Space::new().width(Length::Fill));
    }
    if let Some(back) = back_button(app) {
        bar = bar.push(back);
    }
    Some(container(bar.push(next)).padding([16.0, 32.0]).into())
}
