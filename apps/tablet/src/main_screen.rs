//! The main screen (docs/rewrite/research/06-ux.md §2): header, search, filter
//! chips, the list as a table and a strip of recents under it. Registering someone replaces all of
//! it with the registration screen (`panel`).

use egui::scroll_area::{ScrollBarVisibility, ScrollSource};
use egui::{
    Align, Align2, Color32, Key, Layout, Rect, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2,
};
use or_core::{Filter, RowView, SEARCH_LIMIT};
use or_store::KeyboardMode;
use or_sync::{Blocker, Link, SyncStatus};

use crate::app::{App, Screen, date_text, hhmm};
use crate::icons::{self, Icon};
use crate::keyboard::{self, KeyAction, KeyLayout, Query};
use crate::layout::{self, LayoutInput, RECENTS_HEADER, RECENTS_SHOWN};
use crate::panel::{self, Action};
use crate::strings;
use crate::theme::{self, CHROME_FONT, CHROME_SCALE, GAP, PAD, color, regular};
use crate::widgets::{
    self, ButtonKind, Header, HeaderAction, ListColumns, RecentsAction, RowData, RowState,
    SearchAction, SiState, SyncState, region,
};

/// Between the search field, which ends in ✕, and the SI button.
const SI_CLEARANCE: f32 = 24.0;

/// How long a saved row stays tinted.
const SAVED_TINT_SECONDS: f64 = 2.5;

impl App {
    pub(crate) fn main_screen(&mut self, ui: &mut Ui) {
        let s = self.text_scale();
        let screen = ui.max_rect();
        let landscape = layout::is_landscape(screen.size());
        self.hardware_keys(ui);
        if self.panel.is_some() {
            // Registering takes the whole screen; the list comes back as it was.
            self.registration_panel(ui, screen, landscape, s);
            // A toast (the last save, with its undo) sits over the form's
            // empty end, clear of the amount and Save.
            let free = (self.panel.as_ref()).map_or(screen, |panel| panel.form_rect);
            return self.show_toast(ui, free);
        }
        let columns = self.list_columns(ui, screen.width(), s);
        let banner = self.event_to_offer();
        let regions = layout::regions(&LayoutInput {
            screen,
            keyboard_open: self.keyboard_open && self.settings.keyboard == KeyboardMode::App,
            recents_expanded: self.recents_expanded,
            row_height: columns.row_height,
            banner: banner.as_ref().map_or(0.0, |_| layout::BANNER),
        });
        ui.painter().rect_filled(
            Rect::from_min_max(regions.search.min, regions.list.max),
            0,
            color::SURFACE,
        );

        self.header(ui, regions.header);
        self.search_row(ui, regions.search);
        self.chips_row(ui, regions.chips);
        if let Some((id, label)) = banner {
            self.todays_event_banner(ui, regions.banner, id, &label);
        }
        widgets::list_header(ui, regions.table_header, &columns);
        self.list(ui, regions.list, s, &columns);

        if let Some(rect) = regions.keyboard {
            let keys = if landscape {
                KeyLayout::SearchWide
            } else {
                KeyLayout::Search
            };
            for action in keyboard::keyboard(ui, rect, keys, &mut self.keys) {
                if action == KeyAction::Hide {
                    self.keyboard_open = false;
                }
                self.query.apply(action);
            }
        }

        if regions.dock.height() > 0.0 {
            self.recents_strip(ui, &regions, s);
        }

        self.show_toast(ui, regions.list);
    }

    /// A hardware keyboard: typing goes to the search (or the panel's number
    /// field), Esc backs out, Enter opens the first result or saves.
    // shortcut: no ↑ ↓ row selection; add it if desks start using USB keyboards.
    fn hardware_keys(&mut self, ui: &Ui) {
        let typed = keyboard::hardware_keys(ui);
        let (escape, enter) = ui.input(|input| {
            (
                input.key_pressed(Key::Escape),
                input.key_pressed(Key::Enter),
            )
        });
        if let Some(panel) = &mut self.panel {
            panel.keys.extend(typed);
            if escape && panel.saving.is_none() {
                self.close_panel();
            } else if enter {
                self.save_panel();
            }
            return;
        }
        for action in typed {
            self.query.apply(action);
        }
        if escape {
            self.query = Query::default();
            self.keyboard_open = false;
        } else if enter {
            self.refresh_hits();
            let first = self
                .hits
                .as_ref()
                .and_then(|(.., hits)| hits.ids.first().copied());
            if let Some(id) = first
                .and_then(|idx| self.model.row(idx))
                .map(|row| row.competitor.id.clone())
            {
                self.open_competitor(&id);
            }
        }
    }

    fn header(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(event) = self.model.selected_event() else {
            return;
        };
        let title = format!("{} · {}", event.name, date_text(event.date));
        let time = self
            .sync_status
            .as_ref()
            .and_then(|status| status.last_ok_ms)
            .map(hhmm);
        let (sync, pending) = sync_chip(self.sync_status.as_ref(), time.as_deref());
        let header = Header {
            title: &title,
            wrong_date: event.date != self.today,
            sync,
            pending,
            info: !self.model.info_pages().is_empty(),
            backup_failed: self.journal_error.is_some(),
        };
        if let Some(action) = widgets::header(ui, rect, &header) {
            self.header_action(action);
        }
    }

    /// Where the header's buttons arrive.
    pub(crate) fn header_action(&mut self, action: HeaderAction) {
        self.keyboard_open = false;
        match action {
            HeaderAction::Event => self.screen = Screen::Events,
            // The sync details are the top of the settings.
            HeaderAction::Settings | HeaderAction::Sync => self.open_settings(),
            HeaderAction::Info => self.screen = Screen::Info,
        }
    }

    /// The SI button: a card that waits is opened by a tap; otherwise the tap
    /// says whether a reader is there (the SI thread looks for one by itself).
    fn si_chip(&mut self, ui: &mut Ui, height: f32) {
        let card = self
            .si_card
            .filter(|_| self.si_waiting)
            .map(|card| card.to_string());
        let state = match (&card, &self.si_port) {
            (Some(card), _) => SiState::Card(card),
            (None, Some(_)) => SiState::Ready,
            (None, None) => SiState::Disconnected,
        };
        if !widgets::si_chip(ui, height, state).clicked() {
            return;
        }
        match (self.si_card.filter(|_| self.si_waiting), &self.si_port) {
            (Some(card), _) => self.read_card(card),
            (None, Some(port)) => self.notify(strings::si_reader_on(port)),
            (None, None) => self.notify(strings::SI_NOT_CONNECTED.to_owned()),
        }
    }

    fn search_row(&mut self, ui: &mut Ui, rect: Rect) {
        // The most used control: as big as the row allows.
        let inner = rect
            .shrink2(vec2(PAD, 12.0))
            .with_max_y(rect.bottom() - 8.0);
        region(ui, "search", inner, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let size = vec2(112.0, inner.height());
                let new = widgets::button(
                    ui,
                    size,
                    ButtonKind::Secondary,
                    Some(Icon::Plus),
                    strings::NEW_SHORT,
                    CHROME_SCALE,
                );
                if new.clicked() {
                    self.open_new_competitor("");
                }
                self.si_chip(ui, inner.height());
                // Clear of the field's ✕: neither is hit for the other.
                ui.add_space(SI_CLEARANCE);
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
        // A group deleted in the portal takes its filter with it.
        if self
            .filter
            .as_deref()
            .is_some_and(|id| self.model.payment_group(id).is_none())
        {
            self.filter = None;
        }
        let mut chosen = None;
        region(ui, "chips", rect, |ui| {
            ScrollArea::horizontal()
                .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                .scroll_source(ScrollSource::ALL)
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.add_space(PAD);
                        if widgets::chip(
                            ui,
                            CHROME_SCALE,
                            None,
                            strings::ALL,
                            self.filter.is_none(),
                        )
                        .clicked()
                        {
                            chosen = Some(None);
                        }
                        for group in self.model.payment_groups() {
                            let selected = self.filter.as_deref() == Some(&group.id);
                            let swatch = group.color.map(color32);
                            if widgets::chip(ui, CHROME_SCALE, swatch, &group.name, selected)
                                .clicked()
                            {
                                chosen = Some(Some(group.id.clone()));
                            }
                        }
                        ui.add_space(GAP);
                    });
                });
        });
        if let Some(filter) = chosen {
            self.filter = filter;
            // A search narrowed to another group starts at its top.
            self.results_shown_for.clear();
        }
    }

    /// The open event is not today's and exactly one other is: its id and
    /// the label of the banner that opens it.
    fn event_to_offer(&self) -> Option<(String, String)> {
        let selected = self.model.selected_event().map(|event| event.id.as_str());
        self.todays_event()
            .filter(|event| Some(event.id.as_str()) != selected)
            .map(|event| (event.id.clone(), strings::open_today_event(&event.name)))
    }

    /// One tap opens today's event.
    fn todays_event_banner(&mut self, ui: &mut Ui, bar: Rect, id: String, label: &str) {
        ui.painter()
            .rect_filled(bar, 0, theme::tint(color::WARN, 0.35));
        let inner = bar.shrink2(vec2(PAD, GAP));
        let open = region(ui, "today", inner, |ui| {
            widgets::button(
                ui,
                inner.size(),
                ButtonKind::Warn,
                None,
                label,
                CHROME_SCALE,
            )
            .clicked()
        });
        if open {
            self.select_event(id);
        }
    }

    /// Runs the search when the query, the filter or the data changed. With
    /// a group chosen, only that group is searched.
    fn refresh_hits(&mut self) {
        let fresh = matches!(&self.hits, Some((text, filter, revision, _))
            if *text == self.query.text && *filter == self.filter && *revision == self.revision);
        if !fresh {
            let (text, filter) = (self.query.text.clone(), self.filter.clone());
            let hits = self.model.search(&text, filter_of(&filter));
            self.hits = hits.map(|hits| (text, filter, self.revision, hits));
        }
    }

    /// The list's columns: sized once for the longest names in the whole
    /// directory, so they stay put while the list scrolls or is searched.
    fn list_columns(&mut self, ui: &Ui, width: f32, s: f32) -> ListColumns {
        // shortcut: the longest by letter count stand in for the widest in
        // pixels (16 of each); measure every name if a column ever cuts one.
        const SAMPLES: usize = 16;
        if !matches!(&self.longest_names, Some((revision, ..)) if *revision == self.revision) {
            let longest = |name: fn(&or_core::Competitor) -> &String| {
                let mut names: Vec<&str> =
                    self.model.competitors().map(|c| name(c).as_str()).collect();
                if names.len() > SAMPLES {
                    names.select_nth_unstable_by_key(SAMPLES, |name| {
                        std::cmp::Reverse(name.chars().count())
                    });
                    names.truncate(SAMPLES);
                }
                names.into_iter().map(str::to_owned).collect::<Vec<_>>()
            };
            let (last, first) = (longest(|c| &c.last_name), longest(|c| &c.first_name));
            self.longest_names = Some((self.revision, last, first));
        }
        let (_, last, first) = self.longest_names.as_ref().expect("just filled");
        let courses = self
            .model
            .courses()
            .iter()
            .map(|course| course.name.as_str());
        let mut courses = courses.chain([strings::COURSE_UNDECIDED]);
        widgets::list_columns(ui, width, s, last, first, &mut courses)
    }

    fn list(&mut self, ui: &mut Ui, rows_rect: Rect, s: f32, columns: &ListColumns) {
        self.refresh_hits();
        let now = ui.input(|input| input.time);
        let saved = self.just_saved.as_mut().and_then(|(id, since)| {
            let age = now - *since.get_or_insert(now);
            (age < SAVED_TINT_SECONDS)
                .then(|| (id.clone(), 1.0 - (age / SAVED_TINT_SECONDS) as f32))
        });
        match &saved {
            Some(_) => ui.ctx().request_repaint(),
            None => self.just_saved = None,
        }
        let new_results = self.results_shown_for != self.query.text;
        if new_results {
            self.results_shown_for.clone_from(&self.query.text);
        }

        let model = &self.model;
        let hits = self.hits.as_ref().map(|(.., hits)| hits);
        let ids = hits.map_or(model.list(filter_of(&self.filter)), |hits| &hits.ids);

        let total = ids.len();
        let footer = match hits {
            None => strings::list_count(total),
            Some(hits) if hits.total > total => strings::search_limit(SEARCH_LIMIT),
            Some(_) => strings::found_count(total),
        };
        let row_height = columns.row_height;
        let mut opened = None;
        let mut offer_taken = false;
        // Nothing found: in a group, the search can go on among everyone; a
        // number nobody has can be the code of someone new. A card number
        // that found nobody is not such a code.
        let code = self.query.text.trim();
        let from_card = self.si_card.is_some_and(|card| card.to_string() == code);
        let offer = if hits.is_none() {
            None
        } else if self.filter.is_some() {
            Some((None, strings::SEARCH_EVERYONE.to_owned()))
        } else if !from_card && !code.is_empty() && code.bytes().all(|b| b.is_ascii_digit()) {
            Some((Some(Icon::Plus), strings::add_with_code(code)))
        } else {
            None
        };
        region(ui, "list", rows_rect, |ui| {
            ui.painter().rect_filled(rows_rect, 0, color::SURFACE);
            if total == 0 {
                offer_taken = empty_list(ui, rows_rect, hits.is_some(), offer.as_ref());
                return;
            }
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            // Each list keeps its own scroll position, so clearing the search
            // shows the default list where it was, on the next frame.
            let mut area = ScrollArea::vertical()
                .id_salt((hits.is_some(), &self.filter))
                .auto_shrink(false)
                .scroll_source(ScrollSource::ALL);
            if hits.is_some() && new_results {
                area = area.vertical_scroll_offset(0.0);
            }
            area.show_rows(ui, row_height, total + 1, |ui, range| {
                for position in range {
                    let Some(row) = ids.get(position).and_then(|idx| model.row(*idx)) else {
                        if position == total {
                            widgets::list_footer(ui, &footer);
                        } else {
                            ui.allocate_exact_size(
                                vec2(ui.available_width(), row_height),
                                Sense::hover(),
                            );
                        }
                        continue;
                    };
                    let id = row.competitor.id.as_str();
                    let (last_name, first_name) = names(&row);
                    let state = match &saved {
                        Some((saved_id, left)) if saved_id == id => RowState::JustSaved(*left),
                        _ => RowState::Normal,
                    };
                    let data = RowData {
                        eol: id,
                        last_name,
                        first_name,
                        group: row.tint.map(color32),
                        registered: row
                            .registration
                            .map(|_| row.course_name.unwrap_or(strings::COURSE_UNDECIDED)),
                        state,
                    };
                    if widgets::list_row(ui, s, columns, &data).clicked() {
                        opened = Some(id.to_owned());
                    }
                }
            });
        });

        if let Some(id) = opened {
            self.open_competitor(&id);
        }
        if offer_taken && self.filter.is_some() {
            self.filter = None;
        } else if offer_taken {
            let code = self.query.text.trim().to_owned();
            self.open_new_competitor(&code);
        }
    }

    fn registration_panel(&mut self, ui: &mut Ui, rect: Rect, landscape: bool, s: f32) {
        let Some(mut panel) = self.panel.take() else {
            return;
        };
        let wrong_date = self
            .model
            .selected_event()
            .filter(|event| event.date != self.today)
            .map(|event| date_text(event.date));
        let env = panel::Env {
            model: &self.model,
            s,
            landscape,
            this_year: self.today.year,
            wrong_date,
        };
        let action = panel::show(ui, rect, &mut panel, &env);
        self.panel = Some(panel);
        match action {
            Some(Action::Save) => self.save_panel(),
            Some(Action::Remove) => self.remove_registration(),
            Some(Action::Close) => self.close_panel(),
            Some(Action::Open(id)) => {
                self.panel = None;
                self.open_competitor(&id);
            }
            None => {}
        }
    }

    /// `(competitor id, time, name, course, cents)` of the newest registrations.
    fn recents(&self, count: usize) -> Vec<(String, String, String, String, i64)> {
        let model = &self.model;
        let line = |registration: &or_core::Registration| {
            let course = registration
                .course_id
                .as_ref()
                .and_then(|id| model.courses().iter().find(|course| course.id == *id))
                .map_or(strings::COURSE_UNDECIDED, |course| course.name.as_str());
            (
                registration.competitor_id.clone(),
                hhmm(registration.changed_at_ms),
                self.display_name(&registration.competitor_id),
                course.to_owned(),
                registration.paid_cents,
            )
        };
        model.registrations().iter().take(count).map(line).collect()
    }

    /// The recents under the list: the last four registrations, each with
    /// the running total it ends, or collapsed to one line.
    fn recents_strip(&mut self, ui: &mut Ui, regions: &layout::Regions, s: f32) {
        let (rect, landscape, row) = (regions.dock, regions.landscape, regions.recents_row());
        ui.painter().rect_filled(rect, 0, color::SURFACE);
        ui.painter().hline(
            rect.x_range(),
            rect.top() + 0.5,
            Stroke::new(1.0, color::LINE_STRONG),
        );
        let size = theme::secondary_size(s).min(26.0);
        let count = self.model.registrations().len();
        let totals = self.model.totals();
        let lines = self.recents(RECENTS_SHOWN);

        if !regions.recents_expanded {
            // Collapsed: the newest line, then the running totals.
            let response = widgets::tap_target(ui, rect, Sense::click());
            response.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    true,
                    strings::recent_registrations(count),
                )
            });
            let painter = ui.painter();
            let y = rect.center().y;
            icons::paint(
                painter,
                Icon::ChevronUp,
                pos2(rect.right() - PAD - 10.0, y),
                20.0,
                color::INK_700,
            );
            let sums: Vec<String> = (2..=count.min(4))
                .map(|n| {
                    format!(
                        "{n}: {}",
                        strings::eur(totals[n - 2]).trim_end_matches(" €")
                    )
                })
                .collect();
            let sums = painter.text(
                pos2(rect.right() - PAD - 36.0, y),
                Align2::RIGHT_CENTER,
                sums.join("   "),
                theme::mono(size.min(20.0)),
                color::INK_700,
            );
            // `(text, is a number)`
            let newest = match lines.first() {
                Some((_, time, name, course, cents)) => vec![
                    (format!("{time} "), true),
                    (format!(" {name} · {course} · "), false),
                    (strings::eur(*cents), true),
                ],
                None => vec![(strings::RECENTS_EMPTY.to_owned(), false)],
            };
            let mut job = egui::text::LayoutJob::default();
            for (text, number) in newest {
                let font = if number {
                    theme::mono(size)
                } else {
                    regular(size)
                };
                let format = egui::TextFormat::simple(font, color::INK_900);
                job.append(&text, 0.0, format);
            }
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            job.wrap.max_width = sums.left() - 2.0 * PAD - rect.left();
            let galley = painter.layout_job(job);
            painter.galley(
                pos2(rect.left() + PAD, y - galley.size().y / 2.0),
                galley,
                color::INK_900,
            );
            if response.clicked() {
                self.recents_expanded = true;
                self.keyboard_open = false;
            }
            return;
        }

        let (header, _) = rect.split_top_bottom_at_y(rect.top() + RECENTS_HEADER);
        match widgets::recents_header(ui, header, count, Some(Icon::ChevronDown)) {
            Some(RecentsAction::SeeAll) => self.screen = Screen::Registrations,
            Some(RecentsAction::Collapse) => self.recents_expanded = false,
            None => {}
        }
        if count == 0 {
            empty_note(
                ui,
                pos2(rect.left() + PAD, header.bottom() + GAP),
                strings::RECENTS_EMPTY,
            );
        }
        // Newest first, down each column: one column in portrait, two in landscape.
        let columns = layout::recents_columns(landscape);
        let rows = RECENTS_SHOWN.div_ceil(columns);
        let width = rect.width() / columns as f32;
        for column in 1..columns {
            let x = rect.left() + column as f32 * width;
            ui.painter()
                .vline(x, header.bottom()..=rect.bottom(), theme::divider());
        }
        let mut opened = None;
        for (index, (id, time, name, course, cents)) in lines.iter().enumerate() {
            let min = pos2(
                rect.left() + (index / rows) as f32 * width,
                header.bottom() + (index % rows) as f32 * row,
            );
            let line = Rect::from_min_size(min, vec2(width, row));
            // Left: the registration. Right: the running total it ends.
            let (entry_rect, total_rect) = line.split_left_right_at_fraction(0.6);
            if recents_tap(ui, line, name, course) {
                opened = Some(id.clone());
            }
            if self.is_just_saved(id) {
                ui.painter().rect_filled(line, 0, color::SUCCESS_TINT);
            }
            widgets::recents_line(ui, entry_rect, s, (time, name, course, *cents), false);
            if index > 0 {
                widgets::subtotal_line(ui, total_rect, s, index + 1, totals[index - 1]);
            }
        }
        if let Some(id) = opened {
            self.open_competitor(&id);
        }
    }

    fn is_just_saved(&self, competitor_id: &str) -> bool {
        self.just_saved
            .as_ref()
            .is_some_and(|(id, _)| id == competitor_id)
    }
}

fn filter_of(filter: &Option<String>) -> Filter<'_> {
    filter.as_deref().map_or(Filter::All, Filter::Group)
}

pub(crate) fn color32(color: or_core::Color) -> Color32 {
    let [r, g, b] = color.0;
    Color32::from_rgb(r, g, b)
}

/// The names to show; someone added at the desk has none yet.
pub(crate) fn names<'a>(row: &RowView<'a>) -> (&'a str, &'a str) {
    let competitor = row.competitor;
    if competitor.last_name.is_empty() && competitor.first_name.is_empty() {
        (strings::UNNAMED, "")
    } else {
        (&competitor.last_name, &competitor.first_name)
    }
}

fn sync_chip<'a>(status: Option<&SyncStatus>, last_ok: Option<&'a str>) -> (SyncState<'a>, usize) {
    // Before the first report, and while not paired, nothing is being sent.
    let Some(status) = status else {
        return (SyncState::Offline, 0);
    };
    let state = match (status.blocker, status.link) {
        // The portal refuses this tablet: said on the chip, the desk works on.
        (Some(Blocker::NeedsPairing), _) => SyncState::Error(strings::CHIP_PAIR_AGAIN),
        (Some(Blocker::NeedsUpdate), _) => SyncState::Error(strings::CHIP_UPDATE),
        (_, Link::Syncing) => SyncState::Syncing,
        (_, Link::Online) => SyncState::Synced(last_ok.unwrap_or("–")),
        (_, Link::Offline) => SyncState::Offline,
    };
    (state, status.pending as usize)
}

fn empty_note(ui: &Ui, at: egui::Pos2, text: &str) {
    ui.painter().text(
        at,
        Align2::LEFT_TOP,
        text,
        regular(CHROME_FONT),
        color::INK_500,
    );
}

/// Nothing to list. `offer` is a way on (search everyone, add this code) as a
/// button with its icon and label: returns true when it was tapped.
fn empty_list(
    ui: &mut Ui,
    rect: Rect,
    searching: bool,
    offer: Option<&(Option<Icon>, String)>,
) -> bool {
    let message = if searching {
        strings::NO_COMPETITORS_FOUND
    } else {
        strings::LIST_EMPTY
    };
    let galley = ui.painter().layout(
        message.to_owned(),
        regular(CHROME_FONT),
        color::INK_500,
        rect.width() - 2.0 * PAD,
    );
    // Under the keyboard the list is short: the button has to fit below the message.
    let top = rect.top() + (0.25 * rect.height()).min(96.0);
    let bottom = top + galley.size().y;
    ui.painter().galley(
        pos2(rect.center().x - galley.size().x / 2.0, top),
        galley,
        color::INK_500,
    );

    let Some((icon, label)) = offer else {
        return false;
    };
    let size = vec2((rect.width() - 2.0 * PAD).min(480.0), 56.0);
    let button = Rect::from_min_size(pos2(rect.center().x - size.x / 2.0, bottom + PAD), size);
    region(ui, "add", button, |ui| {
        widgets::button(ui, size, ButtonKind::Secondary, *icon, label, CHROME_SCALE).clicked()
    })
}

/// A recents line opens that person. Its name for screen readers and tests
/// differs from the list row's, which carries the plain name.
fn recents_tap(ui: &mut Ui, rect: Rect, name: &str, course: &str) -> bool {
    let response = widgets::tap_target(ui, rect, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{name} · {course}"))
    });
    if response.is_pointer_button_down_on() {
        ui.painter()
            .rect_filled(rect, 0, Color32::from_black_alpha(20));
    }
    response.clicked()
}

/// A dim line of text for the panel and the lists.
pub(crate) fn caption(ui: &mut Ui, text: &str, ink: Color32) {
    ui.label(
        egui::RichText::new(text)
            .font(regular(theme::CAPTION_FONT))
            .color(ink),
    );
}
