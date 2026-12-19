//! One step of sync at a time: ask the plan, make the request, tell the store,
//! tell the plan. The sync thread calls [`Engine::step`] in a loop; the tests
//! call it with a clock they move by hand.

use std::time::{SystemTime, UNIX_EPOCH};

use or_store::{Lane, Page, Setting, StoreHandle, SyncReader, SyncState};

use crate::plan::{Plan, RETRY_GAP_MS, Request, Step};
use crate::portal::{Portal, PortalError};
use crate::wire::{AppInfo, PairRequest, PushRequest};
use crate::{Command, Paired, SyncEvent, SyncStatus};

pub(crate) struct Engine<P> {
    portal: P,
    store: StoreHandle,
    reader: SyncReader,
    sink: Box<dyn Fn(SyncEvent) + Send>,
    /// Milliseconds on a clock that only goes forward.
    now: Box<dyn Fn() -> u64 + Send>,
    plan: Plan,
    last_ok_ms: Option<i64>,
    /// The status last sent to the sink.
    status: Option<SyncStatus>,
}

/// The tablet's clock. For display only (protocol.md section 2).
fn wall_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

/// The portal's address as typed: `portal.example/` means `https://portal.example`.
fn address(typed: &str) -> String {
    let typed = typed.trim().trim_end_matches('/');
    if typed.starts_with("http://") || typed.starts_with("https://") { typed.to_owned() } else { format!("https://{typed}") }
}

impl<P: Portal> Engine<P> {
    pub(crate) fn new(
        portal: P,
        store: StoreHandle,
        reader: SyncReader,
        sink: Box<dyn Fn(SyncEvent) + Send>,
        now: Box<dyn Fn() -> u64 + Send>,
    ) -> Engine<P> {
        Engine { portal, store, reader, sink, now, plan: Plan::new(), last_ok_ms: None, status: None }
    }

    pub(crate) fn now(&self) -> u64 {
        (self.now)()
    }

    /// The state as committed, after everything sent to the store so far.
    fn state(&self) -> Option<SyncState> {
        self.store.flush();
        self.reader.state().map_err(|error| log::error!("sync: cannot read the local state: {error}")).ok()
    }

    fn publish(&mut self, state: &SyncState) {
        let status = self.plan.status(state, self.last_ok_ms);
        if self.status.as_ref() != Some(&status) {
            self.status = Some(status.clone());
            (self.sink)(SyncEvent::Status(status));
        }
    }

    pub(crate) fn handle(&mut self, command: Command) {
        match command {
            Command::Poke => self.plan.poke(self.now()),
            Command::SyncNow => self.plan.sync_now(),
            Command::Pair { portal_url, code } => self.pair(&portal_url, &code),
            Command::RefreshAll => {
                // Without an epoch nothing was downloaded yet, and the first contact starts from 0 anyway.
                if let Some(epoch) = self.state().and_then(|state| state.epoch) {
                    self.store.reset_feeds(epoch);
                    self.plan.reset();
                }
                self.plan.sync_now();
            }
        }
        if let Some(state) = self.state() {
            self.publish(&state);
        }
    }

    fn pair(&mut self, portal_url: &str, code: &str) {
        let portal_url = address(portal_url);
        // Shown as `K7QM-2XPD`, sent as `K7QM2XPD`.
        let code = code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect();
        let result = match self.portal.pair(&portal_url, &PairRequest { code, app: AppInfo::this() }) {
            Ok(response) => {
                self.store.set_setting(Setting::PortalUrl(portal_url));
                self.store.set_setting(Setting::DeviceToken(response.token));
                self.store.set_setting(Setting::DeviceName(response.device_name.clone()));
                // This portal may never have seen the stream. Asked from 0 it
                // answers with its own position; asked from ours it would take
                // the gap for its own data loss and make every tablet download
                // everything again (protocol.md 4.3).
                self.store.acked(0);
                // The settings are in place before anyone hears of it.
                self.store.flush();
                self.plan = Plan::new();
                Ok(Paired { device_name: response.device_name })
            }
            Err(error) => Err(error.reason()),
        };
        (self.sink)(SyncEvent::Paired(result));
    }

    /// Decides what is next and does it: at most one request. Returns what it
    /// was; after a `Wait` there is nothing to do until then.
    pub(crate) fn step(&mut self) -> Step {
        let Some(state) = self.state() else {
            return Step::Wait(Some(self.now() + RETRY_GAP_MS));
        };
        let step = self.plan.next(&state, self.now());
        self.publish(&state);
        match step {
            Step::Upload { limit } => self.upload(&state, limit),
            Step::Pull { lane, limit } => self.pull(&state, lane, limit),
            Step::Wait(_) => return step,
        }
        if let Some(state) = self.state() {
            self.publish(&state);
        }
        step
    }

    fn upload(&mut self, state: &SyncState, limit: usize) {
        let events = match self.reader.events_after(state.acked_seq, limit) {
            Ok(events) => events,
            Err(error) => return self.failed(format!("cannot read the local events: {error}"), Request::Upload),
        };
        let sent = events.len();
        // An event saved since `state` was read may be among them already.
        let head_seq = events.last().map_or(state.head_seq, |last| last.seq.max(state.head_seq));
        let request = PushRequest {
            stream_id: state.stream_id.clone(),
            head_seq,
            sent_at_ms: wall_ms(),
            app: AppInfo::this(),
            pending: head_seq.saturating_sub(state.acked_seq),
            last_error: self.plan.error().cloned(),
            events,
        };
        let response = match self.portal.upload(&state.portal_url, &state.device_token, &request) {
            Ok(response) => response,
            Err(error) => {
                if error == PortalError::StreamForked {
                    self.store.new_stream();
                }
                return self.plan.failed(&error, Request::Upload, self.now());
            }
        };
        self.store.acked(response.acked_seq);
        if state.epoch.as_deref() != Some(&response.epoch) {
            self.store.reset_feeds(response.epoch.clone());
            self.plan.epoch_changed(self.now());
        }
        // The portal either takes what follows its position or names a lower
        // one. The same position again means it took nothing, or the store
        // could not write: neither gets better by asking again at once.
        let moved = |after: &SyncState| sent == 0 || after.acked_seq != state.acked_seq;
        match self.state() {
            Some(after) if after.epoch.as_deref() == Some(&response.epoch) && moved(&after) => {
                self.plan.uploaded(response.heads, &after, self.now());
                self.last_ok_ms = Some(wall_ms());
            }
            _ => self.failed("the upload changed nothing".into(), Request::Upload),
        }
    }

    fn pull(&mut self, state: &SyncState, lane: Lane, limit: u32) {
        let since = state.cursor(lane);
        let started = self.now();
        let response = match self.portal.pull(&state.portal_url, &state.device_token, lane, since, limit) {
            Ok(response) => response,
            Err(error) => return self.plan.failed(&error, Request::Pull, self.now()),
        };
        if state.epoch.as_deref() != Some(&response.epoch) {
            // The page answers a cursor of the old epoch: it is no page of the new one.
            self.store.reset_feeds(response.epoch);
            return self.plan.epoch_changed(self.now());
        }
        let next = response.next.max(since);
        if response.more && next == since {
            return self.failed("the portal sent a page that leads nowhere".into(), Request::Pull);
        }
        let changes = response
            .rows
            .into_iter()
            .filter_map(|row| {
                let (collection, rev) = (row.c.clone(), row.rev);
                let change = row.change();
                if change.is_none() {
                    log::warn!("sync: skipping a {collection} row this app cannot read (rev {rev})");
                }
                change
            })
            .collect();
        self.store.apply_page(Page { lane, changes, next_cursor: next, epoch: response.epoch, lane_done: !response.more });
        match self.state() {
            Some(after) if after.cursor(lane) == next => {
                self.plan.pulled(lane, next, response.more, response.remaining, self.now() - started);
                self.last_ok_ms = Some(wall_ms());
            }
            _ => self.failed("the page could not be stored".into(), Request::Pull),
        }
    }

    /// A failure that is not the portal's answer. Backs off like one.
    fn failed(&mut self, reason: String, request: Request) {
        log::warn!("sync: {reason}");
        self.plan.failed(&PortalError::Offline { reason, slow: false }, request, self.now());
    }
}
