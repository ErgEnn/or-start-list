//! The app: the threads' inbox, the clock, which screen is up, and the save
//! flow (docs/rewrite/design.md 3.1, 3.2). The screens themselves are
//! `impl App` blocks, one file each (`main_screen`, `events`, `setup`,
//! `settings`, `info`, `registrations`), and the panel in `panel`.
//!
//! The UI thread owns the model and never touches disk or network: it sends
//! commands to the store and sync threads and reads their answers from one inbox.

use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::mpsc::{self, Receiver};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use egui::{Align2, Context, Rect, Ui, vec2};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use or_core::{
    Change, CompetitorIdx, Date, Draft, Event, Filter, Hits, LocalEvent, Model, Registration,
};
use or_si::{SiEvent, SiHandle};
use or_store::{KeyboardMode, Setting, Settings, StoreEvent, StoreHandle};
use or_sync::{SyncEvent, SyncHandle, SyncStatus};

use crate::keyboard::{KeyboardState, Query};
use crate::panel::Panel;
use crate::setup::Setup;
use crate::strings;
use crate::theme::{self, CHROME_SCALE, GAP, color, regular, semibold};
use crate::widgets::{self, ButtonKind};

/// What the other threads tell the UI. Their sinks only send one of these and
/// ask for a repaint.
pub enum Msg {
    Store(StoreEvent),
    Sync(SyncEvent),
    Si(SiEvent),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Main,
    /// Event selection. Also shown whenever no event is selected.
    Events,
    /// Pairing: by itself on the first run, later from settings.
    Setup,
    /// Sync status first, then the settings.
    Settings,
    Info,
    /// Every registration of the selected event.
    Registrations,
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Set by the release build.
pub const BUILD: Option<&str> = option_env!("BUILD_NUMBER");

#[derive(Debug, PartialEq, Eq)]
pub enum Phase {
    /// Until the store thread reports `Loaded`.
    Loading,
    Ready,
    /// The data directory cannot be used, or the store thread died.
    Stopped(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SaveKind {
    /// Save in the registration panel.
    Panel,
    /// "Remove registration" in the panel.
    Remove,
    /// Undo from the toast.
    Undo,
}

/// A save the store has not answered yet.
struct InFlight {
    token: u64,
    kind: SaveKind,
    competitor_id: String,
    /// The registration as it was before this save: what Undo goes back to.
    previous: Option<Registration>,
}

pub struct Toast {
    pub message: String,
    /// What the `Võta tagasi` button records.
    pub undo: Option<LocalEvent>,
    since: Option<f64>,
}

pub struct App {
    inbox: Receiver<Msg>,
    pub store: StoreHandle,
    store_thread: Option<JoinHandle<()>>,
    /// Starts the sync thread once the store has loaded (it reads the database).
    start_sync: Option<Box<dyn FnOnce(StoreHandle) -> SyncHandle>>,
    /// `None` until loaded, and in tests.
    pub sync: Option<SyncHandle>,
    /// Held so the serial thread lives as long as the app. `None` in tests.
    si: Option<SiHandle>,
    /// Milliseconds since the Unix epoch.
    clock: fn() -> i64,

    pub phase: Phase,
    pub model: Model,
    pub settings: Settings,
    pub sync_status: Option<SyncStatus>,
    /// Saves are in the database but the second copy (journal.jsonl) is not being written.
    pub journal_error: Option<String>,
    /// Shown in settings. Empty in tests.
    pub data_dir: PathBuf,
    /// The serial port of the SI station, while one is connected.
    pub si_port: Option<String>,
    /// The card read last.
    pub si_card: Option<u32>,
    /// That card could not be opened yet: it waits on the SI chip for a tap.
    pub si_waiting: bool,
    /// The date in Europe/Tallinn.
    pub today: Date,
    /// Goes up whenever the model changes; cached search results follow it.
    pub(crate) revision: u64,

    pub screen: Screen,
    pub query: Query,
    /// The search field is active. The in-app keyboard shows unless the
    /// setting says a hardware or system keyboard is used.
    pub keyboard_open: bool,
    /// The selected filter chip: a payment group id, `None` for "Kõik".
    pub filter: Option<String>,
    pub recents_expanded: bool,
    pub panel: Option<Panel>,
    pub toast: Option<Toast>,
    /// Events screen: the not-today event waiting for "open anyway".
    pub(crate) confirm_event: Option<String>,
    pub setup: Setup,
    /// Which info page is shown.
    pub(crate) info_page: usize,
    /// Settings: "Laadi kõik uuesti" waits for its confirmation.
    pub(crate) confirm_refresh: bool,
    /// Settings was just opened: show it from its top.
    pub(crate) scroll_top: bool,

    in_flight: Vec<InFlight>,
    next_token: u64,
    /// The row to tint green, and since when.
    pub(crate) just_saved: Option<(String, Option<f64>)>,
    pub(crate) hits: Option<(String, Option<String>, u64, Hits)>,
    /// For this revision: the tagged payment groups (name, colour) and which
    /// of them each listed person shows.
    #[allow(clippy::type_complexity)]
    pub(crate) group_tags: Option<(
        u64,
        Vec<(String, egui::Color32)>,
        std::collections::HashMap<CompetitorIdx, usize>,
    )>,
    /// The query the search list was last scrolled to the top for.
    pub(crate) results_shown_for: String,
    pub(crate) keys: KeyboardState,
}

static TALLINN: LazyLock<TimeZone> =
    LazyLock::new(|| TimeZone::get("Europe/Tallinn").unwrap_or_else(|_| TimeZone::system()));

pub(crate) fn tallinn(ms: i64) -> jiff::ZonedDateTime {
    Timestamp::from_millisecond(ms)
        .unwrap_or(Timestamp::UNIX_EPOCH)
        .to_zoned_datetime(TALLINN.clone())
}

/// The calendar date in Estonia at this instant.
pub fn date_of(ms: i64) -> Date {
    let at = tallinn(ms);
    Date {
        year: at.year(),
        month: at.month() as u8,
        day: at.day() as u8,
    }
}

/// `14:32`, Estonian time.
pub fn hhmm(ms: i64) -> String {
    let at = tallinn(ms);
    format!("{:02}:{:02}", at.hour(), at.minute())
}

pub fn date_text(date: Date) -> String {
    strings::date(date.year, date.month, date.day)
}

pub fn system_clock() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64)
}

/// `{local app data}/or-start-list` (design.md 3.3).
pub fn data_dir() -> PathBuf {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else {
        var("XDG_DATA_HOME").or_else(|| std::env::home_dir().map(|home| home.join(".local/share")))
    };
    base.unwrap_or_else(std::env::temp_dir)
        .join("or-start-list")
}

impl App {
    /// The real wiring: the store thread on `data_dir`, the sync thread once
    /// the store has loaded, both reporting into one inbox. `wake` asks for a
    /// repaint and is all the sinks do besides sending.
    pub fn start(data_dir: PathBuf, wake: impl Fn() + Send + Clone + 'static) -> App {
        let (sender, inbox) = mpsc::channel();
        let (to_ui, wake_ui) = (sender.clone(), wake.clone());
        let (store, thread) = or_store::spawn(data_dir.clone(), move |event| {
            let _ = to_ui.send(Msg::Store(event));
            wake_ui();
        });
        let mut app = App::new(inbox, store, system_clock);
        app.store_thread = Some(thread);
        app.data_dir.clone_from(&data_dir);
        let (to_ui, wake_ui) = (sender.clone(), wake.clone());
        app.si = Some(or_si::spawn(move |event| {
            let _ = to_ui.send(Msg::Si(event));
            wake_ui();
        }));
        app.start_sync = Some(Box::new(move |store| {
            or_sync::spawn(data_dir, store, move |event| {
                let _ = sender.send(Msg::Sync(event));
                wake();
            })
        }));
        app
    }

    /// From parts: whoever spawned the store thread forwards its events into
    /// `inbox`. No sync thread. Tests use this with a fixed clock.
    pub fn new(inbox: Receiver<Msg>, store: StoreHandle, clock: fn() -> i64) -> App {
        App {
            inbox,
            store,
            store_thread: None,
            start_sync: None,
            sync: None,
            si: None,
            clock,
            phase: Phase::Loading,
            model: Model::default(),
            settings: Settings {
                portal_url: String::new(),
                device_token: String::new(),
                device_name: String::new(),
                text_scale_percent: 100,
                selected_event_id: None,
                keyboard: KeyboardMode::App,
            },
            sync_status: None,
            journal_error: None,
            data_dir: PathBuf::new(),
            si_port: None,
            si_card: None,
            si_waiting: false,
            today: date_of(clock()),
            revision: 0,
            screen: Screen::Events,
            query: Query::default(),
            keyboard_open: false,
            filter: None,
            recents_expanded: true,
            panel: None,
            toast: None,
            confirm_event: None,
            setup: Setup::default(),
            info_page: 0,
            confirm_refresh: false,
            scroll_top: false,
            in_flight: Vec::new(),
            next_token: 0,
            just_saved: None,
            hits: None,
            group_tags: None,
            results_shown_for: String::new(),
            keys: KeyboardState::default(),
        }
    }

    /// One frame. `ui` covers the whole window.
    pub fn ui(&mut self, ui: &mut Ui) {
        self.today = date_of((self.clock)());
        // The date is looked at again at least once a minute, also while idle.
        ui.ctx().request_repaint_after(Duration::from_secs(60));
        self.drain(ui.ctx());

        ui.painter()
            .rect_filled(ui.max_rect(), 0, color::SURFACE_ALT);
        match &self.phase {
            Phase::Loading => {
                notice(ui, strings::LOADING, "", false);
            }
            Phase::Stopped(reason) => {
                if notice(ui, strings::CANNOT_START, reason, true) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            Phase::Ready => {
                let needs_event = matches!(self.screen, Screen::Main | Screen::Registrations);
                if needs_event && self.model.selected_event().is_none() {
                    self.screen = Screen::Events;
                    self.panel = None;
                }
                match self.screen {
                    Screen::Main => self.main_screen(ui),
                    Screen::Events => self.events_screen(ui),
                    Screen::Setup => self.setup_screen(ui),
                    Screen::Settings => self.settings_screen(ui),
                    Screen::Info => self.info_screen(ui),
                    Screen::Registrations => self.registrations_screen(ui),
                }
            }
        }
    }

    /// The text-size setting as the kit's `s` (1.0–2.5). The stored 100 %
    /// ("normal") is the designed default of 1.5.
    pub fn text_scale(&self) -> f32 {
        (1.5 * self.settings.text_scale_percent as f32 / 100.0).clamp(1.0, 2.5)
    }

    // ---- the inbox ----

    /// Takes what the other threads sent, for a few milliseconds at most, so a
    /// big download cannot stall a frame.
    fn drain(&mut self, ctx: &Context) {
        let deadline = Instant::now() + Duration::from_millis(4);
        // The model rebuilds its lists once per `apply`: hand downloads over together.
        let mut changes = Vec::new();
        loop {
            match self.inbox.try_recv() {
                Ok(Msg::Store(StoreEvent::Changes(more))) => changes.extend(more),
                Ok(Msg::Store(event)) => {
                    self.apply(std::mem::take(&mut changes));
                    self.on_store(event);
                }
                Ok(Msg::Sync(event)) => self.on_sync(event),
                Ok(Msg::Si(event)) => {
                    // A card is looked up among the people downloaded so far.
                    self.apply(std::mem::take(&mut changes));
                    self.on_si(event);
                }
                Err(_) => break,
            }
            if Instant::now() >= deadline {
                ctx.request_repaint();
                break;
            }
        }
        self.apply(changes);

        // A store thread that died answers nothing: say so instead of "saving" forever.
        let died = self
            .store_thread
            .as_ref()
            .is_some_and(JoinHandle::is_finished);
        if died && self.phase == Phase::Ready {
            self.phase = Phase::Stopped(strings::STORE_STOPPED.to_owned());
        }
    }

    fn apply(&mut self, changes: Vec<Change>) {
        if changes.is_empty() {
            return;
        }
        self.model.apply(changes);
        self.revision += 1;
        // First download after pairing, or the selected event was deleted.
        if self.phase == Phase::Ready && self.model.selected_event().is_none() {
            // Only someone looking at the event list is taken to the event:
            // behind setup or settings it is just selected.
            let screen = self.screen;
            if self.open_todays_event() && screen != Screen::Events {
                self.screen = screen;
            }
        }
    }

    pub fn on_store(&mut self, event: StoreEvent) {
        match event {
            StoreEvent::Loaded { model, settings } => {
                self.model = *model;
                self.settings = settings;
                self.revision += 1;
                self.phase = Phase::Ready;
                self.sync = self
                    .start_sync
                    .take()
                    .map(|start| start(self.store.clone()));
                // The saved choice stays selected behind the list, for `Tagasi`.
                if self.open_todays_event() {
                    self.screen = Screen::Main;
                } else if self.settings.device_token.is_empty() && self.model.events().is_empty() {
                    // The first run: nothing to register for until the tablet is paired.
                    self.open_setup(Screen::Main);
                } else {
                    self.screen = Screen::Events;
                }
            }
            StoreEvent::Saved { token, changes } => {
                // A journal that is still failing says so again right after this.
                self.journal_error = None;
                self.apply(changes);
                if let Some(sync) = &self.sync {
                    sync.poke();
                }
                self.saved(token);
            }
            StoreEvent::SaveFailed { token, error } => self.save_failed(token, error),
            StoreEvent::JournalFailed(error) => self.journal_error = Some(error),
            StoreEvent::Changes(changes) => self.apply(changes),
            // The selected event is not taken from here: the UI applied its own
            // choice already and an older echo must not undo a newer one.
            StoreEvent::SettingsChanged(settings) => self.settings = settings,
            StoreEvent::Fatal(reason) => self.phase = Phase::Stopped(reason),
        }
    }

    pub fn on_sync(&mut self, event: SyncEvent) {
        match event {
            SyncEvent::Status(status) => self.sync_status = Some(status),
            SyncEvent::Paired(result) => self.on_paired(result),
        }
    }

    pub fn on_si(&mut self, event: SiEvent) {
        match event {
            SiEvent::Connected { port } => self.si_port = Some(port),
            SiEvent::Disconnected => self.si_port = None,
            SiEvent::Card(number) => self.read_card(number),
            // Lifting the card off the station changes nothing for the desk.
            SiEvent::CardRemoved => {}
        }
    }

    /// Who holds this SI card.
    // shortcut: or-core has no lookup by card, so the search (which matches the
    // start of a card number) finds the candidates and the exact number
    // decides. Ask or-core for an accessor if cards ever carry leading zeros.
    fn card_owners(&self, number: u32) -> Vec<String> {
        let hits = self.model.search(&number.to_string(), Filter::All);
        hits.iter()
            .flat_map(|hits| &hits.ids)
            .filter_map(|idx| self.model.row(*idx))
            .map(|row| row.competitor)
            .filter(|competitor| {
                let mut cards = competitor.si_cards.iter();
                cards.any(|card| card.trim().parse() == Ok(number))
            })
            .map(|competitor| competitor.id.clone())
            .collect()
    }

    /// A card was read, or the SI button holding one was tapped. One owner:
    /// their registration opens. Several, or none: the number goes to the
    /// search. While someone is being registered, or away from the main
    /// screen, nothing moves and nothing is said: the card waits on the button.
    pub(crate) fn read_card(&mut self, number: u32) {
        self.si_card = Some(number);
        self.si_waiting = true;
        let at_the_desk = self.phase == Phase::Ready
            && self.screen == Screen::Main
            && self.model.selected_event().is_some();
        if !at_the_desk {
            return;
        }
        let owners = self.card_owners(number);
        if let Some(panel) = &self.panel {
            // The card of the person on the screen has nothing to wait for.
            self.si_waiting = owners != [panel.draft.competitor_id().trim()];
            return;
        }
        self.si_waiting = false;
        if let [id] = owners.as_slice() {
            return self.open_competitor(id);
        }
        // The number goes to the search of everyone, selected, so the name
        // typed next replaces it.
        self.filter = None;
        self.keyboard_open = false;
        self.query = Query {
            text: number.to_string(),
            stale: true,
        };
        self.notify(if owners.is_empty() {
            strings::si_card_unknown(number)
        } else {
            strings::si_card_shared(number)
        });
    }

    /// A toast that only says something.
    pub(crate) fn notify(&mut self, message: String) {
        self.toast = Some(Toast {
            message,
            undo: None,
            since: None,
        });
    }

    /// Settings, with the sync status at its top.
    pub(crate) fn open_settings(&mut self) {
        self.screen = Screen::Settings;
        self.scroll_top = true;
        self.confirm_refresh = false;
        self.keyboard_open = false;
    }

    // ---- events ----

    /// The event dated today, when there is exactly one.
    pub(crate) fn todays_event(&self) -> Option<&Event> {
        let mut todays = self
            .model
            .events()
            .into_iter()
            .filter(|event| event.date == self.today);
        todays.next().filter(|_| todays.next().is_none())
    }

    /// Selects today's event if there is exactly one. Returns whether it did.
    fn open_todays_event(&mut self) -> bool {
        let Some(id) = self.todays_event().map(|event| event.id.clone()) else {
            return false;
        };
        self.select_event(id);
        true
    }

    pub fn select_event(&mut self, event_id: String) {
        if self.settings.selected_event_id.as_deref() != Some(&event_id) {
            self.settings.selected_event_id = Some(event_id.clone());
            self.store
                .set_setting(Setting::SelectedEvent(Some(event_id.clone())));
        }
        if self.model.selected_event().map(|event| event.id.as_str()) != Some(&event_id) {
            self.model.select_event(Some(event_id));
            self.revision += 1;
            self.panel = None;
            self.toast = None;
            self.query = Query::default();
            self.keyboard_open = false;
        }
        self.confirm_event = None;
        self.screen = Screen::Main;
    }

    // ---- the panel and the save flow ----

    pub fn open_competitor(&mut self, competitor_id: &str) {
        self.open_panel(Draft::open(&self.model, competitor_id));
    }

    /// `code` may be empty, or what staff searched for.
    pub fn open_new_competitor(&mut self, code: &str) {
        self.open_panel(Draft::new_competitor(&self.model, code));
    }

    fn open_panel(&mut self, draft: Option<Draft>) {
        // A panel that is being saved closes itself when the store answers.
        if self
            .panel
            .as_ref()
            .is_some_and(|panel| panel.saving.is_some())
        {
            return;
        }
        if let Some(draft) = draft {
            self.panel = Some(Panel::new(draft, &self.model));
            self.keyboard_open = false;
        }
    }

    pub(crate) fn close_panel(&mut self) {
        self.panel = None;
        // Back to typing where staff left off; after a save the text is stale
        // and the list keeps the room instead.
        self.keyboard_open = !self.query.text.is_empty() && !self.query.stale;
    }

    fn append(&mut self, kind: SaveKind, competitor_id: String, events: Vec<LocalEvent>) -> u64 {
        self.next_token += 1;
        let previous = self.model.registration(&competitor_id).cloned();
        self.in_flight.push(InFlight {
            token: self.next_token,
            kind,
            competitor_id,
            previous,
        });
        self.store.append(self.next_token, (self.clock)(), events);
        self.next_token
    }

    /// Save was tapped (design.md 3.2): the panel stays up, saving, until the
    /// store has the events on disk.
    pub(crate) fn save_panel(&mut self) {
        let Some(panel) = &mut self.panel else { return };
        if panel.saving.is_some() {
            return;
        }
        panel.settle(self.today.year);
        match panel.draft.commit(&self.model) {
            Ok(events) => {
                let competitor_id = panel.draft.competitor_id().trim().to_owned();
                let token = self.append(SaveKind::Panel, competitor_id, events);
                self.panel_saving(token);
            }
            Err(_) => panel.show_problems(),
        }
    }

    pub(crate) fn remove_registration(&mut self) {
        let Some(panel) = &self.panel else { return };
        let competitor_id = panel.draft.competitor_id().trim().to_owned();
        let Some(registration) = self.model.registration(&competitor_id) else {
            return;
        };
        if panel.saving.is_none() {
            let event = registration.cancelled_event();
            let token = self.append(SaveKind::Remove, competitor_id, vec![event]);
            self.panel_saving(token);
        }
    }

    fn panel_saving(&mut self, token: u64) {
        if let Some(panel) = &mut self.panel {
            panel.saving = Some(token);
            panel.failed = None;
        }
    }

    pub(crate) fn undo(&mut self) {
        if let Some(event) = self.toast.take().and_then(|toast| toast.undo) {
            self.append(SaveKind::Undo, String::new(), vec![event]);
        }
    }

    /// The store has it on disk and the model has the changes.
    fn saved(&mut self, token: u64) {
        let Some(at) = self.in_flight.iter().position(|save| save.token == token) else {
            return;
        };
        let done = self.in_flight.swap_remove(at);
        if done.kind == SaveKind::Undo {
            return;
        }
        let name = self.display_name(&done.competitor_id);
        let registration = self.model.registration(&done.competitor_id);
        let (message, undo) = if done.kind == SaveKind::Remove {
            (
                strings::toast_removed(&name),
                done.previous.as_ref().map(Registration::saved_event),
            )
        } else {
            let course = registration
                .and_then(|registration| registration.course_id.as_ref())
                .and_then(|id| self.model.courses().iter().find(|course| course.id == *id))
                .map_or(strings::COURSE_UNDECIDED, |course| course.name.as_str());
            let paid = registration.map_or(0, |registration| registration.paid_cents);
            // An edit goes back to what it was; a new registration is cancelled.
            let undo = match &done.previous {
                Some(previous) => Some(previous.saved_event()),
                None => registration.map(Registration::cancelled_event),
            };
            (
                strings::toast_saved(&name, course, &strings::eur(paid)),
                undo,
            )
        };
        self.toast = Some(Toast {
            message,
            undo,
            since: None,
        });
        if self
            .panel
            .as_ref()
            .is_some_and(|panel| panel.saving == Some(token))
        {
            self.query.stale = !self.query.text.is_empty();
            self.close_panel();
        }
        if done.kind == SaveKind::Panel {
            self.just_saved = Some((done.competitor_id, None));
        }
    }

    fn save_failed(&mut self, token: u64, error: String) {
        self.in_flight.retain(|save| save.token != token);
        match &mut self.panel {
            Some(panel) if panel.saving == Some(token) => {
                panel.saving = None;
                panel.failed = Some(error);
            }
            // An undo: there is no panel to keep open.
            _ => self.notify(format!(
                "{} · {}",
                strings::NOT_SAVED,
                strings::FAILED_SAVE_RETRY
            )),
        }
    }

    /// `Tamm Mari`; the EOL code for someone the register has not named yet.
    pub(crate) fn display_name(&self, competitor_id: &str) -> String {
        match self.model.competitor(competitor_id) {
            Some(competitor)
                if !(competitor.last_name.is_empty() && competitor.first_name.is_empty()) =>
            {
                format!("{} {}", competitor.last_name, competitor.first_name)
                    .trim()
                    .to_owned()
            }
            _ => format!("{} {competitor_id}", strings::EOL_CODE),
        }
    }

    pub(crate) fn show_toast(&mut self, ui: &mut Ui, area: Rect) {
        let Some(toast) = &mut self.toast else { return };
        let now = ui.input(|input| input.time);
        let age = (now - *toast.since.get_or_insert(now)) as f32;
        // 150 ms fade in and out around 6 s on screen.
        let opacity = (age / 0.15).min((6.0 - age) / 0.15).clamp(0.0, 1.0);
        if age >= 6.0 {
            self.toast = None;
        } else if widgets::toast(ui, area, &toast.message, toast.undo.is_some(), opacity) {
            self.undo();
        } else if opacity < 1.0 {
            ui.ctx().request_repaint();
        } else {
            ui.ctx().request_repaint_after_secs(6.0 - 0.15 - age);
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        // Saves still queued are written before the thread stops.
        self.store.shutdown();
        if let Some(thread) = self.store_thread.take() {
            let _ = thread.join();
        }
    }
}

/// A full-screen message: loading, cannot start, already running.
/// Returns true when `Sulge` was tapped.
pub fn notice(ui: &mut Ui, title: &str, detail: &str, close: bool) -> bool {
    let screen = ui.max_rect();
    let painter = ui.painter();
    painter.rect_filled(screen, 0, color::SURFACE_ALT);
    painter.text(
        screen.center() - vec2(0.0, 40.0),
        Align2::CENTER_CENTER,
        title,
        semibold(theme::KEY_FONT),
        color::INK_900,
    );
    let detail = painter.layout(
        detail.to_owned(),
        regular(theme::CHROME_FONT),
        color::INK_700,
        (screen.width() - 4.0 * theme::PAD).min(720.0),
    );
    let top = screen.center() + vec2(-detail.size().x / 2.0, -8.0);
    let bottom = top.y + detail.size().y;
    painter.galley(top, detail, color::INK_700);
    if !close {
        return false;
    }
    let size = vec2(200.0, 64.0);
    let button = Rect::from_min_size(
        egui::pos2(screen.center().x - size.x / 2.0, bottom + 3.0 * GAP),
        size,
    );
    widgets::region(ui, "notice", button, |ui| {
        widgets::button(
            ui,
            size,
            ButtonKind::Secondary,
            None,
            strings::CLOSE,
            CHROME_SCALE,
        )
        .clicked()
    })
}
