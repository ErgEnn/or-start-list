//! Event selection (docs/rewrite/research/06-ux.md §8, §3.4): today's events
//! first, and one question before opening an event that is not today.

use egui::scroll_area::ScrollSource;
use egui::{Align2, Color32, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

use crate::app::{App, Screen, date_text};
use crate::icons::Icon;
use crate::strings;
use crate::theme::{
    self, CHROME_FONT, CHROME_SCALE, GAP, PAD, RADIUS, RADIUS_BADGE, SECTION_GAP, color, regular,
    semibold,
};
use crate::widgets::{self, ButtonKind, region};

/// One event as a wide button. Today's are taller and tagged; past ones are grey.
fn event_row(ui: &mut Ui, name: &str, date: &str, today: bool, past: bool, selected: bool) -> bool {
    let height = if today { 88.0 } else { 64.0 };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let ink = if past { color::INK_500 } else { color::INK_900 };
    let fill = if response.is_pointer_button_down_on() {
        theme::pressed(color::SURFACE)
    } else {
        color::SURFACE
    };
    let outline = if selected {
        Stroke::new(3.0, color::ACCENT)
    } else {
        Stroke::new(2.0, color::LINE_STRONG)
    };
    let painter = ui.painter();
    painter.rect(rect, RADIUS, fill, outline, StrokeKind::Inside);
    let y = rect.center().y;
    let mut right = rect.right() - PAD;
    if today {
        let tag = painter.layout_no_wrap(
            strings::EVENT_TODAY.to_owned(),
            semibold(theme::CAPTION_FONT),
            Color32::WHITE,
        );
        let pill = Rect::from_min_max(
            pos2(right - tag.size().x - 20.0, y - 16.0),
            pos2(right, y + 16.0),
        );
        painter.rect_filled(pill, RADIUS_BADGE, color::PRIMARY);
        painter.galley(pill.center() - tag.size() / 2.0, tag, Color32::WHITE);
        right = pill.left() - PAD;
    }
    let date = painter.text(
        pos2(right, y),
        Align2::RIGHT_CENTER,
        date,
        regular(CHROME_FONT),
        ink,
    );
    let size = if today { theme::KEY_FONT } else { CHROME_FONT };
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), semibold(size), ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(date.left() - PAD - rect.left() - PAD);
    let name = painter.layout_job(job);
    painter.galley(pos2(rect.left() + PAD, y - name.size().y / 2.0), name, ink);
    response.clicked()
}

impl App {
    pub(crate) fn events_screen(&mut self, ui: &mut Ui) {
        let screen = ui.max_rect();
        let (header, body) = screen.split_top_bottom_at_y(screen.top() + 56.0);
        let selected = self.model.selected_event().map(|event| event.id.clone());
        if widgets::page_header(ui, header, strings::EVENT_SELECT, selected.is_some()) {
            self.confirm_event = None;
            self.screen = Screen::Main;
            return;
        }
        // With no event open this is the first screen: the way to the settings.
        let gear = header.with_min_x(header.right() - 56.0);
        if widgets::icon_button(ui, gear, Icon::Gear, strings::SETTINGS, Color32::WHITE).clicked() {
            self.confirm_event = None;
            return self.open_settings();
        }

        let today = self.today;
        // Today's first, then what is coming, then what has been (newest first).
        let mut events: Vec<(String, String, or_core::Date)> = self
            .model
            .events()
            .into_iter()
            .map(|event| (event.id.clone(), event.name.clone(), event.date))
            .collect();
        if events.is_empty() {
            self.no_events(ui, body);
            return;
        }
        let past_from = events.partition_point(|(_, _, date)| *date < today);
        let mut past = events.drain(..past_from).rev().collect::<Vec<_>>();
        let upcoming_from = events.partition_point(|(_, _, date)| *date == today);
        let upcoming = events.split_off(upcoming_from);
        let sections = [
            (None, events),
            (Some(strings::EVENTS_UPCOMING), upcoming),
            (Some(strings::EVENTS_PAST), std::mem::take(&mut past)),
        ];

        let mut open = None;
        region(ui, "events", body, |ui| {
            ScrollArea::vertical()
                .auto_shrink(false)
                .scroll_source(ScrollSource::ALL)
                .show(ui, |ui| {
                    // A readable column: the rows stop growing at 720.
                    let margin = ((ui.available_width() - 720.0) / 2.0).max(PAD);
                    let column = Rect::from_min_max(
                        ui.max_rect().min + vec2(margin, PAD),
                        ui.max_rect().max - vec2(margin, 0.0),
                    );
                    let used = ui.scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
                        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                        for (label, events) in &sections {
                            if events.is_empty() {
                                continue;
                            }
                            if let Some(label) = label {
                                ui.add_space(SECTION_GAP - GAP);
                                widgets::section_label(ui, label, None);
                            }
                            for (id, name, date) in events {
                                let is_today = *date == today;
                                let is_selected = selected.as_deref() == Some(id);
                                if event_row(
                                    ui,
                                    name,
                                    &date_text(*date),
                                    is_today,
                                    *date < today,
                                    is_selected,
                                ) {
                                    if is_today {
                                        open = Some(id.clone());
                                    } else {
                                        self.confirm_event = Some(id.clone());
                                    }
                                }
                                // The only question, asked once: in place, under the row.
                                if self.confirm_event.as_deref() == Some(id) {
                                    egui::Frame::new()
                                        .fill(theme::tint(color::WARN, 0.3))
                                        .corner_radius(RADIUS)
                                        .inner_margin(PAD)
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.label(
                                                egui::RichText::new(strings::wrong_date_confirm(
                                                    &date_text(*date),
                                                ))
                                                .font(regular(CHROME_FONT))
                                                .color(color::WARN_INK),
                                            );
                                            ui.horizontal(|ui| {
                                                let size =
                                                    vec2((ui.available_width() - GAP) / 2.0, 56.0);
                                                if widgets::button(
                                                    ui,
                                                    size,
                                                    ButtonKind::Warn,
                                                    None,
                                                    strings::OPEN_ANYWAY,
                                                    CHROME_SCALE,
                                                )
                                                .clicked()
                                                {
                                                    open = Some(id.clone());
                                                }
                                                if widgets::button(
                                                    ui,
                                                    size,
                                                    ButtonKind::Secondary,
                                                    None,
                                                    strings::CANCEL,
                                                    CHROME_SCALE,
                                                )
                                                .clicked()
                                                {
                                                    self.confirm_event = None;
                                                }
                                            });
                                        });
                                }
                            }
                        }
                        ui.add_space(SECTION_GAP);
                    });
                    ui.advance_cursor_after_rect(used.response.rect);
                });
        });
        if let Some(id) = open {
            self.select_event(id);
        }
    }

    fn no_events(&mut self, ui: &mut Ui, body: Rect) {
        // Not paired, a sync has nothing to ask: offer the pairing instead.
        let paired = !self.settings.device_token.is_empty();
        let (hint, icon, label) = if paired {
            (
                strings::EVENT_NONE_HINT,
                Some(Icon::Sync),
                strings::FORCE_SYNC,
            )
        } else {
            (strings::NOT_PAIRED, None, strings::PAIR)
        };
        let painter = ui.painter();
        let center = body.center() - vec2(0.0, 80.0);
        painter.text(
            center,
            Align2::CENTER_CENTER,
            strings::EVENT_NONE,
            semibold(theme::KEY_FONT),
            color::INK_900,
        );
        painter.text(
            center + vec2(0.0, 40.0),
            Align2::CENTER_CENTER,
            hint,
            regular(CHROME_FONT),
            color::INK_700,
        );
        let size = vec2(260.0, 64.0);
        let button = Rect::from_min_size(pos2(center.x - size.x / 2.0, center.y + 80.0), size);
        let tapped = region(ui, "sync-now", button, |ui| {
            widgets::button(ui, size, ButtonKind::Secondary, icon, label, CHROME_SCALE).clicked()
        });
        if !tapped {
            return;
        }
        if !paired {
            self.open_setup(Screen::Main);
        } else if let Some(sync) = &self.sync {
            sync.sync_now();
        }
    }
}
