//! Domain types. Their JSON form is the wire form of `docs/rewrite/protocol.md`:
//! a row body of section 5.2 deserialises straight into the struct here.
//!
//! Ids are strings: a competitor's id is their EOL code, everything else is a
//! UUID minted by the portal. Money is integer cents.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Serde through `Display` and `FromStr`, for values that are one JSON string.
macro_rules! serde_via_str {
    ($type:ty) => {
        impl Serialize for $type {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                serializer.collect_str(self)
            }
        }
        impl<'de> Deserialize<'de> for $type {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let text = String::deserialize(deserializer)?;
                text.parse()
                    .map_err(|_| serde::de::Error::custom(format_args!("not a {}: {text:?}", stringify!($type))))
            }
        }
    };
}

/// An enum whose variants are fixed strings, on the wire and in SQLite alike.
macro_rules! str_enum {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $text:literal),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),+ }

        impl $name {
            pub const ALL: &[$name] = &[$($name::$variant),+];

            pub fn as_str(self) -> &'static str {
                match self { $($name::$variant => $text),+ }
            }
        }
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_str())
            }
        }
        impl FromStr for $name {
            type Err = ();
            fn from_str(text: &str) -> Result<Self, ()> {
                match text { $($text => Ok($name::$variant),)+ _ => Err(()) }
            }
        }
        serde_via_str!($name);
    };
}

str_enum!(Gender { Male = "male", Female = "female" });

str_enum!(
    /// In the order the panel offers them.
    PaymentMethod { Cash = "cash", Transfer = "transfer", Debt = "debt", Other = "other", Stebby = "stebby" }
);

str_enum!(CorrectionField { Gender = "gender", Birth = "birth" });

fn digits(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// A calendar date, `YYYY-MM-DD` as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    pub year: i16,
    pub month: u8,
    pub day: u8,
}

impl Date {
    /// `None` for a day that does not exist.
    pub fn new(year: i16, month: u8, day: u8) -> Option<Date> {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return None,
        };
        (1..=days).contains(&day).then_some(Date { year, month, day })
    }
}

impl FromStr for Date {
    type Err = ();
    fn from_str(text: &str) -> Result<Self, ()> {
        let bytes = text.as_bytes();
        if bytes.len() != 10 || !text.is_ascii() || bytes[4] != b'-' || bytes[7] != b'-' {
            return Err(());
        }
        let part = |range: std::ops::Range<usize>| digits(&text[range]).ok_or(());
        Date::new(part(0..4)? as i16, part(5..7)? as u8, part(8..10)? as u8).ok_or(())
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}
serde_via_str!(Date);

/// A birth value: the full date, or only the year when that is all the desk knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Birth {
    Year(i16),
    Date(Date),
}

impl Birth {
    pub fn year(self) -> i16 {
        match self {
            Birth::Year(year) => year,
            Birth::Date(date) => date.year,
        }
    }
}

impl FromStr for Birth {
    type Err = ();
    fn from_str(text: &str) -> Result<Self, ()> {
        if text.len() == 4 {
            return digits(text).map(|year| Birth::Year(year as i16)).ok_or(());
        }
        text.parse().map(Birth::Date)
    }
}

impl fmt::Display for Birth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Birth::Year(year) => write!(f, "{year:04}"),
            Birth::Date(date) => date.fmt(f),
        }
    }
}
serde_via_str!(Birth);

/// `#RRGGBB`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Color(pub [u8; 3]);

impl FromStr for Color {
    type Err = ();
    fn from_str(text: &str) -> Result<Self, ()> {
        let hex = text.strip_prefix('#').filter(|hex| hex.len() == 6 && hex.is_ascii()).ok_or(())?;
        let channel = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).map_err(|_| ());
        Ok(Color([channel(0)?, channel(2)?, channel(4)?]))
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [r, g, b] = self.0;
        write!(f, "#{r:02X}{g:02X}{b:02X}")
    }
}
serde_via_str!(Color);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub name: String,
    pub date: Date,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Course {
    pub id: String,
    pub event_id: String,
    pub name: String,
    pub length_m: Option<u32>,
    pub points: Option<u32>,
    pub sort_order: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompetitionGroup {
    pub id: String,
    pub name: String,
    pub gender: Option<Gender>,
    pub min_birth_year: Option<i16>,
    pub max_birth_year: Option<i16>,
    pub price_cents: i64,
}

/// A group that can pay for competitors. Three kinds (design.md 3.8):
/// plain (covers its members every time), voucher (covers once per voucher),
/// and auto (pays nothing; lists everyone who has competed before).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaymentGroup {
    pub id: String,
    pub name: String,
    pub color: Option<Color>,
    pub price_override_cents: Option<i64>,
    pub sort_order: i32,
    pub auto_from_registrations: bool,
    pub uses_vouchers: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub payment_group_id: String,
    pub competitor_id: String,
    pub price_override_cents: Option<i64>,
}

/// A single-use right to have a voucher group pay once. Nobody stores "used":
/// it is used while a registration that is not cancelled names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Voucher {
    pub id: String,
    pub payment_group_id: String,
    pub competitor_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MapPreference {
    pub competitor_id: String,
    pub course_name: String,
    pub waterproof_map: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReservedCode {
    pub code: String,
    pub claimed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InfoPage {
    pub id: String,
    pub title: String,
    pub sort_order: i32,
    /// A Tiptap document, kept as the portal sent it.
    pub doc: serde_json::Value,
}

/// A desk value that overrides the official register. `value` is a gender or a
/// birth value as text, depending on `field`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Correction {
    pub competitor_id: String,
    pub field: CorrectionField,
    pub value: String,
}

/// The current registration of one competitor at one event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Registration {
    pub event_id: String,
    pub competitor_id: String,
    /// `None`: the course is not decided yet ("?").
    pub course_id: Option<String>,
    pub competition_group_id: String,
    /// Full price of the competition group.
    pub price_cents: i64,
    /// What was collected at the desk.
    pub paid_cents: i64,
    pub payment_method: PaymentMethod,
    pub paying_group_id: Option<String>,
    pub voucher_id: Option<String>,
    pub cancelled: bool,
    pub changed_at_ms: i64,
    /// The local event that last wrote this row; 0 when it came from the portal.
    /// Above the acknowledged seq means "not uploaded yet".
    #[serde(skip)]
    pub seq: u64,
}

/// A person in the directory, with the register's official values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Competitor {
    pub id: String,
    pub first_name: String,
    pub last_name: String,
    pub gender: Option<Gender>,
    pub birth: Option<Birth>,
    pub club: String,
    pub si_cards: Vec<String>,
    pub provisional: bool,
}

impl Competitor {
    /// What a desk-added competitor looks like until the register knows them.
    pub fn bare(id: String) -> Competitor {
        Competitor {
            id,
            first_name: String::new(),
            last_name: String::new(),
            gender: None,
            birth: None,
            club: String::new(),
            si_cards: Vec::new(),
            provisional: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_parse_strictly() {
        assert_eq!("2026-12-19".parse(), Ok(Date { year: 2026, month: 12, day: 19 }));
        assert_eq!("2024-02-29".parse::<Date>().map(|d| d.to_string()).as_deref(), Ok("2024-02-29"));
        for bad in ["2026-02-29", "2026-13-01", "2026-1-01", "2026-01-00", "+026-01-01", "2026/01/01", "õ026-01-01", ""] {
            assert!(bad.parse::<Date>().is_err(), "{bad}");
        }
    }

    #[test]
    fn birth_is_a_year_or_a_date() {
        assert_eq!("1987".parse(), Ok(Birth::Year(1987)));
        assert_eq!("1987-04-12".parse::<Birth>().map(Birth::year), Ok(1987));
        assert_eq!(Birth::Year(1987).to_string(), "1987");
        assert!("87".parse::<Birth>().is_err());
        assert!("1987-04".parse::<Birth>().is_err());
    }

    #[test]
    fn colour_round_trips() {
        assert_eq!("#1D4ED8".parse(), Ok(Color([0x1D, 0x4E, 0xD8])));
        assert_eq!("#1d4ed8".parse::<Color>().map(|c| c.to_string()).as_deref(), Ok("#1D4ED8"));
        assert!("1D4ED8".parse::<Color>().is_err());
        assert!("#1D4ED".parse::<Color>().is_err());
    }

    #[test]
    fn payment_methods_are_offered_in_panel_order() {
        let offered: Vec<&str> = PaymentMethod::ALL.iter().map(|m| m.as_str()).collect();
        assert_eq!(offered, ["cash", "transfer", "debt", "other", "stebby"]);
    }
}
