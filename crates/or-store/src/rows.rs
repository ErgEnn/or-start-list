//! Mirrored tables: one generic way to write, read, delete and sweep a row of
//! any collection. Column names here must match `schema.rs`.

use std::str::FromStr;

use or_core::{
    Change, CompetitionGroup, Competitor, Correction, Course, Event, InfoPage, Key, MapPreference, Member, PaymentGroup,
    Registration, ReservedCode, Row, Voucher,
};
use rusqlite::types::{Type, Value};
use rusqlite::{Connection, params_from_iter};

use crate::Lane;

pub(crate) struct Table {
    name: &'static str,
    lane: Lane,
    keys: &'static [&'static str],
    columns: &'static [&'static str],
    /// The tablet writes it too, so a download must respect the echo guard.
    guarded: bool,
}

const fn table(
    name: &'static str,
    lane: Lane,
    keys: &'static [&'static str],
    columns: &'static [&'static str],
    guarded: bool,
) -> Table {
    Table { name, lane, keys, columns, guarded }
}

static EVENT: Table = table("event", Lane::Core, &["id"], &["name", "date"], false);
static COURSE: Table =
    table("course", Lane::Core, &["id"], &["event_id", "name", "length_m", "points", "sort_order"], false);
static COMPETITION_GROUP: Table = table(
    "competition_group",
    Lane::Core,
    &["id"],
    &["name", "gender", "min_birth_year", "max_birth_year", "price_cents"],
    false,
);
static PAYMENT_GROUP: Table = table(
    "payment_group",
    Lane::Core,
    &["id"],
    &["name", "color", "price_override_cents", "sort_order", "auto_from_registrations", "uses_vouchers"],
    false,
);
static MEMBER: Table =
    table("payment_group_member", Lane::Core, &["payment_group_id", "competitor_id"], &["price_override_cents"], true);
static VOUCHER: Table = table("voucher", Lane::Core, &["id"], &["payment_group_id", "competitor_id"], false);
static MAP_PREFERENCE: Table =
    table("map_preference", Lane::Core, &["competitor_id"], &["course_name", "waterproof_map"], false);
static RESERVED_CODE: Table = table("reserved_code", Lane::Core, &["code"], &["claimed"], true);
static INFO_PAGE: Table = table("info_page", Lane::Core, &["id"], &["title", "sort_order", "doc"], false);
static CORRECTION: Table = table("correction", Lane::Core, &["competitor_id", "field"], &["value"], true);
static REGISTRATION: Table = table(
    "registration",
    Lane::Registrations,
    &["event_id", "competitor_id"],
    &[
        "course_id",
        "competition_group_id",
        "price_cents",
        "paid_cents",
        "payment_method",
        "paying_group_id",
        "voucher_id",
        "cancelled",
        "changed_at_ms",
    ],
    true,
);
// Not guarded: a downloaded competitor always wins, desk values live in `correction`.
static COMPETITOR: Table = table(
    "competitor",
    Lane::Directory,
    &["id"],
    &["first_name", "last_name", "gender", "birth", "club", "si_cards", "provisional"],
    false,
);

// Small tables first: the model is usable in that order.
static TABLES: [&Table; 12] = [
    &EVENT,
    &COURSE,
    &COMPETITION_GROUP,
    &PAYMENT_GROUP,
    &MEMBER,
    &VOUCHER,
    &MAP_PREFERENCE,
    &RESERVED_CODE,
    &INFO_PAGE,
    &CORRECTION,
    &REGISTRATION,
    &COMPETITOR,
];

impl Table {
    /// `INSERT … VALUES (?1 …)`: keys, columns, then `seq` and `generation`.
    fn insert(&self) -> String {
        let names: Vec<&str> = self.keys.iter().chain(self.columns).copied().chain(["seq", "generation"]).collect();
        let slots: Vec<String> = (1..=names.len()).map(|n| format!("?{n}")).collect();
        format!("INSERT INTO {} ({}) VALUES ({})", self.name, names.join(", "), slots.join(", "))
    }

    /// Insert or replace, unless the existing row was written by a local event
    /// above the guard (the parameter after `generation`).
    fn upsert(&self) -> String {
        let set: Vec<String> =
            self.columns.iter().chain(&["seq", "generation"]).map(|name| format!("{name} = excluded.{name}")).collect();
        format!(
            "{} ON CONFLICT ({}) DO UPDATE SET {} WHERE {}.seq <= ?{}",
            self.insert(),
            self.keys.join(", "),
            set.join(", "),
            self.name,
            self.keys.len() + self.columns.len() + 3,
        )
    }

    fn insert_if_absent(&self) -> String {
        format!("{} ON CONFLICT DO NOTHING", self.insert())
    }

    /// Delete by key, with the same guard as the last parameter.
    fn delete(&self) -> String {
        let matches: Vec<String> = self.keys.iter().enumerate().map(|(n, key)| format!("{key} = ?{}", n + 1)).collect();
        format!("DELETE FROM {} WHERE {} AND seq <= ?{}", self.name, matches.join(" AND "), self.keys.len() + 1)
    }

    fn select(&self) -> String {
        let names: Vec<&str> = self.keys.iter().chain(self.columns).copied().collect();
        format!("SELECT {}, seq FROM {}", names.join(", "), self.name)
    }
}

fn text(value: impl ToString) -> Value {
    Value::Text(value.to_string())
}

fn optional<T: ToString>(value: &Option<T>) -> Value {
    value.as_ref().map_or(Value::Null, |value| text(value.to_string()))
}

/// Keys, then columns, in the table's order.
fn row_values(row: &Row) -> (&'static Table, Vec<Value>) {
    match row {
        Row::Event(r) => (&EVENT, vec![text(&r.id), text(&r.name), text(r.date)]),
        Row::Course(r) => (
            &COURSE,
            vec![text(&r.id), text(&r.event_id), text(&r.name), r.length_m.into(), r.points.into(), r.sort_order.into()],
        ),
        Row::CompetitionGroup(r) => (
            &COMPETITION_GROUP,
            vec![
                text(&r.id),
                text(&r.name),
                optional(&r.gender),
                r.min_birth_year.into(),
                r.max_birth_year.into(),
                r.price_cents.into(),
            ],
        ),
        Row::PaymentGroup(r) => (
            &PAYMENT_GROUP,
            vec![
                text(&r.id),
                text(&r.name),
                optional(&r.color),
                r.price_override_cents.into(),
                r.sort_order.into(),
                r.auto_from_registrations.into(),
                r.uses_vouchers.into(),
            ],
        ),
        Row::GroupMember(r) => {
            (&MEMBER, vec![text(&r.payment_group_id), text(&r.competitor_id), r.price_override_cents.into()])
        }
        Row::Voucher(r) => (&VOUCHER, vec![text(&r.id), text(&r.payment_group_id), text(&r.competitor_id)]),
        Row::MapPreference(r) => {
            (&MAP_PREFERENCE, vec![text(&r.competitor_id), text(&r.course_name), r.waterproof_map.into()])
        }
        Row::ReservedCode(r) => (&RESERVED_CODE, vec![text(&r.code), r.claimed.into()]),
        Row::InfoPage(r) => (&INFO_PAGE, vec![text(&r.id), text(&r.title), r.sort_order.into(), text(&r.doc)]),
        Row::Correction(r) => (&CORRECTION, vec![text(&r.competitor_id), text(r.field), text(&r.value)]),
        Row::Registration(r) => (
            &REGISTRATION,
            vec![
                text(&r.event_id),
                text(&r.competitor_id),
                optional(&r.course_id),
                text(&r.competition_group_id),
                r.price_cents.into(),
                r.paid_cents.into(),
                text(r.payment_method),
                optional(&r.paying_group_id),
                optional(&r.voucher_id),
                r.cancelled.into(),
                r.changed_at_ms.into(),
            ],
        ),
        Row::Competitor(r) => (
            &COMPETITOR,
            vec![
                text(&r.id),
                text(&r.first_name),
                text(&r.last_name),
                optional(&r.gender),
                optional(&r.birth),
                text(&r.club),
                text(serde_json::json!(r.si_cards)),
                r.provisional.into(),
            ],
        ),
    }
}

fn key_values(key: &Key) -> (&'static Table, Vec<Value>) {
    match key {
        Key::Event(id) => (&EVENT, vec![text(id)]),
        Key::Course(id) => (&COURSE, vec![text(id)]),
        Key::CompetitionGroup(id) => (&COMPETITION_GROUP, vec![text(id)]),
        Key::PaymentGroup(id) => (&PAYMENT_GROUP, vec![text(id)]),
        Key::GroupMember { payment_group_id, competitor_id } => (&MEMBER, vec![text(payment_group_id), text(competitor_id)]),
        Key::Voucher(id) => (&VOUCHER, vec![text(id)]),
        Key::MapPreference(competitor_id) => (&MAP_PREFERENCE, vec![text(competitor_id)]),
        Key::ReservedCode(code) => (&RESERVED_CODE, vec![text(code)]),
        Key::InfoPage(id) => (&INFO_PAGE, vec![text(id)]),
        Key::Correction { competitor_id, field } => (&CORRECTION, vec![text(competitor_id), text(field)]),
        Key::Registration { event_id, competitor_id } => (&REGISTRATION, vec![text(event_id), text(competitor_id)]),
        Key::Competitor(id) => (&COMPETITOR, vec![text(id)]),
    }
}

fn unreadable(at: usize, text: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(at, Type::Text, format!("unreadable value {text:?}").into())
}

/// A text column that holds one of our own values (a date, an enum …).
fn parsed<T: FromStr>(row: &rusqlite::Row, at: usize) -> rusqlite::Result<T> {
    let text: String = row.get(at)?;
    text.parse().map_err(|_| unreadable(at, &text))
}

fn parsed_optional<T: FromStr>(row: &rusqlite::Row, at: usize) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(at)?;
    text.map(|text| text.parse().map_err(|_| unreadable(at, &text))).transpose()
}

fn json<T: serde::de::DeserializeOwned>(row: &rusqlite::Row, at: usize) -> rusqlite::Result<T> {
    let text: String = row.get(at)?;
    serde_json::from_str(&text).map_err(|_| unreadable(at, &text))
}

/// The inverse of [`row_values`], from a [`Table::select`] row.
fn read_row(table: &Table, r: &rusqlite::Row) -> rusqlite::Result<Row> {
    Ok(match table.name {
        "event" => Row::Event(Event { id: r.get(0)?, name: r.get(1)?, date: parsed(r, 2)? }),
        "course" => Row::Course(Course {
            id: r.get(0)?,
            event_id: r.get(1)?,
            name: r.get(2)?,
            length_m: r.get(3)?,
            points: r.get(4)?,
            sort_order: r.get(5)?,
        }),
        "competition_group" => Row::CompetitionGroup(CompetitionGroup {
            id: r.get(0)?,
            name: r.get(1)?,
            gender: parsed_optional(r, 2)?,
            min_birth_year: r.get(3)?,
            max_birth_year: r.get(4)?,
            price_cents: r.get(5)?,
        }),
        "payment_group" => Row::PaymentGroup(PaymentGroup {
            id: r.get(0)?,
            name: r.get(1)?,
            color: parsed_optional(r, 2)?,
            price_override_cents: r.get(3)?,
            sort_order: r.get(4)?,
            auto_from_registrations: r.get(5)?,
            uses_vouchers: r.get(6)?,
        }),
        "payment_group_member" => {
            Row::GroupMember(Member { payment_group_id: r.get(0)?, competitor_id: r.get(1)?, price_override_cents: r.get(2)? })
        }
        "voucher" => Row::Voucher(Voucher { id: r.get(0)?, payment_group_id: r.get(1)?, competitor_id: r.get(2)? }),
        "map_preference" => {
            Row::MapPreference(MapPreference { competitor_id: r.get(0)?, course_name: r.get(1)?, waterproof_map: r.get(2)? })
        }
        "reserved_code" => Row::ReservedCode(ReservedCode { code: r.get(0)?, claimed: r.get(1)? }),
        "info_page" => Row::InfoPage(InfoPage { id: r.get(0)?, title: r.get(1)?, sort_order: r.get(2)?, doc: json(r, 3)? }),
        "correction" => Row::Correction(Correction { competitor_id: r.get(0)?, field: parsed(r, 1)?, value: r.get(2)? }),
        "registration" => Row::Registration(Registration {
            event_id: r.get(0)?,
            competitor_id: r.get(1)?,
            course_id: r.get(2)?,
            competition_group_id: r.get(3)?,
            price_cents: r.get(4)?,
            paid_cents: r.get(5)?,
            payment_method: parsed(r, 6)?,
            paying_group_id: r.get(7)?,
            voucher_id: r.get(8)?,
            cancelled: r.get(9)?,
            changed_at_ms: r.get(10)?,
            seq: r.get(11)?,
        }),
        "competitor" => Row::Competitor(Competitor {
            id: r.get(0)?,
            first_name: r.get(1)?,
            last_name: r.get(2)?,
            gender: parsed_optional(r, 3)?,
            birth: parsed_optional(r, 4)?,
            club: r.get(5)?,
            si_cards: json(r, 6)?,
            provisional: r.get(7)?,
        }),
        other => unreachable!("no reader for table {other}"),
    })
}

/// From the key columns alone, in the table's order.
fn read_key(table: &Table, r: &rusqlite::Row) -> rusqlite::Result<Key> {
    Ok(match table.name {
        "event" => Key::Event(r.get(0)?),
        "course" => Key::Course(r.get(0)?),
        "competition_group" => Key::CompetitionGroup(r.get(0)?),
        "payment_group" => Key::PaymentGroup(r.get(0)?),
        "payment_group_member" => Key::GroupMember { payment_group_id: r.get(0)?, competitor_id: r.get(1)? },
        "voucher" => Key::Voucher(r.get(0)?),
        "map_preference" => Key::MapPreference(r.get(0)?),
        "reserved_code" => Key::ReservedCode(r.get(0)?),
        "info_page" => Key::InfoPage(r.get(0)?),
        "correction" => Key::Correction { competitor_id: r.get(0)?, field: parsed(r, 1)? },
        "registration" => Key::Registration { event_id: r.get(0)?, competitor_id: r.get(1)? },
        "competitor" => Key::Competitor(r.get(0)?),
        other => unreachable!("no key reader for table {other}"),
    })
}

/// How a change is written.
pub(crate) struct Stamp {
    /// The local event that causes the change; 0 for a download.
    pub seq: u64,
    pub generation: i64,
    /// For a download: the acknowledged seq. A row of a guarded table that a
    /// local event above it wrote is not uploaded yet and is left alone.
    pub guard: Option<u64>,
}

fn run(conn: &Connection, sql: &str, values: Vec<Value>) -> rusqlite::Result<bool> {
    Ok(conn.prepare_cached(sql)?.execute(params_from_iter(values))? > 0)
}

/// Writes one change. Returns whether a row was written or removed: `false`
/// means the change did not apply (guarded, or nothing to do) and must not
/// reach the model either.
pub(crate) fn write(conn: &Connection, change: &Change, stamp: &Stamp) -> rusqlite::Result<bool> {
    let seq = Value::Integer(stamp.seq as i64);
    let generation = Value::Integer(stamp.generation);
    let guard = |table: &Table| {
        Value::Integer(match stamp.guard {
            Some(acked) if table.guarded => acked as i64,
            _ => i64::MAX,
        })
    };
    let insert_if_absent = |row: Row| {
        let (table, mut values) = row_values(&row);
        values.extend([seq.clone(), generation.clone()]);
        run(conn, &table.insert_if_absent(), values)
    };
    match change {
        Change::Put(row) => {
            let (table, mut values) = row_values(row);
            values.extend([seq.clone(), generation.clone(), guard(table)]);
            run(conn, &table.upsert(), values)
        }
        Change::Del(key) => {
            let (table, mut values) = key_values(key);
            values.push(guard(table));
            run(conn, &table.delete(), values)
        }
        Change::AddCompetitor(id) => insert_if_absent(Row::Competitor(Competitor::bare(id.clone()))),
        Change::AddMember { payment_group_id, competitor_id } => insert_if_absent(Row::GroupMember(Member {
            payment_group_id: payment_group_id.clone(),
            competitor_id: competitor_id.clone(),
            price_override_cents: None,
        })),
        Change::Cancel { event_id, competitor_id, at_ms, seq } => run(
            conn,
            "UPDATE registration SET cancelled = 1, changed_at_ms = ?3, seq = ?4, generation = ?5
             WHERE event_id = ?1 AND competitor_id = ?2 AND seq <= ?6",
            vec![text(event_id), text(competitor_id), (*at_ms).into(), Value::Integer(*seq as i64), generation, guard(&REGISTRATION)],
        ),
    }
}

/// Every mirrored row, as the changes that build a model from nothing.
pub(crate) fn load(conn: &Connection) -> rusqlite::Result<Vec<Change>> {
    let mut changes = Vec::new();
    for table in TABLES {
        let mut statement = conn.prepare(&table.select())?;
        for row in statement.query_map([], |row| read_row(table, row))? {
            changes.push(Change::Put(row?));
        }
    }
    Ok(changes)
}

/// After a feed reset, once a lane has been downloaded again in full: removes
/// the lane's rows that did not come back (they still carry an older
/// generation). Rows whose local event is not uploaded yet are kept. Returns
/// the removals for the model.
pub(crate) fn sweep(conn: &Connection, lane: Lane, generation: i64, acked: u64) -> rusqlite::Result<Vec<Change>> {
    let mut gone = Vec::new();
    for table in TABLES.iter().filter(|table| table.lane == lane) {
        let stale = format!("FROM {} WHERE generation < ?1 AND seq <= ?2", table.name);
        let bounds = (generation, acked as i64);
        let mut statement = conn.prepare(&format!("SELECT {} {stale}", table.keys.join(", ")))?;
        for key in statement.query_map(bounds, |row| read_key(table, row))? {
            gone.push(Change::Del(key?));
        }
        conn.execute(&format!("DELETE {stale}"), bounds)?;
    }
    Ok(gone)
}
