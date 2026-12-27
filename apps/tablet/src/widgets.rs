//! Touch widgets (docs/rewrite/research/06-ux.md §5–§7). Plain functions: each paints
//! itself and returns what was tapped. Nothing has a hover state; a press darkens.
//!
//! `s` is the text-scale setting. Chrome passes [`theme::CHROME_SCALE`].

use std::sync::Arc;

use egui::scroll_area::ScrollSource;
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Color32, FontId, Galley, Painter, Pos2, Rect, Response, Role, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};

use crate::icons::{self, Icon};
use crate::layout;
use crate::strings;
use crate::theme::{
    self, CHROME_FONT, GAP, PAD, RADIUS, RADIUS_BADGE, RADIUS_PANEL, SECTION_GAP, color, regular,
    semibold,
};

/// Runs `add_contents` in a child ui that fills `rect` and is clipped to it.
/// The parent's layout is not touched. `salt` keeps the ids inside stable while
/// other regions come and go, so a list keeps its scroll position when the
/// keyboard opens.
pub fn region<R>(
    ui: &mut Ui,
    salt: &str,
    rect: Rect,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> R {
    let mut child = ui.new_child(UiBuilder::new().id_salt(salt).max_rect(rect));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    add_contents(&mut child)
}

/// The body of a secondary page: it scrolls, and `add_contents` gets a centred
/// column at most `max_width` wide. `to_top` puts a page that was just opened
/// back at its start.
pub fn page(
    ui: &mut Ui,
    salt: &str,
    rect: Rect,
    max_width: f32,
    to_top: bool,
    add_contents: impl FnOnce(&mut Ui),
) {
    region(ui, salt, rect, |ui| {
        let mut area = ScrollArea::vertical()
            .auto_shrink(false)
            .scroll_source(ScrollSource::ALL);
        if to_top {
            area = area.vertical_scroll_offset(0.0);
        }
        area.show(ui, |ui| {
            let margin = ((ui.available_width() - max_width) / 2.0).max(PAD);
            let column = Rect::from_min_max(
                ui.max_rect().min + vec2(margin, PAD),
                ui.max_rect().max - vec2(margin, 0.0),
            );
            let used = ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                add_contents(ui);
                ui.add_space(SECTION_GAP);
            });
            ui.advance_cursor_after_rect(used.response.rect);
        });
    });
}

/// Interaction for something drawn at an absolute `rect`. Unlike `Ui::allocate_rect`
/// it leaves the layout cursor and the ui's size alone.
pub fn tap_target(ui: &mut Ui, rect: Rect, sense: Sense) -> Response {
    let id = ui.next_auto_id();
    ui.skip_ahead_auto_ids(1);
    ui.interact(rect, id, sense)
}

/// A small tag: optional colour dot or icon, then text at the secondary size.
pub fn badge(ui: &mut Ui, s: f32, swatch: Option<Color32>, icon: Option<Icon>, label: &str) {
    let size = theme::secondary_size(s);
    let galley = text(ui, label, regular(size), color::INK_900);
    let lead = if swatch.is_some() || icon.is_some() {
        size + 6.0
    } else {
        0.0
    };
    let (rect, _) = ui.allocate_exact_size(
        vec2(8.0 + lead + galley.size().x + 8.0, size + 12.0),
        Sense::hover(),
    );
    let painter = ui.painter();
    painter.rect(
        rect,
        RADIUS_BADGE,
        color::SURFACE,
        theme::outline(),
        StrokeKind::Inside,
    );
    let lead_center = pos2(rect.left() + 8.0 + size / 2.0, rect.center().y);
    if let Some(swatch) = swatch {
        painter.circle_filled(lead_center, size * 0.3, swatch);
    } else if let Some(icon) = icon {
        icons::paint(painter, icon, lead_center, size, color::INK_700);
    }
    paint_left(
        painter,
        pos2(rect.left() + 8.0 + lead, rect.center().y),
        galley,
    );
}

// ---------------------------------------------------------------------------
// Text helpers

pub(crate) fn text(ui: &Ui, text: &str, font: FontId, color: Color32) -> Arc<Galley> {
    ui.painter().layout_no_wrap(text.to_owned(), font, color)
}

/// One line cut with "…" at `max_width`.
pub(crate) fn elided(
    ui: &Ui,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(max_width.max(0.0));
    ui.painter().layout_job(job)
}

/// One line that always fits `max_width`: the font shrinks to 70 % first, then the text is cut.
pub(crate) fn fitted(
    ui: &Ui,
    label: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> Arc<Galley> {
    let galley = text(ui, label, font.clone(), color);
    if galley.size().x <= max_width {
        return galley;
    }
    let size = (font.size * max_width / galley.size().x)
        .max(font.size * 0.7)
        .floor();
    elided(ui, label, FontId::new(size, font.family), color, max_width)
}

fn paint_centered(painter: &Painter, center: Pos2, galley: Arc<Galley>) {
    painter.galley(center - galley.size() / 2.0, galley, Color32::PLACEHOLDER);
}

pub(crate) fn paint_left(painter: &Painter, left_center: Pos2, galley: Arc<Galley>) {
    painter.galley(
        left_center - vec2(0.0, galley.size().y / 2.0),
        galley,
        Color32::PLACEHOLDER,
    );
}

fn label_info(response: &Response, label: &str) {
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
}

// ---------------------------------------------------------------------------
// Buttons

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// Save: near-black fill, white text.
    Primary,
    /// White with a grey outline.
    Secondary,
    /// White with a red outline and red text.
    Danger,
    /// Amber fill: Save while the open event is not today's.
    Warn,
}

/// A large button of exactly `size`. The label shrinks rather than overflow.
pub fn button(
    ui: &mut Ui,
    size: Vec2,
    kind: ButtonKind,
    icon: Option<Icon>,
    label: &str,
    s: f32,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    label_info(&response, label);
    if ui.is_rect_visible(rect) {
        let down = response.is_pointer_button_down_on();
        let press = |c: Color32| if down { theme::pressed(c) } else { c };
        let (fill, stroke, ink) = match kind {
            ButtonKind::Primary => (
                if down {
                    color::PRIMARY_PRESSED
                } else {
                    color::PRIMARY
                },
                Stroke::NONE,
                Color32::WHITE,
            ),
            ButtonKind::Warn => (press(color::WARN), Stroke::NONE, color::WARN_INK),
            ButtonKind::Secondary => (press(color::SURFACE), theme::outline(), color::INK_900),
            ButtonKind::Danger => (
                press(color::SURFACE),
                Stroke::new(1.0, color::DANGER),
                color::DANGER,
            ),
        };
        let painter = ui.painter();
        painter.rect(rect, RADIUS, fill, stroke, StrokeKind::Inside);

        let font = theme::content_size(s);
        let icon_width = if icon.is_some() { font + GAP } else { 0.0 };
        let galley = fitted(
            ui,
            label,
            semibold(font),
            ink,
            rect.width() - 2.0 * 12.0 - icon_width,
        );
        let left = rect.center().x - (icon_width + galley.size().x) / 2.0;
        if let Some(icon) = icon {
            icons::paint(
                painter,
                icon,
                pos2(left + font / 2.0, rect.center().y),
                font,
                ink,
            );
        }
        paint_left(painter, pos2(left + icon_width, rect.center().y), galley);
    }
    response
}

/// An icon alone, in a tap target of `rect`. `label` is its accessible name.
pub fn icon_button(ui: &mut Ui, rect: Rect, icon: Icon, label: &str, ink: Color32) -> Response {
    let response = tap_target(ui, rect, Sense::click());
    label_info(&response, label);
    if response.is_pointer_button_down_on() {
        ui.painter()
            .rect_filled(rect.shrink(4.0), RADIUS, ink.gamma_multiply(0.18));
    }
    icons::paint(ui.painter(), icon, rect.center(), 24.0, ink);
    response
}

/// A filter or choice chip: optional colour dot, text, and a tick when selected.
pub fn chip(ui: &mut Ui, s: f32, swatch: Option<Color32>, label: &str, selected: bool) -> Response {
    let font = theme::content_size(s);
    let galley = text(
        ui,
        label,
        semibold(font),
        if selected {
            Color32::WHITE
        } else {
            color::INK_900
        },
    );
    let swatch_width = if swatch.is_some() {
        0.8 * font + GAP
    } else {
        0.0
    };
    let tick_width = if selected { 0.8 * font + 6.0 } else { 0.0 };
    let size = vec2(
        (2.0 * 14.0 + swatch_width + tick_width + galley.size().x).max(theme::TOUCH_MIN),
        theme::control_height(s) - GAP,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, label));
    if ui.is_rect_visible(rect) {
        let down = response.is_pointer_button_down_on();
        let painter = ui.painter();
        if selected {
            painter.rect_filled(
                rect,
                RADIUS,
                if down {
                    color::PRIMARY_PRESSED
                } else {
                    color::PRIMARY
                },
            );
        } else {
            let fill = if down {
                theme::pressed(color::SURFACE)
            } else {
                color::SURFACE
            };
            painter.rect(rect, RADIUS, fill, theme::outline(), StrokeKind::Inside);
        }
        let content = swatch_width + tick_width + galley.size().x;
        let mut x = rect.center().x - content / 2.0;
        let y = rect.center().y;
        if selected {
            icons::paint(
                painter,
                Icon::Check,
                pos2(x + 0.4 * font, y),
                0.8 * font,
                Color32::WHITE,
            );
            x += tick_width;
        }
        if let Some(swatch) = swatch {
            // Ringed in white so it also shows on the selected chip.
            let ring = if selected {
                Stroke::new(1.5, Color32::WHITE)
            } else {
                Stroke::NONE
            };
            painter.circle(pos2(x + 0.4 * font, y), 0.3 * font, swatch, ring);
            x += swatch_width;
        }
        paint_left(painter, pos2(x, y), galley);
    }
    response
}

/// Equal buttons across the available width, one selected (payment method).
/// When the labels do not fit on one row they wrap to as few rows as needed;
/// a shorter last row is stretched to the full width. Returns true when the choice changed.
pub fn segmented(ui: &mut Ui, s: f32, labels: &[&str], selected: &mut Option<usize>) -> bool {
    let font = theme::content_size(s);
    let width = ui.available_width();
    let height = theme::control_height(s);
    let widest = labels
        .iter()
        .map(|label| text(ui, label, semibold(font), color::INK_900).size().x)
        .fold(0.0, f32::max);
    let cell_width = |columns: usize| (width - GAP * (columns as f32 - 1.0)) / columns as f32;
    let rows = (1..=labels.len().max(1))
        .find(|&rows| cell_width(labels.len().div_ceil(rows)) >= widest + 2.0 * GAP)
        .unwrap_or(labels.len().max(1));
    let columns = labels.len().div_ceil(rows).max(1);

    let total = vec2(width, rows as f32 * height + (rows as f32 - 1.0) * GAP);
    let (area, _) = ui.allocate_exact_size(total, Sense::hover());
    let mut changed = false;
    for (row, chunk) in labels.chunks(columns).enumerate() {
        let cell = cell_width(chunk.len());
        for (column, label) in chunk.iter().enumerate() {
            let index = row * columns + column;
            let min = area.min + vec2(column as f32 * (cell + GAP), row as f32 * (height + GAP));
            let rect = Rect::from_min_size(min, vec2(cell, height));
            let is_selected = *selected == Some(index);
            let response = ui.interact(
                rect,
                ui.scope_id().with(("segment", *label)),
                Sense::click(),
            );
            response
                .widget_info(|| WidgetInfo::selected(Role::RadioButton, true, is_selected, label));
            if response.clicked() && !is_selected {
                *selected = Some(index);
                changed = true;
            }
            let down = response.is_pointer_button_down_on();
            let painter = ui.painter();
            if is_selected {
                painter.rect_filled(
                    rect,
                    RADIUS,
                    if down {
                        color::PRIMARY_PRESSED
                    } else {
                        color::PRIMARY
                    },
                );
            } else {
                let fill = if down {
                    theme::pressed(color::SURFACE)
                } else {
                    color::SURFACE
                };
                painter.rect(rect, RADIUS, fill, theme::outline(), StrokeKind::Inside);
            }
            let ink = if is_selected {
                Color32::WHITE
            } else {
                color::INK_900
            };
            let galley = fitted(ui, label, semibold(font), ink, cell - 2.0 * GAP);
            let tick = 0.8 * font;
            if !is_selected {
                paint_centered(painter, rect.center(), galley);
            } else if galley.size().x + tick + 6.0 <= cell - 2.0 * GAP {
                // Tick beside the label when there is room, else in the corner.
                let left = rect.center().x - (galley.size().x + tick + 6.0) / 2.0;
                icons::paint(
                    painter,
                    Icon::Check,
                    pos2(left + tick / 2.0, rect.center().y),
                    tick,
                    ink,
                );
                paint_left(painter, pos2(left + tick + 6.0, rect.center().y), galley);
            } else {
                paint_centered(painter, rect.center(), galley);
                icons::paint(
                    painter,
                    Icon::Check,
                    rect.right_top() + vec2(-11.0, 11.0),
                    14.0,
                    ink,
                );
            }
        }
    }
    changed
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CourseOption<'a> {
    pub name: &'a str,
    /// Second line, e.g. `3,4 km`.
    pub length: Option<&'a str>,
    /// The competitor's map preference: marked with ★.
    pub preferred: bool,
    /// Cannot be chosen.
    pub locked: bool,
}

/// One course button of exactly `size`.
pub fn course_button(
    ui: &mut Ui,
    size: Vec2,
    s: f32,
    course: &CourseOption<'_>,
    selected: bool,
) -> Response {
    let sense = if course.locked {
        Sense::hover()
    } else {
        Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| {
        WidgetInfo::selected(Role::RadioButton, !course.locked, selected, course.name)
    });
    if ui.is_rect_visible(rect) {
        let down = response.is_pointer_button_down_on();
        let painter = ui.painter();
        let (fill, stroke, ink, dim) = if course.locked {
            (
                color::SURFACE_ALT,
                Stroke::new(1.0, color::LINE),
                color::INK_500,
                color::INK_500,
            )
        } else if selected {
            (
                if down {
                    color::PRIMARY_PRESSED
                } else {
                    color::PRIMARY
                },
                Stroke::NONE,
                Color32::WHITE,
                Color32::WHITE,
            )
        } else {
            let fill = if down {
                theme::pressed(color::SURFACE)
            } else {
                color::SURFACE
            };
            (fill, theme::outline(), color::INK_900, color::INK_700)
        };
        painter.rect(rect, RADIUS, fill, stroke, StrokeKind::Inside);

        let inner = rect.width() - 2.0 * GAP;
        // A grid of many courses has lower buttons: the name gives way first.
        let f = theme::content_size(s);
        let large = size.y >= theme::course_button_height(s).min(1.2 * (1.4 * f + small_line(s)));
        // A button taller than usual carries a bigger name, within reason.
        let grown = (size.y / theme::course_button_height(s)).clamp(1.0, 1.3);
        let name_size = if large { 1.4 * f * grown } else { f };
        let name = fitted(ui, course.name, semibold(name_size), ink, inner);
        if let Some(length) = course.length {
            let length = fitted(ui, length, regular(theme::secondary_size(s)), dim, inner);
            let top = rect.center().y - (name.size().y + length.size().y) / 2.0;
            painter.galley(
                pos2(rect.center().x - name.size().x / 2.0, top),
                name.clone(),
                ink,
            );
            painter.galley(
                pos2(rect.center().x - length.size().x / 2.0, top + name.size().y),
                length,
                dim,
            );
        } else {
            paint_centered(painter, rect.center(), name);
        }
        let corner = rect.right_top() + vec2(-13.0, 13.0);
        if course.locked {
            icons::paint(painter, Icon::Lock, corner, 16.0, dim);
        } else if course.preferred {
            icons::paint(
                painter,
                Icon::Star,
                corner,
                16.0,
                if selected {
                    Color32::WHITE
                } else {
                    color::INK_700
                },
            );
        }
    }
    response
}

fn small_line(s: f32) -> f32 {
    theme::secondary_size(s)
}

/// The lowest a course button gets before the grid scrolls instead.
pub fn course_button_min_height(s: f32) -> f32 {
    (1.15 * (theme::content_size(s) + small_line(s)) + 2.0)
        .max(56.0)
        .min(theme::course_button_height(s))
}

/// With height to spare a course button grows to this and no further.
const COURSE_BUTTON_TALLEST: f32 = 120.0;

/// `columns`, unless that leaves one button alone on the last row: then the
/// count up to `most` that does not, with the fewest rows and, of those, the
/// fullest last row.
fn course_columns(count: usize, columns: usize, most: usize) -> usize {
    let lone = |columns: usize| columns > 1 && count % columns == 1;
    if !lone(columns) {
        return columns;
    }
    (columns..=most)
        .filter(|columns| !lone(*columns))
        .min_by_key(|columns| {
            let rows = count.div_ceil(*columns);
            (rows, rows * columns - count)
        })
        .unwrap_or(columns)
}

/// The course buttons as a grid of equal cells filling the available width,
/// each at least `min_cell` wide. An event with many courses would not fit
/// `max_height` that way: then the grid takes more columns and lower buttons,
/// down to [`course_button_min_height`], and only past that grows taller.
/// Height to spare goes to the buttons, up to [`COURSE_BUTTON_TALLEST`].
/// No button is left alone on the last row when another column count helps.
/// Returns true when the choice changed.
pub fn course_grid(
    ui: &mut Ui,
    s: f32,
    min_cell: f32,
    max_height: f32,
    courses: &[CourseOption<'_>],
    selected: &mut Option<usize>,
) -> bool {
    let width = ui.available_width();
    let widest = |name_font: FontId| {
        courses
            .iter()
            .map(|course| {
                let length = course.length.map_or(0.0, |l| {
                    text(ui, l, regular(theme::secondary_size(s)), color::INK_700)
                        .size()
                        .x
                });
                text(ui, course.name, name_font.clone(), color::INK_900)
                    .size()
                    .x
                    .max(length)
            })
            .fold(0.0, f32::max)
    };
    let f = theme::content_size(s);
    let count = courses.len().max(1);
    let fitting = |cell: f32| (((width + GAP) / (cell + GAP)).floor() as usize).clamp(1, count);
    // Rows of equal length (4 + 3 rather than 6 + 1): bigger, evenly placed targets.
    let even = |fitting: usize| count.div_ceil(count.div_ceil(fitting));
    let height_of = |columns: usize| {
        let rows = count.div_ceil(columns) as f32;
        ((max_height - GAP * (rows - 1.0)) / rows).floor()
    };
    let (full, least) = (theme::course_button_height(s), course_button_min_height(s));
    let roomy = even(fitting(
        (widest(semibold(1.4 * f)) + 2.0 * GAP)
            .max(min_cell)
            .max(72.0),
    ));
    let most = fitting((widest(semibold(f)) + 2.0 * GAP).max(72.0));
    let columns = if height_of(roomy) >= full {
        roomy
    } else {
        let columns = (roomy.min(most)..=most)
            .find(|columns| height_of(*columns) >= least)
            .unwrap_or(most);
        even(columns)
    };
    let columns = course_columns(count, columns, most);
    // An unbounded grid (a scrolling page) keeps the usual height.
    let tallest = if max_height.is_finite() {
        COURSE_BUTTON_TALLEST.max(full)
    } else {
        full
    };
    let height = height_of(columns).clamp(least, tallest);
    let cell = vec2(
        (width - GAP * (columns as f32 - 1.0)) / columns as f32,
        height,
    );

    let mut changed = false;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(GAP);
        for (row, chunk) in courses.chunks(columns).enumerate() {
            ui.horizontal(|ui| {
                for (column, course) in chunk.iter().enumerate() {
                    let index = row * columns + column;
                    if course_button(ui, cell, s, course, *selected == Some(index)).clicked()
                        && *selected != Some(index)
                    {
                        *selected = Some(index);
                        changed = true;
                    }
                }
            });
        }
    });
    changed
}

/// A section caption such as `Rada`. With `error` it turns red and the message follows.
pub fn section_label(ui: &mut Ui, label: &str, error: Option<&str>) {
    let ink = if error.is_some() {
        color::DANGER
    } else {
        color::INK_700
    };
    let galley = text(ui, label, semibold(theme::CAPTION_FONT), ink);
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, ink);
    if let Some(message) = error {
        let galley = text(ui, message, regular(theme::CAPTION_FONT), ink);
        let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
        ui.painter().galley(rect.min, galley, ink);
    }
}

// ---------------------------------------------------------------------------
// Search row

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchAction {
    /// The field was tapped: open the keyboard.
    Open,
    /// ✕ was tapped: empty the query and close the keyboard.
    Clear,
}

/// The search field. Not an OS text field: it only shows `query`, which the caller
/// edits with [`crate::keyboard`] actions. `active` = the keyboard is open;
/// `stale` = the text is left over from the last save and drawn selected.
pub fn search_field(
    ui: &mut Ui,
    rect: Rect,
    query: &str,
    stale: bool,
    active: bool,
) -> Option<SearchAction> {
    let response = tap_target(ui, rect, Sense::click());
    response
        .widget_info(|| WidgetInfo::labeled(Role::SearchInput, true, strings::SEARCH_PLACEHOLDER));
    let mut action = response.clicked().then_some(SearchAction::Open);

    let painter = ui.painter_at(rect);
    let outline = if active {
        Stroke::new(2.0, color::ACCENT)
    } else {
        Stroke::new(1.0, color::INK_500)
    };
    painter.rect(rect, RADIUS, color::SURFACE, outline, StrokeKind::Inside);
    icons::paint(
        &painter,
        Icon::Search,
        pos2(rect.left() + 30.0, rect.center().y),
        26.0,
        if active {
            color::ACCENT
        } else {
            color::INK_700
        },
    );

    let clearable = active || !query.is_empty();
    let clear_rect = Rect::from_min_max(
        pos2(
            rect.right() - rect.height().max(theme::TOUCH_MIN),
            rect.top(),
        ),
        rect.max,
    );
    let text_left = rect.left() + 58.0;
    let text_right = if clearable {
        clear_rect.left()
    } else {
        rect.right() - 12.0
    };
    let font = regular(CHROME_FONT + 4.0);

    if query.is_empty() {
        let hint = elided(
            ui,
            strings::SEARCH_PLACEHOLDER,
            font,
            color::INK_500,
            text_right - text_left,
        );
        if active {
            painter.vline(
                text_left,
                rect.y_range().shrink(16.0),
                Stroke::new(2.0, color::ACCENT),
            );
        }
        paint_left(
            &painter,
            pos2(text_left + if active { 6.0 } else { 0.0 }, rect.center().y),
            hint,
        );
    } else {
        let ink = if stale {
            Color32::WHITE
        } else {
            color::INK_900
        };
        let galley = text(ui, query, semibold(font.size), ink);
        // A query longer than the field keeps its end (where typing happens) in view.
        let x = text_left.min(text_right - 8.0 - galley.size().x);
        let clip = painter.with_clip_rect(Rect::from_min_max(
            pos2(text_left - 4.0, rect.top()),
            pos2(text_right, rect.bottom()),
        ));
        let end = x + galley.size().x;
        if stale {
            let selection = Rect::from_min_max(
                pos2(x - 4.0, rect.center().y - 17.0),
                pos2(end + 4.0, rect.center().y + 17.0),
            );
            clip.rect_filled(selection, RADIUS_BADGE, color::ACCENT);
        }
        paint_left(&clip, pos2(x, rect.center().y), galley);
        if active && !stale {
            clip.vline(
                end + 3.0,
                rect.y_range().shrink(16.0),
                Stroke::new(2.0, color::ACCENT),
            );
        }
    }

    if clearable
        && icon_button(
            ui,
            clear_rect,
            Icon::Close,
            strings::CLEAR_SEARCH,
            color::INK_700,
        )
        .clicked()
    {
        action = Some(SearchAction::Clear);
    }
    action
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiState<'a> {
    /// No reader: grey dashed outline, `SI –`. A tap retries.
    Disconnected,
    Ready,
    /// A card was read and waits for a tap.
    Card(&'a str),
}

/// The SI button of the search row: as big as `+ Uus` beside it.
pub fn si_chip(ui: &mut Ui, height: f32, state: SiState<'_>) -> Response {
    let (label, ink) = match state {
        SiState::Disconnected => (format!("{} –", strings::SI_READER), color::INK_500),
        SiState::Ready => (strings::SI_READER.to_owned(), color::INK_900),
        SiState::Card(number) => (format!("{} {number}", strings::SI_READER), Color32::WHITE),
    };
    let galley = text(ui, &label, semibold(CHROME_FONT), ink);
    let size = vec2(
        (galley.size().x + 2.0 * PAD).max(112.0),
        height.max(theme::TOUCH_MIN),
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    label_info(&response, &label);
    if ui.is_rect_visible(rect) {
        let down = response.is_pointer_button_down_on();
        let painter = ui.painter();
        match state {
            SiState::Card(_) => {
                painter.rect_filled(
                    rect,
                    RADIUS,
                    if down {
                        theme::pressed(color::ACCENT)
                    } else {
                        color::ACCENT
                    },
                );
            }
            SiState::Ready => {
                let fill = if down {
                    theme::pressed(color::SURFACE)
                } else {
                    color::SURFACE
                };
                painter.rect(rect, RADIUS, fill, theme::outline(), StrokeKind::Inside);
            }
            SiState::Disconnected => {
                painter.rect_filled(
                    rect,
                    RADIUS,
                    if down {
                        theme::pressed(color::SURFACE)
                    } else {
                        color::SURFACE
                    },
                );
                let r = rect.shrink(1.0);
                let outline = [
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                    r.left_top(),
                ];
                painter.extend(Shape::dashed_line(&outline, theme::outline(), 6.0, 4.0));
            }
        }
        paint_centered(painter, rect.center(), galley);
    }
    response
}

// ---------------------------------------------------------------------------
// List

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RowState {
    #[default]
    Normal,
    /// Just saved: green tint, `1.0` fading to `0.0` over 2.5 s.
    JustSaved(f32),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RowData<'a> {
    pub eol: &'a str,
    pub last_name: &'a str,
    pub first_name: &'a str,
    /// The colour of the payment group: a bar at the row's left edge.
    pub group: Option<Color32>,
    /// Course name when already registered at this event.
    pub registered: Option<&'a str>,
    pub state: RowState,
}

/// Width of the payment-group bar at a row's left edge.
const GROUP_BAR: f32 = 6.0;

/// The table's columns: EOL code, last name, first name and, right after
/// it, the registered mark. The same for every row of a list: they come
/// from the longest names there are, not from the rows on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ListColumns {
    /// Right edge of the EOL codes, from the row's left edge.
    pub eol_right: f32,
    pub last: f32,
    pub last_width: f32,
    pub first: f32,
    pub first_width: f32,
    /// Left edge of the registered mark: straight after the first names.
    pub status: f32,
    /// The widest the mark gets.
    pub status_width: f32,
    /// Every row is this high: enough for the longest name, wrapped if it must be.
    pub row_height: f32,
}

fn name_job(label: &str, font: FontId, width: f32) -> LayoutJob {
    let mut job = LayoutJob::simple(label.to_owned(), font, color::INK_900, width);
    // Wrapped lines sit a little closer than paragraphs do.
    job.wrap.max_width = width;
    job
}

fn registered_label(ui: &Ui, s: f32, course: &str) -> Arc<Galley> {
    text(
        ui,
        course,
        semibold(theme::secondary_size(s)),
        Color32::WHITE,
    )
}

/// Columns for a list `width` wide at text scale `s`. `last_names` and
/// `first_names` are the longest in the directory, `courses` every label the
/// registered mark can show. Names that cannot fit side by side share the
/// width in proportion and wrap; nothing is cut.
pub fn list_columns(
    ui: &Ui,
    width: f32,
    s: f32,
    last_names: &[String],
    first_names: &[String],
    courses: &mut dyn Iterator<Item = &str>,
) -> ListColumns {
    let f = theme::content_size(s);
    let small = theme::secondary_size(s);
    let gap = 0.9 * f;
    let widest = |names: &[String], font: FontId, least: f32| {
        names
            .iter()
            .map(|name| text(ui, name, font.clone(), color::INK_900).size().x.ceil() + 1.0)
            .fold(least, f32::max)
    };
    let eol_right = PAD
        + text(ui, "0000000", theme::mono(small), color::INK_700)
            .size()
            .x;
    let last = eol_right + gap;
    let pill = courses
        .map(|course| registered_label(ui, s, course).size().x)
        .fold(0.0, f32::max);
    let status_width = (8.0 + small + 4.0 + pill + 10.0).min(0.3 * width);

    let mut last_width = widest(last_names, semibold(f), 5.0 * f);
    let mut first_width = widest(first_names, regular(f), 4.0 * f);
    // What the names share: the mark, a gap before it and the margin after are kept.
    let room = (width - last - 2.0 * gap - status_width - 12.0).max(2.0 * f);
    let mut lines = 1;
    if last_width + first_width > room {
        let share = room / (last_width + first_width);
        (last_width, first_width) = ((last_width * share).floor(), (first_width * share).floor());
        let rows = |names: &[String], font: FontId, width: f32| {
            names
                .iter()
                .map(|name| {
                    ui.painter()
                        .layout_job(name_job(name, font.clone(), width))
                        .rows
                        .len()
                })
                .max()
                .unwrap_or(1)
        };
        lines = rows(last_names, semibold(f), last_width).max(rows(
            first_names,
            regular(f),
            first_width,
        ));
    }
    let line_height = ui.fonts_mut(|fonts| fonts.row_height(&regular(f)));
    ListColumns {
        eol_right,
        last,
        last_width,
        first: last + last_width + gap,
        first_width,
        status: last + last_width + gap + first_width + gap,
        status_width,
        row_height: layout::row_height(s) + (lines as f32 - 1.0) * line_height,
    }
}

/// The column titles above the list rows.
pub fn list_header(ui: &mut Ui, rect: Rect, columns: &ListColumns) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0, color::SURFACE_ALT);
    painter.hline(rect.x_range(), rect.top() + 0.5, theme::divider());
    painter.hline(rect.x_range(), rect.bottom() - 0.5, theme::divider());
    let y = rect.center().y;
    let title = |label: &str| text(ui, label, semibold(theme::LABEL_FONT), color::INK_700);
    let left = |x: f32, label: &str| {
        paint_left(&painter, pos2(rect.left() + x, y), title(label));
    };
    let right = |x: f32, label: &str| {
        let galley = title(label);
        paint_left(&painter, pos2(x - galley.size().x, y), galley);
    };
    right(rect.left() + columns.eol_right, strings::EOL_SHORT);
    left(columns.last, strings::LAST_NAME);
    left(columns.first, strings::FIRST_NAME);
    left(columns.status, strings::COURSE);
}

/// One competitor row, as wide as the ui and `columns.row_height` high.
/// Use inside `ScrollArea::show_rows` with zero item spacing.
pub fn list_row(ui: &mut Ui, s: f32, columns: &ListColumns, row: &RowData<'_>) -> Response {
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), columns.row_height),
        Sense::click(),
    );
    response.widget_info(|| {
        WidgetInfo::labeled(
            Role::Button,
            true,
            format!("{} {}", row.last_name, row.first_name),
        )
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter_at(rect);
    let f = theme::content_size(s);
    let small = theme::secondary_size(s);
    let y = rect.center().y;
    let left = rect.left();

    if let RowState::JustSaved(t) = row.state {
        let fill = color::SURFACE.lerp_to_gamma(color::SUCCESS_TINT, t.clamp(0.0, 1.0));
        painter.rect_filled(rect, 0, fill);
    }
    painter.hline(rect.x_range(), rect.bottom() - 0.5, theme::divider());
    if let Some(group) = row.group {
        let bar = Rect::from_min_max(rect.min, pos2(left + GROUP_BAR, rect.bottom() - 1.0));
        painter.rect_filled(bar, 0, group);
    }

    let eol = text(ui, row.eol, theme::mono(small), color::INK_700);
    paint_left(
        &painter,
        pos2(left + columns.eol_right - eol.size().x, y),
        eol,
    );
    for (label, font, x, width) in [
        (row.last_name, semibold(f), columns.last, columns.last_width),
        (
            row.first_name,
            regular(f),
            columns.first,
            columns.first_width,
        ),
    ] {
        let galley = ui.painter().layout_job(name_job(label, font, width));
        paint_left(&painter, pos2(left + x, y), galley);
    }

    if let Some(course) = row.registered {
        let label = registered_label(ui, s, course);
        let width = (8.0 + small + 4.0 + label.size().x + 10.0).min(columns.status_width);
        let pill = Rect::from_min_size(
            pos2(left + columns.status, y - small * 0.5 - 6.0),
            vec2(width, small + 12.0),
        );
        // For screen readers and tests; the row under it takes the taps.
        ui.interact(pill, response.id.with("registered"), Sense::hover())
            .widget_info(|| {
                WidgetInfo::labeled(Role::Label, true, strings::registered_on(course))
            });
        painter.rect_filled(pill, RADIUS_BADGE, color::SUCCESS);
        icons::paint(
            &painter,
            Icon::Check,
            pos2(pill.left() + 8.0 + small / 2.0, y),
            small,
            Color32::WHITE,
        );
        painter.with_clip_rect(pill.shrink2(vec2(8.0, 0.0))).galley(
            pos2(pill.left() + 8.0 + small + 4.0, y - label.size().y / 2.0),
            label,
            Color32::WHITE,
        );
    }

    if response.is_pointer_button_down_on() {
        painter.rect_filled(rect, 0, Color32::from_black_alpha(20));
    }
    response
}

/// The `Nimekirjas: 312` / `Leitud: 23` line under the last row.
pub fn list_footer(ui: &mut Ui, label: &str) {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), theme::TOUCH_MIN), Sense::hover());
    let galley = text(ui, label, regular(theme::CAPTION_FONT), color::INK_500);
    paint_centered(ui.painter(), rect.center(), galley);
}

// ---------------------------------------------------------------------------
// Recents

/// One line of recents: `(time, name, course, cents)`. A long name is cut.
pub fn recents_line(ui: &Ui, rect: Rect, s: f32, entry: (&str, &str, &str, i64), tinted: bool) {
    let size = theme::secondary_size(s).min(26.0);
    let painter = ui.painter();
    if tinted {
        painter.rect_filled(rect, 0, color::SUCCESS_TINT);
    }
    let (time, name, course, cents) = entry;
    let y = rect.center().y;
    let time_width = text(ui, "00:00", theme::mono(size), color::INK_500)
        .size()
        .x;
    paint_left(
        painter,
        pos2(rect.left() + PAD, y),
        text(ui, time, theme::mono(size), color::INK_500),
    );
    let amount = text(ui, &strings::eur(cents), theme::mono(size), color::INK_900);
    let amount_left = rect.right() - PAD - amount.size().x;
    paint_left(painter, pos2(amount_left, y), amount);
    let course = text(ui, course, semibold(size), color::INK_900);
    let course_left = amount_left - 2.0 * PAD - course.size().x;
    paint_left(painter, pos2(course_left, y), course);
    let name_left = rect.left() + PAD + time_width + 12.0;
    let name = elided(
        ui,
        name,
        semibold(size),
        color::INK_900,
        course_left - 12.0 - name_left,
    );
    paint_left(painter, pos2(name_left, y), name);
}

/// A receipt-style running total: `── Viimased 3 ── 13,00 €`.
pub fn subtotal_line(ui: &Ui, rect: Rect, s: f32, count: usize, cents: i64) {
    let size = (theme::secondary_size(s) * 0.9).clamp(14.0, 22.0);
    let painter = ui.painter();
    let y = rect.center().y;
    let amount = painter.text(
        pos2(rect.right() - PAD, y),
        egui::Align2::RIGHT_CENTER,
        strings::eur(cents),
        theme::mono(size),
        color::INK_700,
    );
    let label = painter.text(
        pos2(amount.left() - 12.0, y),
        egui::Align2::RIGHT_CENTER,
        strings::last_n(count),
        regular(size),
        color::INK_700,
    );
    painter.hline(
        rect.left() + PAD..=label.left() - 12.0,
        y,
        Stroke::new(1.0, color::LINE),
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecentsAction {
    /// `Vaata kõiki`: open the table of all registrations.
    SeeAll,
    /// The rest of the header, in portrait: collapse the strip.
    Collapse,
}

/// `Viimased registreerimised (37)   Vaata kõiki ›` and, in portrait, the
/// collapse chevron.
pub fn recents_header(
    ui: &mut Ui,
    rect: Rect,
    count: usize,
    chevron: Option<Icon>,
) -> Option<RecentsAction> {
    let title = strings::recent_registrations(count);
    let collapse = chevron.map(|_| {
        let response = tap_target(ui, rect, Sense::click());
        label_info(&response, &title);
        response
    });
    let painter = ui.painter().clone();
    let painter = &painter;
    let y = rect.center().y;
    let mut right = rect.right() - PAD;
    if let Some(icon) = chevron {
        icons::paint(painter, icon, pos2(right - 10.0, y), 20.0, color::INK_700);
        right -= 20.0 + PAD;
    }
    icons::paint(
        painter,
        Icon::ChevronRight,
        pos2(right - 8.0, y),
        16.0,
        color::ACCENT,
    );
    let see_all = painter.text(
        pos2(right - 18.0, y),
        egui::Align2::RIGHT_CENTER,
        strings::SEE_ALL,
        semibold(theme::CAPTION_FONT),
        color::ACCENT,
    );
    let title = elided(
        ui,
        &title,
        semibold(theme::CAPTION_FONT),
        color::INK_700,
        see_all.left() - 12.0 - rect.left() - PAD,
    );
    paint_left(painter, pos2(rect.left() + PAD, y), title);

    // Registered after the header's own target, so it wins where they overlap.
    let target = Rect::from_min_max(
        pos2(see_all.left() - PAD, rect.top()),
        pos2(right + GAP, rect.bottom()),
    );
    let response = tap_target(ui, target, Sense::click());
    label_info(&response, strings::SEE_ALL);
    if response.is_pointer_button_down_on() {
        painter.rect_filled(
            target.shrink(2.0),
            RADIUS,
            color::ACCENT.gamma_multiply(0.12),
        );
    }
    if response.clicked() {
        Some(RecentsAction::SeeAll)
    } else {
        collapse
            .is_some_and(|response| response.clicked())
            .then_some(RecentsAction::Collapse)
    }
}

// ---------------------------------------------------------------------------
// Header, sync, toast

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncState<'a> {
    /// Time of the last successful sync, e.g. `14:32`.
    Synced(&'a str),
    Syncing,
    Offline,
    /// Red, with what is wrong in two or three words.
    Error(&'a str),
}

/// The sync status chip for the header. `pending` is appended whenever above 0.
/// `wrong_date` = it sits on the amber header instead of the white one.
pub fn sync_chip(ui: &mut Ui, state: SyncState<'_>, pending: usize, wrong_date: bool) -> Response {
    let (width, label) = sync_chip_size(ui, state, pending);
    let (rect, response) = ui.allocate_exact_size(vec2(width, theme::TOUCH_MIN), Sense::click());
    paint_sync_chip(ui, rect, &response, state, &label, wrong_date, false);
    response
}

fn sync_chip_size(ui: &Ui, state: SyncState<'_>, pending: usize) -> (f32, String) {
    let mut label = match state {
        SyncState::Synced(time) => time.to_owned(),
        SyncState::Syncing => strings::SYNC_RUNNING.to_owned(),
        SyncState::Offline => strings::SYNC_OFFLINE.to_owned(),
        SyncState::Error(what) => what.to_owned(),
    };
    if pending > 0 {
        label = format!("{label} · {}", strings::pending_count(pending));
    }
    let width = text(ui, &label, semibold(theme::CAPTION_FONT), Color32::WHITE)
        .size()
        .x;
    (12.0 + 18.0 + 6.0 + width + 12.0, label)
}

fn paint_sync_chip(
    ui: &Ui,
    touch: Rect,
    response: &Response,
    state: SyncState<'_>,
    label: &str,
    wrong_date: bool,
    backup_failed: bool,
) {
    if backup_failed {
        label_info(
            response,
            &format!("{label} · {}", strings::CHIP_BACKUP_FAILED),
        );
    } else {
        label_info(response, label);
    }
    let rect = Rect::from_center_size(touch.center(), vec2(touch.width(), 36.0));
    let neutral = if wrong_date {
        color::WARN_INK
    } else {
        color::INK_700
    };
    let (icon, ink, fill) = match state {
        SyncState::Synced(_) => (Icon::Check, neutral, None),
        SyncState::Syncing => (Icon::Sync, neutral, None),
        SyncState::Offline => (
            Icon::Offline,
            if wrong_date {
                color::WARN_INK
            } else {
                color::OFFLINE
            },
            None,
        ),
        SyncState::Error(_) => (Icon::Warning, Color32::WHITE, Some(color::DANGER)),
    };
    let painter = ui.painter();
    match fill {
        Some(fill) => {
            painter.rect_filled(rect, RADIUS, fill);
        }
        None => {
            painter.rect_stroke(
                rect,
                RADIUS,
                Stroke::new(1.0, ink.gamma_multiply(0.55)),
                StrokeKind::Inside,
            );
        }
    }
    if response.is_pointer_button_down_on() {
        painter.rect_filled(rect, RADIUS, ink.gamma_multiply(0.18));
    }
    icons::paint(
        painter,
        icon,
        pos2(rect.left() + 12.0 + 9.0, rect.center().y),
        18.0,
        ink,
    );
    let galley = text(ui, label, semibold(theme::CAPTION_FONT), ink);
    paint_left(
        painter,
        pos2(rect.left() + 12.0 + 18.0 + 6.0, rect.center().y),
        galley,
    );
    if backup_failed {
        // An amber "!" on the chip's corner, ringed so it also shows on the amber header.
        let center = rect.right_top() + vec2(-4.0, 3.0);
        let ring = if wrong_date {
            color::WARN_INK
        } else {
            color::HEADER
        };
        painter.circle(center, 10.0, color::WARN, Stroke::new(2.0, ring));
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            "!",
            semibold(theme::LABEL_FONT),
            color::WARN_INK,
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Header<'a> {
    /// Event name and date: `Neljapäevak 12 · 19.12.2026`.
    pub title: &'a str,
    /// The open event is not today's: solid amber header with a warning.
    pub wrong_date: bool,
    pub sync: SyncState<'a>,
    pub pending: usize,
    /// Show the info-pages button (only when pages exist).
    pub info: bool,
    /// The journal file cannot be written: an amber mark on the sync chip.
    pub backup_failed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderAction {
    Settings,
    /// The title was tapped: open event selection.
    Event,
    Sync,
    Info,
}

/// The main screen's header bar.
pub fn header(ui: &mut Ui, rect: Rect, data: &Header<'_>) -> Option<HeaderAction> {
    let (fill, ink) = if data.wrong_date {
        (color::WARN, color::WARN_INK)
    } else {
        (color::HEADER, color::ON_HEADER)
    };
    ui.painter().rect_filled(rect, 0, fill);
    ui.painter()
        .hline(rect.x_range(), rect.bottom() - 0.5, theme::divider());
    let mut action = None;

    let gear = Rect::from_min_size(rect.min, vec2(56.0, rect.height()));
    if icon_button(ui, gear, Icon::Gear, strings::SETTINGS, ink).clicked() {
        action = Some(HeaderAction::Settings);
    }
    let mut right = rect.right() - GAP;
    if data.info {
        let info = Rect::from_min_max(pos2(rect.right() - 56.0, rect.top()), rect.max);
        if icon_button(ui, info, Icon::Info, strings::INFO_PAGES, ink).clicked() {
            action = Some(HeaderAction::Info);
        }
        right = info.left();
    }
    let (width, label) = sync_chip_size(ui, data.sync, data.pending);
    let chip = Rect::from_min_max(pos2(right - width, rect.top()), pos2(right, rect.bottom()));
    let response = tap_target(ui, chip, Sense::click());
    paint_sync_chip(
        ui,
        chip,
        &response,
        data.sync,
        &label,
        data.wrong_date,
        data.backup_failed,
    );
    if response.clicked() {
        action = Some(HeaderAction::Sync);
    }

    let title = Rect::from_min_max(
        pos2(gear.right(), rect.top()),
        pos2(chip.left() - PAD, rect.bottom()),
    );
    let response = tap_target(ui, title, Sense::click());
    label_info(&response, data.title);
    if response.clicked() {
        action = Some(HeaderAction::Event);
    }
    let painter = ui.painter_at(title);
    if response.is_pointer_button_down_on() {
        painter.rect_filled(
            title.shrink2(vec2(0.0, 6.0)),
            RADIUS,
            ink.gamma_multiply(0.18),
        );
    }
    let mut x = title.left() + GAP;
    let y = title.center().y;
    let mut label = data.title.to_owned();
    if data.wrong_date {
        icons::paint(&painter, Icon::Warning, pos2(x + 12.0, y), 24.0, ink);
        x += 24.0 + GAP;
        label = format!("{} · {label}", strings::WRONG_DATE_WARNING_TITLE);
    }
    let galley = elided(
        ui,
        &label,
        semibold(CHROME_FONT),
        ink,
        title.right() - x - 28.0,
    );
    let end = x + galley.size().x;
    paint_left(&painter, pos2(x, y), galley);
    icons::paint(
        &painter,
        Icon::ChevronDown,
        pos2(end + 16.0, y + 1.0),
        20.0,
        ink,
    );
    action
}

/// Header of a secondary page: `‹ Tagasi` at the left (when there is somewhere
/// to go back to), the title centred. Returns true when back was tapped.
pub fn page_header(ui: &mut Ui, rect: Rect, title: &str, back: bool) -> bool {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0, color::HEADER);
    painter.hline(rect.x_range(), rect.bottom() - 0.5, theme::divider());
    paint_centered(
        &painter,
        rect.center(),
        text(ui, title, semibold(CHROME_FONT), color::ON_HEADER),
    );
    if !back {
        return false;
    }

    let label = text(ui, strings::BACK, semibold(CHROME_FONT), color::ON_HEADER);
    let back = Rect::from_min_size(
        rect.min,
        vec2(GAP + 24.0 + label.size().x + PAD, rect.height()),
    );
    let response = tap_target(ui, back, Sense::click());
    label_info(&response, strings::BACK);
    if response.is_pointer_button_down_on() {
        painter.rect_filled(back.shrink(4.0), RADIUS, color::ACCENT_TINT);
    }
    icons::paint(
        &painter,
        Icon::ChevronLeft,
        pos2(back.left() + GAP + 12.0, back.center().y),
        24.0,
        color::ON_HEADER,
    );
    paint_left(
        &painter,
        pos2(back.left() + GAP + 24.0, back.center().y),
        label,
    );
    response.clicked()
}

/// A toast at the bottom of `area` (the list region), over whatever is there.
/// Call it after the list so it is drawn, and tapped, on top. `undo` adds the
/// `Võta tagasi` button; returns true when that was tapped. The caller owns the
/// timing (6 s) and passes the fade as `opacity`.
pub fn toast(ui: &mut Ui, area: Rect, message: &str, undo: bool, opacity: f32) -> bool {
    let undo_label = text(ui, strings::UNDO, semibold(CHROME_FONT), Color32::WHITE);
    let undo_width = if undo {
        12.0 + 20.0 + 6.0 + undo_label.size().x + 12.0 + GAP
    } else {
        0.0
    };
    let max_width = (area.width() - 2.0 * PAD).min(720.0);
    let label = elided(
        ui,
        message,
        regular(CHROME_FONT),
        Color32::WHITE,
        max_width - PAD - 24.0 - GAP - undo_width - PAD,
    );
    let width = PAD + 24.0 + GAP + label.size().x + PAD + undo_width;
    let rect = Rect::from_min_size(
        pos2(area.center().x - width / 2.0, area.bottom() - 64.0 - 12.0),
        vec2(width, 64.0),
    );

    let mut tapped = false;
    ui.scope(|ui| {
        ui.set_opacity(opacity);
        // Swallow taps so the row underneath does not open.
        tap_target(ui, rect, Sense::click());
        let button = Rect::from_min_max(
            pos2(rect.right() - undo_width, rect.top() + GAP),
            rect.max - Vec2::splat(GAP),
        );
        let response = undo.then(|| tap_target(ui, button, Sense::click()));
        let painter = ui.painter();
        painter.rect_filled(rect, RADIUS_PANEL, color::TOAST);
        let y = rect.center().y;
        // What can be taken back was done; anything else is a notice.
        let icon = if undo { Icon::Check } else { Icon::Info };
        icons::paint(
            painter,
            icon,
            pos2(rect.left() + PAD + 12.0, y),
            24.0,
            Color32::WHITE,
        );
        paint_left(painter, pos2(rect.left() + PAD + 24.0 + GAP, y), label);
        if let Some(response) = response {
            label_info(&response, strings::UNDO);
            let fill = if response.is_pointer_button_down_on() {
                Color32::from_white_alpha(50)
            } else {
                Color32::TRANSPARENT
            };
            painter.rect(
                button,
                RADIUS,
                fill,
                Stroke::new(1.0, color::ON_TOAST_DIM),
                StrokeKind::Inside,
            );
            icons::paint(
                painter,
                Icon::Undo,
                pos2(button.left() + 12.0 + 10.0, y),
                20.0,
                Color32::WHITE,
            );
            paint_left(
                painter,
                pos2(button.left() + 12.0 + 20.0 + 6.0, y),
                undo_label,
            );
            tapped = response.clicked();
        }
    });
    tapped
}

#[cfg(test)]
mod tests {
    use super::course_columns;

    #[test]
    fn no_course_button_is_alone_on_the_last_row() {
        // 20 courses and "?": 4 columns would leave "?" alone; 7 × 3 does not.
        assert_eq!(course_columns(21, 4, 9), 7);
        // 12 and "?": two rows, the fuller split.
        assert_eq!(course_columns(13, 4, 9), 7);
        // Nothing to mend, or nothing that mends it: as it was.
        assert_eq!(course_columns(6, 3, 9), 3);
        assert_eq!(course_columns(21, 4, 5), 4);
        assert_eq!(course_columns(1, 1, 1), 1);
        for count in 1..=40 {
            let columns = course_columns(count, 4, 10);
            assert!(count <= 5 || count % columns != 1, "{count} in {columns}");
        }
    }
}
