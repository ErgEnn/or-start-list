//! Timings at real size. Not asserted (machines differ); run and read:
//! `cargo test -p or-core --release --test perf -- --ignored --nocapture`

use std::time::Instant;

use or_core::*;

const FIRST: [&str; 12] = ["Mari", "Jüri", "Ülle", "Tõnu", "Mari-Liis", "Siim", "Kati", "Õie", "Ants", "Šarlote", "Peeter", "Liis"];
const LAST: [&str; 12] = ["Tamm", "Kask", "Õunapuu", "Saar", "Ilves", "Rebane", "Mägi", "Žukov", "Sepp", "Pärn", "Kukk", "Šmidt"];

fn person(n: usize) -> Change {
    Change::Put(Row::Competitor(Competitor {
        last_name: format!("{}{}", LAST[n % 12], n / 144),
        first_name: FIRST[(n / 12) % 12].into(),
        club: format!("OK {}", LAST[(n / 7) % 12]),
        si_cards: vec![format!("{}", 8_000_000 + n)],
        provisional: false,
        ..Competitor::bare((10_000 + n).to_string())
    }))
}

fn registration(event: &str, n: usize) -> Change {
    Change::Put(Row::Registration(Registration {
        event_id: event.into(),
        competitor_id: (10_000 + n).to_string(),
        course_id: None,
        competition_group_id: "k".into(),
        price_cents: 1200,
        paid_cents: 1200,
        payment_method: PaymentMethod::Cash,
        paying_group_id: None,
        voucher_id: None,
        cancelled: false,
        changed_at_ms: n as i64,
        seq: 0,
    }))
}

#[test]
#[ignore = "prints timings"]
fn timings_at_50k() {
    const PEOPLE: usize = 50_000;
    const RETURNING: usize = 20_000; // listed through the auto group
    let mut model = Model::default();
    let auto = PaymentGroup {
        id: "auto".into(),
        name: "Varem osalenud".into(),
        color: None,
        price_override_cents: None,
        sort_order: 0,
        auto_from_registrations: true,
        uses_vouchers: false,
    };
    let today = Event { id: "today".into(), name: "Neljapäevak".into(), date: "2026-12-19".parse().unwrap() };
    model.apply([Change::Put(Row::PaymentGroup(auto)), Change::Put(Row::Event(today))]);
    model.select_event(Some("today".into()));

    // Five earlier events for each returning competitor: 100,000 registrations.
    let started = Instant::now();
    for event in ["a", "b", "c", "d", "e"] {
        for page in (0..RETURNING).collect::<Vec<_>>().chunks(500) {
            model.apply(page.iter().map(|n| registration(event, *n)));
        }
    }
    println!("registrations lane, 100k rows in pages of 500: {:?}", started.elapsed());

    let started = Instant::now();
    let mut slowest = std::time::Duration::ZERO;
    for page in (0..PEOPLE).collect::<Vec<_>>().chunks(500) {
        let changes: Vec<Change> = page.iter().map(|n| person(*n)).collect();
        let one = Instant::now();
        model.apply(changes);
        slowest = slowest.max(one.elapsed());
    }
    println!("directory lane, 50k rows in pages of 500: {:?} (slowest page {slowest:?})", started.elapsed());
    assert_eq!(model.list(Filter::All).len(), RETURNING);

    let started = Instant::now();
    model.apply([registration("today", 49_999)]);
    println!("one save applied (lists rebuilt): {:?}", started.elapsed());

    for query in ["t", "tamm", "tamm ma", "1234", "õun ül", "zzz", "sarlote", "amm", "tamn", "muller ma"] {
        let started = Instant::now();
        let hits = model.search(query, Filter::All).unwrap();
        println!("search {query:?}: {} hits in {:?}", hits.total, started.elapsed());
    }
    let started = Instant::now();
    let index = model.jump_index(model.list(Filter::All));
    println!("jump index over {} rows: {:?} ({} letters)", RETURNING, started.elapsed(), index.letters.len());
}
