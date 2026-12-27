//! The main screen (docs/rewrite/research/06-ux.md §2): header, search, filter
//! chips, the list as a table and a strip of recents under it. Registering someone replaces all of
//! it with the registration screen (`panel`).

use egui::scroll_area::{ScrollBarVisibility, ScrollSource};
use egui::{
    Align, Align2, Color32, Key, Layout, Rect, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2,
};
use or_core::text::{fold, tokens};
use or_core::{Filter, RowView, SEARCH_LIMIT};
use or_store::KeyboardMode;
use or_sync::{Blocker, Link, SyncStatus};

use crate::app::{App, Screen, date_text, hhmm};
use crate::icons::{self, Icon};
use crate::keyboard::{self, KeyAction, KeyLayout, Query};
use crate::layout::{self, LayoutInput, RECENTS_HEADER, RECENTS_ROW, RECENTS_SHOWN};
use crate::panel::{self, Action};
use crate::strings;
use crate::theme::{self, CHROME_FONT, CHROME_SCALE, GAP, PAD, color, regular};
use crate::widgets::{
    self, ButtonKind, Header, HeaderAction, Marks, RecentsAction, RowData, RowState, SearchAction,
    SiState, SyncState, region,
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
            let above_save = screen.with_max_y(screen.bottom() - layout::PANEL_FOOTER);
            return self.show_toast(ui, above_save);
        }
        let regions = layout::regions(&LayoutInput {
            screen,
            keyboard_open: self.keyboard_open && self.settings.keyboard == KeyboardMode::App,
            recents_expanded: self.recents_expanded,
            row_height: layout::row_height(s),
        });
        ui.painter().rect_filled(
            Rect::from_min_max(regions.search.min, regions.list.max),
            0,
            color::SURFACE,
        );

        self.header(ui, regions.header);
        self.search_row(ui, regions.search);
        self.chips_row(ui, regions.chips);
        let table = regions.table_header.union(regions.list);
        let table = self.todays_event_banner(ui, table);
        let (titles, rows) = table.split_top_bottom_at_y(table.top() + layout::TABLE_HEADER);
        widgets::list_header(ui, titles, s);
        self.list(ui, rows, s);

        if let Some(rect) = regions.keyboard {
            for action in keyboard::keyboard(ui, rect, KeyLayout::Search, &mut self.keys) {
                if action == KeyAction::Hide {
                    self.keyboard_open = false;
                }
                self.query.apply(action);
            }
        }

        if regions.dock.height() > 0.0 {
            self.recents_strip(ui, regions.dock, landscape, s);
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

    /// The open event is not today's and exactly one other is: one tap fixes it.
    /// Returns what is left of the list region.
    fn todays_event_banner(&mut self, ui: &mut Ui, list: Rect) -> Rect {
        let selected = self.model.selected_event().map(|event| event.id.as_str());
        let Some(event) = self
            .todays_event()
            .filter(|event| Some(event.id.as_str()) != selected)
        else {
            return list;
        };
        let (id, label) = (event.id.clone(), strings::open_today_event(&event.name));
        let (bar, rest) = list.split_top_bottom_at_y(list.top() + 64.0);
        ui.painter()
            .rect_filled(bar, 0, theme::tint(color::WARN, 0.35));
        let inner = bar.shrink2(vec2(PAD, GAP));
        let open = region(ui, "today", inner, |ui| {
            widgets::button(
                ui,
                inner.size(),
                ButtonKind::Warn,
                None,
                &label,
                CHROME_SCALE,
            )
            .clicked()
        });
        if open {
            self.select_event(id);
        }
        rest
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

    /// Which payment group each listed person is tagged with: the first one
    /// in portal order that has a colour (G4, what used to tint the row).
    // or-core gives a row the colour but not the group: the names come from the group lists.
    fn refresh_group_tags(&mut self) {
        if matches!(&self.group_tags, Some((revision, _, _)) if *revision == self.revision) {
            return;
        }
        let mut groups = Vec::new();
        let mut tags = std::collections::HashMap::new();
        for group in self.model.payment_groups() {
            let Some(color) = group.color else { continue };
            for idx in self.model.list(Filter::Group(&group.id)) {
                tags.entry(*idx).or_insert(groups.len());
            }
            groups.push((group.name.clone(), color32(color)));
        }
        self.group_tags = Some((self.revision, groups, tags));
    }

    fn list(&mut self, ui: &mut Ui, rows_rect: Rect, s: f32) {
        self.refresh_hits();
        self.refresh_group_tags();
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
        let query_tokens = if hits.is_some() {
            tokens(&self.query.text)
        } else {
            Vec::new()
        };
        let group_tags = self.group_tags.as_ref();

        let total = ids.len();
        let footer = match hits {
            None => strings::list_count(total),
            Some(hits) if hits.total > total => strings::search_limit(SEARCH_LIMIT),
            Some(_) => strings::found_count(total),
        };
        let row_height = layout::row_height(s);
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
                    let (marks, si) = search_marks(&query_tokens, &row);
                    let birth_year = row.birth.map(|birth| birth.year().to_string());
                    let state = match &saved {
                        Some((saved_id, left)) if saved_id == id => RowState::JustSaved(*left),
                        _ => RowState::Normal,
                    };
                    let group = group_tags
                        .filter(|_| row.tint.is_some())
                        .and_then(|(_, groups, tags)| groups.get(*tags.get(&ids[position])?))
                        .map(|(name, color)| (name.as_str(), Some(*color)));
                    let data = RowData {
                        eol: id,
                        last_name,
                        first_name,
                        birth_year: birth_year.as_deref().unwrap_or(""),
                        club: &row.competitor.club,
                        si: si.unwrap_or(""),
                        group,
                        registered: row
                            .registration
                            .map(|_| row.course_name.unwrap_or(strings::COURSE_UNDECIDED)),
                        marks,
                        state,
                    };
                    if widgets::list_row(ui, s, &data).clicked() {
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
    fn recents_strip(&mut self, ui: &mut Ui, rect: Rect, landscape: bool, s: f32) {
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

        if rect.height() <= RECENTS_ROW {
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
                sums.join("    "),
                regular(size.min(20.0)),
                color::INK_700,
            );
            let newest = match lines.first() {
                Some((_, time, name, course, cents)) => {
                    format!("{time}  {name} · {course} · {}", strings::eur(*cents))
                }
                None => strings::RECENTS_EMPTY.to_owned(),
            };
            let mut job =
                egui::text::LayoutJob::simple_singleline(newest, regular(size), color::INK_900);
            job.wrap =
                egui::text::TextWrapping::truncate_at_width(sums.left() - 2.0 * PAD - rect.left());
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
                header.bottom() + (index % rows) as f32 * RECENTS_ROW,
            );
            let line = Rect::from_min_size(min, vec2(width, RECENTS_ROW));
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

/// Which leading characters to mark: each query token marks the first field
/// (EOL, last name, first name, SI card) that starts with it. A match further
/// inside a name ("liis" in Mari-Liis) lists the row without a mark.
fn search_marks<'a>(query_tokens: &[String], row: &RowView<'a>) -> (Marks, Option<&'a str>) {
    let mut marks = Marks::default();
    let mut si = None;
    let competitor = row.competitor;
    for token in query_tokens {
        let length = token.chars().count();
        let starts = |field: &str| fold(field).starts_with(token.as_str());
        if marks.eol == 0 && starts(&competitor.id) {
            marks.eol = length;
        } else if marks.last_name == 0 && starts(&competitor.last_name) {
            marks.last_name = length;
        } else if marks.first_name == 0 && starts(&competitor.first_name) {
            marks.first_name = length;
        } else if let Some(card) = competitor
            .si_cards
            .iter()
            .find(|card| si.is_none() && starts(card))
        {
            marks.si = length;
            si = Some(card.as_str());
        }
    }
    (marks, si)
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
