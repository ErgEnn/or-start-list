//! Touch widgets (docs/rewrite/research/06-ux.md §5–§7). Plain functions: each paints
//! itself and returns what was tapped. Nothing has a hover state; a press darkens.
//!
//! `s` is the text-scale setting. Chrome passes [`theme::CHROME_SCALE`].

use std::sync::Arc;

use egui::scroll_area::ScrollSource;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    Color32, FontId, Galley, Painter, Pos2, Rect, Response, Role, ScrollArea, Sense, Shape, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, pos2, vec2,
};

use crate::icons::{self, Icon};
use crate::layout::{self, QUICK_JUMP_CELL};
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

/// A small tag: optional colour square or icon, then text at the secondary size.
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
        color::SURFACE_ALT,
        Stroke::new(1.0, color::LINE),
        StrokeKind::Inside,
    );
    let lead_center = pos2(rect.left() + 8.0 + size / 2.0, rect.center().y);
    if let Some(swatch) = swatch {
        painter.rect_filled(
            Rect::from_center_size(lead_center, Vec2::splat(size * 0.8)),
            3,
            swatch,
        );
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
    /// Save: green fill, white text.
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
            ButtonKind::Secondary => (
                press(color::SURFACE),
                Stroke::new(2.0, color::LINE_STRONG),
                color::INK_900,
            ),
            ButtonKind::Danger => (
                press(color::SURFACE),
                Stroke::new(2.0, color::DANGER),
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

/// A filter or choice chip: optional colour square, text, and a tick when selected.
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
            painter.rect(
                rect,
                RADIUS,
                fill,
                Stroke::new(2.0, color::LINE_STRONG),
                StrokeKind::Inside,
            );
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
            let square = Rect::from_center_size(pos2(x + 0.4 * font, y), Vec2::splat(0.8 * font));
            let outline = if selected {
                Color32::WHITE
            } else {
                color::INK_700
            };
            painter.rect(
                square,
                RADIUS_BADGE,
                swatch,
                Stroke::new(1.0, outline),
                StrokeKind::Inside,
            );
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
                painter.rect(
                    rect,
                    RADIUS,
                    fill,
                    Stroke::new(2.0, color::LINE_STRONG),
                    StrokeKind::Inside,
                );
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
            (
                fill,
                Stroke::new(2.0, color::LINE_STRONG),
                color::INK_900,
                color::INK_700,
            )
        };
        painter.rect(rect, RADIUS, fill, stroke, StrokeKind::Inside);

        let inner = rect.width() - 2.0 * GAP;
        let name = fitted(
            ui,
            course.name,
            semibold(theme::content_size(s) * 1.15),
            ink,
            inner,
        );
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
                    color::OFFLINE
                },
            );
        }
    }
    response
}

/// The course buttons as a grid of equal cells filling the available width.
/// Returns true when the choice changed.
pub fn course_grid(
    ui: &mut Ui,
    s: f32,
    courses: &[CourseOption<'_>],
    selected: &mut Option<usize>,
) -> bool {
    let width = ui.available_width();
    let name_font = semibold(theme::content_size(s) * 1.15);
    let widest = courses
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
        .fold(0.0, f32::max);
    let count = courses.len().max(1);
    let min_cell = (widest + 2.0 * GAP).max(72.0);
    let fitting = (((width + GAP) / (min_cell + GAP)).floor() as usize).clamp(1, count);
    // Rows of equal length (4 + 3 rather than 6 + 1): bigger, evenly placed targets.
    let columns = count.div_ceil(count.div_ceil(fitting));
    let cell = vec2(
        (width - GAP * (columns as f32 - 1.0)) / columns as f32,
        theme::course_button_height(s),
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

/// A section caption such as `RADA`. With `error` it turns red and the message follows.
pub fn section_label(ui: &mut Ui, label: &str, error: Option<&str>) {
    let ink = if error.is_some() {
        color::DANGER
    } else {
        color::INK_700
    };
    let galley = text(ui, &label.to_uppercase(), semibold(theme::LABEL_FONT), ink);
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
        Stroke::new(2.0, color::LINE_STRONG)
    };
    painter.rect(rect, RADIUS, color::SURFACE, outline, StrokeKind::Inside);
    let icon_ink = if active {
        color::ACCENT
    } else {
        color::INK_700
    };
    icons::paint(
        &painter,
        Icon::Search,
        pos2(rect.left() + 26.0, rect.center().y),
        24.0,
        icon_ink,
    );

    let clearable = active || !query.is_empty();
    let clear_rect = Rect::from_min_max(
        pos2(
            rect.right() - rect.height().max(theme::TOUCH_MIN),
            rect.top(),
        ),
        rect.max,
    );
    let text_left = rect.left() + 48.0;
    let text_right = if clearable {
        clear_rect.left()
    } else {
        rect.right() - 12.0
    };
    let font = regular(CHROME_FONT + 2.0);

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

pub fn si_chip(ui: &mut Ui, state: SiState<'_>) -> Response {
    let (label, ink) = match state {
        SiState::Disconnected => (format!("{} –", strings::SI_READER), color::INK_500),
        SiState::Ready => (strings::SI_READER.to_owned(), color::INK_900),
        SiState::Card(number) => (format!("{} {number}", strings::SI_READER), Color32::WHITE),
    };
    let galley = text(ui, &label, semibold(CHROME_FONT), ink);
    let size = vec2(
        (galley.size().x + 2.0 * 14.0).max(theme::TOUCH_MIN),
        theme::TOUCH_MIN,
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
                painter.rect(
                    rect,
                    RADIUS,
                    fill,
                    Stroke::new(2.0, color::LINE_STRONG),
                    StrokeKind::Inside,
                );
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
                painter.extend(Shape::dashed_line(
                    &outline,
                    Stroke::new(2.0, color::LINE_STRONG),
                    6.0,
                    4.0,
                ));
            }
        }
        paint_centered(painter, rect.center(), galley);
    }
    response
}

// ---------------------------------------------------------------------------
// List

/// How many leading characters of each field the search matched (0 = none).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub eol: usize,
    pub last_name: usize,
    pub first_name: usize,
    pub si: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum RowState {
    #[default]
    Normal,
    /// Open in the registration panel.
    Open,
    /// Just saved: green tint, `1.0` fading to `0.0` over 2.5 s.
    JustSaved(f32),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct RowData<'a> {
    pub eol: &'a str,
    pub last_name: &'a str,
    pub first_name: &'a str,
    /// Search mode only: leave empty in browse mode.
    pub birth_year: &'a str,
    /// Search mode only: leave empty in browse mode.
    pub club: &'a str,
    /// SI card number, shown in place of year and club when it is what matched.
    pub si: &'a str,
    /// First payment group in portal order.
    pub group_color: Option<Color32>,
    /// Course name when already registered at this event.
    pub registered: Option<&'a str>,
    pub marks: Marks,
    pub state: RowState,
}

fn append_marked(job: &mut LayoutJob, label: &str, marked: usize, font: FontId, ink: Color32) {
    let split = label
        .char_indices()
        .nth(marked)
        .map_or(label.len(), |(i, _)| i);
    let plain = TextFormat::simple(font, ink);
    if split > 0 {
        let marker = TextFormat {
            color: color::INK_900,
            background: color::MARKER,
            background_corner_radius: RADIUS_BADGE,
            expand_bg: 2.0,
            ..plain.clone()
        };
        job.append(&label[..split], 0.0, marker);
    }
    job.append(&label[split..], 0.0, plain);
}

/// One competitor row, as wide as the ui and [`layout::row_height`] high.
/// Use inside `ScrollArea::show_rows` with zero item spacing.
pub fn list_row(ui: &mut Ui, s: f32, row: &RowData<'_>) -> Response {
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), layout::row_height(s)),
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
    let (ink, dim) = if row.registered.is_some() {
        (color::INK_500, color::INK_500)
    } else {
        (color::INK_900, color::INK_700)
    };
    let y = rect.center().y;

    let mut fill = row
        .group_color
        .map_or(color::SURFACE, |c| theme::tint(c, 0.12));
    match row.state {
        RowState::Normal => {}
        RowState::Open => fill = color::ACCENT_TINT,
        RowState::JustSaved(t) => fill = fill.lerp_to_gamma(color::PRIMARY_TINT, t.clamp(0.0, 1.0)),
    }
    painter.rect_filled(rect, 0, fill);
    if let Some(group) = row.group_color {
        painter.rect_filled(
            Rect::from_min_size(rect.min, vec2(8.0, rect.height())),
            0,
            group,
        );
    }
    painter.hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        Stroke::new(1.0, color::LINE),
    );
    if row.state == RowState::Open {
        painter.rect_stroke(rect, 0, Stroke::new(3.0, color::ACCENT), StrokeKind::Inside);
    }

    let mut right = rect.right() - 12.0;
    if let Some(course) = row.registered {
        let label = text(ui, course, semibold(small), Color32::WHITE);
        let width = 8.0 + small + 4.0 + label.size().x + 10.0;
        let pill = Rect::from_min_max(
            pos2(right - width, y - small * 0.5 - 7.0),
            pos2(right, y + small * 0.5 + 7.0),
        );
        painter.rect_filled(pill, RADIUS_BADGE, color::PRIMARY);
        icons::paint(
            &painter,
            Icon::Check,
            pos2(pill.left() + 8.0 + small / 2.0, y),
            small,
            Color32::WHITE,
        );
        paint_left(&painter, pos2(pill.left() + 8.0 + small + 4.0, y), label);
        right = pill.left() - 12.0;
    }

    let left = rect.left() + 8.0 + 8.0;
    let available = right - left;
    let eol_column = text(ui, "0000000", regular(f), dim).size().x + 12.0;
    let mut name = LayoutJob::default();
    append_marked(
        &mut name,
        row.last_name,
        row.marks.last_name,
        semibold(f),
        ink,
    );
    name.append(" ", 0.0, TextFormat::simple(regular(f), ink));
    append_marked(
        &mut name,
        row.first_name,
        row.marks.first_name,
        regular(f),
        ink,
    );
    let name_width = ui.painter().layout_job(name.clone()).size().x;

    // Columns give way to the name in this order: club, birth year, EOL.
    let secondary = |with_club: bool| -> Option<Arc<Galley>> {
        let mut job = LayoutJob::default();
        if !row.si.is_empty() {
            job.append(
                &format!("{} ", strings::SI_READER),
                0.0,
                TextFormat::simple(regular(small), dim),
            );
            append_marked(&mut job, row.si, row.marks.si, regular(small), dim);
        } else {
            let line = match (row.birth_year.is_empty(), row.club.is_empty() || !with_club) {
                (true, true) => return None,
                (false, true) => row.birth_year.to_owned(),
                (true, false) => row.club.to_owned(),
                (false, false) => format!("{} · {}", row.birth_year, row.club),
            };
            job.append(&line, 0.0, TextFormat::simple(regular(small), dim));
        }
        Some(ui.painter().layout_job(job))
    };
    let fits = |galley: &Arc<Galley>| eol_column + name_width + 16.0 + galley.size().x <= available;
    let secondary = secondary(true)
        .filter(fits)
        .or_else(|| secondary(false).filter(fits));
    let show_eol = secondary.is_some() || eol_column + name_width <= available;

    let mut x = left;
    if show_eol {
        let mut job = LayoutJob::default();
        append_marked(&mut job, row.eol, row.marks.eol, regular(f), dim);
        let galley = ui.painter().layout_job(job);
        paint_left(
            &painter,
            pos2(x + eol_column - 12.0 - galley.size().x, y),
            galley,
        );
        x += eol_column;
    }
    name.wrap = TextWrapping::truncate_at_width((right - x).max(0.0));
    paint_left(&painter, pos2(x, y), ui.painter().layout_job(name));
    if let Some(galley) = secondary {
        paint_left(&painter, pos2(right - galley.size().x, y), galley);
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JumpAction {
    Cell(usize),
    /// The `‹ A–Ü` cell.
    Back,
}

/// The letter column at the right edge of the list. `rect` comes from
/// [`layout::split_quick_jump`] (count the back cell too when `back` is set).
/// `active` is drawn with the marker colour.
pub fn quick_jump(
    ui: &mut Ui,
    rect: Rect,
    cells: &[&str],
    back: bool,
    active: Option<usize>,
) -> Option<JumpAction> {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0, color::SURFACE_ALT);
    painter.vline(
        rect.left() + 0.5,
        rect.y_range(),
        Stroke::new(1.0, color::LINE),
    );
    let columns = ((rect.width() / QUICK_JUMP_CELL.x).round() as usize).max(1);
    let per_column = cells.len().div_ceil(columns).max(1);
    let top = rect.top() + if back { QUICK_JUMP_CELL.y } else { 0.0 };
    // Few cells do not stretch into giant ones.
    let cell = vec2(
        rect.width() / columns as f32,
        ((rect.bottom() - top) / per_column as f32).min(72.0),
    );

    let mut action = None;
    let mut paint_cell =
        |ui: &mut Ui, cell_rect: Rect, label: &str, marked: bool, tapped: JumpAction| {
            let response = ui.interact(
                cell_rect,
                ui.scope_id().with(("jump", label)),
                Sense::click(),
            );
            label_info(&response, label);
            if marked {
                painter.rect_filled(cell_rect.shrink(4.0), RADIUS_BADGE, color::MARKER);
            }
            if response.is_pointer_button_down_on() {
                painter.rect_filled(cell_rect, 0, Color32::from_black_alpha(28));
            }
            let galley = text(ui, label, semibold(CHROME_FONT), color::INK_900);
            paint_centered(&painter, cell_rect.center(), galley);
            if response.clicked() {
                action = Some(tapped);
            }
        };
    if back {
        let back_rect = Rect::from_min_max(rect.min, pos2(rect.right(), top));
        paint_cell(
            ui,
            back_rect,
            &format!("‹ {}", strings::JUMP_BACK),
            false,
            JumpAction::Back,
        );
        painter.hline(rect.x_range(), top - 0.5, Stroke::new(1.0, color::LINE));
    }
    for (index, label) in cells.iter().enumerate() {
        let min = pos2(
            rect.left() + (index / per_column) as f32 * cell.x,
            top + (index % per_column) as f32 * cell.y,
        );
        paint_cell(
            ui,
            Rect::from_min_size(min, cell),
            label,
            active == Some(index),
            JumpAction::Cell(index),
        );
    }
    action
}

// ---------------------------------------------------------------------------
// Recents

/// One line of recents: `(time, name, course, cents)`. A long name is cut.
pub fn recents_line(ui: &Ui, rect: Rect, s: f32, entry: (&str, &str, &str, i64), tinted: bool) {
    let size = theme::secondary_size(s).min(26.0);
    let painter = ui.painter();
    if tinted {
        painter.rect_filled(rect, 0, color::PRIMARY_TINT);
    }
    let (time, name, course, cents) = entry;
    let y = rect.center().y;
    let time_width = text(ui, "00:00", regular(size), color::INK_500).size().x;
    paint_left(
        painter,
        pos2(rect.left() + PAD, y),
        text(ui, time, regular(size), color::INK_500),
    );
    let amount = text(ui, &strings::eur(cents), regular(size), color::INK_900);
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
        semibold(size),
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
/// `wrong_date` = it sits on the amber header instead of the dark one.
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
        color::ON_HEADER_DIM
    };
    let (icon, ink, fill) = match state {
        SyncState::Synced(_) => (Icon::Check, neutral, None),
        SyncState::Syncing => (Icon::Sync, neutral, None),
        // `offline` is too dark to read on the dark header: the lighter amber carries it there.
        SyncState::Offline => (
            Icon::Offline,
            if wrong_date {
                color::WARN_INK
            } else {
                color::WARN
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
        (color::HEADER, Color32::WHITE)
    };
    ui.painter().rect_filled(rect, 0, fill);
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
    paint_centered(
        &painter,
        rect.center(),
        text(ui, title, semibold(CHROME_FONT), Color32::WHITE),
    );
    if !back {
        return false;
    }

    let label = text(ui, strings::BACK, semibold(CHROME_FONT), Color32::WHITE);
    let back = Rect::from_min_size(
        rect.min,
        vec2(GAP + 24.0 + label.size().x + PAD, rect.height()),
    );
    let response = tap_target(ui, back, Sense::click());
    label_info(&response, strings::BACK);
    if response.is_pointer_button_down_on() {
        painter.rect_filled(back.shrink(4.0), RADIUS, Color32::from_white_alpha(40));
    }
    icons::paint(
        &painter,
        Icon::ChevronLeft,
        pos2(back.left() + GAP + 12.0, back.center().y),
        24.0,
        Color32::WHITE,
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
        painter.rect_filled(rect, RADIUS_PANEL, color::HEADER);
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
                Stroke::new(2.0, color::ON_HEADER_DIM),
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
