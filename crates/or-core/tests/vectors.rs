//! The numbered test vectors of research/07 section 2.5 (1–33, as amended by
//! design.md 3.8 for vouchers and Stebby), plus the rules around them.
//! Vector 20 lives in `money.rs`, vector 26 also in `text.rs`.

use or_core::rules::{default_group, eligible_groups};
use or_core::*;

const TODAY: &str = "today";
const EARLIER: &str = "earlier";
const FULL: i64 = 1200;

// ---- builders ----

fn event(id: &str, date: &str) -> Row {
    Row::Event(Event { id: id.into(), name: format!("Neljapäevak {id}"), date: date.parse().unwrap() })
}

fn course(id: &str, name: &str, sort_order: i32) -> Row {
    Row::Course(Course { id: id.into(), event_id: TODAY.into(), name: name.into(), length_m: None, points: None, sort_order })
}

/// A competition group written as in the vectors: `class("M21", Some(Male), Some(2000), Some(2005))`.
fn class(name: &str, gender: Option<Gender>, min: Option<i16>, max: Option<i16>) -> CompetitionGroup {
    CompetitionGroup { id: name.into(), name: name.into(), gender, min_birth_year: min, max_birth_year: max, price_cents: FULL }
}

fn group(id: &str, sort_order: i32, price: Option<i64>) -> PaymentGroup {
    PaymentGroup {
        id: id.into(),
        name: id.into(),
        color: None,
        price_override_cents: price,
        sort_order,
        auto_from_registrations: false,
        uses_vouchers: false,
    }
}

fn voucher_group(id: &str, price: Option<i64>) -> PaymentGroup {
    PaymentGroup { uses_vouchers: true, ..group(id, 0, price) }
}

fn auto_group(id: &str, sort_order: i32) -> PaymentGroup {
    PaymentGroup { auto_from_registrations: true, ..group(id, sort_order, None) }
}

fn member(group: &str, competitor: &str, price: Option<i64>) -> Row {
    Row::GroupMember(Member { payment_group_id: group.into(), competitor_id: competitor.into(), price_override_cents: price })
}

fn voucher(id: &str, group: &str, competitor: &str) -> Row {
    Row::Voucher(Voucher { id: id.into(), payment_group_id: group.into(), competitor_id: competitor.into() })
}

fn person(id: &str, last: &str, first: &str) -> Competitor {
    Competitor { last_name: last.into(), first_name: first.into(), provisional: false, ..Competitor::bare(id.into()) }
}

fn registration(event: &str, competitor: &str, paid: i64, changed_at_ms: i64) -> Registration {
    Registration {
        event_id: event.into(),
        competitor_id: competitor.into(),
        course_id: None,
        competition_group_id: "Open".into(),
        price_cents: FULL,
        paid_cents: paid,
        payment_method: PaymentMethod::Cash,
        paying_group_id: None,
        voucher_id: None,
        cancelled: false,
        changed_at_ms,
        seq: 0,
    }
}

/// A model plus the bookkeeping the store does: events get a seq and are projected.
struct Desk {
    model: Model,
    seq: u64,
}

impl Desk {
    /// Two events (TODAY selected), two courses, one open class at 12 €, and
    /// competitor 100 "Tamm Mari". `rows` are added on top.
    fn new(rows: Vec<Row>) -> Desk {
        let mut model = Model::default();
        let base = vec![
            event(EARLIER, "2026-12-12"),
            event(TODAY, "2026-12-19"),
            course("c1", "Lühike", 1),
            course("c2", "Pikk", 2),
            Row::CompetitionGroup(class("Open", None, None, None)),
            Row::Competitor(person("100", "Tamm", "Mari")),
        ];
        model.apply(base.into_iter().chain(rows).map(Change::Put));
        model.select_event(Some(TODAY.into()));
        Desk { model, seq: 0 }
    }

    fn record(&mut self, events: Vec<LocalEvent>) {
        for event in events {
            self.seq += 1;
            self.model.apply(project(&event, self.seq, self.seq as i64 * 1000));
        }
    }

    fn open(&self, competitor: &str) -> Draft {
        let mut draft = Draft::open(&self.model, competitor).expect("an event is selected");
        if draft.view(&self.model).course.is_none() {
            draft.set_course(CourseChoice::Undecided);
        }
        draft
    }

    /// Commits the draft and applies its events. Returns them.
    fn save(&mut self, draft: &Draft) -> Vec<LocalEvent> {
        let events = draft.commit(&self.model).expect("the draft is complete");
        self.record(events.clone());
        events
    }

    /// Registers competitor 100 with the defaults and returns the saved registration.
    fn register(&mut self) -> Registration {
        let draft = self.open("100");
        self.save(&draft);
        self.model.registration("100").expect("just saved").clone()
    }

    fn select(&mut self, event: &str) {
        self.model.select_event(Some(event.into()));
    }

    /// `(amount to collect, paying group)` as the panel shows them for competitor 100.
    fn price(&self) -> (i64, Option<String>) {
        let draft = self.open("100");
        let view = draft.view(&self.model);
        (view.paid.unwrap(), view.payer.map(|group| group.id.clone()))
    }

    fn ids(&self, list: &[CompetitorIdx]) -> Vec<String> {
        list.iter().map(|idx| self.model.row(*idx).unwrap().competitor.id.clone()).collect()
    }

    fn found(&self, query: &str) -> Vec<String> {
        self.ids(&self.model.search(query, Filter::All).unwrap().ids)
    }
}

fn names(groups: &[&CompetitionGroup]) -> Vec<String> {
    groups.iter().map(|group| group.name.clone()).collect()
}

// ---- 1–7: eligibility ----

#[test]
fn vectors_1_to_6_eligible_groups() {
    use Gender::{Female, Male};
    let open = class("Open", None, None, None);
    let m21 = class("M21", Some(Male), Some(2000), Some(2005));
    let m20 = class("M20", Some(Male), Some(2000), Some(2004));
    let n21 = class("N21", Some(Female), Some(2000), Some(2005));

    // 1
    assert_eq!(names(&eligible_groups([&open, &m21, &m20], Some(Male), Some(2002))), ["M20", "M21", "Open"]);
    // 2
    assert_eq!(names(&eligible_groups([&n21, &m21], None, Some(2004))), ["M21", "N21"]);
    // 3
    assert_eq!(names(&eligible_groups([&open, &n21, &m21], None, Some(2004))), ["M21", "N21", "Open"]);
    // 4
    let m21_any_age = class("M21", Some(Male), None, None);
    let n20 = class("N20", Some(Female), Some(2005), Some(2008));
    assert_eq!(names(&eligible_groups([&m21_any_age, &n21, &n20, &open], Some(Female), Some(2004))), ["N21", "Open"]);
    // 5: bounds are inclusive
    for (year, eligible) in [(1999, false), (2000, true), (2005, true), (2006, false)] {
        assert_eq!(!eligible_groups([&n21], Some(Female), Some(year)).is_empty(), eligible, "{year}");
    }
    // 6: no birth year, so the class without year bounds comes first
    let m16 = class("M16", Some(Male), Some(2010), None);
    let m40 = class("M40", Some(Male), None, Some(1986));
    assert_eq!(names(&eligible_groups([&m16, &m40, &m21_any_age], Some(Male), None)), ["M21", "M16", "M40"]);
}

#[test]
fn vector_7_default_is_the_registered_group_while_eligible() {
    let m40 = class("M40", Some(Gender::Male), None, Some(1986));
    let m50 = class("M50", Some(Gender::Male), None, Some(1976));
    let eligible = eligible_groups([&m40, &m50], Some(Gender::Male), Some(1970));
    assert_eq!(names(&eligible), ["M50", "M40"]);
    assert_eq!(default_group(&eligible, Some("M40")).unwrap().name, "M40");
    assert_eq!(default_group(&eligible, None).unwrap().name, "M50");
    assert_eq!(default_group(&eligible, Some("M21")).unwrap().name, "M50");

    // The same through the panel: reopening keeps the group (E5).
    let mut desk = Desk::new(vec![Row::CompetitionGroup(m40), Row::CompetitionGroup(m50)]);
    desk.record(vec![LocalEvent::CompetitorCorrected {
        competitor_id: "100".into(),
        gender: Some(Gender::Male),
        birth: Some(Birth::Year(1970)),
    }]);
    let mut draft = desk.open("100");
    assert_eq!(draft.view(&desk.model).group.unwrap().name, "M50");
    draft.set_group("M40");
    desk.save(&draft);
    assert_eq!(desk.open("100").view(&desk.model).group.unwrap().name, "M40");
}

#[test]
fn e6_new_competitor_uses_the_same_eligibility() {
    let desk = Desk::new(vec![
        Row::CompetitionGroup(class("N14", Some(Gender::Female), Some(2012), Some(2013))),
        Row::CompetitionGroup(class("M14", Some(Gender::Male), Some(2012), Some(2013))),
    ]);
    let mut draft = Draft::new_competitor(&desk.model, "99001").unwrap();
    // Nothing known yet: the open class is the default (E4).
    assert_eq!(draft.view(&desk.model).group.unwrap().name, "Open");
    draft.set_gender(Gender::Female);
    draft.set_birth(Birth::Year(2012));
    let view = draft.view(&desk.model);
    assert_eq!(names(&view.groups), ["N14", "Open"]);
    assert_eq!(view.group.unwrap().name, "N14");
}

// ---- 8–19: price and payer ----

#[test]
fn vectors_8_9_12_13_15_price_of_one_group() {
    // (group price, member price) -> amount to collect
    for (group_price, member_price, expected) in [
        (Some(900), Some(650), 650), // 8: the member's own price wins
        (Some(250), None, 250),      // 9
        (Some(650), Some(900), 900), // 12: even when it is higher
        (Some(1500), None, FULL),    // 13: never more than the full price
        (None, None, FULL),          // 15
    ] {
        let desk = Desk::new(vec![Row::PaymentGroup(group("G", 0, group_price)), member("G", "100", member_price)]);
        assert_eq!(desk.price(), (expected, Some("G".into())), "{group_price:?} {member_price:?}");
        // 15, P7: a covered competitor defaults to "other".
        assert_eq!(desk.open("100").view(&desk.model).method, PaymentMethod::Other);
    }
}

#[test]
fn vector_10_voucher_group_without_a_free_voucher_does_not_pay() {
    // No voucher at all.
    let desk = Desk::new(vec![Row::PaymentGroup(voucher_group("G", Some(250)))]);
    assert_eq!(desk.price(), (FULL, None));
    assert_eq!(desk.open("100").view(&desk.model).method, PaymentMethod::Cash);

    // One voucher, spent at an earlier event.
    let spent = Registration {
        payment_method: PaymentMethod::Other,
        paying_group_id: Some("G".into()),
        voucher_id: Some("v1".into()),
        ..registration(EARLIER, "100", 250, 1)
    };
    let desk = Desk::new(vec![
        Row::PaymentGroup(voucher_group("G", Some(250))),
        voucher("v1", "G", "100"),
        Row::Registration(spent),
    ]);
    assert_eq!(desk.price(), (FULL, None));

    // With a free voucher it pays.
    let desk = Desk::new(vec![Row::PaymentGroup(voucher_group("G", Some(250))), voucher("v1", "G", "100")]);
    assert_eq!(desk.price(), (250, Some("G".into())));
}

#[test]
fn vector_11_an_auto_group_never_pays() {
    for (auto_order, manual_order) in [(10, 0), (0, 10)] {
        let desk = Desk::new(vec![
            Row::PaymentGroup(auto_group("auto", auto_order)),
            Row::PaymentGroup(group("manual", manual_order, Some(250))),
            member("manual", "100", None),
            member("auto", "100", Some(0)),
            Row::Registration(registration(EARLIER, "100", FULL, 1)),
        ]);
        assert_eq!(desk.price(), (250, Some("manual".into())));
    }
}

#[test]
fn vector_14_the_cheapest_group_pays_and_ties_go_to_display_order() {
    let desk = Desk::new(vec![
        Row::PaymentGroup(group("A", 10, Some(500))),
        Row::PaymentGroup(group("B", 0, Some(0))),
        member("A", "100", None),
        member("B", "100", None),
    ]);
    assert_eq!(desk.price(), (0, Some("B".into())));

    let desk = Desk::new(vec![
        Row::PaymentGroup(group("A", 10, Some(500))),
        Row::PaymentGroup(group("B", 0, Some(500))),
        member("A", "100", None),
        member("B", "100", None),
    ]);
    assert_eq!(desk.price(), (500, Some("A".into())));
}

#[test]
fn vector_16_an_edit_keeps_its_own_voucher() {
    let mut desk = Desk::new(vec![Row::PaymentGroup(voucher_group("G", Some(250))), voucher("v1", "G", "100")]);
    let saved = desk.register();
    assert_eq!((saved.paying_group_id.as_deref(), saved.voucher_id.as_deref()), (Some("G"), Some("v1")));

    // The only voucher is named by the registration being edited: still covered.
    let mut draft = desk.open("100");
    let view = draft.view(&desk.model);
    assert_eq!((view.paid, view.payer.map(|group| group.id.as_str())), (Some(250), Some("G")));
    assert_eq!(view.vouchers_left, Some(0));
    draft.set_course(CourseChoice::Course("c2".into()));
    desk.save(&draft);
    let edited = desk.model.registration("100").unwrap();
    assert_eq!((edited.course_id.as_deref(), edited.voucher_id.as_deref()), (Some("c2"), Some("v1")));

    // A lower id that becomes free later does not replace it.
    desk.model.apply([Change::Put(voucher("v0", "G", "100"))]);
    let draft = desk.open("100");
    assert_eq!(draft.view(&desk.model).vouchers_left, Some(1));
    desk.save(&draft);
    assert_eq!(desk.model.registration("100").unwrap().voucher_id.as_deref(), Some("v1"));
}

#[test]
fn vector_17_vouchers_run_out_but_a_plain_membership_does_not() {
    // Voucher group, zero vouchers: out, even as a member with a price.
    let desk = Desk::new(vec![Row::PaymentGroup(voucher_group("G", Some(250))), member("G", "100", Some(100))]);
    assert_eq!(desk.price(), (FULL, None));
    assert!(desk.model.list(Filter::Group("G")).is_empty());

    // Plain member, 40 earlier events paid by the group: still in.
    let mut rows = vec![Row::PaymentGroup(group("G", 0, Some(250))), member("G", "100", None)];
    for n in 0..40 {
        let paid_by_group =
            Registration { payment_method: PaymentMethod::Other, paying_group_id: Some("G".into()), ..registration(&format!("old{n}"), "100", 250, n) };
        rows.push(Row::Registration(paid_by_group));
    }
    let desk = Desk::new(rows);
    assert_eq!(desk.price(), (250, Some("G".into())));
    assert_eq!(desk.ids(desk.model.list(Filter::Group("G"))), ["100"]);
}

#[test]
fn vector_18_the_payer_is_stored_only_with_method_other() {
    let rows = || vec![Row::PaymentGroup(group("G", 0, Some(900))), member("G", "100", Some(650))];

    let mut desk = Desk::new(rows());
    let mut draft = desk.open("100");
    draft.set_method(PaymentMethod::Cash);
    desk.save(&draft);
    let cash = desk.model.registration("100").unwrap();
    assert_eq!((cash.price_cents, cash.paid_cents, cash.paying_group_id.as_deref()), (FULL, FULL, None));

    let mut desk = Desk::new(rows());
    let other = desk.register();
    assert_eq!((other.price_cents, other.paid_cents, other.paying_group_id.as_deref()), (FULL, 650, Some("G")));
    assert_eq!(other.payment_method, PaymentMethod::Other);
}

#[test]
fn vector_19_desk_pick_of_a_plain_group_adds_the_member() {
    let mut desk = Desk::new(vec![Row::PaymentGroup(group("G", 0, Some(250))), Row::PaymentGroup(auto_group("auto", 5))]);
    let mut draft = desk.open("100");
    let view = draft.view(&desk.model);
    assert_eq!(view.method, PaymentMethod::Cash);
    // Auto groups are not offered.
    assert_eq!(view.pickable.iter().map(|group| group.id.as_str()).collect::<Vec<_>>(), ["G"]);

    draft.set_method(PaymentMethod::Other);
    // "Other" without any group stays allowed and costs the full price.
    assert_eq!((draft.view(&desk.model).paid, draft.view(&desk.model).payer.is_none()), (Some(FULL), true));
    draft.pick_payer(Some("G"));
    assert_eq!(draft.view(&desk.model).paid, Some(250));

    let events = desk.save(&draft);
    assert!(matches!(&events[..], [
        LocalEvent::GroupMemberAdded { payment_group_id, competitor_id },
        LocalEvent::RegistrationSaved { paid_cents: 250, paying_group_id: Some(payer), voucher_id: None, .. },
    ] if payment_group_id == "G" && competitor_id == "100" && payer == "G"));

    // Now a member: the next save does not add them again.
    let events = desk.save(&desk.open("100"));
    assert!(matches!(&events[..], [LocalEvent::RegistrationSaved { paying_group_id: Some(_), .. }]));
}

#[test]
fn a_covered_competitor_can_still_be_given_another_group_at_the_desk() {
    // A member of G (6,50) who was just added to H (2,50), which the portal does not show yet.
    let mut desk = Desk::new(vec![
        Row::PaymentGroup(group("G", 0, Some(650))),
        Row::PaymentGroup(group("H", 1, Some(250))),
        member("G", "100", None),
    ]);
    let mut draft = desk.open("100");
    let view = draft.view(&desk.model);
    assert_eq!((view.paid, view.payer.map(|group| group.id.as_str())), (Some(650), Some("G")));
    assert_eq!(view.pickable.iter().map(|group| group.id.as_str()).collect::<Vec<_>>(), ["H"]);

    draft.pick_payer(Some("H"));
    let view = draft.view(&desk.model);
    assert_eq!((view.paid, view.payer.map(|group| group.id.as_str())), (Some(250), Some("H")));
    // Picking a group selects "other", also from cash.
    let mut from_cash = desk.open("100");
    from_cash.set_method(PaymentMethod::Cash);
    from_cash.pick_payer(Some("H"));
    assert_eq!(from_cash.view(&desk.model).method, PaymentMethod::Other);
    // Back to the default: the group that covers them.
    from_cash.pick_payer(None);
    assert_eq!(from_cash.view(&desk.model).payer.map(|group| group.id.as_str()), Some("G"));

    let events = desk.save(&draft);
    assert!(matches!(&events[..], [
        LocalEvent::GroupMemberAdded { payment_group_id, .. },
        LocalEvent::RegistrationSaved { paid_cents: 250, paying_group_id: Some(payer), .. },
    ] if payment_group_id == "H" && payer == "H"));
    // Reopened, the pick is kept, now as a membership.
    assert_eq!(desk.price(), (250, Some("H".into())));
}

// ---- vouchers and Stebby (design.md 3.8) ----

fn one_voucher_desk(vouchers: &[&str]) -> Desk {
    let mut rows = vec![Row::PaymentGroup(voucher_group("G", Some(250)))];
    rows.extend(vouchers.iter().map(|id| voucher(id, "G", "100")));
    Desk::new(rows)
}

#[test]
fn two_vouchers_the_second_event_uses_the_other_one() {
    let mut desk = one_voucher_desk(&["v2", "v1"]);
    desk.select(EARLIER);
    assert_eq!(desk.open("100").view(&desk.model).vouchers_left, Some(1));
    assert_eq!(desk.register().voucher_id.as_deref(), Some("v1"));
    desk.select(TODAY);
    assert_eq!(desk.open("100").view(&desk.model).vouchers_left, Some(0));
    assert_eq!(desk.register().voucher_id.as_deref(), Some("v2"));
}

#[test]
fn cancelling_frees_the_voucher() {
    let mut desk = one_voucher_desk(&["v1"]);
    desk.select(EARLIER);
    let spent = desk.register();
    desk.select(TODAY);
    assert_eq!(desk.price(), (FULL, None));

    desk.record(vec![spent.cancelled_event()]);
    assert_eq!(desk.price(), (250, Some("G".into())));
    assert_eq!(desk.register().voucher_id.as_deref(), Some("v1"));
}

#[test]
fn switching_from_other_to_cash_frees_the_voucher() {
    let mut desk = one_voucher_desk(&["v1"]);
    desk.select(EARLIER);
    desk.register();
    let mut draft = desk.open("100");
    draft.set_method(PaymentMethod::Cash);
    let events = desk.save(&draft);
    assert!(matches!(&events[..], [LocalEvent::RegistrationSaved { paid_cents: FULL, paying_group_id: None, voucher_id: None, .. }]));

    desk.select(TODAY);
    assert_eq!(desk.register().voucher_id.as_deref(), Some("v1"));
}

#[test]
fn stebby_collects_nothing_and_names_no_payer() {
    let mut desk = one_voucher_desk(&["v1"]);
    let mut draft = desk.open("100");
    draft.set_method(PaymentMethod::Stebby);
    let view = draft.view(&desk.model);
    assert_eq!((view.paid, view.payer.is_none(), view.quote.unwrap().full_cents), (Some(0), true, FULL));
    let events = desk.save(&draft);
    assert!(matches!(&events[..], [LocalEvent::RegistrationSaved {
        price_cents: FULL,
        paid_cents: 0,
        payment_method: PaymentMethod::Stebby,
        paying_group_id: None,
        voucher_id: None,
        ..
    }]));
    // The voucher was not spent.
    desk.select(EARLIER);
    assert_eq!(desk.price(), (250, Some("G".into())));
}

#[test]
fn desk_pick_of_a_voucher_group_records_the_payer_without_a_voucher() {
    let mut desk = one_voucher_desk(&[]);
    let mut draft = desk.open("100");
    draft.set_method(PaymentMethod::Other);
    draft.pick_payer(Some("G"));
    let view = draft.view(&desk.model);
    assert_eq!((view.paid, view.vouchers_left), (Some(250), Some(0)));
    let events = desk.save(&draft);
    assert!(matches!(&events[..], [LocalEvent::RegistrationSaved { paid_cents: 250, paying_group_id: Some(payer), voucher_id: None, .. }] if payer == "G"));

    // Reopening keeps the hand-picked payer.
    assert_eq!(desk.price(), (250, Some("G".into())));
}

#[test]
fn an_edit_keeps_its_payer_when_a_cheaper_group_appears() {
    let mut desk = Desk::new(vec![Row::PaymentGroup(group("A", 0, Some(500))), member("A", "100", None)]);
    desk.register();
    desk.model.apply([Change::Put(Row::PaymentGroup(group("B", 0, Some(0)))), Change::Put(member("B", "100", None))]);
    assert_eq!(desk.price(), (500, Some("A".into())));

    // Staff can still switch, and a new registration takes the cheapest (P3).
    let mut draft = desk.open("100");
    draft.pick_payer(Some("B"));
    assert_eq!(draft.view(&desk.model).paid, Some(0));
    desk.select(EARLIER);
    assert_eq!(desk.price(), (0, Some("B".into())));
}

// ---- the amount field ----

#[test]
fn custom_amount_is_typed_text() {
    let mut desk = Desk::new(vec![]);
    let mut draft = desk.open("100");
    assert_eq!(draft.view(&desk.model).default_paid, Some(FULL));

    draft.set_paid_text(Some("6,5"));
    assert_eq!(draft.view(&desk.model).paid, Some(650));
    draft.set_paid_text(Some("6,555"));
    assert_eq!(draft.view(&desk.model).paid, None);
    assert_eq!(draft.commit(&desk.model), Err(vec![Problem::BadAmount]));
    draft.set_paid_text(Some(""));
    assert_eq!(draft.commit(&desk.model), Err(vec![Problem::BadAmount]));

    // Changing how it is paid returns to the default amount.
    draft.set_paid_text(Some("3"));
    draft.set_method(PaymentMethod::Debt);
    assert_eq!(draft.view(&desk.model).paid, Some(FULL));

    // What was collected is shown again on reopening.
    draft.set_paid_text(Some("3"));
    desk.save(&draft);
    let reopened = desk.open("100");
    let view = reopened.view(&desk.model);
    assert_eq!((view.paid, view.paid_text, view.method), (Some(300), Some("3,00"), PaymentMethod::Debt));
}

// ---- 21–26: search and order ----

fn directory() -> Desk {
    let saar = Competitor { club: "OK Ilves".into(), ..person("77", "Saar", "Mari-Liis") };
    let rebane = Competitor { si_cards: vec!["1234567".into()], ..person("900", "Rebane", "Siim") };
    Desk::new(vec![
        Row::Competitor(person("1001", "Tamme", "Maarja")),
        Row::Competitor(person("1234", "Kask", "Jüri")),
        Row::Competitor(person("12345", "Õunapuu", "Ülle")),
        Row::Competitor(saar),
        Row::Competitor(person("78", "Ilves", "Tõnu")),
        Row::Competitor(rebane),
    ])
}

#[test]
fn vectors_21_to_25_search() {
    let desk = directory();
    assert_eq!(desk.found("tamm ma"), ["100", "1001"]); // 21
    assert_eq!(desk.found("1234"), ["1234", "12345", "900"]); // 22: shortest code first, then the SI card
    for query in ["õun", "ül õ", "ÕUN"] {
        assert_eq!(desk.found(query), ["12345"], "{query}"); // 23
    }
    // 23, amended: õ is a letter of its own. `o` for `õ` is a typing error,
    // found once the word is long enough to allow one.
    assert!(desk.found("oun").is_empty());
    assert_eq!(desk.found("ouna"), ["12345"]);
    assert_eq!(desk.found("liis"), ["77"]); // 24: any word of a field
    assert_eq!(desk.found("ilves"), ["78", "77"]); // 25: last name before club
    assert_eq!(desk.found("mari"), ["77", "100"]); // S4c: Saar before Tamm
    assert!(desk.found("tamm x").is_empty());

    // S1: no tokens means "show the list".
    assert_eq!(desk.model.search(" - ", Filter::All), None);
    // S5: the total is reported.
    assert_eq!(desk.model.search("ta", Filter::All).unwrap().total, 2);
}

fn tiers() -> Desk {
    Desk::new(vec![
        Row::Competitor(person("1", "Saar", "Anna")),
        Row::Competitor(person("2", "Šarlote", "Zanna")),
        Row::Competitor(person("3", "Sarapuu", "Žanna")),
        Row::Competitor(person("4", "Kask", "Šarlote")),
        Row::Competitor(person("5", "Vassar", "Egert")),
        Row::Competitor(person("6", "Müller", "Égert")),
        Row::Competitor(person("7", "Zarapov", "Sass")),
    ])
}

#[test]
fn s6_s_and_z_match_their_carons_both_ways() {
    let desk = tiers();
    assert_eq!(desk.found("sarlote"), ["2", "4"]);
    assert_eq!(desk.found("šarlote"), ["2", "4"]);
    // Typed with the caron or without: both are found, the one as typed first.
    // (Anna is `zanna` with a letter too many: a typing error, listed last.)
    assert_eq!(desk.found("žanna"), ["3", "2", "1"]);
    assert_eq!(desk.found("zanna"), ["2", "3", "1"]);
    assert_eq!(desk.found("ŠAAR")[0], "1");
    // A foreign diacritic folds to its base letter.
    assert_eq!(desk.found("egert"), ["5", "6"]);
    assert_eq!(desk.found("égert"), ["6", "5"]);
    // The Estonian vowels do not: `u` is not `ü` (short of a typing error, below).
    assert!(desk.found("mul").is_empty());
    assert_eq!(desk.found("mül"), ["6"]);
}

#[test]
fn s6_exact_then_folded_then_inside_then_one_typing_error() {
    let desk = tiers();
    // Exact: Saar, Sarapuu (last names), Sass (first name). Folded: Šarlote
    // (last name), Šarlote (first name). `sa` is too short to look inside Vassar.
    assert_eq!(desk.found("sa"), ["1", "3", "7", "2", "4"]);
    // Three letters: also inside a name, after every word start.
    assert_eq!(desk.found("sar"), ["3", "2", "4", "5"]);
    assert_eq!(desk.found("šar"), ["2", "4", "3", "5"]);
    // Inside names only: `23` is not looked for inside a code.
    let numbers = Desk::new(vec![Row::Competitor(person("1234", "Kask", "Jaan"))]);
    assert_eq!(numbers.found("123"), ["1234"]);
    assert!(numbers.found("234").is_empty());

    // One typing error, when little else is found: substituted, missing, extra, swapped.
    assert_eq!(desk.found("muller"), ["6"]);
    assert_eq!(desk.found("zarlote"), ["2", "4"]);
    assert_eq!(desk.found("sarpuu"), ["3"]);
    assert_eq!(desk.found("saarr"), ["1"]);
    assert_eq!(desk.found("vsasar"), ["5"]);
    // Ranked last: Sarapuu starts with `sara`, Zarapov is one letter off.
    assert_eq!(desk.found("sarap"), ["3", "7"]);
    // Every word must still match, each within its own error.
    assert_eq!(desk.found("sarpuu zanna"), ["3"]);
    assert!(desk.found("sarpuu egert").is_empty());
    // Three letters are too few to guess at; two errors are too many.
    assert!(desk.found("sxa").is_empty());
    assert!(desk.found("sxrxpuu").is_empty());
}

#[test]
fn s6_typing_errors_are_not_guessed_when_enough_is_found() {
    let mut desk = tiers();
    desk.model.apply((0..10).map(|n| Change::Put(Row::Competitor(person(&format!("9{n}"), "Sarap", "Jaan")))));
    let found = desk.found("sarap");
    assert_eq!(found.len(), 11, "ten Sarap and Sarapuu, not Zarapov: {found:?}");
    assert!(!found.contains(&"7".to_owned()));
}

#[test]
fn s3_a_group_filter_searches_its_own_list() {
    let mut desk = directory();
    desk.model.apply([Change::Put(Row::PaymentGroup(group("G", 0, None))), Change::Put(member("G", "1001", None))]);
    let hits = desk.model.search("tamm", Filter::Group("G")).unwrap();
    assert_eq!(desk.ids(&hits.ids), ["1001"]);
    assert_eq!(desk.found("tamm"), ["100", "1001"]);
}

#[test]
fn s5_search_is_capped() {
    let mut desk = Desk::new(vec![]);
    desk.model.apply((0..SEARCH_LIMIT + 20).map(|n| Change::Put(Row::Competitor(person(&format!("5{n:04}"), "Kask", "Jaan")))));
    let hits = desk.model.search("kask", Filter::All).unwrap();
    assert_eq!((hits.total, hits.ids.len()), (SEARCH_LIMIT + 20, SEARCH_LIMIT));
    assert_eq!(desk.ids(&hits.ids[..2]), ["50000", "50001"]);
}

#[test]
fn vector_26_lists_are_in_estonian_order() {
    let expected = [
        "Ader", "Égert", "Eha", "Saar", "Šmidt", "Zimmer", "Žukov", "Tamm", "Uus", "Vaher", "Wolf", "Õun", "Äkke", "Öpik",
        "Ülesoo", "Xavier", "Yates",
    ];
    let mut rows = vec![Row::PaymentGroup(group("G", 0, None))];
    for (n, name) in expected.iter().rev().enumerate() {
        rows.push(Row::Competitor(person(&format!("2{n:02}"), name, "A")));
        rows.push(member("G", &format!("2{n:02}"), None));
    }
    let desk = Desk::new(rows);
    let listed: Vec<&str> =
        desk.model.list(Filter::All).iter().map(|idx| desk.model.row(*idx).unwrap().competitor.last_name.as_str()).collect();
    assert_eq!(listed, expected);

    // G5: first name, then the code, break ties.
    let mut desk = Desk::new(vec![Row::PaymentGroup(group("G", 0, None))]);
    for (id, first) in [("3", "Mari"), ("2", "Mari"), ("1", "Ülle"), ("4", "Anu")] {
        desk.model.apply([Change::Put(Row::Competitor(person(id, "Tamm", first))), Change::Put(member("G", id, None))]);
    }
    assert_eq!(desk.ids(desk.model.list(Filter::All)), ["4", "2", "3", "1"]);
}

// ---- 27–29: lists and colour ----

#[test]
fn vector_27_a_member_is_listed_without_being_registered() {
    let desk = Desk::new(vec![Row::PaymentGroup(group("G", 0, None)), member("G", "100", None)]);
    assert_eq!(desk.ids(desk.model.list(Filter::All)), ["100"]);
    assert_eq!(desk.ids(desk.model.list(Filter::Group("G"))), ["100"]);
}

#[test]
fn vector_28_spent_vouchers_drop_out_of_the_group() {
    let coloured = PaymentGroup { color: Some(Color([1, 2, 3])), ..voucher_group("G", Some(250)) };
    let mut desk = Desk::new(vec![Row::PaymentGroup(coloured), voucher("v1", "G", "100")]);
    let tint = |desk: &Desk| desk.model.row(desk.model.idx_of("100").unwrap()).unwrap().tint;
    assert_eq!(tint(&desk), Some(Color([1, 2, 3])));

    desk.select(EARLIER);
    desk.register();
    // Still in the group at the event that spends the voucher.
    assert_eq!(desk.ids(desk.model.list(Filter::Group("G"))), ["100"]);
    assert_eq!(tint(&desk), Some(Color([1, 2, 3])));

    // All vouchers spent, not registered today: in neither list.
    desk.select(TODAY);
    assert!(desk.model.list(Filter::All).is_empty());
    assert!(desk.model.list(Filter::Group("G")).is_empty());

    // Registered today: "All" only, no colour.
    desk.register();
    assert_eq!(desk.ids(desk.model.list(Filter::All)), ["100"]);
    assert!(desk.model.list(Filter::Group("G")).is_empty());
    assert_eq!(tint(&desk), None);
}

#[test]
fn vector_29_registered_today_and_competed_before() {
    // A non-member registered today is in "All".
    let mut desk = Desk::new(vec![]);
    assert!(desk.model.list(Filter::All).is_empty());
    desk.register();
    assert_eq!(desk.ids(desk.model.list(Filter::All)), ["100"]);
    let row = desk.model.row(desk.model.idx_of("100").unwrap()).unwrap();
    assert_eq!((row.registration.is_some(), row.course_name), (true, None));

    // Competed before, and an auto group exists: "All" and the auto filter.
    let desk = Desk::new(vec![Row::PaymentGroup(auto_group("auto", 0)), Row::Registration(registration(EARLIER, "100", FULL, 1))]);
    assert_eq!(desk.ids(desk.model.list(Filter::All)), ["100"]);
    assert_eq!(desk.ids(desk.model.list(Filter::Group("auto"))), ["100"]);

    // A cancelled registration is not "competed before".
    let cancelled = Registration { cancelled: true, ..registration(EARLIER, "100", FULL, 1) };
    let desk = Desk::new(vec![Row::PaymentGroup(auto_group("auto", 0)), Row::Registration(cancelled)]);
    assert!(desk.model.list(Filter::All).is_empty());
}

#[test]
fn g4_tint_is_the_first_coloured_group_in_display_order() {
    let red = PaymentGroup { color: Some(Color([255, 0, 0])), ..group("red", 1, None) };
    let blue = PaymentGroup { color: Some(Color([0, 0, 255])), ..group("blue", 5, None) };
    let plain = group("plain", 9, None);
    let desk = Desk::new(vec![
        Row::PaymentGroup(red),
        Row::PaymentGroup(blue),
        Row::PaymentGroup(plain),
        member("red", "100", None),
        member("blue", "100", None),
        member("plain", "100", None),
    ]);
    let chips: Vec<&str> = desk.model.payment_groups().map(|group| group.id.as_str()).collect();
    assert_eq!(chips, ["plain", "blue", "red"]);
    assert_eq!(desk.model.row(desk.model.idx_of("100").unwrap()).unwrap().tint, Some(Color([0, 0, 255])));
}

// ---- 30: recent list and totals ----

#[test]
fn vector_30_totals_of_the_last_registrations() {
    let mut rows = Vec::new();
    for (n, paid) in [500, 0, 800, 800, 300].into_iter().enumerate() {
        rows.push(Row::Registration(registration(TODAY, &format!("4{n}"), paid, 100 - n as i64)));
    }
    // Neither another event nor a cancelled registration counts.
    rows.push(Row::Registration(registration(EARLIER, "40", 9999, 500)));
    rows.push(Row::Registration(Registration { cancelled: true, ..registration(TODAY, "49", 9999, 500) }));
    let desk = Desk::new(rows);
    let paid: Vec<i64> = desk.model.registrations().iter().map(|registration| registration.paid_cents).collect();
    assert_eq!(paid, [500, 0, 800, 800, 300]);
    assert_eq!(desk.model.totals(), [500, 1300, 2100]);

    let desk = Desk::new(vec![Row::Registration(registration(TODAY, "40", 700, 1))]);
    assert_eq!(desk.model.totals(), [700, 700, 700]);
    assert_eq!(Desk::new(vec![]).model.totals(), [0, 0, 0]);
}

#[test]
fn t1_a_changed_registration_moves_to_the_top() {
    let mut desk = Desk::new(vec![Row::Competitor(person("200", "Kask", "Jaan"))]);
    desk.register();
    let second = desk.open("200");
    desk.save(&second);
    assert_eq!(desk.model.registrations()[0].competitor_id, "200");
    desk.register();
    assert_eq!(desk.model.registrations()[0].competitor_id, "100");
    assert_eq!(desk.model.registrations().len(), 2);
}

// ---- 31: map preference ----

#[test]
fn vector_31_map_preference_preselects_and_locks_the_course() {
    let preference = |course: &str| {
        Row::MapPreference(MapPreference { competitor_id: "100".into(), course_name: course.into(), waterproof_map: true })
    };
    let desk = Desk::new(vec![preference("lühike"), Row::CompetitionGroup(class("N21", Some(Gender::Female), None, None))]);
    let mut draft = Draft::open(&desk.model, "100").unwrap();
    let view = draft.view(&desk.model);
    assert_eq!(view.course, Some(CourseChoice::Course("c1".into())));
    assert!(view.course_locked && view.waterproof_map);
    assert_eq!(view.preferred_course.map(|course| course.name.as_str()), Some("Lühike"));
    // Locked: the course buttons do nothing. The competition group stays editable (M2).
    draft.set_course(CourseChoice::Course("c2".into()));
    draft.set_group("N21");
    let view = draft.view(&desk.model);
    assert_eq!(view.course, Some(CourseChoice::Course("c1".into())));
    assert_eq!(view.group.unwrap().name, "N21");

    // No course of that name: nothing preselected, nothing locked.
    let desk = Desk::new(vec![preference("Keskmine")]);
    let mut draft = Draft::open(&desk.model, "100").unwrap();
    let view = draft.view(&desk.model);
    assert_eq!((view.course.clone(), view.course_locked), (None, false));
    assert_eq!(draft.commit(&desk.model), Err(vec![Problem::NoCourse]));
    draft.set_course(CourseChoice::Course("c2".into()));
    assert_eq!(draft.view(&desk.model).course, Some(CourseChoice::Course("c2".into())));
}

#[test]
fn an_existing_registration_decides_the_course() {
    let mut desk = Desk::new(vec![]);
    let mut draft = desk.open("100");
    draft.set_course(CourseChoice::Course("c2".into()));
    desk.save(&draft);
    let row = desk.model.row(desk.model.idx_of("100").unwrap()).unwrap();
    assert_eq!(row.course_name, Some("Pikk"));
    assert_eq!(desk.open("100").view(&desk.model).course, Some(CourseChoice::Course("c2".into())));

    // The course was removed in the portal: staff must choose again.
    desk.model.apply([Change::Del(Key::Course("c2".into()))]);
    let draft = Draft::open(&desk.model, "100").unwrap();
    // One course is left, so it is preselected.
    assert_eq!(draft.view(&desk.model).course, Some(CourseChoice::Course("c1".into())));
}

// ---- 32, 33: selected event, applying downloads ----

#[test]
fn vector_32_selected_event() {
    let mut desk = Desk::new(vec![]);
    assert_eq!(desk.model.selected_event().map(|event| event.id.as_str()), Some(TODAY)); // kept
    desk.model.apply([Change::Del(Key::Event(TODAY.into()))]);
    assert!(desk.model.selected_event().is_none()); // cleared
    assert!(Draft::open(&desk.model, "100").is_none());
    assert!(Model::default().selected_event().is_none()); // never set

    let dates: Vec<String> = desk.model.events().iter().map(|event| event.date.to_string()).collect();
    assert_eq!(dates, ["2026-12-12"]);
}

#[test]
fn a_draft_does_not_save_into_another_event() {
    let mut desk = Desk::new(vec![]);
    let draft = desk.open("100");
    desk.select(EARLIER);
    assert_eq!(draft.commit(&desk.model), Err(vec![Problem::NoEvent]));
}

#[test]
fn vector_33_a_downloaded_page_shows_up() {
    let mut desk = Desk::new(vec![]);
    desk.model.apply([
        Change::Put(Row::Competitor(person("555", "Uus", "Inimene"))),
        Change::Put(Row::Registration(registration(TODAY, "555", 800, 5))),
    ]);
    assert_eq!(desk.model.competitor("555").unwrap().last_name, "Uus");
    assert_eq!(desk.model.registrations()[0].competitor_id, "555");
    assert_eq!(desk.ids(desk.model.list(Filter::All)), ["555"]);

    // A registration may arrive before its competitor (the lanes are separate).
    desk.model.apply([Change::Put(Row::Registration(registration(TODAY, "556", 100, 6)))]);
    assert_eq!(desk.model.registrations()[0].competitor_id, "556");
    assert_eq!(desk.ids(desk.model.list(Filter::All)), ["555"]);
    desk.model.apply([Change::Put(Row::Competitor(person("556", "Aas", "Teine")))]);
    assert_eq!(desk.ids(desk.model.list(Filter::All)), ["556", "555"]);

    // A removed competitor leaves the list; the slot of the other stays valid.
    let kept = desk.model.idx_of("555").unwrap();
    let removed = desk.model.idx_of("556").unwrap();
    desk.model.apply([Change::Del(Key::Competitor("556".into()))]);
    assert_eq!(desk.model.list(Filter::All), [kept]);
    assert!(desk.model.row(removed).is_none());
}

// ---- new competitor, corrections, cancel ----

#[test]
fn new_competitor_with_a_reserved_code() {
    let mut desk = Desk::new(vec![
        Row::ReservedCode(ReservedCode { code: "99010".into(), claimed: false }),
        Row::ReservedCode(ReservedCode { code: "9902".into(), claimed: false }),
        Row::ReservedCode(ReservedCode { code: "99003".into(), claimed: true }),
    ]);
    assert_eq!(desk.model.free_codes(), ["9902", "99010"]);

    let mut draft = Draft::new_competitor(&desk.model, "").unwrap();
    draft.set_course(CourseChoice::Undecided);
    assert_eq!(draft.commit(&desk.model), Err(vec![Problem::NoCode]));
    draft.set_code("100");
    assert_eq!(draft.commit(&desk.model), Err(vec![Problem::CodeTaken]));
    draft.set_code(" 9902 ");
    draft.set_gender(Gender::Female);
    draft.set_birth(Birth::Year(2012));
    let events = desk.save(&draft);
    assert!(matches!(&events[..], [
        LocalEvent::CompetitorAdded { competitor_id, birth_year: Some(2012), gender: Some(Gender::Female), reserved: true },
        LocalEvent::RegistrationSaved { competitor_id: registered, .. },
    ] if competitor_id == "9902" && registered == "9902"));

    // The model now has a bare person with the desk's values laid over, and the code is taken.
    let row = desk.model.row(desk.model.idx_of("9902").unwrap()).unwrap();
    assert!(row.competitor.provisional && row.competitor.last_name.is_empty());
    assert_eq!((row.gender, row.birth, row.registration.is_some()), (Some(Gender::Female), Some(Birth::Year(2012)), true));
    assert_eq!(desk.model.free_codes(), ["99010"]);
    assert_eq!(desk.found("9902"), ["9902"]);

    // A typed code that is not on the reserved list.
    let mut draft = Draft::new_competitor(&desk.model, "4242").unwrap();
    draft.set_course(CourseChoice::Undecided);
    let events = desk.save(&draft);
    assert!(matches!(&events[0], LocalEvent::CompetitorAdded { birth_year: None, gender: None, reserved: false, .. }));
}

#[test]
fn a_competitor_added_event_does_not_overwrite_a_known_person() {
    let mut desk = Desk::new(vec![]);
    desk.record(vec![LocalEvent::CompetitorAdded {
        competitor_id: "100".into(),
        birth_year: Some(1990),
        gender: None,
        reserved: false,
    }]);
    let row = desk.model.row(desk.model.idx_of("100").unwrap()).unwrap();
    assert_eq!((row.competitor.last_name.as_str(), row.competitor.provisional, row.birth), ("Tamm", false, Some(Birth::Year(1990))));
}

#[test]
fn corrections_are_recorded_once_and_overlay_the_register() {
    let official = Competitor { gender: Some(Gender::Male), birth: "1987-04-12".parse().ok(), ..person("300", "Kask", "Kai") };
    let mut desk = Desk::new(vec![Row::Competitor(official)]);

    let mut draft = desk.open("300");
    draft.set_gender(Gender::Female);
    draft.set_birth("1987-04-12".parse().unwrap()); // same as the register: not a correction
    let events = desk.save(&draft);
    assert!(matches!(&events[..], [
        LocalEvent::CompetitorCorrected { gender: Some(Gender::Female), birth: None, .. },
        LocalEvent::RegistrationSaved { .. },
    ]));
    let row = desk.model.row(desk.model.idx_of("300").unwrap()).unwrap();
    assert_eq!((row.gender, row.competitor.gender), (Some(Gender::Female), Some(Gender::Male)));

    // Saving again changes nothing about the person.
    let mut draft = desk.open("300");
    draft.set_gender(Gender::Female);
    assert!(matches!(&desk.save(&draft)[..], [LocalEvent::RegistrationSaved { .. }]));

    // The portal drops the correction once the register agrees.
    desk.model.apply([Change::Del(Key::Correction { competitor_id: "300".into(), field: CorrectionField::Gender })]);
    assert_eq!(desk.model.effective("300").0, Some(Gender::Male));
}

#[test]
fn cancel_keeps_the_row_and_save_brings_it_back() {
    let mut desk = Desk::new(vec![]);
    let saved = desk.register();
    desk.record(vec![saved.cancelled_event()]);
    assert!(desk.model.registration("100").is_none());
    assert!(desk.model.registrations().is_empty());
    assert!(desk.model.list(Filter::All).is_empty());
    assert!(desk.open("100").view(&desk.model).existing.is_none());

    // Undo of the cancel.
    desk.record(vec![saved.saved_event()]);
    let restored = desk.model.registration("100").unwrap();
    assert_eq!((restored.paid_cents, restored.cancelled, restored.seq), (saved.paid_cents, false, 3));
}

#[test]
fn a_draft_without_a_group_cannot_be_saved() {
    let mut desk = Desk::new(vec![]);
    desk.model.apply([Change::Del(Key::CompetitionGroup("Open".into()))]);
    let draft = desk.open("100");
    let view = draft.view(&desk.model);
    assert_eq!((view.quote.is_none(), view.paid), (true, None));
    assert_eq!(draft.commit(&desk.model), Err(vec![Problem::NoGroup]));
}

// ---- quick jump ----

#[test]
fn j1_to_j4_quick_jump() {
    let mut rows = vec![Row::PaymentGroup(group("G", 0, None))];
    for (n, name) in ["Kask", "Kelder", "Kesk", "Égert", "Šmidt", "Saar", "Õun", "7up"].iter().enumerate() {
        rows.push(Row::Competitor(person(&format!("6{n}"), name, "A")));
        rows.push(member("G", &format!("6{n}"), None));
    }
    let desk = Desk::new(rows);
    let list = desk.model.list(Filter::All);
    // Sorted: 7up, Égert, Kask, Kelder, Kesk, Saar, Šmidt, Õun
    let index = desk.model.jump_index(list);
    let letters: Vec<&str> = index.letters.iter().map(|entry| entry.letter.as_str()).collect();
    assert_eq!(letters, ["E", "K", "S", "Š", "Õ"]); // J1: present only, alphabet order; J4: É under E
    assert_eq!(index.row("E"), Some(1));
    assert_eq!(index.letters[1].prefixes, [("KA".to_owned(), 2), ("KE".to_owned(), 3)]);

    // J2
    let mut jump = Jump::default();
    assert_eq!(jump.tap("K", &index), Some(2));
    assert_eq!(jump.selected(), Some("K"));
    assert_eq!(jump.tap("KE", &index), Some(3));
    assert_eq!(jump.selected(), Some("KE"));
    assert_eq!(jump.tap("KE", &index), Some(2)); // again: back to the letter
    assert_eq!(jump.selected(), Some("K"));
    assert_eq!(jump.tap("Q", &index), None);
    assert_eq!(jump.selected(), Some("K"));

    // J3: the prefix leaves the list.
    jump.tap("Š", &index);
    let without = desk.model.jump_index(&list[..6]);
    jump.retain(&without);
    assert_eq!(jump.selected(), None);
    jump.tap("K", &index);
    jump.retain(&without);
    assert_eq!(jump.selected(), Some("K"));
    jump.close();
    assert_eq!(jump.selected(), None);
}
