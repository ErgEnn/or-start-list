//! Everything in the kit on screen with fake Estonian data: a mock of the main
//! screen, a widget catalogue and an info page. Used by `main.rs` and the
//! screenshot tests; none of it touches real data.

use egui::scroll_area::{ScrollBarVisibility, ScrollSource};
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Align2, Color32, Layout, Rect, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2};
use or_core::text::{collation_key, fold, jump_prefix};
use serde_json::{Value, json};

use crate::icons::{self, Icon};
use crate::keyboard::{self, KeyAction, KeyLayout, KeyboardState, Query};
use crate::layout::{self, LayoutInput, PANEL_FOOTER, RECENTS_HEADER, RECENTS_ROW};
use crate::richtext::rich_text;
use crate::strings;
use crate::theme::{
    self, CHROME_FONT, CHROME_SCALE, GAP, PAD, SECTION_GAP, color, regular, semibold,
};
use crate::widgets::{
    self, ButtonKind, CourseOption, Header, HeaderAction, JumpAction, Marks, RowData, RowState,
    SearchAction, SiState, SyncState, region,
};

const SEARCH_LIMIT: usize = 50;

const STEMS: [&str; 38] = [
    "Tamme", "Kase", "Kuuse", "Männi", "Lepa", "Saare", "Mäe", "Järve", "Jõe", "Kivi", "Liiva",
    "Põllu", "Metsa", "Oja", "Raua", "Kulla", "Sepa", "Rebase", "Karu", "Hundi", "Ilvese", "Kotka",
    "Luige", "Õuna", "Ääre", "Üla", "Nurme", "Aru", "Varese", "Pärna", "Vahtra", "Haava", "Toome",
    "Paju", "Roo", "Laane", "Uue", "Vana",
];
const SUFFIXES: [&str; 25] = [
    "mägi", "saar", "mets", "oja", "pere", "põld", "salu", "maa", "väli", "kivi", "talu", "soo",
    "nurm", "org", "rand", "laid", "mäe", "küla", "vee", "puu", "aed", "pea", "kond", "sild",
    "tee",
];
const PLAIN: [&str; 50] = [
    "Tamm", "Saar", "Sepp", "Mägi", "Kask", "Kukk", "Rebane", "Ilves", "Pärn", "Koppel", "Kuusk",
    "Karu", "Lepik", "Oja", "Kallas", "Mets", "Luik", "Õunapuu", "Ööbik", "Ülesoo", "Šmidt",
    "Šults", "Žukov", "Želnin", "Aas", "Aavik", "Allik", "Eller", "Hein", "Jakobson", "Jõgi",
    "Kangur", "Kivi", "Kruus", "Laas", "Lill", "Nõmm", "Ots", "Paju", "Peterson", "Põder", "Raud",
    "Rand", "Sild", "Teder", "Toom", "Uibo", "Vaher", "Vares", "Väli",
];
const FIRST_NAMES: [&str; 50] = [
    "Aino", "Andres", "Anna", "Ants", "Eha", "Eino", "Elo", "Enn", "Epp", "Erki", "Heli",
    "Hendrik", "Ilmar", "Indrek", "Jaan", "Jüri", "Kadri", "Kaia", "Kalev", "Karl", "Katrin",
    "Kristjan", "Külli", "Laura", "Lauri", "Leida", "Liisa", "Maarja", "Madis", "Mari", "Mart",
    "Mihkel", "Õie", "Ülle", "Peeter", "Piret", "Priit", "Rasmus", "Reet", "Riina", "Sander",
    "Siim", "Šarlote", "Tiina", "Tiit", "Toomas", "Triin", "Urmas", "Vello", "Žanna",
];
const CLUBS: [&str; 12] = [
    "OK Võru",
    "Tartu OK",
    "OK Ilves",
    "SK 100",
    "OK Põlva Kobras",
    "Orienteerumisklubi Kape",
    "TON",
    "OK West",
    "JOKA",
    "Rakvere OK",
    "OK Saue Tammed",
    "",
];
const GROUPS: [(&str, Color32); 6] = [
    ("TÜ", Color32::from_rgb(0x25, 0x63, 0xEB)),
    ("Kool 21", Color32::from_rgb(0xEA, 0x58, 0x0C)),
    ("Elva Gümnaasium", Color32::from_rgb(0x7C, 0x3A, 0xED)),
    ("Firma X", Color32::from_rgb(0x0D, 0x94, 0x88)),
    ("Kaitsevägi", Color32::from_rgb(0x4D, 0x7C, 0x0F)),
    ("Pensionärid", Color32::from_rgb(0xDB, 0x27, 0x77)),
];
const COURSES: [CourseOption<'static>; 6] = [
    CourseOption {
        name: "1",
        length: Some("2,1 km"),
        preferred: false,
        locked: false,
    },
    CourseOption {
        name: "2",
        length: Some("3,4 km"),
        preferred: false,
        locked: false,
    },
    CourseOption {
        name: "3",
        length: Some("4,8 km"),
        preferred: true,
        locked: false,
    },
    CourseOption {
        name: "4",
        length: Some("6,2 km"),
        preferred: false,
        locked: false,
    },
    CourseOption {
        name: "5",
        length: Some("8,9 km"),
        preferred: false,
        locked: false,
    },
    CourseOption {
        name: "?",
        length: None,
        preferred: false,
        locked: false,
    },
];
pub const PAYMENT_METHODS: [&str; 5] = [
    strings::PAYMENT_CASH,
    strings::PAYMENT_TRANSFER,
    strings::PAYMENT_DEBT,
    strings::PAYMENT_OTHER,
    strings::PAYMENT_STEBBY,
];
/// (time, name, course, cents), newest first.
const RECENTS: [(&str, &str, &str, i64); 7] = [
    ("14:32", "Tamm Mari", "3", 500),
    ("14:32", "Tamm Jüri", "3", 500),
    ("14:31", "Tamm Karl", "1", 300),
    ("14:31", "Tamm Liisa", "1", 300),
    ("14:20", "Kask Peeter", "2", 500),
    ("14:18", "Õunapuu Ülle", "4", 800),
    ("14:15", "Šmidt Žanna", "2", 500),
];

/// 50,000 made-up competitors in Estonian alphabetical order, generated from the index.
struct Directory {
    surnames: Vec<String>,
    folded_surnames: Vec<String>,
    first_names: Vec<&'static str>,
    folded_first_names: Vec<String>,
}

struct Person<'a> {
    eol: String,
    last_name: &'a str,
    first_name: &'a str,
    birth_year: String,
    club: &'static str,
    group: Option<usize>,
    registered: Option<&'static str>,
}

impl Directory {
    fn new() -> Self {
        let mut surnames: Vec<String> = PLAIN.iter().map(|s| (*s).to_owned()).collect();
        surnames.extend(
            STEMS
                .iter()
                .flat_map(|stem| SUFFIXES.iter().map(move |suffix| format!("{stem}{suffix}"))),
        );
        surnames.sort_by_cached_key(|name| collation_key(name));
        let mut first_names = FIRST_NAMES.to_vec();
        first_names.sort_by_cached_key(|name| collation_key(name));
        Self {
            folded_surnames: surnames.iter().map(|name| fold(name)).collect(),
            folded_first_names: first_names.iter().map(|name| fold(name)).collect(),
            surnames,
            first_names,
        }
    }

    fn len(&self) -> usize {
        self.surnames.len() * self.first_names.len()
    }

    fn eol(index: usize) -> usize {
        1_000 + index * 7_919 % 98_999
    }

    fn group(index: usize) -> Option<usize> {
        match index % 23 {
            2 | 3 => Some(0),
            9 => Some(1),
            14 => Some(index / 23 % GROUPS.len()),
            _ => None,
        }
    }

    fn person(&self, index: usize) -> Person<'_> {
        Person {
            eol: Self::eol(index).to_string(),
            last_name: &self.surnames[index / self.first_names.len()],
            first_name: self.first_names[index % self.first_names.len()],
            birth_year: (1941 + index * 37 % 74).to_string(),
            club: CLUBS[index * 13 % CLUBS.len()],
            group: Self::group(index),
            registered: (index % 17 == 1).then_some(["3", "1", "5"][index % 3]),
        }
    }

    /// Prefix search over the whole directory: at most one row more than the limit.
    fn search(&self, query: &str) -> Vec<usize> {
        let query = fold(query.trim());
        let digits = !query.is_empty() && query.bytes().all(|b| b.is_ascii_digit());
        let mut found = Vec::new();
        if query.is_empty() {
            return found;
        }
        for index in 0..self.len() {
            let per = self.first_names.len();
            let hit = if digits {
                Self::eol(index).to_string().starts_with(&query)
            } else {
                self.folded_surnames[index / per].starts_with(&query)
                    || self.folded_first_names[index % per].starts_with(&query)
            };
            if hit {
                found.push(index);
                if found.len() > SEARCH_LIMIT {
                    break;
                }
            }
        }
        found
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Mock of the main screen.
    Main,
    /// Every widget in its states.
    Widgets,
    /// An info page rendered from a Tiptap document.
    Info,
}

pub struct Gallery {
    pub page: Page,
    /// The text-size setting, 1.0–2.5.
    pub text_scale: f32,
    pub query: Query,
    pub keyboard_open: bool,
    /// Directory index of the competitor open in the registration panel.
    pub panel: Option<usize>,
    pub recents_expanded: bool,
    pub wrong_date: bool,
    /// 0 synced, 1 syncing, 2 offline, 3 error. Tapping the chip steps through them.
    pub sync: u8,
    pub toast: Option<String>,
    pub course: Option<usize>,
    pub competition_group: Option<usize>,
    pub payment: Option<usize>,
    /// Selected filter chip: 0 is `Kõik`, then the payment groups.
    pub filter: usize,

    directory: Directory,
    filtered: Vec<usize>,
    results: Vec<usize>,
    results_for: String,
    letters: Vec<String>,
    /// Second quick-jump level: the chosen letter.
    jump_letter: Option<usize>,
    jump_target: String,
    scroll_to_row: Option<usize>,
    sheet_height: f32,
    toast_since: Option<f64>,
    keyboard: KeyboardState,
    numpad: KeyboardState,
    setup_keyboard: KeyboardState,
    amount: String,
    setup_text: String,
    info_tab: usize,
    info_page: Value,
}

impl Default for Gallery {
    fn default() -> Self {
        let directory = Directory::new();
        let mut letters: Vec<String> = directory
            .surnames
            .iter()
            .filter_map(|name| jump_prefix(name, 1))
            .collect();
        letters.dedup();
        Self {
            page: Page::Main,
            text_scale: 1.5,
            query: Query::default(),
            keyboard_open: false,
            panel: None,
            recents_expanded: true,
            wrong_date: false,
            sync: 0,
            toast: None,
            course: Some(2),
            competition_group: Some(0),
            payment: Some(0),
            filter: 0,
            directory,
            filtered: Vec::new(),
            results: Vec::new(),
            results_for: String::new(),
            letters,
            jump_letter: None,
            jump_target: String::new(),
            scroll_to_row: None,
            sheet_height: 640.0,
            toast_since: None,
            keyboard: KeyboardState::default(),
            numpad: KeyboardState::default(),
            setup_keyboard: KeyboardState::default(),
            amount: "5,00".to_owned(),
            setup_text: "PORTAAL.NAIDE.EE".to_owned(),
            info_tab: 0,
            info_page: sample_info_page(),
        }
    }
}

impl Gallery {
    pub fn ui(&mut self, ui: &mut Ui) {
        ui.painter()
            .rect_filled(ui.max_rect(), 0, color::SURFACE_ALT);
        match self.page {
            Page::Main => self.main_screen(ui),
            Page::Widgets => self.widgets_page(ui),
            Page::Info => self.info_screen(ui),
        }
    }

    fn sync_state(&self) -> (SyncState<'static>, usize) {
        match self.sync % 4 {
            0 => (SyncState::Synced("14:32"), 0),
            1 => (SyncState::Syncing, 2),
            2 => (SyncState::Offline, 3),
            _ => (SyncState::Error, 3),
        }
    }

    // -----------------------------------------------------------------------
    // Main screen mock

    fn main_screen(&mut self, ui: &mut Ui) {
        let s = self.text_scale;
        let screen = ui.max_rect();
        let landscape = layout::is_landscape(screen.size());
        let regions = layout::regions(&LayoutInput {
            screen,
            keyboard_open: self.keyboard_open,
            query_empty: self.query.text.is_empty(),
            recents_expanded: self.recents_expanded,
            sheet_height: (!landscape && self.panel.is_some()).then_some(self.sheet_height),
        });

        for action in keyboard::hardware_keys(ui) {
            self.query.apply(action);
        }

        let (sync, pending) = self.sync_state();
        let title = if self.wrong_date {
            "Neljapäevak 11 · 12.12.2026"
        } else {
            "Neljapäevak 12 · 19.12.2026"
        };
        let header = Header {
            title,
            wrong_date: self.wrong_date,
            sync,
            pending,
            info: true,
        };
        match widgets::header(ui, regions.header, &header) {
            Some(HeaderAction::Settings) => self.page = Page::Widgets,
            Some(HeaderAction::Info) => self.page = Page::Info,
            Some(HeaderAction::Sync) => self.sync = (self.sync + 1) % 4,
            Some(HeaderAction::Event) => self.wrong_date = !self.wrong_date,
            None => {}
        }

        self.search_row(ui, regions.search);
        if let Some(chips) = regions.chips {
            self.chips_row(ui, chips);
        }
        self.list(ui, &regions, s);

        if let Some(rect) = regions.keyboard {
            for action in keyboard::keyboard(ui, rect, KeyLayout::Search, &mut self.keyboard) {
                if action == KeyAction::Hide {
                    self.keyboard_open = false;
                }
                self.query.apply(action);
            }
        }

        if !landscape && self.panel.is_some() {
            // The list stays visible behind the sheet, dimmed and inert.
            let dimmed = Rect::from_min_max(regions.search.min, regions.list.max);
            widgets::tap_target(ui, dimmed, Sense::click_and_drag());
            ui.painter()
                .rect_filled(dimmed, 0, Color32::from_white_alpha(140));
        }
        match self.panel {
            Some(index) => self.registration_panel(ui, regions.dock, index, landscape, s),
            None if landscape => recents_column(ui, regions.dock, s),
            None => {
                if recents_strip(ui, regions.dock, s) {
                    self.recents_expanded = !self.recents_expanded;
                }
            }
        }

        self.toast(ui, regions.list);
    }

    fn search_row(&mut self, ui: &mut Ui, rect: Rect) {
        let inner = rect.shrink2(vec2(GAP, (rect.height() - theme::TOUCH_MIN) / 2.0));
        region(ui, "search", inner, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let size = vec2(104.0, inner.height());
                if widgets::button(
                    ui,
                    size,
                    ButtonKind::Secondary,
                    Some(Icon::Plus),
                    strings::NEW_SHORT,
                    CHROME_SCALE,
                )
                .clicked()
                {
                    self.toast = Some(strings::ADD_NEW_COMPETITOR.to_owned());
                    self.toast_since = None;
                }
                widgets::si_chip(ui, SiState::Ready);
                let field = ui.available_rect_before_wrap();
                match widgets::search_field(
                    ui,
                    field,
                    &self.query.text,
                    self.query.stale,
                    self.keyboard_open,
                ) {
                    Some(SearchAction::Open) => self.keyboard_open = true,
                    Some(SearchAction::Clear) => {
                        self.query = Query::default();
                        self.keyboard_open = false;
                    }
                    None => {}
                }
            });
        });
    }

    fn chips_row(&mut self, ui: &mut Ui, rect: Rect) {
        region(ui, "chips", rect, |ui| {
            ScrollArea::horizontal()
                .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                .scroll_source(ScrollSource::ALL)
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add_space(GAP);
                        let mut chosen = self.filter;
                        if widgets::chip(ui, CHROME_SCALE, None, strings::ALL, chosen == 0)
                            .clicked()
                        {
                            chosen = 0;
                        }
                        for (index, (name, group_color)) in GROUPS.iter().enumerate() {
                            if widgets::chip(
                                ui,
                                CHROME_SCALE,
                                Some(*group_color),
                                name,
                                chosen == index + 1,
                            )
                            .clicked()
                            {
                                chosen = index + 1;
                            }
                        }
                        ui.add_space(GAP);
                        if chosen != self.filter {
                            self.filter = chosen;
                            self.jump_letter = None;
                            self.filtered = (0..self.directory.len())
                                .filter(|&index| {
                                    chosen > 0 && Directory::group(index) == Some(chosen - 1)
                                })
                                .collect();
                        }
                    });
                });
        });
    }

    fn list(&mut self, ui: &mut Ui, regions: &layout::Regions, s: f32) {
        if self.results_for != self.query.text {
            self.results = self.directory.search(&self.query.text);
            self.results_for.clone_from(&self.query.text);
        }
        let searching = !self.query.text.is_empty();
        // Quick-jump works on the full alphabetical list only.
        let jump = regions.browse && self.filter == 0;
        let second_level: Vec<String> = match self.jump_letter {
            Some(letter) if jump => {
                let mut prefixes: Vec<String> = (self.directory.surnames.iter())
                    .filter(|name| {
                        jump_prefix(name, 1).as_deref() == Some(self.letters[letter].as_str())
                    })
                    .filter_map(|name| jump_prefix(name, 2))
                    .map(|prefix| title_case(&prefix))
                    .collect();
                prefixes.dedup();
                prefixes
            }
            _ => Vec::new(),
        };
        let cells: Vec<&str> = if self.jump_letter.is_some() {
            second_level.iter().map(String::as_str).collect()
        } else {
            self.letters.iter().map(String::as_str).collect()
        };
        let back = jump && self.jump_letter.is_some();
        let (rows_rect, jump_rect) = if jump {
            layout::split_quick_jump(regions.list, cells.len() + usize::from(back))
        } else {
            (regions.list, Rect::NOTHING)
        };

        let total = if searching {
            self.results.len().min(SEARCH_LIMIT)
        } else if self.filter > 0 {
            self.filtered.len()
        } else {
            self.directory.len()
        };
        let footer = if !searching {
            strings::list_count(total)
        } else if self.results.len() > SEARCH_LIMIT {
            strings::search_limit(SEARCH_LIMIT)
        } else if total == 0 {
            strings::NO_COMPETITORS_FOUND.to_owned()
        } else {
            strings::found_count(total)
        };
        let query_chars = fold(self.query.text.trim()).chars().count();
        let row_height = layout::row_height(s);

        let mut opened = None;
        region(ui, "list", rows_rect, |ui| {
            ui.painter().rect_filled(rows_rect, 0, color::SURFACE);
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            // Browse and search keep separate scroll positions: clearing the query restores the list where it was.
            let mut area = ScrollArea::vertical()
                .id_salt(searching)
                .auto_shrink(false)
                .scroll_source(ScrollSource::ALL);
            if let Some(row) = self.scroll_to_row.take() {
                area = area.vertical_scroll_offset(row as f32 * row_height);
            }
            area.show_rows(ui, row_height, total + 1, |ui, range| {
                for position in range {
                    if position == total {
                        widgets::list_footer(ui, &footer);
                        continue;
                    }
                    let index = if searching {
                        self.results[position]
                    } else if self.filter > 0 {
                        self.filtered[position]
                    } else {
                        position
                    };
                    let person = self.directory.person(index);
                    let mut marks = Marks::default();
                    if searching {
                        let query = fold(self.query.text.trim());
                        if person.eol.starts_with(&query) {
                            marks.eol = query_chars;
                        } else if fold(person.last_name).starts_with(&query) {
                            marks.last_name = query_chars;
                        } else {
                            marks.first_name = query_chars;
                        }
                    } else if !self.jump_target.is_empty()
                        && fold(person.last_name).starts_with(&self.jump_target)
                    {
                        marks.last_name = self.jump_target.chars().count();
                    }
                    let row = RowData {
                        eol: &person.eol,
                        last_name: person.last_name,
                        first_name: person.first_name,
                        birth_year: if searching { &person.birth_year } else { "" },
                        club: if searching { person.club } else { "" },
                        si: "",
                        group_color: person.group.map(|group| GROUPS[group].1),
                        registered: person.registered,
                        marks,
                        state: if self.panel == Some(index) {
                            RowState::Open
                        } else {
                            RowState::Normal
                        },
                    };
                    if widgets::list_row(ui, s, &row).clicked() {
                        opened = Some(index);
                    }
                }
            });
        });
        if let Some(index) = opened {
            self.panel = Some(index);
            self.keyboard_open = false;
        }

        if jump {
            let active = None;
            match widgets::quick_jump(ui, jump_rect, &cells, back, active) {
                Some(JumpAction::Back) => {
                    self.jump_letter = None;
                    self.jump_target.clear();
                }
                Some(JumpAction::Cell(cell)) => {
                    let prefix = fold(cells[cell]);
                    if let Some(surname) = self
                        .directory
                        .folded_surnames
                        .iter()
                        .position(|name| name.starts_with(&prefix))
                    {
                        self.scroll_to_row = Some(surname * self.directory.first_names.len());
                    }
                    if self.jump_letter.is_none() {
                        self.jump_letter = Some(cell);
                    }
                    self.jump_target = prefix;
                }
                None => {}
            }
        }
    }

    fn toast(&mut self, ui: &mut Ui, area: Rect) {
        let Some(message) = self.toast.clone() else {
            return;
        };
        let now = ui.input(|input| input.time);
        let age = (now - *self.toast_since.get_or_insert(now)) as f32;
        // 150 ms fade in and out around 6 s on screen.
        let opacity = (age / 0.15).min((6.0 - age) / 0.15).clamp(0.0, 1.0);
        if age >= 6.0 || widgets::toast(ui, area, &message, true, opacity) {
            self.toast = None;
            self.toast_since = None;
        } else if opacity < 1.0 {
            ui.ctx().request_repaint();
        } else {
            ui.ctx().request_repaint_after_secs(6.0 - 0.15 - age);
        }
    }

    /// The registration panel: right column in landscape, bottom sheet in portrait.
    fn registration_panel(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        index: usize,
        landscape: bool,
        s: f32,
    ) {
        let person = self.directory.person(index);
        let f = theme::content_size(s);
        let painter = ui.painter().clone();
        painter.rect_filled(rect, 0, color::SURFACE);
        if landscape {
            painter.vline(
                rect.left() + 0.5,
                rect.y_range(),
                Stroke::new(1.0, color::LINE),
            );
        } else {
            painter.hline(
                rect.x_range(),
                rect.top() + 1.0,
                Stroke::new(2.0, color::LINE_STRONG),
            );
        }

        let note_height = if self.wrong_date { 28.0 } else { 0.0 };
        let footer = Rect::from_min_max(
            pos2(rect.left(), rect.bottom() - PANEL_FOOTER - note_height),
            rect.max,
        );
        let top = Rect::from_min_max(rect.min, pos2(rect.right(), footer.top()));

        let mut close = false;
        let mut content_height = 0.0;
        region(ui, "panel", top.shrink2(vec2(PAD, 0.0)), |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            ui.add_space(GAP);
            // Who: name, then the facts staff check against the person in front of them.
            let name_width = ui.available_width() - 56.0;
            let wrapped = |ui: &mut Ui, mut job: LayoutJob, width: f32| {
                job.wrap.max_width = width;
                let galley = ui.painter().layout_job(job);
                let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
                ui.painter().galley(rect.min, galley, color::INK_900);
            };
            let mut name = LayoutJob::default();
            name.append(
                &person.last_name.to_uppercase(),
                0.0,
                TextFormat::simple(semibold(theme::title_size(s)), color::INK_900),
            );
            name.append(
                &format!(" {}", person.first_name),
                0.0,
                TextFormat::simple(regular(theme::title_size(s)), color::INK_900),
            );
            wrapped(ui, name, name_width);
            let facts = format!(
                "EOL {} · {} · 15.03.{} · {}",
                person.eol,
                strings::GENDER_SHORT_F,
                person.birth_year,
                if person.club.is_empty() {
                    "–"
                } else {
                    person.club
                }
            );
            let facts = LayoutJob::simple(
                facts,
                regular(theme::secondary_size(s)),
                color::INK_700,
                name_width,
            );
            wrapped(ui, facts, name_width);
            ui.horizontal_wrapped(|ui| {
                widgets::badge(
                    ui,
                    s,
                    None,
                    None,
                    &format!("{} 8001234", strings::SI_READER),
                );
                if let Some(group) = person.group {
                    widgets::badge(ui, s, Some(GROUPS[group].1), None, GROUPS[group].0);
                }
                widgets::badge(ui, s, None, Some(Icon::Drop), strings::WATERPROOF_MAP);
            });
            let line = ui.cursor().top();
            painter.hline(rect.x_range(), line, Stroke::new(1.0, color::LINE));
            let head_height = line - top.top();

            let body = ScrollArea::vertical()
                .auto_shrink(false)
                .scroll_source(ScrollSource::ALL)
                .show(ui, |ui| {
                    ui.add_space(PAD);
                    widgets::section_label(ui, strings::COURSE, None);
                    widgets::course_grid(ui, s, &COURSES, &mut self.course);

                    ui.add_space(SECTION_GAP - GAP);
                    widgets::section_label(ui, strings::COMPETITION_GROUP, None);
                    ui.horizontal_wrapped(|ui| {
                        for (group, name) in ["N21", "N35", "N40"].iter().enumerate() {
                            if widgets::chip(
                                ui,
                                s,
                                None,
                                name,
                                self.competition_group == Some(group),
                            )
                            .clicked()
                            {
                                self.competition_group = Some(group);
                            }
                        }
                    });

                    ui.add_space(SECTION_GAP - GAP);
                    widgets::section_label(ui, strings::PAYMENT_METHOD, None);
                    widgets::segmented(ui, s, &PAYMENT_METHODS, &mut self.payment);
                    if self.payment == Some(3) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(strings::paying_group("")).font(regular(f)),
                            );
                            widgets::badge(ui, s, Some(GROUPS[0].1), None, GROUPS[0].0);
                            ui.label(
                                egui::RichText::new(strings::vouchers_left(2))
                                    .font(regular(theme::secondary_size(s)))
                                    .color(color::INK_700),
                            );
                        });
                    }

                    ui.add_space(GAP);
                    let (price, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 1.8 * f), Sense::hover());
                    let painter = ui.painter();
                    let to_pay = amount_cents(self.payment);
                    let full = format!("{} {}", strings::FULL_PRICE, strings::eur(800));
                    let strike = if to_pay < 800 {
                        Stroke::new(1.5, color::INK_700)
                    } else {
                        Stroke::NONE
                    };
                    let format = TextFormat {
                        strikethrough: strike,
                        ..TextFormat::simple(regular(theme::secondary_size(s)), color::INK_700)
                    };
                    let full = painter.layout_job(LayoutJob::single_section(full, format));
                    painter.galley(
                        pos2(price.left(), price.center().y - full.size().y / 2.0),
                        full,
                        color::INK_700,
                    );
                    let pencil = pos2(price.right() - f / 2.0, price.center().y);
                    icons::paint(painter, Icon::Pencil, pencil, f * 0.9, color::ACCENT);
                    let amount = format!("{} {}", strings::TO_PAY, strings::eur(to_pay));
                    painter.text(
                        pencil - vec2(f / 2.0 + GAP, 0.0),
                        Align2::RIGHT_CENTER,
                        amount,
                        semibold(f),
                        color::INK_900,
                    );
                });
            content_height = head_height + body.content_size.y;
        });

        let close_rect = Rect::from_min_size(
            pos2(rect.right() - 60.0, rect.top() + 4.0),
            Vec2::splat(56.0),
        );
        close |= widgets::icon_button(ui, close_rect, Icon::Close, strings::CLOSE, color::INK_700)
            .clicked();

        region(ui, "panel-footer", footer, |ui| {
            ui.painter().hline(
                footer.x_range(),
                footer.top() + 0.5,
                Stroke::new(1.0, color::LINE),
            );
            if self.wrong_date {
                let note = strings::wrong_date_save_note("12.12.2026");
                let at = pos2(footer.right() - PAD, footer.top() + 6.0 + note_height / 2.0);
                ui.painter().text(
                    at,
                    Align2::RIGHT_CENTER,
                    note,
                    semibold(theme::CAPTION_FONT),
                    color::WARN_INK,
                );
            }
            let buttons = Rect::from_min_max(
                pos2(footer.left() + PAD, footer.bottom() - PANEL_FOOTER + GAP),
                footer.max - vec2(PAD, GAP),
            );
            region(ui, "buttons", buttons, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    let save_width = ((buttons.width() - GAP) * 0.62).round();
                    let size = vec2(buttons.width() - GAP - save_width, theme::SAVE_HEIGHT);
                    if widgets::button(
                        ui,
                        size,
                        ButtonKind::Secondary,
                        None,
                        strings::CANCEL,
                        s.min(1.75),
                    )
                    .clicked()
                    {
                        close = true;
                    }
                    let kind = if self.wrong_date {
                        ButtonKind::Warn
                    } else {
                        ButtonKind::Primary
                    };
                    let label =
                        strings::save_with_amount(&strings::eur(amount_cents(self.payment)));
                    if widgets::button(
                        ui,
                        vec2(save_width, theme::SAVE_HEIGHT),
                        kind,
                        None,
                        &label,
                        s.min(1.75),
                    )
                    .clicked()
                    {
                        close = true;
                        let course = self.course.map_or("?", |course| COURSES[course].name);
                        let name = format!("{} {}", person.last_name, person.first_name);
                        self.toast = Some(strings::toast_saved(
                            &name,
                            course,
                            &strings::eur(amount_cents(self.payment)),
                        ));
                        self.toast_since = None;
                        self.query.stale = !self.query.text.is_empty();
                    }
                });
            });
        });

        // Portrait: the sheet is as tall as its content; known one frame late.
        let wanted = (content_height + PANEL_FOOTER + note_height).round();
        if !landscape && (wanted - self.sheet_height).abs() > 0.5 {
            self.sheet_height = wanted;
            ui.ctx().request_repaint();
        }
        if close {
            self.panel = None;
            self.keyboard_open = !self.query.text.is_empty() && !self.query.stale;
        }
    }

    // -----------------------------------------------------------------------
    // Widget catalogue

    fn widgets_page(&mut self, ui: &mut Ui) {
        let screen = ui.max_rect();
        let (header, body) = screen.split_top_bottom_at_y(screen.top() + 56.0);
        if widgets::page_header(ui, header, strings::SETTINGS) {
            self.page = Page::Main;
        }
        region(ui, "catalogue", body, |ui| {
            ScrollArea::vertical()
                .auto_shrink(false)
                .scroll_source(ScrollSource::ALL)
                .show(ui, |ui| {
                    let columns = if body.width() >= 1000.0 { 2 } else { 1 };
                    let column =
                        ((body.width() - PAD * (columns as f32 + 1.0)) / columns as f32).floor();
                    ui.add_space(PAD);
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = PAD;
                        // A zero-width first item, so the spacing also makes the left margin.
                        ui.allocate_exact_size(Vec2::ZERO, Sense::hover());
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::splat(GAP);
                            ui.set_width(column);
                            self.catalogue_controls(ui);
                            if columns == 1 {
                                ui.add_space(PAD);
                                self.catalogue_rows(ui);
                            }
                        });
                        if columns == 2 {
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::splat(GAP);
                                ui.set_width(column);
                                self.catalogue_rows(ui);
                            });
                        }
                    });
                    ui.add_space(PAD);
                });
        });
    }

    fn catalogue_controls(&mut self, ui: &mut Ui) {
        let s = self.text_scale;
        let width = ui.available_width();

        widgets::section_label(ui, strings::TEXT_SIZE, None);
        ui.horizontal(|ui| {
            if widgets::button(
                ui,
                vec2(72.0, 56.0),
                ButtonKind::Secondary,
                None,
                "A−",
                CHROME_SCALE,
            )
            .clicked()
            {
                self.text_scale = (self.text_scale - 0.25).max(1.0);
            }
            if widgets::button(
                ui,
                vec2(72.0, 56.0),
                ButtonKind::Secondary,
                None,
                "A+",
                CHROME_SCALE,
            )
            .clicked()
            {
                self.text_scale = (self.text_scale + 0.25).min(2.5);
            }
            ui.label(format!("{:.2}×", self.text_scale).replace('.', ","));
        });

        ui.add_space(PAD);
        widgets::section_label(ui, "Nupud", None);
        let half = vec2((width - GAP) / 2.0, theme::control_height(s));
        ui.horizontal(|ui| {
            widgets::button(
                ui,
                half,
                ButtonKind::Primary,
                None,
                &strings::save_with_amount(&strings::eur(500)),
                s,
            );
            widgets::button(ui, half, ButtonKind::Secondary, None, strings::CANCEL, s);
        });
        ui.horizontal(|ui| {
            widgets::button(
                ui,
                half,
                ButtonKind::Danger,
                Some(Icon::Trash),
                strings::REMOVE_REGISTRATION,
                s,
            );
            widgets::button(ui, half, ButtonKind::Warn, None, strings::SAVE, s);
        });
        ui.horizontal(|ui| {
            widgets::button(
                ui,
                vec2(104.0, 48.0),
                ButtonKind::Secondary,
                Some(Icon::Plus),
                strings::NEW_SHORT,
                CHROME_SCALE,
            );
            widgets::button(
                ui,
                vec2(200.0, 48.0),
                ButtonKind::Secondary,
                Some(Icon::Sync),
                strings::FORCE_SYNC,
                CHROME_SCALE,
            );
        });

        ui.add_space(PAD);
        widgets::section_label(ui, "Filtrid ja SI", None);
        ui.horizontal_wrapped(|ui| {
            widgets::chip(ui, CHROME_SCALE, None, strings::ALL, true);
            for (name, group_color) in &GROUPS[..3] {
                widgets::chip(ui, CHROME_SCALE, Some(*group_color), name, false);
            }
        });
        ui.horizontal_wrapped(|ui| {
            widgets::si_chip(ui, SiState::Disconnected);
            widgets::si_chip(ui, SiState::Ready);
            widgets::si_chip(ui, SiState::Card("8001234"));
        });

        ui.add_space(PAD);
        widgets::section_label(ui, strings::SYNC_TITLE, None);
        let states = [
            (SyncState::Synced("14:32"), 0),
            (SyncState::Syncing, 0),
            (SyncState::Offline, 3),
            (SyncState::Error, 3),
        ];
        for (salt, wrong_date, shown) in [
            ("dark", false, &states[..3]),
            ("error", false, &states[3..]),
            ("amber", true, &states[..3]),
        ] {
            let (strip, _) = ui.allocate_exact_size(vec2(width, 56.0), Sense::hover());
            ui.painter().rect_filled(
                strip,
                theme::RADIUS,
                if wrong_date {
                    color::WARN
                } else {
                    color::HEADER
                },
            );
            region(ui, salt, strip.shrink2(vec2(GAP, 0.0)), |ui| {
                ui.horizontal_centered(|ui| {
                    for &(state, pending) in shown {
                        widgets::sync_chip(ui, state, pending, wrong_date);
                    }
                });
            });
        }
        let (bar, _) = ui.allocate_exact_size(vec2(width, 56.0), Sense::hover());
        let amber = Header {
            title: "Neljapäevak 11 · 12.12.2026",
            wrong_date: true,
            sync: SyncState::Synced("14:32"),
            pending: 0,
            info: true,
        };
        region(ui, "amber-header", bar, |ui| {
            widgets::header(ui, bar, &amber)
        });

        ui.add_space(PAD);
        widgets::section_label(ui, strings::COURSE, Some(strings::COURSE_REQUIRED));
        let mut courses = COURSES;
        courses[4].locked = true;
        widgets::course_grid(ui, s, &courses, &mut self.course);

        ui.add_space(PAD);
        widgets::section_label(ui, strings::PAYMENT_METHOD, None);
        widgets::segmented(ui, s, &PAYMENT_METHODS, &mut self.payment);

        ui.add_space(PAD);
        widgets::section_label(ui, strings::CUSTOM_AMOUNT, None);
        ui.label(
            egui::RichText::new(format!("{} €", self.amount)).font(semibold(theme::title_size(s))),
        );
        let (pad, _) = ui.allocate_exact_size(keyboard::numpad_size(width), Sense::hover());
        for action in keyboard::keyboard(ui, pad, KeyLayout::Numpad, &mut self.numpad) {
            action.apply(&mut self.amount);
        }
    }

    fn catalogue_rows(&mut self, ui: &mut Ui) {
        let s = self.text_scale;
        let width = ui.available_width();

        widgets::section_label(ui, "Nimekirja read", None);
        let rows = [
            RowData {
                eol: "12345",
                last_name: "Aas",
                first_name: "Mari",
                ..Default::default()
            },
            RowData {
                eol: "20871",
                last_name: "Aavik",
                first_name: "Jüri",
                group_color: Some(GROUPS[0].1),
                registered: Some("3"),
                ..Default::default()
            },
            RowData {
                eol: "3310",
                last_name: "Allik",
                first_name: "Karl",
                group_color: Some(GROUPS[1].1),
                ..Default::default()
            },
            RowData {
                eol: "10234",
                last_name: "Tamm",
                first_name: "Mari",
                birth_year: "1987",
                club: "OK Võru",
                marks: Marks {
                    last_name: 3,
                    ..Default::default()
                },
                ..Default::default()
            },
            RowData {
                eol: "10977",
                last_name: "Tamme",
                first_name: "Jüri",
                birth_year: "1961",
                club: "Tartu OK",
                registered: Some("3"),
                marks: Marks {
                    last_name: 3,
                    ..Default::default()
                },
                ..Default::default()
            },
            RowData {
                eol: "8442",
                last_name: "Õunapuu",
                first_name: "Ülle",
                si: "8001234",
                marks: Marks {
                    si: 4,
                    ..Default::default()
                },
                ..Default::default()
            },
            RowData {
                eol: "777",
                last_name: "Šmidt",
                first_name: "Žanna",
                state: RowState::Open,
                ..Default::default()
            },
            RowData {
                eol: "41002",
                last_name: "Kask",
                first_name: "Peeter",
                registered: Some("2"),
                state: RowState::JustSaved(1.0),
                ..Default::default()
            },
            RowData {
                eol: "1234567",
                last_name: "Kuusemäe-Järvesalu",
                first_name: "Kristjan-Hendrik",
                birth_year: "2009",
                club: "Orienteerumisklubi Kape",
                ..Default::default()
            },
        ];
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let top = ui.cursor().top();
            for row in &rows {
                widgets::list_row(ui, s, row);
            }
            let frame = Rect::from_min_max(
                pos2(ui.max_rect().left(), top),
                pos2(ui.max_rect().left() + width, ui.cursor().top()),
            );
            ui.painter().rect_stroke(
                frame,
                0,
                Stroke::new(1.0, color::LINE),
                egui::StrokeKind::Outside,
            );
        });

        ui.add_space(PAD);
        widgets::section_label(ui, "Otsing", None);
        for (salt, query, stale, active) in [
            ("empty", "", false, false),
            ("typing", "TAM", false, true),
            ("stale", "TAMM", true, true),
        ] {
            let (rect, _) = ui.allocate_exact_size(vec2(width, 48.0), Sense::hover());
            region(ui, salt, rect, |ui| {
                widgets::search_field(ui, rect, query, stale, active)
            });
        }

        ui.add_space(PAD);
        widgets::section_label(ui, "Kiirvalik ja teade", None);
        let (area, _) = ui.allocate_exact_size(vec2(width, 216.0), Sense::hover());
        ui.painter().rect(
            area,
            0,
            color::SURFACE,
            Stroke::new(1.0, color::LINE),
            egui::StrokeKind::Outside,
        );
        let cells: Vec<&str> = self.letters.iter().take(8).map(String::as_str).collect();
        let (rest, jump) = layout::split_quick_jump(area, cells.len() + 1);
        region(ui, "jump", jump, |ui| {
            widgets::quick_jump(ui, jump, &cells, true, Some(2))
        });
        let message = strings::toast_saved("Tamm Mari", "3", &strings::eur(500));
        region(ui, "toast", rest, |ui| {
            widgets::toast(ui, rest, &message, true, 1.0)
        });

        ui.add_space(PAD);
        widgets::section_label(ui, strings::SETUP_TITLE, None);
        ui.label(
            egui::RichText::new(format!("https://{}", self.setup_text.to_lowercase()))
                .font(regular(CHROME_FONT)),
        );
        let (tray, _) = ui.allocate_exact_size(vec2(width, 288.0), Sense::hover());
        for action in keyboard::keyboard(ui, tray, KeyLayout::Setup, &mut self.setup_keyboard) {
            action.apply(&mut self.setup_text);
        }
    }

    // -----------------------------------------------------------------------
    // Info page

    fn info_screen(&mut self, ui: &mut Ui) {
        let screen = ui.max_rect();
        let (header, rest) = screen.split_top_bottom_at_y(screen.top() + 56.0);
        let (tabs, body) = rest.split_top_bottom_at_y(rest.top() + 56.0);
        if widgets::page_header(ui, header, strings::INFO_PAGES) {
            self.page = Page::Main;
        }
        ui.painter().rect_filled(rest, 0, color::SURFACE);
        region(ui, "tabs", tabs, |ui| {
            ui.painter().hline(
                tabs.x_range(),
                tabs.bottom() - 0.5,
                Stroke::new(1.0, color::LINE),
            );
            ui.horizontal_centered(|ui| {
                ui.add_space(GAP);
                for (index, title) in ["Hinnakiri", "Ajakava", "Parkimine ja jäätmed"]
                    .iter()
                    .enumerate()
                {
                    if widgets::chip(ui, CHROME_SCALE, None, title, self.info_tab == index)
                        .clicked()
                    {
                        self.info_tab = index;
                    }
                }
            });
        });
        region(ui, "page", body, |ui| {
            ScrollArea::vertical()
                .auto_shrink(false)
                .scroll_source(ScrollSource::ALL)
                .show(ui, |ui| {
                    // A readable measure: the text column stops growing at 760.
                    let margin = ((ui.available_width() - 760.0) / 2.0).max(SECTION_GAP);
                    let column = Rect::from_min_max(
                        ui.max_rect().min + vec2(margin, PAD),
                        ui.max_rect().max - vec2(margin, 0.0),
                    );
                    let used = ui.scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
                        rich_text(ui, &self.info_page, self.text_scale);
                        ui.add_space(SECTION_GAP);
                    });
                    ui.advance_cursor_after_rect(used.response.rect);
                });
        });
    }
}

/// What the mock charges: Stebby is paid elsewhere, `Muu` uses a voucher price.
fn amount_cents(payment: Option<usize>) -> i64 {
    match payment {
        Some(4) => 0,
        Some(3) => 200,
        _ => 800,
    }
}

fn title_case(prefix: &str) -> String {
    let mut chars = prefix.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_string() + &chars.as_str().to_lowercase()
    })
}

/// One line of recents: time, name, course, amount.
fn recents_line(ui: &Ui, rect: Rect, s: f32, entry: (&str, &str, &str, i64), tinted: bool) {
    let size = theme::secondary_size(s).min(26.0);
    let painter = ui.painter();
    if tinted {
        painter.rect_filled(rect, 0, color::PRIMARY_TINT);
    }
    let (time, name, course, cents) = entry;
    let y = rect.center().y;
    let time_width = painter
        .layout_no_wrap("00:00".to_owned(), regular(size), color::INK_500)
        .size()
        .x;
    painter.text(
        pos2(rect.left() + PAD, y),
        Align2::LEFT_CENTER,
        time,
        regular(size),
        color::INK_500,
    );
    painter.text(
        pos2(rect.left() + PAD + time_width + 12.0, y),
        Align2::LEFT_CENTER,
        name,
        semibold(size),
        color::INK_900,
    );
    let amount = painter.text(
        pos2(rect.right() - PAD, y),
        Align2::RIGHT_CENTER,
        strings::eur(cents),
        regular(size),
        color::INK_900,
    );
    painter.text(
        pos2(amount.left() - 2.0 * PAD, y),
        Align2::RIGHT_CENTER,
        course,
        semibold(size),
        color::INK_900,
    );
}

fn subtotal_line(ui: &Ui, rect: Rect, s: f32, count: usize, cents: i64) {
    let size = (theme::secondary_size(s) * 0.9).clamp(14.0, 22.0);
    let painter = ui.painter();
    let y = rect.center().y;
    let amount = painter.text(
        pos2(rect.right() - PAD, y),
        Align2::RIGHT_CENTER,
        strings::eur(cents),
        semibold(size),
        color::INK_700,
    );
    let label = painter.text(
        pos2(amount.left() - 12.0, y),
        Align2::RIGHT_CENTER,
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

fn recents_header(ui: &mut Ui, rect: Rect, chevron: Option<Icon>) -> bool {
    let response = widgets::tap_target(ui, rect, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, strings::SEE_ALL));
    let painter = ui.painter();
    let y = rect.center().y;
    let title = strings::recent_registrations(37);
    painter.text(
        pos2(rect.left() + PAD, y),
        Align2::LEFT_CENTER,
        title,
        semibold(theme::CAPTION_FONT),
        color::INK_700,
    );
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
    painter.text(
        pos2(right - 18.0, y),
        Align2::RIGHT_CENTER,
        strings::SEE_ALL,
        semibold(theme::CAPTION_FONT),
        color::ACCENT,
    );
    response.clicked()
}

/// Landscape: recents fill the right column, running totals as receipt-style lines.
fn recents_column(ui: &mut Ui, rect: Rect, s: f32) {
    ui.painter().rect_filled(rect, 0, color::SURFACE);
    ui.painter().vline(
        rect.left() + 0.5,
        rect.y_range(),
        Stroke::new(1.0, color::LINE),
    );
    let (header, _) = rect.split_top_bottom_at_y(rect.top() + 64.0);
    recents_header(ui, header, None);
    ui.painter().hline(
        rect.x_range(),
        header.bottom() - 0.5,
        Stroke::new(1.0, color::LINE),
    );

    let mut y = header.bottom();
    let mut total = 0;
    let line = |y: f32, height: f32| {
        Rect::from_min_max(pos2(rect.left() + 1.0, y), pos2(rect.right(), y + height))
    };
    for (index, entry) in RECENTS.iter().enumerate() {
        recents_line(ui, line(y, RECENTS_ROW), s, *entry, index == 0);
        y += RECENTS_ROW;
        total += entry.3;
        if (1..4).contains(&index) {
            subtotal_line(ui, line(y, 32.0), s, index + 1, total);
            y += 32.0;
        }
    }
}

/// Portrait: recents under the list, four lines or collapsed to one. Returns true when the header was tapped.
fn recents_strip(ui: &mut Ui, rect: Rect, s: f32) -> bool {
    ui.painter().rect_filled(rect, 0, color::SURFACE);
    ui.painter().hline(
        rect.x_range(),
        rect.top() + 0.5,
        Stroke::new(1.0, color::LINE_STRONG),
    );
    let size = theme::secondary_size(s).min(26.0);
    if rect.height() <= RECENTS_ROW {
        // Collapsed: the newest line, then the running totals.
        let response = widgets::tap_target(ui, rect, Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, strings::recent_registrations(37))
        });
        let painter = ui.painter();
        let y = rect.center().y;
        let (time, name, course, cents) = RECENTS[0];
        let newest = format!("{time}  {name} · {course} · {}", strings::eur(cents));
        painter.text(
            pos2(rect.left() + PAD, y),
            Align2::LEFT_CENTER,
            newest,
            regular(size),
            color::INK_900,
        );
        icons::paint(
            painter,
            Icon::ChevronUp,
            pos2(rect.right() - PAD - 10.0, y),
            20.0,
            color::INK_700,
        );
        let totals = "2: 10,00    3: 13,00    4: 16,00";
        painter.text(
            pos2(rect.right() - PAD - 36.0, y),
            Align2::RIGHT_CENTER,
            totals,
            regular(size.min(20.0)),
            color::INK_700,
        );
        return response.clicked();
    }
    let (header, _) = rect.split_top_bottom_at_y(rect.top() + RECENTS_HEADER);
    let tapped = recents_header(ui, header, Some(Icon::ChevronDown));
    let mut total = 0;
    for (index, entry) in RECENTS.iter().take(4).enumerate() {
        let y = header.bottom() + index as f32 * RECENTS_ROW;
        let line = Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + RECENTS_ROW));
        // Left half: the registration. Right half: the running total it ends.
        let (entry_rect, total_rect) = line.split_left_right_at_fraction(0.6);
        if index == 0 {
            ui.painter().rect_filled(line, 0, color::PRIMARY_TINT);
        }
        recents_line(ui, entry_rect, s, *entry, false);
        total += entry.3;
        if index > 0 {
            subtotal_line(ui, total_rect, s, index + 1, total);
        }
    }
    tapped
}

/// A document in the shape the portal's Tiptap editor saves.
pub fn sample_info_page() -> Value {
    let text = |t: &str| json!({ "type": "text", "text": t });
    let marked = |t: &str, marks: Value| json!({ "type": "text", "text": t, "marks": marks });
    let paragraph = |content: Value| json!({ "type": "paragraph", "attrs": { "textAlign": null }, "content": content });
    let item = |content: Value| json!({ "type": "listItem", "content": [paragraph(content)] });
    json!({
        "type": "doc",
        "content": [
            { "type": "heading", "attrs": { "level": 1, "textAlign": null }, "content": [text("Neljapäevak 12 · Vooremäe")] },
            paragraph(json!([
                text("Start on avatud "),
                marked("16.00–18.30", json!([{ "type": "bold" }])),
                text(". Finiš suletakse kell "),
                marked("19.30", json!([{ "type": "bold" }])),
                text(". Täpsem juhend on "),
                marked("korraldaja kodulehel", json!([{ "type": "link", "attrs": { "href": "https://example.org/juhend" } }])),
                text("."),
            ])),
            { "type": "heading", "attrs": { "level": 2, "textAlign": null }, "content": [text("Hinnad")] },
            { "type": "bulletList", "content": [
                item(json!([text("Täiskasvanu "), marked("8 €", json!([{ "type": "bold" }]))])),
                item(json!([text("Õpilane, üliõpilane, pensionär "), marked("5 €", json!([{ "type": "bold" }]))])),
                item(json!([text("SI-pulga rent "), marked("1 €", json!([{ "type": "bold" }])), text(" – "), marked("kaotamisel 40 €", json!([{ "type": "highlight", "attrs": { "color": "var(--tt-color-highlight-yellow)" } }]))])),
            ] },
            { "type": "heading", "attrs": { "level": 2, "textAlign": null }, "content": [text("Registreerimise järjekord")] },
            { "type": "orderedList", "attrs": { "start": 1 }, "content": [
                item(json!([text("Küsi nime või EOL koodi ja leia võistleja nimekirjast.")])),
                item(json!([text("Vali rada. "), marked("Eelistatud rada", json!([{ "type": "italic" }])), text(" on tähisega märgitud.")])),
                item(json!([text("Ütle summa valjusti ja vajuta "), marked("Salvesta", json!([{ "type": "bold" }])), text(".")])),
            ] },
            { "type": "blockquote", "content": [paragraph(json!([
                text("Stebby kaudu tasunud võistlejale vali makseviisiks "),
                marked("Stebby", json!([{ "type": "bold" }])),
                text(": tasuda jääb 0 €."),
            ]))] },
            { "type": "heading", "attrs": { "level": 3, "textAlign": null }, "content": [text("Muudatused")] },
            paragraph(json!([
                marked("Rada 6 jääb ära", json!([{ "type": "strike" }])),
                { "type": "hardBreak" },
                marked("Rada 5 on pikendatud 8,9 kilomeetrini", json!([{ "type": "underline" }])),
                text(" ja selle start on "),
                marked("eraldi stardikoridoris", json!([{ "type": "highlight", "attrs": { "color": "var(--tt-color-highlight-green)" } }])),
                text("."),
            ])),
            { "type": "horizontalRule" },
            { "type": "heading", "attrs": { "level": 4, "textAlign": "center" }, "content": [text("Korraldaja")] },
            { "type": "paragraph", "attrs": { "textAlign": "center" }, "content": [text("OK Võru · Õie Šmidt-Žukov · 5555 1234")] },
            { "type": "paragraph", "attrs": { "textAlign": "right" }, "content": [marked("Uuendatud 19.12.2026 kell 14.05", json!([{ "type": "italic" }]))] },
            { "type": "callout", "content": [text("Tundmatu plokk näitab oma teksti.")] },
        ]
    })
}
