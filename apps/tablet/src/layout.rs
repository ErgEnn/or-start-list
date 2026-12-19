//! Where things go for a given window (docs/rewrite/research/06-ux.md §2.0).
//! Pure maths: no widgets, no state.

use egui::{Rect, Vec2, pos2, vec2};

pub const CHIPS_ROW: f32 = 56.0;
pub const RECENTS_HEADER: f32 = 40.0;
pub const RECENTS_ROW: f32 = 44.0;
/// Rows of recents shown under the list in portrait while expanded.
pub const RECENTS_ROWS_PORTRAIT: f32 = 4.0;
/// Pinned footer of the registration panel (Loobu / Salvesta).
pub const PANEL_FOOTER: f32 = 80.0;
pub const QUICK_JUMP_CELL: Vec2 = vec2(56.0, 48.0);
pub const KEYBOARD_MAX_WIDTH: f32 = 900.0;

/// Two columns (list left, recents/panel right) or one.
pub fn is_landscape(size: Vec2) -> bool {
    size.x >= 1.2 * size.y && size.x >= 1000.0
}

/// Height of a list row at text scale `s`.
pub fn row_height(s: f32) -> f32 {
    ((1.6 * 16.0 * s).round() + 18.0).max(48.0)
}

pub fn keyboard_height(window_height: f32) -> f32 {
    (0.40 * window_height).clamp(276.0, 340.0).round()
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
    pub query_empty: bool,
    /// Portrait only: the user's choice for the recents strip while the keyboard is hidden.
    pub recents_expanded: bool,
    /// Portrait only: the registration panel is open and its content is this tall.
    /// The sheet then takes the place of keyboard and recents.
    pub sheet_height: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Regions {
    pub landscape: bool,
    /// Browse mode: query empty and keyboard hidden. Otherwise search mode,
    /// where chips and quick-jump give their space to the list.
    pub browse: bool,
    pub header: Rect,
    pub search: Rect,
    pub chips: Option<Rect>,
    /// Rows plus, in browse mode, the quick-jump strip (see [`split_quick_jump`]).
    pub list: Rect,
    /// Full width of its column; the keys are centred in it, at most 900 wide.
    pub keyboard: Option<Rect>,
    /// Recents or the registration panel: the right column in landscape,
    /// the strip or sheet under the list in portrait.
    pub dock: Rect,
}

impl Regions {
    /// Whole rows visible in the list at text scale `s`.
    pub fn visible_rows(&self, s: f32) -> usize {
        (self.list.height() / row_height(s)).floor() as usize
    }
}

pub fn regions(input: &LayoutInput) -> Regions {
    let size = input.screen.size();
    let landscape = is_landscape(size);
    let browse = input.query_empty && !input.keyboard_open;
    let (header_h, search_h) = if size.y < 760.0 {
        (48.0, 56.0)
    } else {
        (56.0, 64.0)
    };

    let mut rest = input.screen;
    let header = take_top(&mut rest, header_h);
    let mut dock = Rect::NOTHING;
    if landscape {
        let width = (0.36 * size.x).clamp(400.0, 520.0).round();
        dock = Rect::from_min_max(pos2(rest.right() - width, rest.top()), rest.max);
        rest.max.x = dock.left();
    }
    let search = take_top(&mut rest, search_h);
    let chips = browse.then(|| take_top(&mut rest, CHIPS_ROW));

    let mut keyboard = None;
    if landscape {
        if input.keyboard_open {
            keyboard = Some(take_bottom(&mut rest, keyboard_height(size.y)));
        }
    } else if let Some(sheet) = input.sheet_height {
        dock = take_bottom(&mut rest, sheet.min(size.y - 300.0));
    } else {
        if input.keyboard_open {
            keyboard = Some(take_bottom(&mut rest, keyboard_height(size.y)));
        }
        let expanded = input.recents_expanded && !input.keyboard_open;
        let recents = if expanded {
            RECENTS_HEADER + RECENTS_ROWS_PORTRAIT * RECENTS_ROW
        } else {
            RECENTS_ROW
        };
        dock = take_bottom(&mut rest, recents);
    }

    Regions {
        landscape,
        browse,
        header,
        search,
        chips,
        list: rest,
        keyboard,
        dock,
    }
}

/// Columns of letter cells so that every cell is at least 48 high.
pub fn jump_columns(cells: usize, list_height: f32) -> usize {
    ((cells as f32 * QUICK_JUMP_CELL.y) / list_height.max(QUICK_JUMP_CELL.y))
        .ceil()
        .max(1.0) as usize
}

/// Splits the list region into the rows and the quick-jump strip at its right edge.
pub fn split_quick_jump(list: Rect, cells: usize) -> (Rect, Rect) {
    let width = if cells == 0 {
        0.0
    } else {
        jump_columns(cells, list.height()) as f32 * QUICK_JUMP_CELL.x
    };
    let x = (list.right() - width).max(list.left());
    (
        Rect::from_min_max(list.min, pos2(x, list.bottom())),
        Rect::from_min_max(pos2(x, list.top()), list.max),
    )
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

    fn input(w: f32, h: f32, keyboard_open: bool) -> LayoutInput {
        LayoutInput {
            screen: Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h)),
            keyboard_open,
            query_empty: true,
            recents_expanded: true,
            sheet_height: None,
        }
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
        assert!(r.landscape && r.browse);
        assert_eq!(
            r.header,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1280.0, 56.0))
        );
        assert_eq!(
            r.dock,
            Rect::from_min_max(pos2(819.0, 56.0), pos2(1280.0, 800.0))
        );
        assert_eq!(
            r.search,
            Rect::from_min_max(pos2(0.0, 56.0), pos2(819.0, 120.0))
        );
        assert_eq!(r.chips.unwrap().height(), 56.0);
        assert_eq!(
            r.list,
            Rect::from_min_max(pos2(0.0, 176.0), pos2(819.0, 800.0))
        );
        assert_eq!(r.keyboard, None);
    }

    #[test]
    fn landscape_keyboard_shown_sits_under_the_list_only() {
        let r = regions(&input(1280.0, 800.0, true));
        assert!(!r.browse);
        assert_eq!(r.chips, None);
        assert_eq!(r.list.height(), 360.0);
        let keyboard = r.keyboard.unwrap();
        assert_eq!(
            keyboard,
            Rect::from_min_max(pos2(0.0, 480.0), pos2(819.0, 800.0))
        );
        // The right column is never covered.
        assert_eq!(r.dock.height(), 744.0);
        assert!(keyboard.right() <= r.dock.left());
    }

    #[test]
    fn portrait_keyboard_hidden_and_shown() {
        let r = regions(&input(800.0, 1280.0, false));
        assert!(!r.landscape);
        assert_eq!(
            r.list,
            Rect::from_min_max(pos2(0.0, 176.0), pos2(800.0, 1064.0))
        );
        assert_eq!(r.dock.height(), 216.0);

        let r = regions(&input(800.0, 1280.0, true));
        assert_eq!(r.list.height(), 776.0);
        assert_eq!(r.dock.height(), 44.0, "recents collapse to one line");
        assert_eq!(r.keyboard.unwrap().height(), 340.0);
        assert_eq!(r.keyboard.unwrap().bottom(), 1280.0);
    }

    #[test]
    fn visible_rows_table() {
        // (s, portrait hidden, portrait keyboard, landscape hidden, landscape keyboard)
        let table = [
            (1.0, 18, 16, 13, 7),
            (1.25, 17, 15, 12, 7),
            (1.5, 15, 13, 11, 6),
            (2.0, 12, 11, 9, 5),
            (2.5, 10, 9, 7, 4),
        ];
        for (s, ph, pk, lh, lk) in table {
            assert_eq!(
                regions(&input(800.0, 1280.0, false)).visible_rows(s),
                ph,
                "s = {s}"
            );
            assert_eq!(
                regions(&input(800.0, 1280.0, true)).visible_rows(s),
                pk,
                "s = {s}"
            );
            assert_eq!(
                regions(&input(1280.0, 800.0, false)).visible_rows(s),
                lh,
                "s = {s}"
            );
            assert_eq!(
                regions(&input(1280.0, 800.0, true)).visible_rows(s),
                lk,
                "s = {s}"
            );
        }
    }

    #[test]
    fn short_window_uses_compact_chrome() {
        let r = regions(&input(1280.0, 720.0, true));
        assert_eq!(r.header.height(), 48.0);
        assert_eq!(r.search.height(), 56.0);
        assert_eq!(r.keyboard.unwrap().height(), 288.0);
        assert_eq!(r.visible_rows(1.5), 5);
    }

    #[test]
    fn right_column_width_is_clamped() {
        let width = |w: f32, h: f32| regions(&input(w, h, false)).dock.width();
        assert_eq!(width(1280.0, 800.0), 461.0);
        assert_eq!(width(1024.0, 768.0), 400.0);
        assert_eq!(width(1920.0, 1080.0), 520.0);
    }

    #[test]
    fn search_mode_without_keyboard_still_hides_chips() {
        let mut i = input(1280.0, 800.0, false);
        i.query_empty = false;
        let r = regions(&i);
        assert!(!r.browse);
        assert_eq!(r.chips, None);
        assert_eq!(r.list.height(), 680.0);
    }

    #[test]
    fn portrait_sheet_replaces_keyboard_and_recents() {
        let mut i = input(800.0, 1280.0, true);
        i.sheet_height = Some(620.0);
        let r = regions(&i);
        assert_eq!(r.keyboard, None);
        assert_eq!(r.dock.height(), 620.0);
        i.sheet_height = Some(5000.0);
        assert_eq!(regions(&i).dock.height(), 980.0, "at most H − 300");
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
                    r.chips,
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

    #[test]
    fn quick_jump_columns() {
        // 22 letters: two columns in landscape and in portrait with recents expanded.
        assert_eq!(jump_columns(22, 624.0), 2);
        assert_eq!(jump_columns(22, 888.0), 2);
        assert_eq!(jump_columns(22, 1100.0), 1);
        assert_eq!(jump_columns(8, 624.0), 1);

        let list = Rect::from_min_max(pos2(0.0, 176.0), pos2(800.0, 1064.0));
        let (rows, jump) = split_quick_jump(list, 22);
        assert_eq!(rows.width(), 688.0);
        assert_eq!(jump.width(), 112.0);
        assert_eq!(split_quick_jump(list, 0).0, list);
    }
}
