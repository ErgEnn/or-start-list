//! What to do next (protocol.md section 7). No clock, no network, no disk:
//! time comes in as milliseconds, so every rule is tested without waiting.

use or_store::{Lane, SyncState};

use crate::portal::PortalError;
use crate::wire::Heads;
use crate::{Blocker, Download, Link, SyncStatus};

const BATCH_START: usize = 50;
const BATCH_MAX: usize = 200;
const PAGE_START: u32 = 1000;
const PAGE_MIN: u32 = 100;
const PAGE_MAX: u32 = 5000;
/// A page that took less doubles the page size.
const FAST_PAGE_MS: u64 = 5_000;
const SAVE_DELAY_MS: u64 = 300;
const IDLE_MS: u64 = 30_000;
/// A save or "Sync now" retries a failed attempt at once, but not sooner after it than this.
pub(crate) const RETRY_GAP_MS: u64 = 2_000;
const MAX_BACKOFF_MS: u64 = 60_000;
/// The number of failures in a row at which the back-off is the longest.
const SLOWEST: u32 = 6;
/// The portal's `Retry-After` is obeyed up to this much.
const MAX_RETRY_AFTER_S: u64 = 300;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Step {
    /// Send at most `limit` events; none is the heartbeat.
    Upload { limit: usize },
    Pull { lane: Lane, limit: u32 },
    /// Nothing to do before this time. `None`: before a command arrives.
    Wait(Option<u64>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Request {
    Upload,
    Pull,
}

pub(crate) struct Plan {
    batch: usize,
    page: u32,
    /// The newest revision of each lane, as the portal last said. `None`: an upload must come first.
    heads: Option<[u64; 3]>,
    /// Lanes to read to their end whatever `heads` says: all of them after a
    /// start or a feed reset. Only a lane's last page makes the store sweep the
    /// rows that did not come back, and an empty lane has no revision to be behind.
    owed: [bool; 3],
    /// Failed attempts in a row, by `Request`. Counted apart, so that uploads
    /// that work do not restart the back-off of pages that do not.
    failures: [u32; 2],
    failed_at: u64,
    not_before: u64,
    /// The wait was set by the portal: a save does not shorten it.
    rate_limited: bool,
    idle_at: u64,
    save_at: u64,
    sync_now: bool,
    /// The last answer was `stream_forked`.
    forked: bool,
    /// Epoch changes since a page was last stored.
    epochs: u32,
    blocker: Option<Blocker>,
    error: Option<String>,
    download: Option<Download>,
}

fn paired(state: &SyncState) -> bool {
    !state.portal_url.is_empty() && !state.device_token.is_empty()
}

impl Plan {
    pub(crate) fn new() -> Plan {
        Plan {
            batch: BATCH_START,
            page: PAGE_START,
            heads: None,
            owed: [true; 3],
            failures: [0, 0],
            failed_at: 0,
            not_before: 0,
            rate_limited: false,
            idle_at: 0,
            save_at: 0,
            sync_now: false,
            forked: false,
            epochs: 0,
            blocker: None,
            error: None,
            download: None,
        }
    }

    /// The first lane with something to fetch. Also one whose cursor is above
    /// the portal's head: presenting that cursor is how a restored portal
    /// notices, and it answers with a new epoch (protocol.md 5.4).
    fn behind(&self, state: &SyncState) -> Option<Lane> {
        let heads = self.heads?;
        Lane::ALL.into_iter().find(|&lane| self.owed[lane as usize] || heads[lane as usize] != state.cursor(lane))
    }

    pub(crate) fn next(&mut self, state: &SyncState, now: u64) -> Step {
        if !paired(state) || (self.blocker.is_some() && !self.sync_now) {
            return Step::Wait(None);
        }
        if now < self.not_before {
            return Step::Wait(Some(self.not_before));
        }
        let waiting = state.pending() > 0;
        let behind = self.behind(state);
        // Upload first: it is small, and it is the heartbeat.
        if self.heads.is_none()
            || self.sync_now
            || self.failures[Request::Upload as usize] > 0
            || now >= self.idle_at
            || (waiting && (now >= self.save_at || behind.is_some()))
        {
            self.sync_now = false;
            return Step::Upload { limit: self.batch };
        }
        match behind {
            Some(lane) => Step::Pull { lane, limit: self.page },
            None => Step::Wait(Some(if waiting { self.save_at.min(self.idle_at) } else { self.idle_at })),
        }
    }

    /// A local save happened.
    pub(crate) fn poke(&mut self, now: u64) {
        // A second save does not push the first one's upload further away.
        if self.save_at < now {
            self.save_at = now + SAVE_DELAY_MS;
        }
        self.hurry();
    }

    /// The button. Also makes one attempt while blocked: the portal may have been put right.
    pub(crate) fn sync_now(&mut self) {
        self.sync_now = true;
        self.hurry();
    }

    fn hurry(&mut self) {
        if self.failures != [0, 0] && !self.rate_limited {
            self.not_before = self.not_before.min(self.failed_at + RETRY_GAP_MS);
        }
    }

    /// The feeds were reset: every lane is read again from 0, after an upload
    /// has brought the heads of the new epoch.
    pub(crate) fn reset(&mut self) {
        self.heads = None;
        self.owed = [true; 3];
        self.download = None;
    }

    /// A response carried another epoch than the stored one: [`Plan::reset`].
    pub(crate) fn epoch_changed(&mut self, now: u64) {
        self.reset();
        self.epochs += 1;
        // Two in a row happen: an upload's answer, then a page from a portal
        // that has just been restored. More is a portal that keeps changing
        // its mind, and resetting the feeds each time would never end.
        if self.epochs > 2 {
            self.error = Some("the portal keeps changing its epoch".into());
            self.back_off(Request::Pull, SLOWEST, now);
        }
    }

    fn ok(&mut self, request: Request) {
        self.failures[request as usize] = 0;
        self.rate_limited = false;
        self.blocker = None;
        if self.failures == [0, 0] {
            self.error = None;
        }
    }

    /// An upload was answered; `state` is how things stand after it.
    pub(crate) fn uploaded(&mut self, heads: Heads, state: &SyncState, now: u64) {
        self.batch = (self.batch * 2).min(BATCH_MAX);
        self.heads = Some([heads.core, heads.registrations, heads.directory]);
        self.idle_at = now + IDLE_MS;
        self.forked = false;
        // With nothing left to fetch, a page that failed has nothing to prove any more.
        if self.behind(state).is_none() {
            self.failures[Request::Pull as usize] = 0;
        }
        self.ok(Request::Upload);
    }

    /// A page was stored; the request took `took_ms`.
    pub(crate) fn pulled(&mut self, lane: Lane, next: u64, more: bool, remaining: u64, took_ms: u64) {
        self.ok(Request::Pull);
        if took_ms < FAST_PAGE_MS {
            self.page = (self.page * 2).min(PAGE_MAX);
        }
        if more {
            self.download = Some(Download { lane, remaining });
            return;
        }
        self.download = None;
        self.owed[lane as usize] = false;
        self.epochs = 0;
        // The lane is read to its end: it is not behind until the portal says so again.
        if let Some(heads) = &mut self.heads {
            heads[lane as usize] = next;
        }
    }

    pub(crate) fn failed(&mut self, error: &PortalError, request: Request, now: u64) {
        self.error = Some(error.reason());
        let again = self.failures[request as usize] + 1;
        match error {
            PortalError::Unauthorized(_) => self.blocker = Some(Blocker::NeedsPairing),
            PortalError::UpgradeRequired(_) => self.blocker = Some(Blocker::NeedsUpdate),
            // The caller has minted a new stream: upload again at once.
            PortalError::StreamForked if request == Request::Upload && !self.forked => self.forked = true,
            PortalError::BatchTooLarge if request == Request::Upload && self.batch > 1 => self.batch /= 2,
            PortalError::RateLimited(seconds) => {
                self.back_off(request, again, now);
                if let Some(seconds) = seconds {
                    self.not_before = now + (*seconds).min(MAX_RETRY_AFTER_S) * 1000;
                }
                self.rate_limited = true;
            }
            PortalError::Offline { slow, .. } => {
                if *slow {
                    match request {
                        Request::Upload => self.batch = (self.batch / 2).max(1),
                        Request::Pull => self.page = (self.page / 2).max(PAGE_MIN),
                    }
                }
                self.back_off(request, again, now);
            }
            // A bug on one side or the other: trying again soon will not help.
            _ => self.back_off(request, SLOWEST, now),
        }
    }

    /// 2, 4, 8 … 60 seconds.
    fn back_off(&mut self, request: Request, failures: u32, now: u64) {
        let failures = failures.min(SLOWEST);
        self.failures[request as usize] = failures;
        self.failed_at = now;
        self.rate_limited = false;
        self.not_before = now + (1000 << failures).min(MAX_BACKOFF_MS);
    }

    /// The reason of the last failure, for the heartbeat.
    pub(crate) fn error(&self) -> Option<&String> {
        self.error.as_ref()
    }

    pub(crate) fn status(&self, state: &SyncState, last_ok_ms: Option<i64>) -> SyncStatus {
        let blocker = if paired(state) { self.blocker } else { Some(Blocker::NotPaired) };
        let link = if blocker.is_some() || self.failures != [0, 0] {
            Link::Offline
        } else if self.heads.is_none() || state.pending() > 0 || self.behind(state).is_some() {
            Link::Syncing
        } else {
            Link::Online
        };
        SyncStatus {
            link,
            pending: state.pending(),
            last_ok_ms,
            last_error: if link == Link::Offline { self.error.clone() } else { None },
            download: self.download.clone(),
            blocker,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADS: Heads = Heads { core: 10, registrations: 20, directory: 30 };

    fn state(acked_seq: u64, head_seq: u64, cursors: [u64; 3]) -> SyncState {
        SyncState {
            stream_id: "s".into(),
            acked_seq,
            head_seq,
            epoch: Some("e".into()),
            cursors,
            portal_url: "https://portal".into(),
            device_token: "t".into(),
        }
    }

    fn timeout() -> PortalError {
        PortalError::Offline { reason: "timeout".into(), slow: true }
    }

    fn down() -> PortalError {
        PortalError::Offline { reason: "no network".into(), slow: false }
    }

    /// A plan that has caught up at time 0: the next thing is the idle exchange.
    fn idle() -> (Plan, SyncState) {
        let state = state(0, 0, [10, 20, 30]);
        let mut plan = Plan::new();
        plan.uploaded(HEADS, &state, 0);
        for lane in Lane::ALL {
            plan.pulled(lane, state.cursor(lane), false, 0, FAST_PAGE_MS);
        }
        assert_eq!(plan.next(&state, 0), Step::Wait(Some(IDLE_MS)));
        (plan, state)
    }

    #[test]
    fn upload_first_then_the_lanes_in_order() {
        let mut plan = Plan::new();
        let mut state = state(0, 0, [0, 0, 0]);
        assert_eq!(plan.status(&state, None).link, Link::Syncing);
        assert_eq!(plan.next(&state, 0), Step::Upload { limit: 50 });
        plan.uploaded(HEADS, &state, 0);
        for (lane, head) in Lane::ALL.into_iter().zip([10, 20, 30]) {
            assert!(matches!(plan.next(&state, 0), Step::Pull { lane: next, .. } if next == lane));
            state.cursors[lane as usize] = head;
            plan.pulled(lane, head, false, 0, FAST_PAGE_MS);
        }
        assert_eq!(plan.next(&state, 0), Step::Wait(Some(IDLE_MS)));
        assert_eq!(plan.status(&state, None).link, Link::Online);
    }

    #[test]
    fn every_lane_is_read_to_its_end_once_even_when_it_is_not_behind() {
        let mut plan = Plan::new();
        let state = state(0, 0, [10, 20, 30]);
        plan.uploaded(HEADS, &state, 0);
        assert!(matches!(plan.next(&state, 0), Step::Pull { lane: Lane::Core, .. }));
        plan.pulled(Lane::Core, 10, false, 0, 0);
        assert!(matches!(plan.next(&state, 0), Step::Pull { lane: Lane::Registrations, .. }));
    }

    #[test]
    fn a_cursor_above_the_head_is_presented_to_the_portal() {
        let (mut plan, state) = idle();
        plan.uploaded(Heads { core: 10, registrations: 20, directory: 7 }, &state, 0);
        assert!(matches!(plan.next(&state, 0), Step::Pull { lane: Lane::Directory, .. }));
    }

    #[test]
    fn a_save_is_uploaded_after_300_ms_and_the_idle_exchange_comes_every_30_s() {
        let (mut plan, mut state) = idle();
        state.head_seq = 1;
        plan.poke(1_000);
        assert_eq!(plan.next(&state, 1_000), Step::Wait(Some(1_300)));
        plan.poke(1_200);
        assert_eq!(plan.next(&state, 1_299), Step::Wait(Some(1_300)));
        assert_eq!(plan.next(&state, 1_300), Step::Upload { limit: 100 });
        state.acked_seq = 1;
        plan.uploaded(HEADS, &state, 1_350);
        assert_eq!(plan.next(&state, 1_350), Step::Wait(Some(31_350)));
        assert_eq!(plan.next(&state, 31_350), Step::Upload { limit: 200 });
    }

    #[test]
    fn between_pages_a_waiting_save_goes_first() {
        let (mut plan, mut state) = idle();
        plan.uploaded(Heads { directory: 90_000, ..HEADS }, &state, 0);
        assert!(matches!(plan.next(&state, 10), Step::Pull { lane: Lane::Directory, .. }));
        plan.pulled(Lane::Directory, 1_030, true, 40_000, 800);
        state.cursors[2] = 1_030;
        state.head_seq = 1;
        plan.poke(900);
        // Not even the 300 ms are waited: the next page could take a minute.
        assert!(matches!(plan.next(&state, 900), Step::Upload { .. }));
        state.acked_seq = 1;
        plan.uploaded(Heads { directory: 90_000, ..HEADS }, &state, 950);
        assert!(matches!(plan.next(&state, 950), Step::Pull { lane: Lane::Directory, .. }));
    }

    #[test]
    fn failures_back_off_2_4_8_up_to_60_seconds() {
        let (mut plan, state) = idle();
        let mut now = IDLE_MS;
        for delay in [2, 4, 8, 16, 32, 60, 60] {
            assert!(matches!(plan.next(&state, now), Step::Upload { .. }));
            plan.failed(&down(), Request::Upload, now);
            assert_eq!(plan.status(&state, None).link, Link::Offline);
            assert_eq!(plan.status(&state, None).last_error.as_deref(), Some("no network"));
            assert_eq!(plan.next(&state, now), Step::Wait(Some(now + delay * 1000)));
            now += delay * 1000;
        }
        assert!(matches!(plan.next(&state, now), Step::Upload { .. }));
        plan.uploaded(HEADS, &state, now);
        assert_eq!(plan.status(&state, None).link, Link::Online);
        assert_eq!(plan.status(&state, None).last_error, None);
    }

    #[test]
    fn pages_that_keep_failing_back_off_though_uploads_work() {
        let (mut plan, mut state) = idle();
        let heads = Heads { directory: 90_000, ..HEADS };
        plan.uploaded(heads, &state, 0);
        let mut now = 0;
        for delay in [2, 4, 8, 16] {
            assert!(matches!(plan.next(&state, now), Step::Pull { lane: Lane::Directory, .. }));
            plan.failed(&timeout(), Request::Pull, now);
            assert_eq!(plan.next(&state, now), Step::Wait(Some(now + delay * 1000)));
            // A save in between goes up, and the pages are no better for it.
            state.head_seq += 1;
            plan.poke(now);
            assert!(matches!(plan.next(&state, now + 2_000), Step::Upload { .. }));
            state.acked_seq += 1;
            plan.uploaded(heads, &state, now + 2_000);
            let status = plan.status(&state, None);
            assert_eq!((status.link, status.pending, status.last_error.as_deref()), (Link::Offline, 0, Some("timeout")));
            now += delay * 1000;
        }
        // When there is nothing left to fetch, the failure is history.
        plan.uploaded(HEADS, &state, now);
        let status = plan.status(&state, None);
        assert_eq!((status.link, status.last_error), (Link::Online, None));
    }

    #[test]
    fn a_save_retries_at_once_but_not_within_2_s_of_the_last_attempt() {
        let (mut plan, mut state) = idle();
        state.head_seq = 1;
        for now in [100_000, 102_000, 106_000] {
            plan.failed(&down(), Request::Upload, now);
        }
        assert_eq!(plan.next(&state, 106_000), Step::Wait(Some(114_000)));
        plan.poke(106_500);
        assert_eq!(plan.next(&state, 106_500), Step::Wait(Some(108_000)));
        plan.sync_now();
        assert_eq!(plan.next(&state, 107_999), Step::Wait(Some(108_000)));
        assert!(matches!(plan.next(&state, 108_000), Step::Upload { .. }));
        // The back-off goes on from where it was.
        plan.failed(&down(), Request::Upload, 108_000);
        assert_eq!(plan.next(&state, 108_000), Step::Wait(Some(124_000)));
        plan.poke(120_000);
        assert!(matches!(plan.next(&state, 120_000), Step::Upload { .. }));
    }

    #[test]
    fn the_batch_halves_on_a_timeout_or_413_and_doubles_on_success() {
        let (mut plan, mut state) = idle();
        state.head_seq = 500;
        let batch = |plan: &mut Plan| match plan.next(&state, u64::MAX) {
            Step::Upload { limit } => limit,
            other => panic!("{other:?}"),
        };
        assert_eq!(batch(&mut plan), 100);
        for expected in [50, 25, 12, 6, 3, 1, 1] {
            plan.failed(&timeout(), Request::Upload, 0);
            assert_eq!(batch(&mut plan), expected);
        }
        for expected in [2, 4, 8, 16, 32, 64, 128, 200, 200] {
            plan.uploaded(HEADS, &state, 100_000);
            assert_eq!(batch(&mut plan), expected);
        }
        // 413 is retried at once with half.
        plan.failed(&PortalError::BatchTooLarge, Request::Upload, 100_000);
        assert_eq!(plan.next(&state, 100_000), Step::Upload { limit: 100 });
        assert_eq!(plan.status(&state, None).link, Link::Syncing);
        // A failure that is not about time or size changes nothing.
        plan.failed(&down(), Request::Upload, 100_000);
        assert_eq!(batch(&mut plan), 100);
    }

    #[test]
    fn the_page_halves_on_a_timeout_and_doubles_when_fast() {
        let (mut plan, state) = idle();
        plan.uploaded(Heads { directory: 90_000, ..HEADS }, &state, 0);
        let page = |plan: &mut Plan| {
            // The idle exchange may be due first.
            if matches!(plan.next(&state, u64::MAX - 1), Step::Upload { .. }) {
                plan.uploaded(Heads { directory: 90_000, ..HEADS }, &state, u64::MAX - IDLE_MS);
            }
            match plan.next(&state, u64::MAX - IDLE_MS) {
                Step::Pull { lane: Lane::Directory, limit } => limit,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(page(&mut plan), 1000);
        for expected in [500, 250, 125, 100, 100] {
            plan.failed(&timeout(), Request::Pull, 0);
            assert_eq!(page(&mut plan), expected);
        }
        // A page that took 5 s or more leaves the size alone.
        plan.pulled(Lane::Directory, 40, true, 9, FAST_PAGE_MS);
        assert_eq!(page(&mut plan), 100);
        for expected in [200, 400, 800, 1600, 3200, 5000, 5000] {
            plan.pulled(Lane::Directory, 40, true, 9, FAST_PAGE_MS - 1);
            assert_eq!(page(&mut plan), expected);
        }
    }

    #[test]
    fn a_rejected_token_or_an_old_app_stops_sync_until_asked() {
        for (error, blocker) in [
            (PortalError::Unauthorized("Unknown or revoked device token".into()), Blocker::NeedsPairing),
            (PortalError::UpgradeRequired("Update the app".into()), Blocker::NeedsUpdate),
        ] {
            let (mut plan, mut state) = idle();
            plan.failed(&error, Request::Upload, IDLE_MS);
            state.head_seq = 3;
            plan.poke(IDLE_MS);
            assert_eq!(plan.next(&state, u64::MAX), Step::Wait(None));
            let status = plan.status(&state, None);
            assert_eq!((status.link, status.blocker, status.pending), (Link::Offline, Some(blocker), 3));
            assert_eq!(status.last_error, Some(error.reason()));
            // The button tries once.
            plan.sync_now();
            assert!(matches!(plan.next(&state, IDLE_MS), Step::Upload { .. }));
            plan.failed(&error, Request::Upload, IDLE_MS);
            assert_eq!(plan.next(&state, u64::MAX), Step::Wait(None));
            plan.sync_now();
            assert!(matches!(plan.next(&state, IDLE_MS), Step::Upload { .. }));
            plan.uploaded(HEADS, &state, IDLE_MS);
            assert_eq!(plan.status(&state, None).blocker, None);
        }
    }

    #[test]
    fn not_paired_waits_for_a_command() {
        let mut plan = Plan::new();
        let state = SyncState { device_token: String::new(), ..state(0, 4, [0, 0, 0]) };
        plan.sync_now();
        assert_eq!(plan.next(&state, 0), Step::Wait(None));
        let status = plan.status(&state, None);
        assert_eq!((status.link, status.blocker, status.pending), (Link::Offline, Some(Blocker::NotPaired), 4));
    }

    #[test]
    fn the_portal_s_retry_after_is_obeyed_and_a_save_does_not_shorten_it() {
        let (mut plan, mut state) = idle();
        state.head_seq = 1;
        plan.failed(&PortalError::RateLimited(Some(45)), Request::Upload, 1_000);
        plan.poke(10_000);
        plan.sync_now();
        assert_eq!(plan.next(&state, 10_000), Step::Wait(Some(46_000)));
        assert!(matches!(plan.next(&state, 46_000), Step::Upload { .. }));
        // Without the header: the ordinary back-off. A day-long one is cut.
        plan.failed(&PortalError::RateLimited(None), Request::Upload, 46_000);
        assert_eq!(plan.next(&state, 46_000), Step::Wait(Some(50_000)));
        plan.failed(&PortalError::RateLimited(Some(86_400)), Request::Upload, 50_000);
        assert_eq!(plan.next(&state, 50_000), Step::Wait(Some(350_000)));
    }

    #[test]
    fn a_bug_is_retried_at_the_slowest_pace() {
        let (mut plan, mut state) = idle();
        state.head_seq = 1;
        plan.failed(&PortalError::BadRequest("events[0].seq must be an integer".into()), Request::Upload, 0);
        assert_eq!(plan.next(&state, 0), Step::Wait(Some(60_000)));
        assert_eq!(plan.status(&state, None).last_error.as_deref(), Some("events[0].seq must be an integer"));
        // So is a portal that answers `stream_forked` to a stream it has never seen.
        let (mut plan, _) = idle();
        plan.failed(&PortalError::StreamForked, Request::Upload, 0);
        assert!(matches!(plan.next(&state, 0), Step::Upload { .. }));
        plan.failed(&PortalError::StreamForked, Request::Upload, 0);
        assert_eq!(plan.next(&state, 0), Step::Wait(Some(60_000)));
    }

    #[test]
    fn a_portal_that_keeps_changing_its_epoch_is_slowed_down() {
        let (mut plan, state) = idle();
        plan.epoch_changed(0);
        plan.epoch_changed(0);
        assert!(matches!(plan.next(&state, 0), Step::Upload { .. }));
        plan.epoch_changed(0);
        assert_eq!(plan.next(&state, 0), Step::Wait(Some(60_000)));
        let status = plan.status(&state, None);
        assert_eq!((status.link, status.last_error.as_deref()), (Link::Offline, Some("the portal keeps changing its epoch")));
        // A lane read to its end under one epoch settles it.
        plan.uploaded(HEADS, &state, 60_000);
        plan.pulled(Lane::Core, 10, false, 0, 0);
        plan.epoch_changed(60_000);
        assert!(matches!(plan.next(&state, 60_000), Step::Upload { .. }));
    }

    #[test]
    fn a_reset_reads_every_lane_again_after_an_upload() {
        let (mut plan, mut state) = idle();
        plan.pulled(Lane::Directory, 30, true, 5, 0);
        plan.reset();
        state.cursors = [0, 0, 0];
        assert_eq!(plan.status(&state, None).download, None);
        assert!(matches!(plan.next(&state, 1), Step::Upload { .. }));
        plan.uploaded(Heads { core: 0, registrations: 0, directory: 0 }, &state, 1);
        // Even the empty lanes: their old rows must be swept.
        assert!(matches!(plan.next(&state, 1), Step::Pull { lane: Lane::Core, .. }));
    }
}
