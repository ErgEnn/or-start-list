//! Property tests of research/07 section 8 that concern the core. The text
//! properties (collation order, fold) are next to the code in `text.rs`.

use std::collections::HashMap;

use or_core::rules::{payer_price, quote};
use or_core::*;
use proptest::prelude::*;

// ---- search equals a naive reference ----

fn words(field: &str) -> Vec<String> {
    text::fold(field).split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_owned).collect()
}

fn starts_with(word: &str, token: &str) -> bool {
    let mut letters = word.chars();
    token.chars().all(|letter| letters.next() == Some(letter))
}

/// S1–S5 written the slow, obvious way: `(total, ids in order)`.
fn reference(people: &[Competitor], query: &str) -> Option<(usize, Vec<String>)> {
    let tokens = words(query);
    tokens.first()?;
    let mut found = Vec::new();
    for person in people {
        // In rank order: EOL code, last name, first name, SI cards, club.
        let fields = [
            words(&person.id),
            words(&person.last_name),
            words(&person.first_name),
            person.si_cards.iter().flat_map(|card| words(card)).collect(),
            words(&person.club),
        ];
        let field_of = |token: &String| fields.iter().position(|field| field.iter().any(|word| starts_with(word, token)));
        if tokens.iter().all(|token| field_of(token).is_some()) {
            let field = field_of(&tokens[0]).unwrap();
            let code_length = if field == 0 { person.id.chars().count() } else { 0 };
            found.push((field, code_length, person));
        }
    }
    found.sort_by(|a, b| {
        (a.0, a.1)
            .cmp(&(b.0, b.1))
            .then_with(|| text::compare(&a.2.last_name, &b.2.last_name))
            .then_with(|| text::compare(&a.2.first_name, &b.2.first_name))
            .then_with(|| a.2.id.cmp(&b.2.id))
    });
    Some((found.len(), found.iter().take(SEARCH_LIMIT).map(|hit| hit.2.id.clone()).collect()))
}

// A small alphabet, so prefixes collide and diacritics meet their base letters.
const NAME: &str = "[aäoõöuüsšzžtmkAÕŠTé]{1,4}([ -][aäoõuüsšmk]{1,3})?";

fn person() -> impl Strategy<Value = Competitor> {
    ("[0-9]{1,4}", NAME, NAME, "(|OK [oõiIlves]{1,4})", proptest::collection::vec("[0-9]{2,5}", 0..3)).prop_map(
        |(id, last_name, first_name, club, si_cards)| Competitor {
            last_name,
            first_name,
            club,
            si_cards,
            provisional: false,
            ..Competitor::bare(id)
        },
    )
}

proptest! {
    #[test]
    fn search_equals_the_naive_reference(
        people in proptest::collection::vec(person(), 0..40),
        query in "[aäoõuüsšmkOÕ0-9]{0,3}( [aoõsšmk0-9]{1,2})?[ -]?",
    ) {
        // The directory holds one person per code: the last one sent wins.
        let by_id: HashMap<String, Competitor> = people.into_iter().map(|person| (person.id.clone(), person)).collect();
        let people: Vec<Competitor> = by_id.into_values().collect();
        let mut model = Model::default();
        model.apply(people.iter().cloned().map(|person| Change::Put(Row::Competitor(person))));

        let found = model.search(&query, Filter::All).map(|hits| {
            let ids = hits.ids.iter().map(|idx| model.row(*idx).unwrap().competitor.id.clone()).collect::<Vec<_>>();
            (hits.total, ids)
        });
        prop_assert_eq!(found, reference(&people, &query));
    }
}

// ---- quote invariants ----

fn payers(full: i64, overrides: &[(Option<i64>, Option<i64>)]) -> Vec<Payer> {
    overrides
        .iter()
        .enumerate()
        .map(|(n, (member, group))| Payer {
            group_id: n.to_string(),
            price_cents: payer_price(full, *member, *group),
            voucher_id: None,
        })
        .collect()
}

proptest! {
    #[test]
    fn quote_invariants(
        full in 0i64..5000,
        overrides in proptest::collection::vec((proptest::option::of(0i64..6000), proptest::option::of(0i64..6000)), 0..6),
        extra in (proptest::option::of(0i64..6000), proptest::option::of(0i64..6000)),
    ) {
        let candidates = payers(full, &overrides);
        let quoted = quote(full, &candidates);

        prop_assert!(quoted.compensated_cents() <= full);
        prop_assert_eq!(quoted.payer.is_none(), candidates.is_empty());
        if quoted.payer.is_none() {
            prop_assert_eq!(quoted.compensated_cents(), full);
        }
        // Nobody is cheaper than the payer, and nobody equally cheap comes before it.
        if let Some(payer) = &quoted.payer {
            let first_cheapest = candidates.iter().find(|candidate| candidate.price_cents <= payer.price_cents);
            prop_assert_eq!(first_cheapest, Some(payer));
        }

        // Adding a group never raises the price.
        let mut more = overrides.clone();
        more.push(extra);
        prop_assert!(quote(full, &payers(full, &more)).compensated_cents() <= quoted.compensated_cents());

        // The order of the groups does not change the price.
        let mut reversed = candidates.clone();
        reversed.reverse();
        prop_assert_eq!(quote(full, &reversed).compensated_cents(), quoted.compensated_cents());

        // P6
        prop_assert_eq!(quoted.default_paid(PaymentMethod::Other), quoted.compensated_cents());
        prop_assert_eq!(quoted.default_paid(PaymentMethod::Cash), full);
        prop_assert_eq!(quoted.default_paid(PaymentMethod::Stebby), 0);
    }
}
