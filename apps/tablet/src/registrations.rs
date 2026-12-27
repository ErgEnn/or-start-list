//! All registrations of the selected event (docs/rewrite/research/06-ux.md
//! §8): a table, newest first, with what was collected by payment method.

use egui::scroll_area::ScrollSource;
use egui::{Color32, FontId, Rect, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2};
use or_core::{PaymentMethod, Registration};

use crate::app::{App, Screen, date_of};
use crate::layout;
use crate::panel::method_label;
use crate::strings;
use crate::theme::{self, CAPTION_FONT, CHROME_FONT, LABEL_FONT, PAD, color, regular, semibold};
use crate::widgets::{self, elided, fitted, paint_left, region, tap_target, text};

/// Time, EOL code, name, course, competition group, method, paid, paying group.
const COLUMNS: usize = 8;
const NAME: usize = 2;
/// Numbers line up at their right edge.
const RIGHT_ALIGNED: [usize; 2] = [1, 6];
/// Time, code and amount: in the monospaced font.
const NUMBERS: [usize; 3] = [0, 1, 6];
const COLUMN_GAP: f32 = 14.0;

/// What each payment method collected, in the panel's order: (method, how
/// many registrations, cents). Methods nobody used are left out.
// or-core has no such total: `Model::totals` is the last few registrations'.
pub fn method_totals(registrations: &[Registration]) -> Vec<(PaymentMethod, usize, i64)> {
    PaymentMethod::ALL
        .iter()
        .map(|method| {
            let paid = registrations
                .iter()
                .filter(|registration| registration.payment_method == *method)
                .map(|registration| registration.paid_cents);
            (*method, paid.clone().count(), paid.sum())
        })
        .filter(|(_, count, _)| *count > 0)
        .collect()
}

/// Paints one row of cells. `edges[i]` is where column `i` starts; the last
/// column ends at the rect's right padding.
fn cells(
    ui: &Ui,
    rect: Rect,
    edges: &[f32; COLUMNS],
    cells: [&str; COLUMNS],
    font: FontId,
    ink: Color32,
    titles: bool,
) {
    let painter = ui.painter_at(rect);
    for (column, cell) in cells.into_iter().enumerate() {
        let left = rect.left() + edges[column];
        let right = match edges.get(column + 1) {
            Some(next) => rect.left() + next - COLUMN_GAP,
            None => rect.right() - PAD,
        };
        let weight = if column == NAME {
            semibold(font.size)
        } else if NUMBERS.contains(&column) && !titles {
            theme::mono(font.size)
        } else {
            font.clone()
        };
        let galley = elided(ui, cell, weight, ink, right - left);
        let x = if RIGHT_ALIGNED.contains(&column) {
            right - galley.size().x
        } else {
            left
        };
        paint_left(&painter, pos2(x, rect.center().y), galley);
    }
}

impl App {
    pub(crate) fn registrations_screen(&mut self, ui: &mut Ui) {
        let screen = ui.max_rect();
        let (header, body) = screen.split_top_bottom_at_y(screen.top() + 56.0);
        let registrations = self.model.registrations();
        let title = strings::registered_competitors(registrations.len());
        if widgets::page_header(ui, header, &title, true) {
            self.screen = Screen::Main;
            return;
        }
        let (body, footer) = body.split_top_bottom_at_y(body.bottom() - 80.0);
        let (titles, rows) = body.split_top_bottom_at_y(body.top() + 40.0);

        let titles_text = [
            strings::REG_TIME,
            strings::EOL_CODE,
            strings::NAME,
            strings::COURSE,
            strings::GROUP_SHORT,
            strings::PAYMENT_METHOD,
            strings::PAID,
            strings::PAYER_SHORT,
        ];
        let model = &self.model;
        // The widest thing each column may hold. The list is newest first: if
        // its last line is from another day, times carry their day.
        let other_days = registrations
            .last()
            .is_some_and(|oldest| date_of(oldest.changed_at_ms) != self.today);
        let time = if other_days { "00.00 00:00" } else { "00:00" };
        let widest = |font: f32| -> [f32; COLUMNS] {
            let width = |label: &str| text(ui, label, regular(font), color::INK_900).size().x;
            let longest = |labels: &mut dyn Iterator<Item = &str>| {
                // A very long group name is cut rather than given half the table.
                labels.map(width).fold(0.0, f32::max).min(9.0 * font)
            };
            let number = |label: &str| {
                let galley = text(ui, label, theme::mono(font), color::INK_900);
                galley.size().x
            };
            let content = [
                number(time),
                number("0000000"),
                0.0,
                longest(&mut model.courses().iter().map(|course| course.name.as_str())),
                longest(&mut model.competition_groups().map(|group| group.name.as_str())),
                longest(
                    &mut PaymentMethod::ALL
                        .iter()
                        .map(|method| method_label(*method)),
                ),
                number(&strings::eur(88_800)),
                longest(
                    &mut model
                        .payment_groups()
                        .filter(|group| !group.auto_from_registrations)
                        .map(|group| group.name.as_str()),
                ),
            ];
            std::array::from_fn(|column| {
                let title = text(
                    ui,
                    titles_text[column],
                    semibold(LABEL_FONT),
                    color::INK_700,
                );
                content[column].max(title.size().x) + COLUMN_GAP
            })
        };
        // The table follows the text size as far as the name keeps a third of
        // the width; past that the font gives way, as button labels do.
        let wanted = theme::secondary_size(self.text_scale());
        let room = (rows.width() - 2.0 * PAD) * 0.67;
        let fixed: f32 = widest(wanted).iter().sum();
        let font = (wanted * (room / fixed).min(1.0)).floor().max(LABEL_FONT);
        let widths = widest(font);
        let fixed: f32 = widths.iter().sum();
        let mut x = PAD;
        let edges: [f32; COLUMNS] = std::array::from_fn(|column| {
            let left = x;
            x += if column == NAME {
                (rows.width() - 2.0 * PAD - fixed + COLUMN_GAP).max(COLUMN_GAP)
            } else {
                widths[column]
            };
            left
        });

        ui.painter().rect_filled(titles, 0, color::SURFACE_ALT);
        cells(
            ui,
            titles,
            &edges,
            titles_text,
            semibold(LABEL_FONT),
            color::INK_700,
            true,
        );
        ui.painter().hline(
            titles.x_range(),
            titles.bottom() - 0.5,
            Stroke::new(1.0, color::LINE_STRONG),
        );

        // As tall as a list row whose secondary text (0.8 of its content size) is this font.
        let row_height = layout::row_height(font / 0.8 / theme::content_size(1.0));
        let mut opened = None;
        region(ui, "registrations", rows, |ui| {
            ui.painter().rect_filled(rows, 0, color::SURFACE);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            ScrollArea::vertical()
                .auto_shrink(false)
                .scroll_source(ScrollSource::ALL)
                .show_rows(ui, row_height, registrations.len(), |ui, range| {
                    for registration in &registrations[range] {
                        let id = &registration.competitor_id;
                        let name = self.display_name(id);
                        let (rect, response) = ui.allocate_exact_size(
                            vec2(ui.available_width(), row_height),
                            Sense::click(),
                        );
                        response.widget_info(|| {
                            egui::WidgetInfo::labeled(egui::Role::Button, true, &name)
                        });
                        let course = registration
                            .course_id
                            .as_ref()
                            .and_then(|id| model.courses().iter().find(|course| course.id == *id))
                            .map_or(strings::COURSE_UNDECIDED, |course| course.name.as_str());
                        let group = model
                            .competition_group(&registration.competition_group_id)
                            .map_or("", |group| group.name.as_str());
                        let payer = registration
                            .paying_group_id
                            .as_ref()
                            .and_then(|id| model.payment_group(id))
                            .map_or("", |group| group.name.as_str());
                        cells(
                            ui,
                            rect,
                            &edges,
                            [
                                &self.when(registration.changed_at_ms),
                                id,
                                &name,
                                course,
                                group,
                                method_label(registration.payment_method),
                                &strings::eur(registration.paid_cents),
                                payer,
                            ],
                            regular(font),
                            color::INK_900,
                            false,
                        );
                        ui.painter().hline(
                            rect.x_range(),
                            rect.bottom() - 0.5,
                            Stroke::new(1.0, color::LINE),
                        );
                        if response.is_pointer_button_down_on() {
                            ui.painter()
                                .rect_filled(rect, 0, Color32::from_black_alpha(20));
                        }
                        if response.clicked() {
                            opened = Some(id.clone());
                        }
                    }
                });
        });

        // Pinned: the count and the sum, then each payment method's share.
        ui.painter().rect_filled(footer, 0, color::SURFACE_ALT);
        ui.painter().hline(
            footer.x_range(),
            footer.top() + 0.5,
            Stroke::new(1.0, color::LINE_STRONG),
        );
        let sum = registrations
            .iter()
            .map(|registration| registration.paid_cents)
            .sum();
        let total = strings::registrations_total(registrations.len(), &strings::eur(sum));
        let methods: Vec<String> = method_totals(registrations)
            .into_iter()
            .map(|(method, count, cents)| {
                strings::method_total(method_label(method), count, &strings::eur(cents))
            })
            .collect();
        let methods = methods.join("     ");
        let (upper, lower) = footer
            .shrink2(vec2(PAD, 8.0))
            .split_top_bottom_at_fraction(0.5);
        for (line, label, font) in [
            (upper, &total, semibold(CHROME_FONT)),
            (lower, &methods, regular(CAPTION_FONT + 2.0)),
        ] {
            let response = tap_target(ui, line, Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, label));
            let galley = fitted(ui, label, font, color::INK_900, line.width());
            paint_left(ui.painter(), line.left_center(), galley);
        }

        if let Some(id) = opened {
            self.screen = Screen::Main;
            self.open_competitor(&id);
        }
    }
}
