//! Text handling: Estonian collation, search folding and tokenising.
//!
//! Two different normalisations live here and must not be confused:
//!
//! * [`collation_key`] orders names the way an Estonian reader expects
//!   (`a b … r s š z ž t u v w õ ä ö ü x y`). It keeps `š ž õ ä ö ü` as letters
//!   of their own.
//! * [`fold`] makes matching forgiving. It lower-cases and strips every
//!   diacritic, so a search for `muller` finds `Müller` and `soot` finds `Sööt`.

use std::cmp::Ordering;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

/// The Estonian alphabet in dictionary order, lower case.
pub const ESTONIAN_ALPHABET: &str = "abcdefghijklmnopqrsšzžtuvwõäöüxy";

const WEIGHT_SPACE: u32 = 1;
const WEIGHT_HYPHEN: u32 = 2;
const WEIGHT_PUNCTUATION: u32 = 3;
const WEIGHT_DIGIT_BASE: u32 = 10;
const WEIGHT_LETTER_BASE: u32 = 100;
const WEIGHT_UNKNOWN_BASE: u32 = 10_000;

/// A precomputed sort key. Compare two keys with `Ord`; never inspect the
/// contents.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct CollationKey(Box<[u32]>);

fn estonian_weight(c: char) -> Option<u32> {
    ESTONIAN_ALPHABET
        .chars()
        .position(|letter| letter == c)
        .map(|index| WEIGHT_LETTER_BASE + index as u32)
}

/// Letters that have no canonical decomposition but should sort and match as
/// plain Latin letters.
fn expand_special(c: char) -> Option<&'static str> {
    Some(match c {
        'ø' => "o",
        'ł' => "l",
        'đ' | 'ð' => "d",
        'ß' => "ss",
        'æ' => "ae",
        'œ' => "oe",
        'þ' => "th",
        'ı' => "i",
        _ => return None,
    })
}

/// Sort key for a name in Estonian dictionary order.
///
/// Comparison is case-insensitive. Letters with foreign diacritics (`é`, `å`,
/// `ñ` …) sort with their base letter, just after the plain form. Shorter
/// strings sort before longer strings that start with them.
pub fn collation_key(text: &str) -> CollationKey {
    let mut primary: Vec<u32> = Vec::with_capacity(text.len() + 1);
    let mut secondary: Vec<u32> = Vec::new();

    let mut push = |weight: u32, tie: u32| {
        primary.push(weight);
        secondary.push(tie);
    };

    for original in text.trim().chars().flat_map(char::to_lowercase) {
        if let Some(weight) = estonian_weight(original) {
            push(weight, 0);
            continue;
        }
        if let Some(expansion) = expand_special(original) {
            for c in expansion.chars() {
                push(estonian_weight(c).unwrap_or(WEIGHT_UNKNOWN_BASE), 1);
            }
            continue;
        }
        match original {
            ' ' | '\u{a0}' | '\t' => push(WEIGHT_SPACE, 0),
            '-' | '\u{2010}'..='\u{2015}' => push(WEIGHT_HYPHEN, 0),
            '0'..='9' => push(WEIGHT_DIGIT_BASE + (original as u32 - '0' as u32), 0),
            _ => {
                // Decompose: é -> e + combining acute. The base letter gives the
                // primary weight; the presence of marks is a tie-breaker.
                let mut base = None;
                let mut marks = 0u32;
                for part in original.nfd() {
                    if is_combining_mark(part) {
                        marks = marks.wrapping_mul(31).wrapping_add(part as u32);
                    } else if base.is_none() {
                        base = Some(part);
                    }
                }
                match base.and_then(estonian_weight) {
                    Some(weight) => push(weight, 1 + (marks % 1_000)),
                    None if original.is_alphanumeric() => {
                        push(WEIGHT_UNKNOWN_BASE + original as u32, 0);
                    }
                    None => push(WEIGHT_PUNCTUATION, original as u32),
                }
            }
        }
    }

    // Weight 0 never occurs above, so it separates the primary level from the
    // tie-break level and makes prefixes sort first.
    primary.push(0);
    primary.extend(secondary);
    CollationKey(primary.into_boxed_slice())
}

/// Compare two strings in Estonian dictionary order without keeping the keys.
pub fn compare(a: &str, b: &str) -> Ordering {
    collation_key(a).cmp(&collation_key(b))
}

/// Fold text for matching: lower-case and without any diacritics.
///
/// `fold("Šmigun-Vähi") == "smigun-vahi"`.
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for original in text.chars().flat_map(char::to_lowercase) {
        if original.is_ascii() {
            out.push(original);
            continue;
        }
        if let Some(expansion) = expand_special(original) {
            out.push_str(expansion);
            continue;
        }
        for part in original.nfd() {
            if !is_combining_mark(part) {
                out.push(part);
            }
        }
    }
    out
}

/// Split text into folded words. Anything that is not a letter or digit
/// separates words, so `"Mari-Liis  O'Neil"` gives `mari`, `liis`, `o`, `neil`.
pub fn tokens(text: &str) -> Vec<String> {
    fold(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The first `length` letters of a name, upper-cased, used by the quick-jump
/// bar. Estonian letters stay distinct (`Š` is not `S`); a letter with a foreign
/// diacritic is filed under its base letter, as in sorting (`Égert` under `E`).
/// Returns `None` when the name is shorter than `length`.
pub fn jump_prefix(name: &str, length: usize) -> Option<String> {
    let mut prefix = String::new();
    let mut count = 0;
    for original in name.trim().chars().flat_map(char::to_lowercase) {
        let mut push = |letter: char| {
            if count < length {
                prefix.extend(letter.to_uppercase());
                count += 1;
            }
        };
        if estonian_weight(original).is_some() {
            push(original);
        } else if let Some(expansion) = expand_special(original) {
            expansion.chars().for_each(push);
        } else if let Some(base) = original.nfd().find(|part| !is_combining_mark(*part)) {
            push(base);
        }
        if count == length {
            return Some(prefix);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sorted(mut names: Vec<&str>) -> Vec<&str> {
        names.sort_by(|a, b| compare(a, b));
        names
    }

    #[test]
    fn estonian_alphabet_order() {
        // s š z ž t … w õ ä ö ü x y
        assert_eq!(
            sorted(vec!["Tamm", "Zirk", "Saar", "Šmigun", "Žukov", "Vaher", "Õun", "Ader", "Ööbik", "Ülle", "Xavier", "Äkke", "Wahl", "Yrjö"]),
            vec!["Ader", "Saar", "Šmigun", "Zirk", "Žukov", "Tamm", "Vaher", "Wahl", "Õun", "Äkke", "Ööbik", "Ülle", "Xavier", "Yrjö"],
        );
    }

    #[test]
    fn case_does_not_matter_and_prefix_sorts_first() {
        assert_eq!(compare("tamm", "TAMM"), Ordering::Equal);
        assert_eq!(sorted(vec!["Tamme", "Tamm", "Tam"]), vec!["Tam", "Tamm", "Tamme"]);
    }

    #[test]
    fn foreign_diacritics_sort_with_their_base_letter() {
        assert_eq!(sorted(vec!["Erm", "Édouard", "Eda", "Eeva"]), vec!["Eda", "Édouard", "Eeva", "Erm"]);
        // Same base letters: plain form first.
        assert_eq!(sorted(vec!["René", "Rene"]), vec!["Rene", "René"]);
        assert_eq!(sorted(vec!["Øyvind", "Olev", "Ott"]), vec!["Olev", "Ott", "Øyvind"]);
    }

    #[test]
    fn spaces_and_hyphens_sort_before_letters() {
        assert_eq!(
            sorted(vec!["Kaskmann", "Kask-Tamm", "Kask", "Kask Tamm"]),
            vec!["Kask", "Kask Tamm", "Kask-Tamm", "Kaskmann"],
        );
    }

    #[test]
    fn fold_strips_all_diacritics() {
        assert_eq!(fold("Šmigun-Vähi"), "smigun-vahi");
        assert_eq!(fold("SÖÖT"), "soot");
        assert_eq!(fold("Õun Ülle"), "oun ulle");
        assert_eq!(fold("Müller"), "muller");
        assert_eq!(fold("Łukasz Sørensen Weiß"), "lukasz sorensen weiss");
        assert_eq!(fold("12345"), "12345");
    }

    #[test]
    fn tokens_split_on_anything_not_alphanumeric() {
        assert_eq!(tokens("Mari-Liis  O'Neil"), vec!["mari", "liis", "o", "neil"]);
        assert_eq!(tokens("  tamm, 123 "), vec!["tamm", "123"]);
        assert!(tokens(" - ").is_empty());
    }

    #[test]
    fn jump_prefix_keeps_estonian_letters() {
        assert_eq!(jump_prefix("Šmigun", 1).as_deref(), Some("Š"));
        assert_eq!(jump_prefix(" õun", 2).as_deref(), Some("ÕU"));
        assert_eq!(jump_prefix("A", 2), None);
        assert_eq!(jump_prefix("", 1), None);
        // J4: filed under the base letter.
        assert_eq!(jump_prefix("Égert", 2).as_deref(), Some("EG"));
        assert_eq!(jump_prefix("Øyvind", 1).as_deref(), Some("O"));
    }

    #[test]
    fn vector_26_sort_order() {
        let expected = vec![
            "Ader", "Égert", "Eha", "Saar", "Šmidt", "Zimmer", "Žukov", "Tamm", "Uus", "Vaher", "Wolf", "Õun", "Äkke",
            "Öpik", "Ülesoo", "Xavier", "Yates",
        ];
        let mut reversed = expected.clone();
        reversed.reverse();
        assert_eq!(sorted(reversed), expected);
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        fn alphabet_word() -> impl Strategy<Value = String> {
            let letters: Vec<char> = ESTONIAN_ALPHABET.chars().collect();
            proptest::collection::vec(proptest::sample::select(letters), 0..8).prop_map(String::from_iter)
        }

        fn positions(word: &str) -> Vec<usize> {
            word.chars().map(|c| ESTONIAN_ALPHABET.chars().position(|letter| letter == c).unwrap()).collect()
        }

        proptest! {
            #[test]
            fn collation_follows_the_alphabet(a in alphabet_word(), b in alphabet_word()) {
                prop_assert_eq!(compare(&a, &b), positions(&a).cmp(&positions(&b)));
                prop_assert_eq!(compare(&a.to_uppercase(), &b), compare(&a, &b));
            }

            #[test]
            fn collation_is_a_total_order(a in any::<String>(), b in any::<String>(), c in any::<String>()) {
                prop_assert_eq!(compare(&a, &b), compare(&b, &a).reverse());
                let mut three = [&a, &b, &c];
                three.sort_by(|x, y| compare(x, y));
                prop_assert_ne!(compare(three[0], three[2]), Ordering::Greater);
            }

            #[test]
            fn fold_is_idempotent(text in any::<String>()) {
                prop_assert_eq!(fold(&fold(&text)), fold(&text));
            }
        }
    }
}
