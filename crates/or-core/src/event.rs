//! Facts recorded on the tablet. The JSON of [`Envelope`] is exactly the event
//! envelope of `docs/rewrite/protocol.md` 4.1–4.2: the same bytes go into the
//! local log, the journal file and the upload.

use serde::{Deserialize, Serialize};

use crate::domain::{Birth, Gender, PaymentMethod, Registration};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
pub enum LocalEvent {
    /// The registration now has exactly this state (create, change or restore).
    #[serde(rename = "registration.saved", rename_all = "camelCase")]
    RegistrationSaved {
        event_id: String,
        competitor_id: String,
        course_id: Option<String>,
        competition_group_id: String,
        price_cents: i64,
        paid_cents: i64,
        payment_method: PaymentMethod,
        paying_group_id: Option<String>,
        voucher_id: Option<String>,
    },
    #[serde(rename = "registration.cancelled", rename_all = "camelCase")]
    RegistrationCancelled { event_id: String, competitor_id: String },
    #[serde(rename = "competitor.added", rename_all = "camelCase")]
    CompetitorAdded { competitor_id: String, birth_year: Option<i16>, gender: Option<Gender>, reserved: bool },
    /// A `None` field was not corrected.
    #[serde(rename = "competitor.corrected", rename_all = "camelCase")]
    CompetitorCorrected { competitor_id: String, gender: Option<Gender>, birth: Option<Birth> },
    #[serde(rename = "group.memberAdded", rename_all = "camelCase")]
    GroupMemberAdded { payment_group_id: String, competitor_id: String },
}

/// An event with its identity and its place in the tablet's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    /// UUID v7, minted when the event is appended.
    pub id: String,
    pub seq: u64,
    pub at_ms: i64,
    #[serde(flatten)]
    pub event: LocalEvent,
}

impl Registration {
    /// The event that records this state again: undo of a change or of a cancel.
    pub fn saved_event(&self) -> LocalEvent {
        LocalEvent::RegistrationSaved {
            event_id: self.event_id.clone(),
            competitor_id: self.competitor_id.clone(),
            course_id: self.course_id.clone(),
            competition_group_id: self.competition_group_id.clone(),
            price_cents: self.price_cents,
            paid_cents: self.paid_cents,
            payment_method: self.payment_method,
            paying_group_id: self.paying_group_id.clone(),
            voucher_id: self.voucher_id.clone(),
        }
    }

    /// The event that cancels this registration.
    pub fn cancelled_event(&self) -> LocalEvent {
        LocalEvent::RegistrationCancelled {
            event_id: self.event_id.clone(),
            competitor_id: self.competitor_id.clone(),
        }
    }
}
