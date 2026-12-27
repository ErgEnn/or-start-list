//! The in-memory model: everything the screens read. Owned by the UI thread.
//!
//! It holds every mirrored row, including the registrations of all events
//! (vouchers in use and "has competed before" are derived from them), and a few
//! views that are rebuilt whenever a change could affect them.

use std::cmp::Ordering;
use std::collections::HashMap;

use crate::change::{Change, Key, Row};
use crate::domain::*;
use crate::rules::{Payer, payer_price};
use crate::text::{self, CollationKey};

/// S5: a search shows at most this many rows.
pub const SEARCH_LIMIT: usize = 500;

/// A competitor's slot in the directory. Stable while the model lives; the slot
/// of a competitor who was removed stays empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CompetitorIdx(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter<'a> {
    All,
    /// A payment group id.
    Group(&'a str),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hits {
    /// How many competitors matched; `ids` holds the best [`SEARCH_LIMIT`].
    pub total: usize,
    pub ids: Vec<CompetitorIdx>,
}

/// One line of the competitor list.
#[derive(Debug, Clone, Copy)]
pub struct RowView<'a> {
    /// Official values: EOL code (`id`), names, club, SI cards.
    pub competitor: &'a Competitor,
    /// Effective values: the desk correction if there is one, else the official one.
    pub gender: Option<Gender>,
    pub birth: Option<Birth>,
    /// G4: colour of the first payment group that has one and lists this person.
    /// For "All" and search; a group filter shows no tint.
    pub tint: Option<Color>,
    /// The registration at the selected event, if there is one and it is not cancelled.
    pub registration: Option<&'a Registration>,
    /// `None` when not registered or the course is undecided.
    pub course_name: Option<&'a str>,
}

// Field tags of a search record, in rank order (S4).
const TAG_EOL: u8 = 1;
const TAG_LAST: u8 = 2;
const TAG_FIRST: u8 = 3;
const TAG_SI: u8 = 4;
const TAG_CLUB: u8 = 5;

/// How well a query word matched, best first (S6).
const EXACT: u8 = 0;
const FOLDED: u8 = 1;
const INSIDE: u8 = 2;
const TYPO: u8 = 3;
/// A word of this many letters is also looked for inside names.
const INSIDE_MIN_LETTERS: usize = 3;
/// A word of this many letters may hold one typing error...
const TYPO_MIN_LETTERS: usize = 4;
/// ...when the search found fewer people than this without allowing one.
const TYPO_BELOW: usize = 10;
/// Marks a stored word whose typed form differs from the folded one.
const HAS_TYPED: u8 = 0x80;

#[derive(Debug)]
struct Slot {
    competitor: Competitor,
    /// G5: last name, first name; the EOL code breaks ties.
    sort_key: (CollationKey, CollationKey),
    /// Search record: every word of every field as `[field tag][length][folded
    /// bytes]`, fields in rank order. A word that folding changed (`šmigun`)
    /// has [`HAS_TYPED`] set in its tag and `[length][typed bytes]` after it.
    words: Box<[u8]>,
}

impl Slot {
    fn new(competitor: Competitor) -> Slot {
        // One length byte. No name has a 255-byte word; if one does, its start still matches.
        fn push(words: &mut Vec<u8>, word: &str) {
            let mut length = word.len().min(255);
            while !word.is_char_boundary(length) {
                length -= 1;
            }
            words.push(length as u8);
            words.extend_from_slice(&word.as_bytes()[..length]);
        }
        let mut words = Vec::new();
        let mut add = |tag: u8, field: &str| {
            for (typed, folded) in text::words(field) {
                let differs = typed != folded;
                words.push(if differs { tag | HAS_TYPED } else { tag });
                push(&mut words, &folded);
                if differs {
                    push(&mut words, &typed);
                }
            }
        };
        add(TAG_EOL, &competitor.id);
        add(TAG_LAST, &competitor.last_name);
        add(TAG_FIRST, &competitor.first_name);
        competitor.si_cards.iter().for_each(|card| add(TAG_SI, card));
        add(TAG_CLUB, &competitor.club);
        let sort_key = (text::collation_key(&competitor.last_name), text::collation_key(&competitor.first_name));
        Slot { competitor, sort_key, words: words.into() }
    }
}

/// A query word: as typed (lower-cased) and folded.
struct Token {
    typed: String,
    folded: String,
    letters: usize,
}

/// S2, S6: the best `(quality, field tag)` any word of the record gives the
/// token. Words are stored in rank order, so among equals the first is kept.
#[inline]
fn best_match(record: &[u8], token: &Token, typos: bool) -> Option<(u8, u8)> {
    let (typed, folded) = (token.typed.as_bytes(), token.folded.as_bytes());
    let mut best: Option<(u8, u8)> = None;
    let mut rest = record;
    while let [tagged, length, after @ ..] = rest {
        let tag = tagged & !HAS_TYPED;
        let (word, mut next) = after.split_at(*length as usize);
        let mut word_typed = word;
        if tagged & HAS_TYPED != 0
            && let [length, after @ ..] = next
        {
            (word_typed, next) = after.split_at(*length as usize);
        }
        rest = next;
        let name = tag == TAG_LAST || tag == TAG_FIRST;
        // The first byte decides for most words, without a call.
        let quality = if word.first() == folded.first() && word.starts_with(folded) {
            if word_typed.starts_with(typed) {
                return Some((EXACT, tag));
            }
            FOLDED
        } else if !name {
            continue;
        } else if token.letters >= INSIDE_MIN_LETTERS && word.windows(folded.len()).any(|part| part == folded) {
            INSIDE
        } else if typos && token.letters >= TYPO_MIN_LETTERS && text::within_one_typo_bytes(folded, word) {
            TYPO
        } else {
            continue;
        };
        if best.is_none_or(|found| quality < found.0) {
            best = Some((quality, tag));
        }
    }
    best
}

/// Desk values that override the register.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Overlay {
    gender: Option<Gender>,
    birth: Option<Birth>,
}

#[derive(Debug, Default)]
struct Views {
    /// Payment group ids in display order: `sort_order` descending, name, id.
    groups: Vec<String>,
    /// G2: everyone in any group, plus everyone registered at the selected event.
    all: Vec<CompetitorIdx>,
    /// G3: one list per payment group.
    by_group: HashMap<String, Vec<CompetitorIdx>>,
    /// Courses of the selected event, in portal order.
    courses: Vec<Course>,
    /// T1: registrations of the selected event, not cancelled, most recently changed first.
    recent: Vec<Registration>,
}

#[derive(Debug, Default)]
pub struct Model {
    slots: Vec<Option<Slot>>,
    by_id: HashMap<String, u32>,
    corrections: HashMap<String, Overlay>,
    events: HashMap<String, Event>,
    courses: HashMap<String, Course>,
    competition_groups: HashMap<String, CompetitionGroup>,
    payment_groups: HashMap<String, PaymentGroup>,
    /// By competitor, each list sorted by group id.
    members: HashMap<String, Vec<Member>>,
    /// By competitor, each list sorted by voucher id.
    vouchers: HashMap<String, Vec<Voucher>>,
    voucher_owner: HashMap<String, String>,
    map_preferences: HashMap<String, MapPreference>,
    /// Code to "claimed".
    reserved_codes: HashMap<String, bool>,
    info_pages: HashMap<String, InfoPage>,
    /// By competitor, each list sorted by event id. Cancelled ones included.
    registrations: HashMap<String, Vec<Registration>>,
    /// Kept even while the event is missing: see [`Model::selected_event`].
    selected: Option<String>,
    views: Views,
}

/// Same rows and same selected event. Slot numbers may differ.
impl PartialEq for Model {
    fn eq(&self, other: &Model) -> bool {
        self.by_id.len() == other.by_id.len()
            && self.by_id.keys().all(|id| self.competitor(id) == other.competitor(id))
            && self.corrections == other.corrections
            && self.events == other.events
            && self.courses == other.courses
            && self.competition_groups == other.competition_groups
            && self.payment_groups == other.payment_groups
            && self.members == other.members
            && self.vouchers == other.vouchers
            && self.map_preferences == other.map_preferences
            && self.reserved_codes == other.reserved_codes
            && self.info_pages == other.info_pages
            && self.registrations == other.registrations
            && self.selected == other.selected
    }
}

fn upsert<T>(list: &mut Vec<T>, item: T, key: impl Fn(&T) -> &str) {
    match list.binary_search_by(|probe| key(probe).cmp(key(&item))) {
        Ok(at) => list[at] = item,
        Err(at) => list.insert(at, item),
    }
}

fn remove<T>(map: &mut HashMap<String, Vec<T>>, owner: &str, gone: impl Fn(&T) -> bool) {
    if let Some(list) = map.get_mut(owner) {
        list.retain(|item| !gone(item));
        if list.is_empty() {
            map.remove(owner);
        }
    }
}

fn active(registration: &&Registration) -> bool {
    !registration.cancelled
}

/// Vouchers of one group that are free to use: no registration that is not
/// cancelled names them, other than the one at `editing` (the selected event),
/// which keeps or gives back its own voucher.
fn free_vouchers<'a>(
    vouchers: &'a [Voucher],
    registrations: &'a [Registration],
    group_id: &'a str,
    editing: Option<&'a str>,
) -> impl Iterator<Item = &'a Voucher> {
    vouchers.iter().filter(move |voucher| {
        voucher.payment_group_id == group_id
            && !registrations.iter().filter(active).any(|registration| {
                registration.voucher_id.as_deref() == Some(voucher.id.as_str()) && Some(registration.event_id.as_str()) != editing
            })
    })
}

/// Whether a group lists (and, unless auto, covers) a competitor.
fn in_group(
    group: &PaymentGroup,
    registrations: &[Registration],
    members: &[Member],
    vouchers: &[Voucher],
    editing: Option<&str>,
) -> bool {
    if group.auto_from_registrations {
        registrations.iter().any(|registration| !registration.cancelled)
    } else if group.uses_vouchers {
        free_vouchers(vouchers, registrations, &group.id, editing).next().is_some()
    } else {
        members.iter().any(|member| member.payment_group_id == group.id)
    }
}

impl Model {
    // ---- changes ----

    /// Applies changes in order, then rebuilds the lists once if any of them
    /// could have changed. Hand over everything drained in one frame in one call.
    pub fn apply(&mut self, changes: impl IntoIterator<Item = Change>) {
        let mut stale = false;
        for change in changes {
            stale |= self.apply_one(change);
        }
        if stale {
            self.rebuild();
        }
    }

    /// The UI also has to persist this (the store's `selected event` setting).
    pub fn select_event(&mut self, event_id: Option<String>) {
        self.selected = event_id;
        self.rebuild();
    }

    /// Returns whether the views may be stale.
    fn apply_one(&mut self, change: Change) -> bool {
        match change {
            Change::Put(row) => self.put(row),
            Change::Del(key) => self.del(key),
            Change::AddCompetitor(id) => !self.by_id.contains_key(&id) && self.put(Row::Competitor(Competitor::bare(id))),
            Change::AddMember { payment_group_id, competitor_id } => {
                let exists = self.members_of(&competitor_id).iter().any(|m| m.payment_group_id == payment_group_id);
                !exists && self.put(Row::GroupMember(Member { payment_group_id, competitor_id, price_override_cents: None }))
            }
            Change::Cancel { event_id, competitor_id, at_ms, seq } => {
                let registration = self.registrations.get_mut(&competitor_id).and_then(|list| list.iter_mut().find(|r| r.event_id == event_id));
                registration.is_some_and(|registration| {
                    registration.cancelled = true;
                    registration.changed_at_ms = at_ms;
                    registration.seq = seq;
                    true
                })
            }
        }
    }

    /// Only people with a membership, a voucher or a registration can be in a list.
    fn may_be_listed(&self, competitor_id: &str) -> bool {
        self.members.contains_key(competitor_id)
            || self.vouchers.contains_key(competitor_id)
            || self.registrations.contains_key(competitor_id)
    }

    fn set_overlay(&mut self, competitor_id: String, field: CorrectionField, value: Option<&str>) {
        let mut overlay = self.corrections.get(&competitor_id).copied().unwrap_or_default();
        match field {
            CorrectionField::Gender => overlay.gender = value.and_then(|value| value.parse().ok()),
            CorrectionField::Birth => overlay.birth = value.and_then(|value| value.parse().ok()),
        }
        if overlay == Overlay::default() {
            self.corrections.remove(&competitor_id);
        } else {
            self.corrections.insert(competitor_id, overlay);
        }
    }

    fn drop_voucher(&mut self, voucher_id: &str) {
        if let Some(owner) = self.voucher_owner.remove(voucher_id) {
            remove(&mut self.vouchers, &owner, |voucher| voucher.id == voucher_id);
        }
    }

    /// Returns whether the views may be stale.
    fn put(&mut self, row: Row) -> bool {
        match row {
            Row::Competitor(competitor) => {
                let stale = self.may_be_listed(&competitor.id);
                let slot = Slot::new(competitor);
                match self.by_id.get(&slot.competitor.id) {
                    Some(&at) => self.slots[at as usize] = Some(slot),
                    None => {
                        self.by_id.insert(slot.competitor.id.clone(), self.slots.len() as u32);
                        self.slots.push(Some(slot));
                    }
                }
                stale
            }
            Row::Correction(correction) => {
                self.set_overlay(correction.competitor_id, correction.field, Some(&correction.value));
                false
            }
            Row::CompetitionGroup(group) => {
                self.competition_groups.insert(group.id.clone(), group);
                false
            }
            Row::MapPreference(preference) => {
                self.map_preferences.insert(preference.competitor_id.clone(), preference);
                false
            }
            Row::ReservedCode(code) => {
                self.reserved_codes.insert(code.code, code.claimed);
                false
            }
            Row::InfoPage(page) => {
                self.info_pages.insert(page.id.clone(), page);
                false
            }
            Row::Event(event) => {
                self.events.insert(event.id.clone(), event);
                true
            }
            Row::Course(course) => {
                self.courses.insert(course.id.clone(), course);
                true
            }
            Row::PaymentGroup(group) => {
                self.payment_groups.insert(group.id.clone(), group);
                true
            }
            Row::GroupMember(member) => {
                upsert(self.members.entry(member.competitor_id.clone()).or_default(), member, |m| &m.payment_group_id);
                true
            }
            Row::Voucher(voucher) => {
                // The same id may come back under another competitor.
                self.drop_voucher(&voucher.id);
                self.voucher_owner.insert(voucher.id.clone(), voucher.competitor_id.clone());
                upsert(self.vouchers.entry(voucher.competitor_id.clone()).or_default(), voucher, |v| &v.id);
                true
            }
            Row::Registration(registration) => {
                let list = self.registrations.entry(registration.competitor_id.clone()).or_default();
                upsert(list, registration, |r| &r.event_id);
                true
            }
        }
    }

    /// Returns whether the views may be stale.
    fn del(&mut self, key: Key) -> bool {
        match key {
            Key::Competitor(id) => {
                let Some(at) = self.by_id.remove(&id) else { return false };
                self.slots[at as usize] = None;
                self.may_be_listed(&id)
            }
            Key::Correction { competitor_id, field } => {
                self.set_overlay(competitor_id, field, None);
                false
            }
            Key::CompetitionGroup(id) => {
                self.competition_groups.remove(&id);
                false
            }
            Key::MapPreference(competitor_id) => {
                self.map_preferences.remove(&competitor_id);
                false
            }
            Key::ReservedCode(code) => {
                self.reserved_codes.remove(&code);
                false
            }
            Key::InfoPage(id) => {
                self.info_pages.remove(&id);
                false
            }
            Key::Event(id) => {
                self.events.remove(&id);
                true
            }
            Key::Course(id) => {
                self.courses.remove(&id);
                true
            }
            Key::PaymentGroup(id) => {
                self.payment_groups.remove(&id);
                true
            }
            Key::GroupMember { payment_group_id, competitor_id } => {
                remove(&mut self.members, &competitor_id, |member| member.payment_group_id == payment_group_id);
                true
            }
            Key::Voucher(id) => {
                self.drop_voucher(&id);
                true
            }
            Key::Registration { event_id, competitor_id } => {
                remove(&mut self.registrations, &competitor_id, |registration| registration.event_id == event_id);
                true
            }
        }
    }

    // shortcut: every list is rebuilt and re-sorted after each relevant change
    // (a few ms for 20,000 listed people). Make it incremental if applying a
    // change ever costs more than a frame on the tablet.
    fn rebuild(&mut self) {
        let selected = self.selected_event().map(|event| event.id.clone());
        let editing = selected.as_deref();

        let mut groups: Vec<&PaymentGroup> = self.payment_groups.values().collect();
        groups.sort_by(|a, b| {
            b.sort_order.cmp(&a.sort_order).then_with(|| a.name.cmp(&b.name)).then_with(|| a.id.cmp(&b.id))
        });

        let mut all = Vec::new();
        let mut lists = vec![Vec::new(); groups.len()];
        let members_only = self.members.keys();
        let with_vouchers = self.vouchers.keys().filter(|id| !self.members.contains_key(*id));
        let registered = self
            .registrations
            .keys()
            .filter(|id| !self.members.contains_key(*id) && !self.vouchers.contains_key(*id));
        for id in members_only.chain(with_vouchers).chain(registered) {
            let Some(&at) = self.by_id.get(id) else { continue };
            let (registrations, members, vouchers) = (self.registrations_of(id), self.members_of(id), self.vouchers_of(id));
            let mut listed = registrations.iter().filter(active).any(|r| Some(r.event_id.as_str()) == editing);
            for (group, list) in groups.iter().zip(&mut lists) {
                if in_group(group, registrations, members, vouchers, editing) {
                    list.push(CompetitorIdx(at));
                    listed = true;
                }
            }
            if listed {
                all.push(CompetitorIdx(at));
            }
        }
        // One collation sort; the group lists reuse its order.
        all.sort_unstable_by(|a, b| self.order(*a, *b));
        let mut rank = vec![0u32; self.slots.len()];
        for (position, idx) in all.iter().enumerate() {
            rank[idx.0 as usize] = position as u32;
        }
        for list in &mut lists {
            list.sort_unstable_by_key(|idx| rank[idx.0 as usize]);
        }

        let mut courses: Vec<Course> =
            self.courses.values().filter(|course| Some(course.event_id.as_str()) == editing).cloned().collect();
        courses.sort_by(|a, b| {
            a.sort_order.cmp(&b.sort_order).then_with(|| a.name.cmp(&b.name)).then_with(|| a.id.cmp(&b.id))
        });

        let mut recent: Vec<Registration> = self
            .registrations
            .values()
            .flatten()
            .filter(|r| !r.cancelled && Some(r.event_id.as_str()) == editing)
            .cloned()
            .collect();
        recent.sort_by(|a, b| {
            b.changed_at_ms
                .cmp(&a.changed_at_ms)
                .then_with(|| b.seq.cmp(&a.seq))
                .then_with(|| a.competitor_id.cmp(&b.competitor_id))
        });

        let groups: Vec<String> = groups.iter().map(|group| group.id.clone()).collect();
        let by_group = groups.iter().cloned().zip(lists).collect();
        self.views = Views { groups, all, by_group, courses, recent };
    }

    fn slot(&self, idx: CompetitorIdx) -> Option<&Slot> {
        self.slots.get(idx.0 as usize)?.as_ref()
    }

    /// G5. Both must be live slots; lists and search results only hold those.
    fn order(&self, a: CompetitorIdx, b: CompetitorIdx) -> Ordering {
        let (Some(a), Some(b)) = (self.slot(a), self.slot(b)) else { return Ordering::Equal };
        a.sort_key.cmp(&b.sort_key).then_with(|| a.competitor.id.cmp(&b.competitor.id))
    }

    fn registrations_of(&self, competitor_id: &str) -> &[Registration] {
        self.registrations.get(competitor_id).map_or(&[], Vec::as_slice)
    }

    fn members_of(&self, competitor_id: &str) -> &[Member] {
        self.members.get(competitor_id).map_or(&[], Vec::as_slice)
    }

    fn vouchers_of(&self, competitor_id: &str) -> &[Voucher] {
        self.vouchers.get(competitor_id).map_or(&[], Vec::as_slice)
    }

    // ---- events ----

    /// All events, by date, then name.
    pub fn events(&self) -> Vec<&Event> {
        let mut events: Vec<&Event> = self.events.values().collect();
        events.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.name.cmp(&b.name)).then_with(|| a.id.cmp(&b.id)));
        events
    }

    /// V3: `None` when nothing was selected or the selected event no longer
    /// exists. The choice itself is kept, so an event that comes back (deleted
    /// and restored in the portal) is selected again.
    pub fn selected_event(&self) -> Option<&Event> {
        self.events.get(self.selected.as_deref()?)
    }

    fn editing(&self) -> Option<&str> {
        self.selected_event().map(|event| event.id.as_str())
    }

    /// Courses of the selected event, in portal order.
    pub fn courses(&self) -> &[Course] {
        &self.views.courses
    }

    pub fn competition_groups(&self) -> impl Iterator<Item = &CompetitionGroup> {
        self.competition_groups.values()
    }

    pub fn competition_group(&self, id: &str) -> Option<&CompetitionGroup> {
        self.competition_groups.get(id)
    }

    /// Info pages in portal order.
    pub fn info_pages(&self) -> Vec<&InfoPage> {
        let mut pages: Vec<&InfoPage> = self.info_pages.values().collect();
        pages.sort_by(|a, b| a.sort_order.cmp(&b.sort_order).then_with(|| a.title.cmp(&b.title)).then_with(|| a.id.cmp(&b.id)));
        pages
    }

    /// Reserved EOL codes nobody has claimed yet, ascending.
    pub fn free_codes(&self) -> Vec<&str> {
        let mut codes: Vec<&str> =
            self.reserved_codes.iter().filter(|(_, claimed)| !**claimed).map(|(code, _)| code.as_str()).collect();
        // Shorter first, so numeric codes sort as numbers.
        codes.sort_unstable_by_key(|code| (code.len(), *code));
        codes
    }

    /// Whether the code is on the reserved list, claimed or not.
    pub fn is_reserved(&self, code: &str) -> bool {
        self.reserved_codes.contains_key(code)
    }

    // ---- competitors ----

    pub fn competitor_count(&self) -> usize {
        self.by_id.len()
    }

    pub fn idx_of(&self, competitor_id: &str) -> Option<CompetitorIdx> {
        self.by_id.get(competitor_id).map(|&at| CompetitorIdx(at))
    }

    pub fn competitor(&self, competitor_id: &str) -> Option<&Competitor> {
        Some(&self.slot(self.idx_of(competitor_id)?)?.competitor)
    }

    /// E1: gender and birth with the desk correction laid over the register.
    pub fn effective(&self, competitor_id: &str) -> (Option<Gender>, Option<Birth>) {
        let overlay = self.corrections.get(competitor_id).copied().unwrap_or_default();
        let official = self.competitor(competitor_id);
        (
            overlay.gender.or(official.and_then(|competitor| competitor.gender)),
            overlay.birth.or(official.and_then(|competitor| competitor.birth)),
        )
    }

    pub fn map_preference(&self, competitor_id: &str) -> Option<&MapPreference> {
        self.map_preferences.get(competitor_id)
    }

    /// `None` when the competitor has since been removed from the directory.
    pub fn row(&self, idx: CompetitorIdx) -> Option<RowView<'_>> {
        let competitor = &self.slot(idx)?.competitor;
        let id = competitor.id.as_str();
        let (gender, birth) = self.effective(id);
        let (registrations, members, vouchers) = (self.registrations_of(id), self.members_of(id), self.vouchers_of(id));
        let editing = self.editing();
        let tint = self
            .payment_groups()
            .filter(|group| in_group(group, registrations, members, vouchers, editing))
            .find_map(|group| group.color);
        let registration = self.registration(id);
        let course_name = registration
            .and_then(|registration| registration.course_id.as_ref())
            .and_then(|course_id| self.courses.get(course_id))
            .map(|course| course.name.as_str());
        Some(RowView { competitor, gender, birth, tint, registration, course_name })
    }

    // ---- lists and search ----

    /// Payment groups in display order. With [`Filter::Group`] and [`Model::list`]
    /// these are the filter chips after "All".
    pub fn payment_groups(&self) -> impl Iterator<Item = &PaymentGroup> {
        self.views.groups.iter().filter_map(|id| self.payment_groups.get(id))
    }

    pub fn payment_group(&self, id: &str) -> Option<&PaymentGroup> {
        self.payment_groups.get(id)
    }

    /// G2, G3: the list shown while the search field is empty. Already sorted (G5).
    pub fn list(&self, filter: Filter) -> &[CompetitorIdx] {
        match filter {
            Filter::All => &self.views.all,
            Filter::Group(id) => self.views.by_group.get(id).map_or(&[], Vec::as_slice),
        }
    }

    /// S1–S6. `None` when the query holds no letters or digits: show [`Model::list`].
    ///
    /// "All" searches the whole directory, a group filter its own list. Every
    /// word of the query must match a word of the EOL code, a name, an SI card
    /// or the club. Best first (S6): a word that starts exactly as typed, then
    /// one that does after folding (`s` for `š`), then, in names only, the
    /// query inside a word. When that finds fewer than [`TYPO_BELOW`] people,
    /// names within one typing error follow. Within a tier: S4.
    // shortcut: a plain scan of every record, about two milliseconds at 50,000
    // people on a desktop. If it exceeds 8 ms on the tablet, add a first-letter
    // bitmask per record, then narrow from the previous result.
    pub fn search(&self, query: &str, filter: Filter) -> Option<Hits> {
        let tokens: Vec<Token> = text::words(query)
            .into_iter()
            .map(|(typed, folded)| Token { letters: folded.chars().count(), typed, folded })
            .collect();
        tokens.first()?;
        // (worst quality of a token, field matched by the first token, length
        // of the EOL code if that matched, who)
        type Hit = (u8, u8, usize, CompetitorIdx);
        let scan = |found: &mut Vec<Hit>, typos: bool| {
            let mut one = |idx: CompetitorIdx, slot: &Slot| {
                let mut worst = EXACT;
                let mut field = None;
                for token in &tokens {
                    let Some((quality, tag)) = best_match(&slot.words, token, typos) else { return };
                    worst = worst.max(quality);
                    field.get_or_insert(tag);
                }
                // The second pass adds only who the first did not find.
                if let Some(field) = field.filter(|_| !typos || worst == TYPO) {
                    let code_length = if field == TAG_EOL { slot.competitor.id.chars().count() } else { 0 };
                    found.push((worst, field, code_length, idx));
                }
            };
            match filter {
                Filter::All => {
                    for (at, slot) in self.slots.iter().enumerate() {
                        if let Some(slot) = slot {
                            one(CompetitorIdx(at as u32), slot);
                        }
                    }
                }
                Filter::Group(_) => {
                    for &idx in self.list(filter) {
                        if let Some(slot) = self.slot(idx) {
                            one(idx, slot);
                        }
                    }
                }
            }
        };
        let mut found: Vec<Hit> = Vec::new();
        scan(&mut found, false);
        if found.len() < TYPO_BELOW && tokens.iter().any(|token| token.letters >= TYPO_MIN_LETTERS) {
            scan(&mut found, true);
        }
        let total = found.len();
        let rank = |a: &Hit, b: &Hit| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)).then_with(|| self.order(a.3, b.3));
        if total > SEARCH_LIMIT {
            found.select_nth_unstable_by(SEARCH_LIMIT, rank);
            found.truncate(SEARCH_LIMIT);
        }
        found.sort_unstable_by(rank);
        Some(Hits { total, ids: found.into_iter().map(|hit| hit.3).collect() })
    }

    /// Everyone in the directory, in no particular order.
    pub fn competitors(&self) -> impl Iterator<Item = &Competitor> {
        self.slots.iter().flatten().map(|slot| &slot.competitor)
    }

    /// J1, J4: the letters present in a list and where each starts.
    pub fn jump_index(&self, list: &[CompetitorIdx]) -> JumpIndex {
        let alphabet: Vec<String> = text::ESTONIAN_ALPHABET.chars().map(|letter| letter.to_uppercase().collect()).collect();
        let mut letters: Vec<Option<JumpLetter>> = vec![None; alphabet.len()];
        for (row, idx) in list.iter().enumerate() {
            let Some(slot) = self.slot(*idx) else { continue };
            let name = &slot.competitor.last_name;
            let Some(letter) = text::jump_prefix(name, 1) else { continue };
            let Some(at) = alphabet.iter().position(|known| *known == letter) else { continue };
            let entry = letters[at].get_or_insert_with(|| JumpLetter { letter, row, prefixes: Vec::new() });
            if let Some(prefix) = text::jump_prefix(name, 2)
                && !entry.prefixes.iter().any(|(known, _)| *known == prefix)
            {
                entry.prefixes.push((prefix, row));
            }
        }
        JumpIndex { letters: letters.into_iter().flatten().collect() }
    }

    // ---- registrations and money ----

    /// The competitor's registration at the selected event, unless cancelled.
    pub fn registration(&self, competitor_id: &str) -> Option<&Registration> {
        let editing = self.editing()?;
        self.registrations_of(competitor_id).iter().filter(active).find(|r| r.event_id == editing)
    }

    /// T1: the selected event's registrations, most recently changed first. The
    /// "recent" strip shows the head of it, the registrations page all of it.
    pub fn registrations(&self) -> &[Registration] {
        &self.views.recent
    }

    /// T1: what the last 2, 3 and 4 registrations paid together (a family at the desk).
    pub fn totals(&self) -> [i64; 3] {
        [2, 3, 4].map(|count| self.views.recent.iter().take(count).map(|r| r.paid_cents).sum())
    }

    /// The groups that cover the competitor at the selected event, in display
    /// order, each with the price it gives (design.md 3.8). A plain group covers
    /// its members; a voucher group covers who holds a free voucher; an auto
    /// group never pays. For a voucher group the payer names the voucher to
    /// spend: the one the registration being edited already names, else the
    /// lowest id that is free.
    pub fn payers(&self, competitor_id: &str, full_cents: i64) -> Vec<Payer> {
        let (registrations, members, vouchers) =
            (self.registrations_of(competitor_id), self.members_of(competitor_id), self.vouchers_of(competitor_id));
        let editing = self.editing();
        let named = self.registration(competitor_id).and_then(|registration| registration.voucher_id.as_deref());
        self.payment_groups()
            .filter(|group| !group.auto_from_registrations)
            .filter_map(|group| {
                let member = members.iter().find(|member| member.payment_group_id == group.id);
                let voucher_id = if group.uses_vouchers {
                    let mut free = free_vouchers(vouchers, registrations, &group.id, editing).peekable();
                    let lowest = free.peek().copied()?;
                    Some(free.find(|voucher| Some(voucher.id.as_str()) == named).unwrap_or(lowest).id.clone())
                } else {
                    member?;
                    None
                };
                let price_cents = payer_price(full_cents, member.and_then(|m| m.price_override_cents), group.price_override_cents);
                Some(Payer { group_id: group.id.clone(), price_cents, voucher_id })
            })
            .collect()
    }

    /// The price a group gives this competitor when staff pick it at the desk.
    pub fn desk_price(&self, competitor_id: &str, group: &PaymentGroup, full_cents: i64) -> i64 {
        let member = self.members_of(competitor_id).iter().find(|member| member.payment_group_id == group.id);
        payer_price(full_cents, member.and_then(|m| m.price_override_cents), group.price_override_cents)
    }

    /// How many vouchers of a group the competitor can still use at the selected
    /// event, counting the one its registration there already names.
    pub fn free_voucher_count(&self, competitor_id: &str, group_id: &str) -> usize {
        free_vouchers(self.vouchers_of(competitor_id), self.registrations_of(competitor_id), group_id, self.editing()).count()
    }
}

/// J1: the quick-jump bar of one list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JumpIndex {
    /// In alphabet order: `A…R S Š Z Ž T U V W Õ Ä Ö Ü X Y`.
    pub letters: Vec<JumpLetter>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JumpLetter {
    /// Upper case, as [`text::jump_prefix`] gives it.
    pub letter: String,
    /// First row of the list with this initial.
    pub row: usize,
    /// The letter's two-letter prefixes (`"KA"`, `"KE"`, …) and their first rows.
    pub prefixes: Vec<(String, usize)>,
}

impl JumpIndex {
    /// The first row for a letter or a two-letter prefix.
    pub fn row(&self, key: &str) -> Option<usize> {
        let letter = self.letters.iter().find(|entry| key.starts_with(&entry.letter))?;
        if key == letter.letter {
            return Some(letter.row);
        }
        letter.prefixes.iter().find(|(prefix, _)| prefix == key).map(|(_, row)| *row)
    }
}

/// J2, J3: what is selected in the quick-jump bar. Rows whose
/// `jump_prefix(last_name, n)` equals the selection are the highlighted ones.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Jump(Option<String>);

impl Jump {
    /// The selected letter or two-letter prefix. While something is selected the
    /// bar shows that letter's prefixes and a close button.
    pub fn selected(&self) -> Option<&str> {
        self.0.as_deref()
    }

    /// A tap on a letter or prefix. Returns the row to scroll to. Tapping the
    /// selected prefix again goes back to its letter.
    pub fn tap(&mut self, key: &str, index: &JumpIndex) -> Option<usize> {
        let again = self.0.as_deref() == Some(key);
        let key = match key.char_indices().nth(1) {
            Some((second, _)) if again => &key[..second],
            _ => key,
        };
        let row = index.row(key)?;
        self.0 = Some(key.to_owned());
        Some(row)
    }

    /// The close button, and J3: call it when the filter changes.
    pub fn close(&mut self) {
        self.0 = None;
    }

    /// J3: call it when the list changed; the selection is dropped if it left the list.
    pub fn retain(&mut self, index: &JumpIndex) {
        if self.0.as_deref().is_some_and(|key| index.row(key).is_none()) {
            self.0 = None;
        }
    }
}
