//! Row changes: the one currency both SQLite and the in-memory model consume.
//!
//! A change comes from one of two places: a downloaded row ([`Change::Put`] or
//! [`Change::Del`], built by the sync thread) or a local event ([`project`]).

use serde::{Deserialize, Serialize};

use crate::domain::*;
use crate::event::LocalEvent;

/// A row of one mirrored collection. Its JSON is a download row of protocol.md
/// 5.2 without `rev` and `del`: `{"c": "course", "body": {…}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "c", content = "body", rename_all = "camelCase")]
pub enum Row {
    Event(Event),
    Course(Course),
    CompetitionGroup(CompetitionGroup),
    PaymentGroup(PaymentGroup),
    GroupMember(Member),
    Voucher(Voucher),
    MapPreference(MapPreference),
    ReservedCode(ReservedCode),
    InfoPage(InfoPage),
    Correction(Correction),
    Registration(Registration),
    Competitor(Competitor),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Event(String),
    Course(String),
    CompetitionGroup(String),
    PaymentGroup(String),
    GroupMember { payment_group_id: String, competitor_id: String },
    Voucher(String),
    MapPreference(String),
    ReservedCode(String),
    InfoPage(String),
    Correction { competitor_id: String, field: CorrectionField },
    Registration { event_id: String, competitor_id: String },
    Competitor(String),
}

impl Row {
    pub fn key(&self) -> Key {
        match self {
            Row::Event(r) => Key::Event(r.id.clone()),
            Row::Course(r) => Key::Course(r.id.clone()),
            Row::CompetitionGroup(r) => Key::CompetitionGroup(r.id.clone()),
            Row::PaymentGroup(r) => Key::PaymentGroup(r.id.clone()),
            Row::GroupMember(r) => Key::GroupMember {
                payment_group_id: r.payment_group_id.clone(),
                competitor_id: r.competitor_id.clone(),
            },
            Row::Voucher(r) => Key::Voucher(r.id.clone()),
            Row::MapPreference(r) => Key::MapPreference(r.competitor_id.clone()),
            Row::ReservedCode(r) => Key::ReservedCode(r.code.clone()),
            Row::InfoPage(r) => Key::InfoPage(r.id.clone()),
            Row::Correction(r) => Key::Correction { competitor_id: r.competitor_id.clone(), field: r.field },
            Row::Registration(r) => Key::Registration {
                event_id: r.event_id.clone(),
                competitor_id: r.competitor_id.clone(),
            },
            Row::Competitor(r) => Key::Competitor(r.id.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// Insert the row, or replace the one with the same key.
    Put(Row),
    /// Remove the row with this key.
    Del(Key),
    /// From a local event: a bare competitor, unless the code is already in the
    /// directory (then the official data stays).
    AddCompetitor(String),
    /// From a local event: a membership without a price of its own, unless the
    /// competitor is a member already.
    AddMember { payment_group_id: String, competitor_id: String },
    /// From a local event: mark the registration cancelled. The row stays, with
    /// this `seq`, so a stale download cannot bring it back.
    Cancel { event_id: String, competitor_id: String, at_ms: i64, seq: u64 },
}

/// What a local event does to the rows. Used when the event is saved and again
/// when the log is replayed from the journal.
pub fn project(event: &LocalEvent, seq: u64, at_ms: i64) -> Vec<Change> {
    let correction = |competitor_id: &String, field, value: String| {
        Change::Put(Row::Correction(Correction { competitor_id: competitor_id.clone(), field, value }))
    };
    match event {
        LocalEvent::RegistrationSaved {
            event_id,
            competitor_id,
            course_id,
            competition_group_id,
            price_cents,
            paid_cents,
            payment_method,
            paying_group_id,
            voucher_id,
        } => vec![Change::Put(Row::Registration(Registration {
            event_id: event_id.clone(),
            competitor_id: competitor_id.clone(),
            course_id: course_id.clone(),
            competition_group_id: competition_group_id.clone(),
            price_cents: *price_cents,
            paid_cents: *paid_cents,
            payment_method: *payment_method,
            paying_group_id: paying_group_id.clone(),
            voucher_id: voucher_id.clone(),
            cancelled: false,
            changed_at_ms: at_ms,
            seq,
        }))],
        LocalEvent::RegistrationCancelled { event_id, competitor_id } => vec![Change::Cancel {
            event_id: event_id.clone(),
            competitor_id: competitor_id.clone(),
            at_ms,
            seq,
        }],
        LocalEvent::CompetitorAdded { competitor_id, birth_year, gender, reserved } => {
            let mut changes = vec![Change::AddCompetitor(competitor_id.clone())];
            if let Some(gender) = gender {
                changes.push(correction(competitor_id, CorrectionField::Gender, gender.to_string()));
            }
            if let Some(year) = birth_year {
                changes.push(correction(competitor_id, CorrectionField::Birth, Birth::Year(*year).to_string()));
            }
            if *reserved {
                changes.push(Change::Put(Row::ReservedCode(ReservedCode { code: competitor_id.clone(), claimed: true })));
            }
            changes
        }
        LocalEvent::CompetitorCorrected { competitor_id, gender, birth } => {
            let gender = gender.map(|gender| correction(competitor_id, CorrectionField::Gender, gender.to_string()));
            let birth = birth.map(|birth| correction(competitor_id, CorrectionField::Birth, birth.to_string()));
            gender.into_iter().chain(birth).collect()
        }
        LocalEvent::GroupMemberAdded { payment_group_id, competitor_id } => vec![Change::AddMember {
            payment_group_id: payment_group_id.clone(),
            competitor_id: competitor_id.clone(),
        }],
    }
}
