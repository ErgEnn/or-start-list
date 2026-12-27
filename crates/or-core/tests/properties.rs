//! Property tests of research/07 section 8 that concern the core. The text
//! properties (collation order, fold) are next to the code in `text.rs`.

use std::collections::HashMap;

use or_core::rules::{payer_price, quote};
use or_core::*;
use proptest::prelude::*;

// ---- search equals a naive reference ----

fn starts_with(word: &[char], token: &[char]) -> bool {
    word.len() >= token.len() && word[..token.len()] == *token
}

/// Optimal string alignment distance: substitutions, insertions, deletions and
/// swaps of neighbours, the textbook table.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut table = vec![vec![0; b.len() + 1]; a.len() + 1];
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            table[i][j] = if i == 0 || j == 0 {
                i + j
            } else {
                let substituted = table[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]);
                let mut best = (table[i - 1][j] + 1).min(table[i][j - 1] + 1).min(substituted);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    best = best.min(table[i - 2][j - 2] + 1);
                }
                best
            };
        }
    }
    table[a.len()][b.len()]
}

fn chars(text: &str) -> Vec<char> {
    text.chars().collect()
}

/// S1–S6 written the slow, obvious way: `(total, ids in order)`.
fn reference(people: &[Competitor], query: &str) -> Option<(usize, Vec<String>)> {
    let tokens = text::words(query);
    tokens.first()?;
    // 0 exact start, 1 folded start, 2 inside a name, 3 one typing error in a name.
    let quality = |field: usize, word: &(String, String), token: &(String, String), typos: bool| {
        let (word_typed, word, token_typed, token) = (chars(&word.0), chars(&word.1), chars(&token.0), chars(&token.1));
        let name = field == 1 || field == 2;
        if starts_with(&word_typed, &token_typed) {
            Some(0)
        } else if starts_with(&word, &token) {
            Some(1)
        } else if name && token.len() >= 3 && word.windows(token.len()).any(|part| part == token) {
            Some(2)
        } else if name && typos && token.len() >= 4 && (0..=word.len()).any(|end| distance(&token, &word[..end]) <= 1) {
            Some(3)
        } else {
            None
        }
    };
    let pass = |typos: bool| {
        let mut found = Vec::new();
        for person in people {
            // In rank order: EOL code, last name, first name, SI cards, club.
            let fields = [
                text::words(&person.id),
                text::words(&person.last_name),
                text::words(&person.first_name),
                person.si_cards.iter().flat_map(|card| text::words(card)).collect(),
                text::words(&person.club),
            ];
            let best = |token: &(String, String)| {
                let all = fields.iter().enumerate().flat_map(|(field, words)| {
                    words.iter().filter_map(move |word| Some((quality(field, word, token, typos)?, field)))
                });
                all.min()
            };
            let matches: Vec<(usize, usize)> = tokens.iter().filter_map(best).collect();
            if matches.len() == tokens.len() {
                let worst = matches.iter().map(|found| found.0).max().unwrap();
                let field = matches[0].1;
                let code_length = if field == 0 { person.id.chars().count() } else { 0 };
                found.push((worst, field, code_length, person));
            }
        }
        found
    };
    let mut found = pass(false);
    if found.len() < 10 && tokens.iter().any(|token| token.1.chars().count() >= 4) {
        found.extend(pass(true).into_iter().filter(|hit| hit.0 == 3));
    }
    found.sort_by(|a, b| {
        (a.0, a.1, a.2)
            .cmp(&(b.0, b.1, b.2))
            .then_with(|| text::compare(&a.3.last_name, &b.3.last_name))
            .then_with(|| text::compare(&a.3.first_name, &b.3.first_name))
            .then_with(|| a.3.id.cmp(&b.3.id))
    });
    Some((found.len(), found.iter().take(SEARCH_LIMIT).map(|hit| hit.3.id.clone()).collect()))
}

// A small alphabet, so prefixes collide and diacritics meet their base letters.
const NAME: &str = "[aäoõöuüsšzžtmkAÕŠTé]{1,6}([ -][aäoõuüsšmk]{1,3})?";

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
        query in "[aäoõuüsšzžmkOÕŠ0-9]{0,5}( [aoõsšmk0-9]{1,2})?[ -]?",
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
