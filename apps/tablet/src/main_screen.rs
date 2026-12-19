//! The main screen (docs/rewrite/research/06-ux.md §2): header, search, filter
//! chips, the list with quick jump, recents, and the docked registration panel.

use egui::scroll_area::{ScrollBarVisibility, ScrollSource};
use egui::{
    Align, Align2, Color32, Key, Layout, Rect, ScrollArea, Sense, Stroke, Ui, Vec2, pos2, vec2,
};
use or_core::text::{fold, jump_prefix, tokens};
use or_core::{Filter, RowView, SEARCH_LIMIT};
use or_store::KeyboardMode;
use or_sync::{Blocker, Link, SyncStatus};

use crate::app::{App, Screen, date_text, hhmm};
use crate::icons::{self, Icon};
use crate::keyboard::{self, KeyAction, KeyLayout, Query};
use crate::layout::{self, LayoutInput, RECENTS_HEADER, RECENTS_ROW};
use crate::panel::{self, Action};
use crate::strings;
use crate::theme::{self, CHROME_FONT, CHROME_SCALE, GAP, PAD, color, regular};
use crate::widgets::{
    self, ButtonKind, Header, HeaderAction, JumpAction, Marks, RecentsAction, RowData, RowState,
    SearchAction, SiState, SyncState, region,
};

/// How long a saved row stays tinted.
const SAVED_TINT_SECONDS: f64 = 2.5;

impl App {
    pub(crate) fn main_screen(&mut self, ui: &mut Ui) {
        let s = self.text_scale();
        let screen = ui.max_rect();
        let landscape = layout::is_landscape(screen.size());
        self.hardware_keys(ui);
        let regions = layout::regions(&LayoutInput {
            screen,
            keyboard_open: self.keyboard_open && self.settings.keyboard == KeyboardMode::App,
            query_empty: self.query.text.is_empty(),
            recents_expanded: self.recents_expanded,
            sheet_height: self
                .panel
                .as_ref()
                .filter(|_| !landscape)
                .map(|panel| panel.sheet_height),
        });

        self.header(ui, regions.header);
        self.search_row(ui, regions.search);
        if let Some(chips) = regions.chips {
            self.chips_row(ui, chips);
        }
        let rows = self.todays_event_banner(ui, regions.list);
        self.list(ui, rows, regions.browse, s);

        if let Some(rect) = regions.keyboard {
            for action in keyboard::keyboard(ui, rect, KeyLayout::Search, &mut self.keys) {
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
        if self.panel.is_some() {
            self.registration_panel(ui, regions.dock, landscape, s);
        } else if landscape {
            self.recents_column(ui, regions.dock, s);
        } else {
            self.recents_strip(ui, regions.dock, s);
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
                .and_then(|(_, _, hits)| hits.ids.first().copied());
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

    /// Where the header's buttons arrive. An open panel stays as it is behind
    /// the other screens.
    pub(crate) fn header_action(&mut self, action: HeaderAction) {
        self.keyboard_open = false;
        match action {
            HeaderAction::Event => self.screen = Screen::Events,
            // The sync details are the top of the settings.
            HeaderAction::Settings | HeaderAction::Sync => self.open_settings(),
            HeaderAction::Info => self.screen = Screen::Info,
        }
    }

    /// The SI chip: a card that waits is opened by a tap; otherwise the tap
    /// says whether a reader is there (the serial thread looks for one by itself).
    fn si_chip(&mut self, ui: &mut Ui) {
        let card = self
            .si_card
            .filter(|_| self.si_waiting)
            .map(|card| card.to_string());
        let state = match (&card, &self.si_port) {
            (Some(card), _) => SiState::Card(card),
            (None, Some(_)) => SiState::Ready,
            (None, None) => SiState::Disconnected,
        };
        if !widgets::si_chip(ui, state).clicked() {
            return;
        }
        match (self.si_card.filter(|_| self.si_waiting), &self.si_port) {
            (Some(card), _) => self.read_card(card),
            (None, Some(port)) => self.notify(strings::si_reader_on(port)),
            (None, None) => self.notify(strings::SI_NOT_CONNECTED.to_owned()),
        }
    }

    fn search_row(&mut self, ui: &mut Ui, rect: Rect) {
        let inner = rect.shrink2(vec2(GAP, (rect.height() - theme::TOUCH_MIN) / 2.0));
        region(ui, "search", inner, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let size = vec2(104.0, inner.height());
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
                self.si_chip(ui);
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
                        ui.add_space(GAP);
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
        if let Some(filter) = chosen
            && filter != self.filter
        {
            self.filter = filter;
            self.jump.close();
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
        let inner = bar.shrink2(vec2(GAP, GAP));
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

    /// Runs the search when the query or the data changed. Always over the
    /// whole directory: the chip only filters the default list.
    fn refresh_hits(&mut self) {
        let fresh = matches!(&self.hits, Some((text, revision, _)) if *text == self.query.text && *revision == self.revision);
        if !fresh {
            self.hits = self
                .model
                .search(&self.query.text, Filter::All)
                .map(|hits| (self.query.text.clone(), self.revision, hits));
        }
    }

    fn refresh_jump_index(&mut self) {
        let fresh = matches!(&self.jump_index, Some((filter, revision, _)) if *filter == self.filter && *revision == self.revision);
        if !fresh {
            let index = self
                .model
                .jump_index(self.model.list(filter_of(&self.filter)));
            self.jump.retain(&index);
            self.jump_index = Some((self.filter.clone(), self.revision, index));
        }
    }

    fn list(&mut self, ui: &mut Ui, rect: Rect, browse: bool, s: f32) {
        self.refresh_hits();
        if browse {
            self.refresh_jump_index();
        }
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
        let scroll_to_row = self.scroll_to_row.take();
        let new_results = self.results_shown_for != self.query.text;
        if new_results {
            self.results_shown_for.clone_from(&self.query.text);
        }

        let model = &self.model;
        let hits = self.hits.as_ref().map(|(_, _, hits)| hits);
        let ids = hits.map_or(model.list(filter_of(&self.filter)), |hits| &hits.ids);
        let query_tokens = if hits.is_some() {
            tokens(&self.query.text)
        } else {
            Vec::new()
        };
        let open_id = self
            .panel
            .as_ref()
            .map(|panel| panel.draft.competitor_id().trim());

        // Quick jump: the letters, or the chosen letter's two-letter prefixes.
        let jump_index = self
            .jump_index
            .as_ref()
            .filter(|_| browse && hits.is_none())
            .map(|(_, _, index)| index);
        let jump_selected = self.jump.selected().filter(|_| jump_index.is_some());
        let jump_letter = jump_selected.and_then(|key| {
            jump_index?
                .letters
                .iter()
                .find(|letter| key.starts_with(letter.letter.as_str()))
        });
        let jump_keys: Vec<&str> = match (jump_index, jump_letter) {
            (_, Some(letter)) => letter
                .prefixes
                .iter()
                .map(|(prefix, _)| prefix.as_str())
                .collect(),
            (Some(index), None) => index
                .letters
                .iter()
                .map(|letter| letter.letter.as_str())
                .collect(),
            (None, None) => Vec::new(),
        };
        // What is left of the list above a tall sheet has no room for the letters.
        let jump_keys = if rect.height() < 5.0 * layout::QUICK_JUMP_CELL.y {
            Vec::new()
        } else {
            jump_keys
        };
        let back = jump_letter.is_some() && !jump_keys.is_empty();
        let (rows_rect, jump_rect) =
            layout::split_quick_jump(rect, jump_keys.len() + usize::from(back));

        let total = ids.len();
        let footer = match hits {
            None => strings::list_count(total),
            Some(hits) if hits.total > total => strings::search_limit(SEARCH_LIMIT),
            Some(_) => strings::found_count(total),
        };
        let row_height = layout::row_height(s);
        let mut opened = None;
        let mut add_code = None;
        region(ui, "list", rows_rect, |ui| {
            ui.painter().rect_filled(rows_rect, 0, color::SURFACE);
            if total == 0 {
                // A card number that found nobody is not a code to add someone under.
                let from_card = self.si_card.is_some_and(|card| card.to_string() == self.query.text.trim());
                add_code = empty_list(ui, rows_rect, hits.is_some(), !from_card, &self.query.text);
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
            } else if let Some(row) = scroll_to_row {
                area = area.vertical_scroll_offset(row as f32 * row_height);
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
                    let (mut marks, si) = search_marks(&query_tokens, &row);
                    if let Some(key) = jump_selected {
                        let length = key.chars().count();
                        if jump_prefix(last_name, length).as_deref() == Some(key) {
                            marks.last_name = length;
                        }
                    }
                    let birth_year = row
                        .birth
                        .filter(|_| hits.is_some())
                        .map(|birth| birth.year().to_string());
                    let state = match &saved {
                        _ if open_id == Some(id) => RowState::Open,
                        Some((saved_id, left)) if saved_id == id => RowState::JustSaved(*left),
                        _ => RowState::Normal,
                    };
                    let data = RowData {
                        eol: id,
                        last_name,
                        first_name,
                        birth_year: birth_year.as_deref().unwrap_or(""),
                        club: if hits.is_some() {
                            &row.competitor.club
                        } else {
                            ""
                        },
                        si: si.unwrap_or(""),
                        group_color: row.tint.map(color32),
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

        let mut jump_tap = None;
        if !jump_keys.is_empty() {
            let cells: Vec<String> = jump_keys.iter().map(|key| title_case(key)).collect();
            let cells: Vec<&str> = cells.iter().map(String::as_str).collect();
            let active =
                jump_selected.and_then(|key| jump_keys.iter().position(|cell| *cell == key));
            jump_tap = match widgets::quick_jump(ui, jump_rect, &cells, back, active) {
                Some(JumpAction::Cell(cell)) => Some(Some(jump_keys[cell].to_owned())),
                Some(JumpAction::Back) => Some(None),
                None => None,
            };
        }

        match jump_tap {
            Some(Some(key)) => {
                if let Some((_, _, index)) = &self.jump_index {
                    self.scroll_to_row = self.jump.tap(&key, index);
                    ui.ctx().request_repaint();
                }
            }
            Some(None) => self.jump.close(),
            None => {}
        }
        if let Some(id) = opened {
            self.open_competitor(&id);
        }
        if let Some(code) = add_code {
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

    /// Landscape: recents fill the right column, running totals as receipt-style lines.
    fn recents_column(&mut self, ui: &mut Ui, rect: Rect, s: f32) {
        ui.painter().rect_filled(rect, 0, color::SURFACE);
        ui.painter().vline(
            rect.left() + 0.5,
            rect.y_range(),
            Stroke::new(1.0, color::LINE),
        );
        let (header, _) = rect.split_top_bottom_at_y(rect.top() + 64.0);
        let count = self.model.registrations().len();
        if widgets::recents_header(ui, header, count, None).is_some() {
            self.screen = Screen::Registrations;
        }
        ui.painter().hline(
            rect.x_range(),
            header.bottom() - 0.5,
            Stroke::new(1.0, color::LINE),
        );
        if count == 0 {
            empty_note(
                ui,
                pos2(rect.left() + PAD, header.bottom() + PAD),
                strings::RECENTS_EMPTY,
            );
            return;
        }

        let totals = self.model.totals();
        let lines = self.recents((rect.height() / RECENTS_ROW) as usize);
        let line = |y: f32, height: f32| {
            Rect::from_min_max(pos2(rect.left() + 1.0, y), pos2(rect.right(), y + height))
        };
        let mut y = header.bottom();
        let mut opened = None;
        for (index, (id, time, name, course, cents)) in lines.iter().enumerate() {
            if y + RECENTS_ROW > rect.bottom() {
                break;
            }
            let row = line(y, RECENTS_ROW);
            if recents_tap(ui, row, name, course) {
                opened = Some(id.clone());
            }
            widgets::recents_line(
                ui,
                row,
                s,
                (time, name, course, *cents),
                self.is_just_saved(id),
            );
            y += RECENTS_ROW;
            if (1..4).contains(&index) && y + 32.0 <= rect.bottom() {
                widgets::subtotal_line(ui, line(y, 32.0), s, index + 1, totals[index - 1]);
                y += 32.0;
            }
        }
        if let Some(id) = opened {
            self.open_competitor(&id);
        }
    }

    /// Portrait: recents under the list, four lines or collapsed to one.
    fn recents_strip(&mut self, ui: &mut Ui, rect: Rect, s: f32) {
        ui.painter().rect_filled(rect, 0, color::SURFACE);
        ui.painter().hline(
            rect.x_range(),
            rect.top() + 0.5,
            Stroke::new(1.0, color::LINE_STRONG),
        );
        let size = theme::secondary_size(s).min(26.0);
        let count = self.model.registrations().len();
        let totals = self.model.totals();
        let lines = self.recents(4);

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
        let mut opened = None;
        for (index, (id, time, name, course, cents)) in lines.iter().enumerate() {
            let y = header.bottom() + index as f32 * RECENTS_ROW;
            let line =
                Rect::from_min_max(pos2(rect.left(), y), pos2(rect.right(), y + RECENTS_ROW));
            // Left: the registration. Right: the running total it ends.
            let (entry_rect, total_rect) = line.split_left_right_at_fraction(0.6);
            if recents_tap(ui, line, name, course) {
                opened = Some(id.clone());
            }
            if self.is_just_saved(id) {
                ui.painter().rect_filled(line, 0, color::PRIMARY_TINT);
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

/// `KA` as the quick-jump cell shows it: `Ka`.
fn title_case(key: &str) -> String {
    let mut chars = key.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_string() + &chars.as_str().to_lowercase()
    })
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

/// Nothing to list. For a search by number that found nobody, offers to add
/// that code: returns it when the button was tapped.
fn empty_list(ui: &mut Ui, rect: Rect, searching: bool, offer_add: bool, query: &str) -> Option<String> {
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
    let top = rect.top() + (0.25 * rect.height()).min(96.0);
    let bottom = top + galley.size().y;
    ui.painter().galley(
        pos2(rect.center().x - galley.size().x / 2.0, top),
        galley,
        color::INK_500,
    );

    let code = query.trim();
    if !searching || !offer_add || code.is_empty() || !code.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let size = vec2((rect.width() - 2.0 * PAD).min(480.0), 56.0);
    let button = Rect::from_min_size(pos2(rect.center().x - size.x / 2.0, bottom + PAD), size);
    let label = strings::add_with_code(code);
    region(ui, "add", button, |ui| {
        widgets::button(
            ui,
            size,
            ButtonKind::Secondary,
            Some(Icon::Plus),
            &label,
            CHROME_SCALE,
        )
        .clicked()
    })
    .then(|| code.to_owned())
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
