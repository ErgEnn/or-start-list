//! In-app on-screen keyboard and numeric pad (docs/rewrite/research/06-ux.md §4, §3.1).
//!
//! Keys fire on touch-DOWN and every finger is tracked on its own, so two-thumb
//! roll-over types both letters. The keyboard reads raw input events, never takes
//! focus and needs no text field: the caller applies the returned actions to its
//! own `String`.

use egui::{
    Align2, Event, Key, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind, TouchId, TouchPhase,
    Ui, Vec2, vec2,
};

use crate::icons::{self, Icon};
use crate::layout::KEYBOARD_MAX_WIDTH;
use crate::strings;
use crate::theme::{self, color};

const GAP: f32 = 6.0;
const PADDING: f32 = 8.0;
const FLASH_SECONDS: f64 = 0.08;
const REPEAT_DELAY: f64 = 0.4;
const REPEAT_INTERVAL: f64 = 0.07;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    /// Letters arrive as the capitals printed on the keys; `Tühik` is `Char(' ')`.
    Char(char),
    Backspace,
    Clear,
    Hide,
}

impl KeyAction {
    /// Applies a typing action to `text`. `Hide` changes no text: it is the caller's to act on.
    pub fn apply(self, text: &mut String) {
        match self {
            Self::Char(c) => text.push(c),
            Self::Backspace => {
                text.pop();
            }
            Self::Clear => text.clear(),
            Self::Hide => {}
        }
    }
}

/// The search text. After a save it stays on screen but `stale` (drawn selected):
/// the next letter replaces it and backspace empties it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    pub text: String,
    pub stale: bool,
}

impl Query {
    pub fn apply(&mut self, action: KeyAction) {
        if self.stale && matches!(action, KeyAction::Char(_) | KeyAction::Backspace) {
            self.text.clear();
        }
        if action != KeyAction::Hide {
            self.stale = false;
        }
        action.apply(&mut self.text);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyLayout {
    /// Portrait: digits, Estonian letters, `Peida` / `Tühik` / `Tühjenda`.
    Search,
    /// Landscape: no digit row; the letters at the left, a number pad at the
    /// right, across the whole width.
    SearchWide,
    /// First-run setup (portal address, pairing code): the bottom row offers `. / :` instead of space.
    Setup,
    /// `1 2 3 / 4 5 6 / 7 8 9 / , 0 ⌫` for amounts, dates and codes.
    Numpad,
}

/// Which fingers are down and which keys were just hit. One per keyboard on screen.
#[derive(Debug, Default)]
pub struct KeyboardState {
    held: Vec<Held>,
    flashes: Vec<(KeyAction, f64)>,
}

#[derive(Debug)]
struct Held {
    /// `None` is the mouse.
    touch: Option<TouchId>,
    key: KeyAction,
    since: f64,
    repeats: u32,
}

/// Size for a numpad given the width on offer: keys are at least 120×56, the pad at most 420 wide.
pub fn numpad_size(available_width: f32) -> Vec2 {
    vec2(
        available_width.min(420.0),
        4.0 * 56.0 + 3.0 * GAP + 2.0 * PADDING,
    )
}

// The layouts, as they look. A letter or digit is a key; `_` is half a key of
// empty space (it staggers the rows as on a keyboard); `⌫` is backspace. To move
// a key, move its letter. Š and Ž have no keys: the search reads S and Z as both.
const DIGIT_ROW: &str = "1234567890";
const LETTER_ROWS: [&str; 3] = ["QWERTYUIOPÜÕ", "_ASDFGHJKLÖÄ_", "__ZXCVBNM-⌫"];
/// Beside the letters in landscape. `0` is two keys wide.
const SIDE_PAD_ROWS: [&str; 4] = ["123", "456", "789", "0⌫"];
const NUMPAD_ROWS: [&str; 4] = ["123", "456", "789", ",0⌫"];

/// A key (or, with `None`, empty space) and its width in units of its row.
type Cell = (Option<KeyAction>, f32);

/// The keys of a row written as above. A plain key is `unit` wide, backspace `backspace`.
fn row(spec: &str, unit: f32, backspace: f32) -> Vec<Cell> {
    spec.chars()
        .map(|c| match c {
            '_' => (None, 0.5),
            '⌫' => (Some(KeyAction::Backspace), backspace),
            c => (Some(KeyAction::Char(c)), unit),
        })
        .collect()
}

/// Key rectangles for a keyboard drawn in `rect`, in reading order.
pub fn key_rects(rect: Rect, layout: KeyLayout) -> Vec<(Rect, KeyAction)> {
    use KeyAction::{Char, Clear, Hide};

    let letters = || LETTER_ROWS.map(|spec| row(spec, 1.0, 3.0));
    // Under the letters; as wide as a letter row (12 units).
    let search_bottom = vec![
        (Some(Hide), 2.0),
        (Some(Char(' ')), 7.0),
        (Some(Clear), 3.0),
    ];
    let rows: Vec<Vec<Cell>> = match layout {
        KeyLayout::Numpad => NUMPAD_ROWS.map(|spec| row(spec, 1.0, 1.0)).into(),
        KeyLayout::SearchWide => {
            let mut rows = Vec::from(letters());
            rows.push(search_bottom);
            for (row_cells, pad) in rows.iter_mut().zip(SIDE_PAD_ROWS) {
                row_cells.push((None, 0.5));
                let digit = if pad.starts_with('0') { 3.0 } else { 1.5 };
                row_cells.extend(row(pad, digit, 1.5));
            }
            rows
        }
        KeyLayout::Search | KeyLayout::Setup => {
            let bottom = if layout == KeyLayout::Search {
                search_bottom
            } else {
                vec![
                    (Some(Hide), 2.0),
                    (Some(Char('.')), 3.0),
                    (Some(Char('/')), 2.0),
                    (Some(Char(':')), 2.0),
                    (Some(Clear), 3.0),
                ]
            };
            let mut rows = vec![row(DIGIT_ROW, 1.2, 1.2)];
            rows.extend(letters());
            rows.push(bottom);
            rows
        }
    };

    let width = match layout {
        KeyLayout::Numpad | KeyLayout::SearchWide => rect.width(),
        KeyLayout::Search | KeyLayout::Setup => rect.width().min(KEYBOARD_MAX_WIDTH),
    };
    // Cells tile this area; each key is its cell shrunk by half a gap, which leaves
    // the full gap between keys and the full padding at the edges.
    let area = Rect::from_center_size(rect.center(), vec2(width, rect.height()))
        .shrink(PADDING - GAP / 2.0);
    let row_height = area.height() / rows.len() as f32;
    let mut keys = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        let unit = area.width() / row.iter().map(|(_, units)| units).sum::<f32>();
        let mut x = area.left();
        for &(key, units) in row {
            let min = Pos2::new(x, area.top() + r as f32 * row_height);
            if let Some(key) = key {
                keys.push((
                    Rect::from_min_size(min, vec2(units * unit, row_height)).shrink(GAP / 2.0),
                    key,
                ));
            }
            x += units * unit;
        }
    }
    keys
}

fn repeats_due(held_for: f64) -> u32 {
    if held_for < REPEAT_DELAY {
        0
    } else {
        1 + ((held_for - REPEAT_DELAY) / REPEAT_INTERVAL) as u32
    }
}

/// Draws the keyboard in `rect` (its tray fills the rect, the keys are centred) and
/// returns the keys that went down this frame, in order.
pub fn keyboard(
    ui: &mut Ui,
    rect: Rect,
    layout: KeyLayout,
    state: &mut KeyboardState,
) -> Vec<KeyAction> {
    // Own the area, so a scroll area underneath (the numpad sits in the panel body) does not drag.
    crate::widgets::tap_target(ui, rect, Sense::click_and_drag());
    let keys = key_rects(rect, layout);
    let mut actions = Vec::new();

    let now = ui.input(|input| {
        let now = input.time;
        for event in &input.events {
            let press = match *event {
                Event::Touch {
                    id,
                    phase: TouchPhase::Start,
                    pos,
                    ..
                } => Some((Some(id), pos)),
                // egui-winit also reports the first finger as a mouse press, right after its
                // touch event: by then that finger is in `held`, so it is not counted twice.
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    ..
                } if state.held.iter().all(|held| held.touch.is_none()) => Some((None, pos)),
                Event::Touch {
                    id,
                    phase: TouchPhase::End | TouchPhase::Cancel,
                    ..
                } => {
                    state.held.retain(|held| held.touch != Some(id));
                    None
                }
                Event::PointerButton {
                    button: PointerButton::Primary,
                    pressed: false,
                    ..
                }
                | Event::PointerGone => {
                    state.held.retain(|held| held.touch.is_some());
                    None
                }
                Event::WindowFocused(false) => {
                    state.held.clear();
                    None
                }
                _ => None,
            };
            // Half a gap of slack around each key: no dead strips between keys.
            let hit = press.and_then(|(touch, pos)| {
                keys.iter()
                    .find(|(key_rect, _)| key_rect.expand(GAP / 2.0).contains(pos))
                    .map(|&(_, key)| (touch, key))
            });
            if let Some((touch, key)) = hit {
                actions.push(key);
                state.held.retain(|held| held.touch != touch);
                state.held.push(Held {
                    touch,
                    key,
                    since: now,
                    repeats: 0,
                });
                state.flashes.push((key, now));
            }
        }
        // Only backspace repeats.
        for held in state
            .held
            .iter_mut()
            .filter(|held| held.key == KeyAction::Backspace)
        {
            let due = repeats_due(now - held.since);
            actions.extend((held.repeats..due).map(|_| KeyAction::Backspace));
            held.repeats = held.repeats.max(due);
        }
        now
    });
    state.flashes.retain(|&(_, at)| now - at < FLASH_SECONDS);
    if state
        .held
        .iter()
        .any(|held| held.key == KeyAction::Backspace)
    {
        ui.ctx()
            .request_repaint_after_secs(REPEAT_INTERVAL as f32 / 2.0);
    } else if !state.flashes.is_empty() {
        ui.ctx().request_repaint_after_secs(FLASH_SECONDS as f32);
    }

    if ui.is_rect_visible(rect) {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0, color::SURFACE_ALT);
        for &(key_rect, key) in &keys {
            let down = state.held.iter().any(|held| held.key == key)
                || state.flashes.iter().any(|&(k, _)| k == key);
            let function_key = !matches!(key, KeyAction::Char(c) if c != ' ');
            let fill = match (function_key, down) {
                (false, false) => color::SURFACE,
                (false, true) => color::LINE,
                (true, false) => color::KEY_ALT,
                (true, true) => color::LINE_STRONG,
            };
            painter.rect(
                key_rect,
                theme::RADIUS,
                fill,
                Stroke::new(1.0, color::LINE),
                StrokeKind::Inside,
            );
            let center = key_rect.center();
            let label = |text: &str, x: f32| {
                painter.text(
                    Pos2::new(x, center.y),
                    Align2::CENTER_CENTER,
                    text,
                    theme::semibold(theme::CHROME_FONT),
                    color::INK_900,
                );
            };
            match key {
                KeyAction::Char(' ') => label(strings::KB_SPACE, center.x),
                KeyAction::Char(c) => {
                    painter.text(
                        center,
                        Align2::CENTER_CENTER,
                        c,
                        theme::semibold(theme::KEY_FONT),
                        color::INK_900,
                    );
                }
                KeyAction::Backspace => {
                    icons::paint(&painter, Icon::Backspace, center, 30.0, color::INK_900)
                }
                KeyAction::Clear => label(strings::KB_CLEAR, center.x),
                KeyAction::Hide => {
                    // Label and chevron centred as one group, so they do not collide on a narrow key.
                    let text = painter.layout_no_wrap(
                        strings::KB_HIDE.to_owned(),
                        theme::semibold(theme::CHROME_FONT),
                        color::INK_900,
                    );
                    let left = center.x - (text.size().x + 4.0 + 18.0) / 2.0;
                    icons::paint(
                        &painter,
                        Icon::ChevronDown,
                        Pos2::new(left + text.size().x + 4.0 + 9.0, center.y + 1.0),
                        18.0,
                        color::INK_900,
                    );
                    painter.galley(
                        Pos2::new(left, center.y - text.size().y / 2.0),
                        text,
                        color::INK_900,
                    );
                }
            }
        }
    }
    actions
}

/// Text typed on a hardware keyboard this frame, as the same actions the on-screen keys give.
pub fn hardware_keys(ui: &Ui) -> Vec<KeyAction> {
    ui.input(|input| {
        let mut actions = Vec::new();
        for event in &input.events {
            match event {
                Event::Text(text) => actions.extend(text.chars().map(KeyAction::Char)),
                Event::Key {
                    key: Key::Backspace,
                    pressed: true,
                    ..
                } => actions.push(KeyAction::Backspace),
                _ => {}
            }
        }
        actions
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_sizes_match_the_spec_table() {
        let key = |w: f32, h: f32, wanted: KeyAction| {
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(w, h));
            key_rects(rect, KeyLayout::Search)
                .into_iter()
                .find(|&(_, k)| k == wanted)
                .unwrap()
                .0
        };
        // Portrait 800×1280: keys about 59×60. Landscape 1280×720: 50 high.
        let q = key(800.0, 340.0, KeyAction::Char('Q'));
        assert!(
            (q.width() - 59.0).abs() < 1.5 && (q.height() - 60.0).abs() < 1.0,
            "{q:?}"
        );
        assert!((key(819.0, 288.0, KeyAction::Char('Q')).height() - 50.0).abs() < 1.0);
        // Wider than 900: keys stay centred.
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 320.0));
        let keys = key_rects(rect, KeyLayout::Search);
        let left = keys
            .iter()
            .map(|(r, _)| r.left())
            .fold(f32::INFINITY, f32::min);
        let right = keys.iter().map(|(r, _)| r.right()).fold(0.0, f32::max);
        assert!(
            (left - (150.0 + PADDING)).abs() < 0.01 && (right - (1050.0 - PADDING)).abs() < 0.01,
            "{left} {right}"
        );
    }

    #[test]
    fn layouts_have_the_specified_keys() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 340.0));
        let labels = |layout| -> String {
            key_rects(rect, layout)
                .iter()
                .filter_map(|&(_, k)| {
                    if let KeyAction::Char(c) = k {
                        Some(c)
                    } else {
                        None
                    }
                })
                .collect()
        };
        // No Š or Ž; the dash ends the bottom letter row, as on an Estonian keyboard.
        assert_eq!(
            labels(KeyLayout::Search),
            "1234567890QWERTYUIOPÜÕASDFGHJKLÖÄZXCVBNM- "
        );
        assert_eq!(
            labels(KeyLayout::Setup),
            "1234567890QWERTYUIOPÜÕASDFGHJKLÖÄZXCVBNM-./:"
        );
        assert_eq!(
            labels(KeyLayout::SearchWide),
            "QWERTYUIOPÜÕ123ASDFGHJKLÖÄ456ZXCVBNM-789 0"
        );
        assert_eq!(labels(KeyLayout::Numpad), "123456789,0");
        // Every key is a comfortable target.
        for (key_rect, key) in key_rects(rect, KeyLayout::Search) {
            assert!(
                key_rect.width() >= 48.0 && key_rect.height() >= 48.0,
                "{key:?} {key_rect:?}"
            );
        }
        let pad = Rect::from_min_size(Pos2::ZERO, numpad_size(420.0));
        for (key_rect, _) in key_rects(pad, KeyLayout::Numpad) {
            assert!(
                key_rect.width() >= 120.0 && key_rect.height() >= 56.0,
                "{key_rect:?}"
            );
        }
    }

    #[test]
    fn rows_are_staggered_as_on_a_keyboard() {
        for (layout, w, h) in [
            (KeyLayout::Search, 800.0, 340.0),
            (KeyLayout::SearchWide, 1280.0, 232.0),
        ] {
            let keys = key_rects(Rect::from_min_size(Pos2::ZERO, vec2(w, h)), layout);
            let x = |c: char| {
                let (rect, _) = keys.iter().find(|(_, k)| *k == KeyAction::Char(c)).unwrap();
                rect.center().x
            };
            // A sits under Q–W, Z under A–S … M under J–K.
            for (below, left, right) in [('A', 'Q', 'W'), ('Z', 'A', 'S'), ('M', 'J', 'K')] {
                assert!(
                    x(left) < x(below) && x(below) < x(right),
                    "{layout:?} {below}"
                );
            }
            assert!(x('-') > x('M'));
        }
    }

    #[test]
    fn landscape_has_a_number_pad_instead_of_the_digit_row() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 232.0));
        let keys = key_rects(rect, KeyLayout::SearchWide);
        let find = |wanted: KeyAction| -> Vec<Rect> {
            let found = keys.iter().filter(|(_, k)| *k == wanted);
            found.map(|(r, _)| *r).collect()
        };
        let letters_end = find(KeyAction::Char('Õ'))[0].right();
        // 1 2 3 over 4 5 6 over 7 8 9 over 0, right of every letter.
        for (row, digits) in ["123", "456", "789", "0"].iter().enumerate() {
            for digit in digits.chars() {
                let key = find(KeyAction::Char(digit))[0];
                assert!(key.left() > letters_end, "{digit}");
                assert!(
                    (key.top() - find(KeyAction::Char('1'))[0].top() - row as f32 * 55.5).abs()
                        < 1.0
                );
            }
        }
        // Backspace both beside the letters and on the pad.
        assert_eq!(find(KeyAction::Backspace).len(), 2);
        // The whole width is used, and every key is a comfortable target.
        let left = keys
            .iter()
            .map(|(r, _)| r.left())
            .fold(f32::INFINITY, f32::min);
        let right = keys.iter().map(|(r, _)| r.right()).fold(0.0, f32::max);
        assert!((left - PADDING).abs() < 0.01 && (right - (1280.0 - PADDING)).abs() < 0.01);
        for (key_rect, key) in &keys {
            assert!(
                key_rect.width() >= 48.0 && key_rect.height() >= 48.0,
                "{key:?} {key_rect:?}"
            );
        }
    }

    #[test]
    fn backspace_repeat_timing() {
        assert_eq!(repeats_due(0.39), 0);
        assert_eq!(repeats_due(0.40), 1);
        assert_eq!(repeats_due(0.48), 2);
        assert_eq!(repeats_due(1.11), 11);
    }

    #[test]
    fn stale_query_is_replaced_by_the_next_letter() {
        let mut query = Query {
            text: "TAMM".into(),
            stale: true,
        };
        query.apply(KeyAction::Hide);
        assert!(query.stale);
        query.apply(KeyAction::Char('K'));
        assert_eq!(
            query,
            Query {
                text: "K".into(),
                stale: false
            }
        );

        let mut query = Query {
            text: "TAMM".into(),
            stale: true,
        };
        query.apply(KeyAction::Backspace);
        assert_eq!(query.text, "");

        let mut query = Query {
            text: "TAMM".into(),
            stale: false,
        };
        query.apply(KeyAction::Backspace);
        assert_eq!(query.text, "TAM");
        query.apply(KeyAction::Clear);
        assert_eq!(query.text, "");
    }
}
