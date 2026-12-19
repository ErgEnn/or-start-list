//! `--bench`: times what the owner must feel as instant, on the machine it runs
//! on. Loads the real data directory (read only: nothing is saved into it), or
//! a made-up directory of 50,000 people when it is empty.
//!
//! Its output is for the developer, so it is in English and not in `strings`.

use std::fmt::Write as _;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use or_core::{
    Change, CompetitionGroup, Competitor, Course, Date, Event, Filter, LocalEvent, Member, Model,
    PaymentGroup, PaymentMethod, Row, project,
};
use or_store::{StoreEvent, StoreHandle};

use crate::app::{date_of, system_clock};

const WAIT: Duration = Duration::from_secs(120);

fn ms(elapsed: Duration) -> String {
    format!("{:.2} ms", elapsed.as_secs_f64() * 1000.0)
}

fn start(
    dir: &Path,
) -> (
    StoreHandle,
    std::thread::JoinHandle<()>,
    Receiver<StoreEvent>,
) {
    let (events, inbox) = mpsc::channel();
    let (store, thread) = or_store::spawn(dir.to_owned(), move |event| {
        let _ = events.send(event);
    });
    (store, thread, inbox)
}

fn load(dir: &Path) -> Result<(Model, Duration), String> {
    let started = Instant::now();
    let (store, thread, inbox) = start(dir);
    let loaded = inbox.recv_timeout(WAIT);
    let took = started.elapsed();
    store.shutdown();
    let _ = thread.join();
    match loaded {
        Ok(StoreEvent::Loaded { model, .. }) => Ok((*model, took)),
        Ok(StoreEvent::Fatal(reason)) => Err(reason),
        _ => Err("the store thread did not answer".into()),
    }
}

/// 50,000 people, 2,000 of them in a payment group, 300 registered today.
fn synthetic(today: Date) -> Model {
    const LAST: [&str; 20] = [
        "Tamm", "Saar", "Sepp", "Mägi", "Kask", "Kukk", "Rebane", "Ilves", "Pärn", "Koppel",
        "Õunapuu", "Ööbik", "Šmidt", "Žukov", "Aas", "Jõgi", "Kivi", "Lill", "Nõmm", "Väli",
    ];
    const FIRST: [&str; 16] = [
        "Mari", "Jüri", "Anna", "Karl", "Liisa", "Peeter", "Ülle", "Õie", "Mart", "Kadri", "Tiit",
        "Piret", "Siim", "Triin", "Enn", "Žanna",
    ];
    let mut changes = vec![
        Change::Put(Row::Event(Event {
            id: "event".into(),
            name: "Bench".into(),
            date: today,
        })),
        Change::Put(Row::Course(Course {
            id: "course".into(),
            event_id: "event".into(),
            name: "1".into(),
            length_m: None,
            points: None,
            sort_order: 1,
        })),
        Change::Put(Row::CompetitionGroup(CompetitionGroup {
            id: "open".into(),
            name: "Open".into(),
            gender: None,
            min_birth_year: None,
            max_birth_year: None,
            price_cents: 800,
        })),
        Change::Put(Row::PaymentGroup(PaymentGroup {
            id: "group".into(),
            name: "Group".into(),
            color: None,
            price_override_cents: Some(0),
            sort_order: 1,
            auto_from_registrations: false,
            uses_vouchers: false,
        })),
    ];
    for n in 0..50_000usize {
        let id = (10_000 + n).to_string();
        let mut competitor = Competitor::bare(id.clone());
        competitor.last_name = format!("{}{}", LAST[n % LAST.len()], n / 320);
        competitor.first_name = FIRST[n / LAST.len() % FIRST.len()].to_owned();
        competitor.club = "OK Bench".to_owned();
        competitor.si_cards = vec![(8_000_000 + n).to_string()];
        competitor.provisional = false;
        changes.push(Change::Put(Row::Competitor(competitor)));
        if n % 25 == 0 {
            changes.push(Change::Put(Row::GroupMember(Member {
                payment_group_id: "group".into(),
                competitor_id: id.clone(),
                price_override_cents: None,
            })));
        }
        if n % 167 == 0 {
            changes.extend(project(&registration("event", &id), 0, 0));
        }
    }
    let mut model = Model::default();
    model.select_event(Some("event".into()));
    model.apply(changes);
    model
}

fn registration(event_id: &str, competitor_id: &str) -> LocalEvent {
    LocalEvent::RegistrationSaved {
        event_id: event_id.to_owned(),
        competitor_id: competitor_id.to_owned(),
        course_id: None,
        competition_group_id: "open".into(),
        price_cents: 800,
        paid_cents: 800,
        payment_method: PaymentMethod::Cash,
        paying_group_id: None,
        voucher_id: None,
    }
}

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort();
    samples[samples.len() / 2]
}

/// How long the disk takes to make one save durable, in a scratch directory
/// next to the real data (same disk, none of the real files).
fn disk_saves(dir: &Path) -> Result<(Duration, Duration), String> {
    let scratch = dir.join("bench-tmp");
    let _ = std::fs::remove_dir_all(&scratch);
    let (store, thread, inbox) = start(&scratch);
    let answer = |inbox: &Receiver<StoreEvent>| {
        inbox
            .recv_timeout(WAIT)
            .map_err(|_| "the store thread did not answer".to_owned())
    };
    let mut result = match answer(&inbox)? {
        StoreEvent::Loaded { .. } => Ok(Vec::new()),
        other => Err(format!("{other:?}")),
    };
    for token in 0..10 {
        let Ok(samples) = &mut result else { break };
        let started = Instant::now();
        store.append(
            token,
            system_clock(),
            vec![registration("event", &token.to_string())],
        );
        match answer(&inbox)? {
            StoreEvent::Saved { .. } => samples.push(started.elapsed()),
            other => result = Err(format!("{other:?}")),
        }
    }
    store.shutdown();
    let _ = thread.join();
    let _ = std::fs::remove_dir_all(&scratch);
    let samples = result?;
    Ok((
        median(samples.clone()),
        samples.into_iter().max().unwrap_or_default(),
    ))
}

/// Runs the benchmark and returns the report. Also written to `bench.txt` in
/// the data directory, because a Windows GUI program has no console to print to.
pub fn run(dir: &Path) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "or-tablet bench · {}", dir.display());
    let lock = match or_store::lock(dir) {
        Ok(Some(lock)) => lock,
        Ok(None) => return out + "The app is running: close it first.\n",
        Err(error) => return out + &format!("Cannot use the data directory: {error}\n"),
    };

    let today = date_of(system_clock());
    let mut model = match load(dir) {
        Ok((model, took)) => {
            let _ = writeln!(
                out,
                "load: {} ({} competitors, {} events)",
                ms(took),
                model.competitor_count(),
                model.events().len()
            );
            model
        }
        Err(reason) => return out + &format!("load failed: {reason}\n"),
    };
    if model.competitor_count() == 0 {
        let started = Instant::now();
        model = synthetic(today);
        let _ = writeln!(
            out,
            "empty directory: built {} made-up competitors in {}",
            model.competitor_count(),
            ms(started.elapsed())
        );
    }
    if model.selected_event().is_none() {
        let event = model.events().last().map(|event| event.id.clone());
        model.select_event(event);
    }

    let started = Instant::now();
    let listed = model.list(Filter::All).len();
    let _ = writeln!(
        out,
        "default list: {} rows, ready in {:?} (precomputed)",
        listed,
        started.elapsed()
    );

    for query in [
        "t", "ta", "tam", "tamm", "tamm ma", "õun", "1", "123", "80012",
    ] {
        let mut found = 0;
        let samples = (0..20)
            .map(|_| {
                let started = Instant::now();
                found = model
                    .search(query, Filter::All)
                    .map_or(0, |hits| hits.total);
                started.elapsed()
            })
            .collect();
        let _ = writeln!(
            out,
            "search {query:?}: {} ({found} found)",
            ms(median(samples))
        );
    }

    // What the UI thread does when the store says "saved": apply the changes
    // and rebuild the lists. In memory only; the real data is not written.
    let event_id = model
        .selected_event()
        .map(|event| event.id.clone())
        .unwrap_or_default();
    let person = model
        .list(Filter::All)
        .first()
        .and_then(|idx| model.row(*idx))
        .map(|row| row.competitor.id.clone());
    let changes = project(
        &registration(&event_id, &person.unwrap_or_else(|| "bench".into())),
        u64::MAX,
        system_clock(),
    );
    let started = Instant::now();
    model.apply(changes);
    let _ = writeln!(out, "save, apply to the lists: {}", ms(started.elapsed()));

    match disk_saves(dir) {
        Ok((median, worst)) => {
            let _ = writeln!(
                out,
                "save, to disk (10 saves): median {}, worst {}",
                ms(median),
                ms(worst)
            );
        }
        Err(reason) => {
            let _ = writeln!(out, "save, to disk: failed: {reason}");
        }
    }
    drop(lock);
    let _ = std::fs::write(dir.join("bench.txt"), &out);
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn bench_runs_on_an_empty_directory_and_leaves_no_data_behind() {
        let dir = tempfile::tempdir().unwrap();
        let report = super::run(dir.path());
        assert!(report.contains("50000 made-up competitors"), "{report}");
        assert!(report.contains("save, to disk (10 saves)"), "{report}");
        assert!(report.contains("search \"tamm\""), "{report}");
        assert!(!dir.path().join("bench-tmp").exists());
        // The scratch saves did not reach the real database.
        let (model, _) = super::load(dir.path()).unwrap();
        assert!(model.registrations().is_empty() && model.competitor_count() == 0);
    }
}
