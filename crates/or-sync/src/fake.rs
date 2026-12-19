//! The portal's side of protocol.md, in memory, for the tests. It keeps the
//! server's rules (streams, the skip/fork/gap table, one application per event
//! id, revisions, paging, epoch) and misbehaves on request.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use or_core::{Change, Competitor, Envelope, Key, Member, Row, project};
use or_store::Lane;
use serde_json::Value;

use crate::portal::{Portal, PortalError};
use crate::wire::{ChangesResponse, ChangesRow, Heads, PairRequest, PairResponse, PushRequest, PushResponse};

/// A request that reached the portal.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Call {
    Pair(PairRequest),
    Upload(PushRequest),
    Pull { lane: Lane, since: u64, limit: u32 },
}

#[derive(Debug, Clone)]
pub(crate) struct Stored {
    pub rev: u64,
    pub del: bool,
    pub row: Row,
}

/// Everything a backup of the portal's database would hold.
#[derive(Debug, Clone, Default)]
pub(crate) struct Data {
    pub epoch: u32,
    /// The portal-wide revision counter.
    pub rev: u64,
    /// Per stream, the events stored; the head is the length.
    pub streams: HashMap<String, Vec<Envelope>>,
    /// Every distinct event, in the order it was applied.
    pub applied: Vec<Envelope>,
    seen: HashSet<String>,
    pub rows: HashMap<Key, Stored>,
}

fn lane_of(row: &Row) -> Lane {
    match row {
        Row::Registration(_) => Lane::Registrations,
        Row::Competitor(_) => Lane::Directory,
        _ => Lane::Core,
    }
}

impl Data {
    pub(crate) fn epoch(&self) -> String {
        format!("epoch-{}", self.epoch)
    }

    /// An admin's change, or an applied event: the row gets the next revision.
    pub(crate) fn put(&mut self, row: Row) {
        self.rev += 1;
        self.rows.insert(row.key(), Stored { rev: self.rev, del: false, row });
    }

    /// The row stays, as a tombstone with a new revision.
    pub(crate) fn delete(&mut self, key: &Key) {
        self.rev += 1;
        let stored = self.rows.get_mut(key).expect("the row exists");
        (stored.rev, stored.del) = (self.rev, true);
    }

    pub(crate) fn head(&self, lane: Lane) -> u64 {
        self.rows.values().filter(|stored| lane_of(&stored.row) == lane).map(|stored| stored.rev).max().unwrap_or(0)
    }

    fn live(&self, key: &Key) -> Option<&Row> {
        self.rows.get(key).filter(|stored| !stored.del).map(|stored| &stored.row)
    }

    /// protocol.md 4.4. Every row the event addresses gets a new revision.
    fn apply(&mut self, event: &Envelope) {
        for change in project(&event.event, 0, event.at_ms) {
            match change {
                Change::Put(row) => self.put(row),
                Change::Del(key) => self.delete(&key),
                Change::AddCompetitor(id) => {
                    if self.live(&Key::Competitor(id.clone())).is_none() {
                        self.put(Row::Competitor(Competitor::bare(id)));
                    }
                }
                Change::AddMember { payment_group_id, competitor_id } => {
                    let new = Row::GroupMember(Member { payment_group_id, competitor_id, price_override_cents: None });
                    let member = self.live(&new.key()).cloned();
                    self.put(member.unwrap_or(new));
                }
                Change::Cancel { event_id, competitor_id, at_ms, .. } => {
                    if let Some(Row::Registration(registration)) = self.live(&Key::Registration { event_id, competitor_id }) {
                        let mut registration = registration.clone();
                        (registration.cancelled, registration.changed_at_ms) = (true, at_ms);
                        self.put(Row::Registration(registration));
                    }
                }
            }
        }
    }
}

type Hook = Box<dyn FnMut(&Call) + Send>;

pub(crate) struct Server {
    pub data: Data,
    /// Pairing code to device name. A code works once.
    pub codes: HashMap<String, String>,
    /// The one token that is valid.
    pub token: Option<String>,
    tokens: u32,
    pub max_batch: usize,
    /// No request arrives.
    pub offline: bool,
    /// Answers for the next requests, instead of handling them.
    pub refuse: VecDeque<PortalError>,
    /// The next request is handled, but its answer never arrives.
    pub lose_response: bool,
    /// Each request takes this long on the test clock.
    pub latency_ms: u64,
    /// Runs when a request has arrived, before it is handled.
    pub on_call: Option<Hook>,
    pub calls: Vec<Call>,
}

#[derive(Clone)]
pub(crate) struct FakePortal {
    server: Arc<Mutex<Server>>,
    /// The clock of the test, in milliseconds.
    pub clock: Arc<AtomicU64>,
}

impl FakePortal {
    pub(crate) fn new() -> FakePortal {
        let server = Server {
            data: Data::default(),
            codes: HashMap::new(),
            token: None,
            tokens: 0,
            max_batch: 200,
            offline: false,
            refuse: VecDeque::new(),
            lose_response: false,
            latency_ms: 0,
            on_call: None,
            calls: Vec::new(),
        };
        FakePortal { server: Arc::new(Mutex::new(server)), clock: Arc::new(AtomicU64::new(0)) }
    }

    /// Looks at the portal, or changes it.
    pub(crate) fn with<R>(&self, act: impl FnOnce(&mut Server) -> R) -> R {
        act(&mut self.server.lock().unwrap())
    }

    /// A device that is paired already.
    pub(crate) fn issue_token(&self) -> String {
        self.with(|server| {
            server.tokens += 1;
            let token = format!("ord_fake_{}", server.tokens);
            server.token = Some(token.clone());
            token
        })
    }

    /// The request arrives, or it does not.
    fn arrive(&self, call: Call, token: Option<&str>) -> Result<MutexGuard<'_, Server>, PortalError> {
        let mut server = self.server.lock().unwrap();
        self.clock.fetch_add(server.latency_ms, Ordering::Relaxed);
        if server.offline {
            return Err(PortalError::Offline { reason: "no network".into(), slow: false });
        }
        server.calls.push(call.clone());
        // The hook may use the portal itself.
        if let Some(mut hook) = server.on_call.take() {
            drop(server);
            hook(&call);
            server = self.server.lock().unwrap();
            server.on_call.get_or_insert(hook);
        }
        if let Some(error) = server.refuse.pop_front() {
            return Err(error);
        }
        if token.is_some_and(|token| server.token.as_deref() != Some(token)) {
            return Err(PortalError::Unauthorized("Unknown or revoked device token".into()));
        }
        Ok(server)
    }

    fn answer<T>(mut server: MutexGuard<'_, Server>, response: T) -> Result<T, PortalError> {
        if std::mem::take(&mut server.lose_response) {
            return Err(PortalError::Offline { reason: "timeout".into(), slow: true });
        }
        Ok(response)
    }
}

impl Portal for FakePortal {
    fn pair(&self, _portal_url: &str, request: &PairRequest) -> Result<PairResponse, PortalError> {
        let mut server = self.arrive(Call::Pair(request.clone()), None)?;
        let Some(device_name) = server.codes.remove(&request.code) else {
            return Err(PortalError::PairingInvalid);
        };
        server.tokens += 1;
        let token = format!("ord_fake_{}", server.tokens);
        server.token = Some(token.clone());
        Self::answer(server, PairResponse { device_id: "device-1".into(), device_name, token })
    }

    /// The table of protocol.md 4.3.
    fn upload(&self, _portal_url: &str, token: &str, request: &PushRequest) -> Result<PushResponse, PortalError> {
        let mut server = self.arrive(Call::Upload(request.clone()), Some(token))?;
        if request.events.len() > server.max_batch {
            return Err(PortalError::BatchTooLarge);
        }
        let data = &mut server.data;
        let mut stream = data.streams.get(&request.stream_id).cloned().unwrap_or_default();
        let mut new = Vec::new();
        for (at, event) in request.events.iter().enumerate() {
            let head = stream.len() as u64;
            if event.seq == 0 {
                return Err(PortalError::BadRequest("seq starts at 1".into()));
            } else if event.seq <= head {
                if stream[event.seq as usize - 1].id != event.id {
                    return Err(PortalError::StreamForked);
                }
            } else if event.seq == head + 1 {
                stream.push(event.clone());
                new.push(event);
            } else {
                // A gap at the very start: events this portal once acknowledged are gone.
                if at == 0 {
                    data.epoch += 1;
                }
                break;
            }
        }
        let acked_seq = stream.len() as u64;
        data.streams.insert(request.stream_id.clone(), stream);
        for event in new {
            // Held in another stream already: stored here too, applied once.
            if data.seen.insert(event.id.clone()) {
                data.apply(event);
                data.applied.push(event.clone());
            }
        }
        let response = PushResponse {
            acked_seq,
            server_time_ms: 0,
            epoch: data.epoch(),
            heads: Heads {
                core: data.head(Lane::Core),
                registrations: data.head(Lane::Registrations),
                directory: data.head(Lane::Directory),
            },
        };
        Self::answer(server, response)
    }

    fn pull(&self, _portal_url: &str, token: &str, lane: Lane, since: u64, limit: u32) -> Result<ChangesResponse, PortalError> {
        let mut server = self.arrive(Call::Pull { lane, since, limit }, Some(token))?;
        let data = &mut server.data;
        // The tablet has seen revisions this portal never gave out: it was restored.
        if since > data.rev {
            data.epoch += 1;
        }
        // Rows deleted before the tablet ever saw them are left out of a first download.
        let mut rows: Vec<&Stored> = data
            .rows
            .values()
            .filter(|stored| lane_of(&stored.row) == lane && stored.rev > since && !(since == 0 && stored.del))
            .collect();
        rows.sort_by_key(|stored| stored.rev);
        let remaining = rows.len().saturating_sub(limit as usize) as u64;
        rows.truncate(limit as usize);
        let response = ChangesResponse {
            epoch: data.epoch(),
            next: rows.last().map_or(since, |stored| stored.rev),
            more: remaining > 0,
            remaining,
            rows: rows
                .into_iter()
                .map(|stored| {
                    let Ok(Value::Object(mut row)) = serde_json::to_value(&stored.row) else { unreachable!() };
                    let Some(Value::String(c)) = row.remove("c") else { unreachable!() };
                    ChangesRow { c, rev: stored.rev, del: stored.del, body: row.remove("body").unwrap_or_default() }
                })
                .collect(),
        };
        Self::answer(server, response)
    }
}
