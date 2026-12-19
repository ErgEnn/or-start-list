//! The JSON of `docs/rewrite/protocol.md`, as sent and received. Each file in
//! `protocol/fixtures/` is one of these types.

use or_core::{Change, Envelope, Row};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct AppInfo {
    pub version: String,
    pub os: String,
}

impl AppInfo {
    pub(crate) fn this() -> AppInfo {
        AppInfo { version: env!("CARGO_PKG_VERSION").into(), os: std::env::consts::OS.into() }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct PairRequest {
    pub code: String,
    pub app: AppInfo,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PairResponse {
    pub device_id: String,
    pub device_name: String,
    pub token: String,
}

/// An upload, and the heartbeat: `events` may be empty.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PushRequest {
    pub stream_id: String,
    pub head_seq: u64,
    pub sent_at_ms: i64,
    pub app: AppInfo,
    pub pending: u64,
    pub last_error: Option<String>,
    pub events: Vec<Envelope>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PushResponse {
    pub acked_seq: u64,
    pub server_time_ms: i64,
    pub epoch: String,
    pub heads: Heads,
}

/// The newest revision of each lane.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(crate) struct Heads {
    pub core: u64,
    pub registrations: u64,
    pub directory: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ChangesResponse {
    pub epoch: String,
    pub next: u64,
    pub more: bool,
    pub remaining: u64,
    pub rows: Vec<ChangesRow>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ChangesRow {
    pub c: String,
    pub rev: u64,
    pub del: bool,
    pub body: Value,
}

impl ChangesRow {
    /// `None`: a collection this app does not know, or a row it cannot read.
    /// Such a row is skipped and the cursor still moves (protocol.md 5.2).
    pub(crate) fn change(self) -> Option<Change> {
        let row: Row = serde_json::from_value(json!({ "c": self.c, "body": self.body })).ok()?;
        Some(if self.del { Change::Del(row.key()) } else { Change::Put(row) })
    }
}

/// The body of every non-2xx answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct ErrorDetail {
    pub code: String,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde::de::DeserializeOwned;

    use super::*;

    fn round_trip<T: Serialize + DeserializeOwned>(text: &str) -> T {
        let parsed: T = serde_json::from_str(text).unwrap();
        let original: Value = serde_json::from_str(text).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), original);
        parsed
    }

    #[test]
    fn every_fixture_round_trips() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../protocol/fixtures");
        let mut seen = 0;
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            let text = fs::read_to_string(&path).unwrap();
            match name.as_str() {
                "pair.request.json" => drop(round_trip::<PairRequest>(&text)),
                "pair.response.json" => drop(round_trip::<PairResponse>(&text)),
                "push.request.json" => drop(round_trip::<PushRequest>(&text)),
                "push.response.json" => drop(round_trip::<PushResponse>(&text)),
                "error.json" => drop(round_trip::<ErrorBody>(&text)),
                name if name.starts_with("changes.") => {
                    // Every row is one this app stores, and it stores all of it.
                    for row in round_trip::<ChangesResponse>(&text).rows {
                        let (c, body, del) = (row.c.clone(), row.body.clone(), row.del);
                        match row.change() {
                            Some(Change::Put(stored)) if !del => {
                                assert_eq!(serde_json::to_value(&stored).unwrap(), json!({ "c": c, "body": body }));
                            }
                            Some(Change::Del(_)) if del => {}
                            other => panic!("{name}: a {c} row became {other:?}"),
                        }
                    }
                }
                other => panic!("no wire type for fixture {other}"),
            }
            seen += 1;
        }
        assert!(seen >= 8, "fixtures are missing from {dir}");
    }

    #[test]
    fn an_unknown_or_unreadable_row_is_skipped() {
        let row = |c: &str, body: Value| ChangesRow { c: c.into(), rev: 1, del: false, body };
        assert_eq!(row("hologram", json!({ "id": "x" })).change(), None);
        assert_eq!(row("event", json!({ "id": "x", "name": "N", "date": "not a date" })).change(), None);
        assert!(row("event", json!({ "id": "x", "name": "N", "date": "2026-12-19", "new": 1 })).change().is_some());
    }
}
