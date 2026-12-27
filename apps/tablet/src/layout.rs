//! Where things go for a given window (docs/rewrite/research/06-ux.md §2.0).
//! Pure maths: no widgets, no state.

use egui::{Rect, Vec2, pos2};

pub const CHIPS_ROW: f32 = 56.0;
pub const RECENTS_HEADER: f32 = 40.0;
pub const RECENTS_ROW: f32 = 44.0;
/// The recents strip lists this many registrations: one column in portrait, two in landscape.
pub const RECENTS_SHOWN: usize = 4;
/// Pinned footer of the registration panel (Loobu / Salvesta).
pub const PANEL_FOOTER: f32 = 80.0;
/// The column titles above the list.
pub const TABLE_HEADER: f32 = 40.0;
/// The "open today's event" banner above the table, when it shows.
pub const BANNER: f32 = 64.0;
pub const KEYBOARD_MAX_WIDTH: f32 = 900.0;
const KEYBOARD_MIN_HEIGHT: f32 = 276.0;

/// Wide enough for two columns on the registration screen and two columns of recents.
pub fn is_landscape(size: Vec2) -> bool {
    size.x >= 1.2 * size.y && size.x >= 1000.0
}

/// Height of a list row at text scale `s`.
pub fn row_height(s: f32) -> f32 {
    ((1.6 * 16.0 * s).round() + 18.0).max(48.0)
}

pub fn keyboard_height(window_height: f32) -> f32 {
    (0.40 * window_height)
        .clamp(KEYBOARD_MIN_HEIGHT, 340.0)
        .round()
}

/// The setup screen's keyboard: across the bottom of the window.
pub fn setup_keyboard(screen: Rect) -> Rect {
    let top = (screen.bottom() - keyboard_height(screen.height())).max(screen.top());
    Rect::from_min_max(pos2(screen.left(), top), screen.max)
}

#[derive(Clone, Copy, Debug)]
pub struct LayoutInput {
    pub screen: Rect,
    pub keyboard_open: bool,
    /// The user's choice for the recents strip while the keyboard is hidden.
    pub recents_expanded: bool,
    /// [`row_height`] at the text scale in use: under the keyboard the list
    /// ends on a whole row.
    pub row_height: f32,
    /// Height of the banner above the table: [`BANNER`] or nothing.
    pub banner: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Regions {
    pub landscape: bool,
    pub header: Rect,
    pub search: Rect,
    /// The group filters: also there while searching, which they narrow.
    pub chips: Rect,
    pub banner: Rect,
    pub table_header: Rect,
    pub list: Rect,
    /// Full width; the keys are centred in it, at most 900 wide.
    pub keyboard: Option<Rect>,
    /// The recents strip under the list. One line while the keyboard is open;
    /// nothing at all in landscape, where the list needs the height. With
    /// the keyboard hidden it also takes the part of a row the list has left.
    pub dock: Rect,
    /// The strip shows its four lines, not one.
    pub recents_expanded: bool,
}

impl Regions {
    /// Height of one line of the expanded strip: [`RECENTS_ROW`], or more
    /// when the strip took the list's spare part of a row.
    pub fn recents_row(&self) -> f32 {
        let rows = RECENTS_SHOWN.div_ceil(recents_columns(self.landscape));
        ((self.dock.height() - RECENTS_HEADER) / rows as f32).floor()
    }

    /// Whole rows visible in the list at text scale `s`.
    pub fn visible_rows(&self, s: f32) -> usize {
        (self.list.height() / row_height(s)).floor() as usize
    }
}

/// Columns of the expanded recents strip.
pub fn recents_columns(landscape: bool) -> usize {
    if landscape { 2 } else { 1 }
}

pub fn regions(input: &LayoutInput) -> Regions {
    let size = input.screen.size();
    let landscape = is_landscape(size);
    let (header_h, search_h) = if size.y < 760.0 {
        (48.0, 64.0)
    } else {
        (56.0, 80.0)
    };

    let mut rest = input.screen;
    let header = take_top(&mut rest, header_h);
    let search = take_top(&mut rest, search_h);
    let chips = take_top(&mut rest, CHIPS_ROW);
    let banner = take_top(&mut rest, input.banner);
    let table_header = take_top(&mut rest, TABLE_HEADER);

    let recents_expanded = !input.keyboard_open && input.recents_expanded;
    let mut recents = if recents_expanded {
        let rows = RECENTS_SHOWN.div_ceil(recents_columns(landscape));
        RECENTS_HEADER + rows as f32 * RECENTS_ROW
    } else if input.keyboard_open && landscape {
        0.0
    } else {
        RECENTS_ROW
    };
    let row = input.row_height.max(1.0);
    // The list ends on a whole row: without the keyboard, the strip takes
    // what is left of one.
    let list = rest.height() - recents;
    if !input.keyboard_open && list >= row {
        recents += list.rem_euclid(row);
    }
    let keyboard = input.keyboard_open.then(|| {
        // The keyboard gives or takes part of a row, so that the list ends on
        // a whole one instead of a row cut in half at the keys.
        // Landscape has four rows of keys, not five.
        let rows = if landscape { 0.8 } else { 1.0 };
        let mut height = (rows * keyboard_height(size.y)).round();
        let list = rest.height() - recents - height;
        let cut = list.rem_euclid(row);
        if list > 0.0 && cut > 0.0 {
            if height - (row - cut) >= rows * KEYBOARD_MIN_HEIGHT {
                height -= row - cut;
            } else {
                height += cut;
            }
        }
        take_bottom(&mut rest, height)
    });
    let dock = take_bottom(&mut rest, recents);

    Regions {
        landscape,
        header,
        search,
        chips,
        banner,
        table_header,
        list: rest,
        keyboard,
        dock,
        recents_expanded,
    }
}

// A window can be dragged smaller than the chrome: slices are clamped so no rect turns inside out.
fn take_top(rest: &mut Rect, height: f32) -> Rect {
    let y = (rest.top() + height.max(0.0)).min(rest.bottom());
    let taken = Rect::from_min_max(rest.min, pos2(rest.right(), y));
    rest.min.y = y;
    taken
}

fn take_bottom(rest: &mut Rect, height: f32) -> Rect {
    let y = (rest.bottom() - height.max(0.0)).max(rest.top());
    let taken = Rect::from_min_max(pos2(rest.left(), y), rest.max);
    rest.max.y = y;
    taken
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    fn input_at(w: f32, h: f32, keyboard_open: bool, s: f32) -> LayoutInput {
        LayoutInput {
            screen: Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)),
            keyboard_open,
            recents_expanded: true,
            row_height: row_height(s),
            banner: 0.0,
        }
    }

    fn input(w: f32, h: f32, keyboard_open: bool) -> LayoutInput {
        input_at(w, h, keyboard_open, 1.5)
    }

    #[test]
    fn orientation_rule() {
        assert!(is_landscape(vec2(1280.0, 800.0)));
        assert!(is_landscape(vec2(1280.0, 720.0)));
        assert!(!is_landscape(vec2(800.0, 1280.0)));
        // 1920×1200 at 200 % scaling: wide enough in shape, too narrow for two columns.
        assert!(!is_landscape(vec2(960.0, 600.0)));
        assert!(!is_landscape(vec2(1100.0, 1000.0)));
    }

    #[test]
    fn row_height_table() {
        for (s, expected) in [
            (1.0, 48.0),
            (1.25, 50.0),
            (1.5, 56.0),
            (2.0, 69.0),
            (2.5, 82.0),
        ] {
            assert_eq!(row_height(s), expected, "s = {s}");
        }
    }

    #[test]
    fn landscape_keyboard_hidden() {
        let r = regions(&input(1280.0, 800.0, false));
        assert!(r.landscape);
        assert_eq!(
            r.header,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1280.0, 56.0))
        );
        // Everything is as wide as the window: no side column.
        assert_eq!(
            r.search,
            Rect::from_min_max(pos2(0.0, 56.0), pos2(1280.0, 136.0))
        );
        assert_eq!(r.chips.height(), 56.0);
        assert_eq!(r.table_header.height(), 40.0);
        assert_eq!(
            r.list,
            Rect::from_min_max(pos2(0.0, 232.0), pos2(1280.0, 624.0))
        );
        // Four recents in two columns under a header, and the 48 px that
        // were not a whole row of the list.
        assert_eq!(
            r.dock,
            Rect::from_min_max(pos2(0.0, 624.0), pos2(1280.0, 800.0))
        );
        assert_eq!(r.recents_row(), 68.0);
        assert_eq!(r.keyboard, None);
    }

    #[test]
    fn landscape_keyboard_takes_the_full_width_and_the_recents_give_way() {
        let r = regions(&input(1280.0, 800.0, true));
        assert_eq!(r.chips.height(), 56.0, "the filters stay");
        assert_eq!(r.dock.height(), 0.0);
        assert_eq!(
            r.keyboard.unwrap(),
            Rect::from_min_max(pos2(0.0, 568.0), pos2(1280.0, 800.0))
        );
        assert_eq!(r.list.height(), 6.0 * 56.0);
    }

    #[test]
    fn portrait_keyboard_hidden_and_shown() {
        let r = regions(&input(800.0, 1280.0, false));
        assert!(!r.landscape);
        assert_eq!(
            r.list,
            Rect::from_min_max(pos2(0.0, 232.0), pos2(800.0, 1016.0))
        );
        assert_eq!(r.dock.height(), 264.0);

        let r = regions(&input(800.0, 1280.0, true));
        assert_eq!(r.list.height(), 12.0 * 56.0);
        assert_eq!(r.dock.height(), 44.0, "recents collapse to one line");
        assert_eq!(r.keyboard.unwrap().height(), 332.0);
        assert_eq!(r.keyboard.unwrap().bottom(), 1280.0);
    }

    #[test]
    fn the_list_ends_on_a_whole_row_at_the_keyboard() {
        for (w, h) in [(1280.0, 800.0), (800.0, 1280.0), (1280.0, 720.0)] {
            for s in [1.0, 1.25, 1.5, 2.0, 2.5] {
                let r = regions(&input_at(w, h, true, s));
                let rows = r.list.height() / row_height(s);
                assert_eq!(rows.fract(), 0.0, "{w}×{h} s = {s}: {rows} rows");
                assert!(rows >= 2.0, "{w}×{h} s = {s}: {rows} rows");
                let keyboard = r.keyboard.unwrap().height();
                let least = if r.landscape { 0.8 } else { 1.0 } * KEYBOARD_MIN_HEIGHT;
                assert!(
                    (least..=340.0 + row_height(s)).contains(&keyboard),
                    "{w}×{h} s = {s}: keyboard {keyboard}"
                );
            }
        }
    }

    #[test]
    fn the_list_ends_on_a_whole_row_at_the_strip_and_under_the_banner() {
        for (w, h) in [(1280.0, 800.0), (800.0, 1280.0), (1280.0, 720.0)] {
            for s in [1.0, 1.25, 1.5, 2.0, 2.5] {
                for (keyboard_open, expanded, banner) in [
                    (false, true, 0.0),
                    (false, false, 0.0),
                    (false, true, BANNER),
                    (false, false, BANNER),
                    (true, true, BANNER),
                ] {
                    let mut i = input_at(w, h, keyboard_open, s);
                    (i.recents_expanded, i.banner) = (expanded, banner);
                    let r = regions(&i);
                    let rows = r.list.height() / row_height(s);
                    let case = format!("{w}×{h} s = {s} {keyboard_open} {expanded} {banner}");
                    assert_eq!(rows.fract(), 0.0, "{case}: {rows} rows");
                    assert!(rows >= 1.0, "{case}: {rows} rows");
                    assert_eq!(r.banner.height(), banner, "{case}");
                    assert_eq!(r.table_header.top(), r.banner.bottom(), "{case}");
                    if r.recents_expanded {
                        assert!(r.recents_row() >= RECENTS_ROW, "{case}");
                    }
                }
            }
        }
    }

    #[test]
    fn short_window_uses_compact_chrome() {
        let r = regions(&input(1280.0, 720.0, true));
        assert_eq!(r.header.height(), 48.0);
        assert_eq!(r.search.height(), 64.0);
    }

    #[test]
    fn a_collapsed_strip_is_one_line_in_both_orientations() {
        for (w, h) in [(1280.0, 800.0), (800.0, 1280.0)] {
            let mut i = input(w, h, false);
            i.recents_expanded = false;
            let dock = regions(&i).dock.height();
            assert!((RECENTS_ROW..RECENTS_ROW + 56.0).contains(&dock), "{dock}");
        }
    }

    #[test]
    fn regions_tile_the_screen() {
        for (w, h) in [
            (1280.0, 800.0),
            (800.0, 1280.0),
            (1280.0, 720.0),
            (960.0, 600.0),
            (1920.0, 1080.0),
        ] {
            for keyboard_open in [false, true] {
                let r = regions(&input(w, h, keyboard_open));
                let parts = [
                    Some(r.header),
                    Some(r.search),
                    Some(r.chips),
                    Some(r.banner),
                    Some(r.table_header),
                    Some(r.list),
                    r.keyboard,
                    Some(r.dock),
                ];
                let area: f32 = parts.iter().flatten().map(Rect::area).sum();
                assert_eq!(area, w * h, "{w}×{h} keyboard {keyboard_open}");
            }
        }
    }

    #[test]
    fn tiny_window_does_not_invert_rects() {
        let r = regions(&input(300.0, 200.0, true));
        for rect in [r.header, r.search, r.list, r.dock, r.keyboard.unwrap()] {
            assert!(rect.width() >= 0.0 && rect.height() >= 0.0);
        }
    }
}
