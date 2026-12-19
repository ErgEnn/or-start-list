//! The JSON shapes are the contract of `docs/rewrite/protocol.md`. These tests
//! read the shared fixtures, so the tablet and the portal cannot drift apart.

use std::collections::HashSet;

use or_core::{Envelope, Row};
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    let path = format!("{}/../../protocol/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn every_event_of_the_push_fixture_round_trips() {
    let request = fixture("push.request.json");
    let mut kinds = HashSet::new();
    for sent in request["events"].as_array().unwrap() {
        let envelope: Envelope = serde_json::from_value(sent.clone()).unwrap();
        assert_eq!(&serde_json::to_value(&envelope).unwrap(), sent);
        kinds.insert(std::mem::discriminant(&envelope.event));
    }
    assert_eq!(kinds.len(), 5, "the fixture shows every event type");
}

#[test]
fn every_row_of_the_changes_fixtures_round_trips() {
    let mut collections = HashSet::new();
    for file in ["changes.core.json", "changes.registrations.json", "changes.directory.json"] {
        for sent in fixture(file)["rows"].as_array().unwrap() {
            let row: Row = serde_json::from_value(sent.clone()).unwrap_or_else(|error| panic!("{sent}: {error}"));
            let again = serde_json::to_value(&row).unwrap();
            assert_eq!(again, json!({ "c": sent["c"], "body": sent["body"] }));
            collections.insert(std::mem::discriminant(&row));
        }
    }
    assert_eq!(collections.len(), 12, "the fixtures show every collection");
}

#[test]
fn a_row_the_tablet_cannot_read_is_an_error_not_a_guess() {
    // The sync thread skips such rows and still moves its cursor (protocol 5.2).
    for unreadable in [
        json!({ "c": "rentalCard", "body": { "id": "x" } }),
        json!({ "c": "event", "body": { "id": "x", "name": "n", "date": "19.12.2026" } }),
        json!({ "c": "paymentGroup", "body": { "id": "x", "name": "n", "color": "blue", "priceOverrideCents": null,
                "sortOrder": 0, "autoFromRegistrations": false, "usesVouchers": false } }),
        json!({ "c": "correction", "body": { "competitorId": "1", "field": "club", "value": "x" } }),
    ] {
        assert!(serde_json::from_value::<Row>(unreadable.clone()).is_err(), "{unreadable}");
    }
    // Unknown fields are ignored.
    let extra = json!({ "c": "reservedCode", "rev": 7, "del": false, "body": { "code": "9", "claimed": false, "note": "new" } });
    assert!(serde_json::from_value::<Row>(extra).is_ok());
}
