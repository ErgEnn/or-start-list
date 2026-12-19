//! Eligibility and pricing. The only place a competition group is chosen or a
//! price is computed. Rule numbers refer to research/07 section 2; payer rules
//! are those of design.md 3.8 (vouchers).

use std::cmp::Reverse;

use crate::domain::{CompetitionGroup, Gender, PaymentMethod};

/// E2–E4: the groups a competitor may enter, best default first.
///
/// A group is out only when a known attribute contradicts it. Order: youngest
/// class first (`min_birth_year` descending, then `max_birth_year` ascending,
/// missing bounds last, then name). With the birth year unknown, groups without
/// year bounds come first, so the default is an open group, not the youngest class.
pub fn eligible_groups<'a>(
    groups: impl IntoIterator<Item = &'a CompetitionGroup>,
    gender: Option<Gender>,
    birth_year: Option<i16>,
) -> Vec<&'a CompetitionGroup> {
    let mut eligible: Vec<&CompetitionGroup> = groups
        .into_iter()
        .filter(|group| {
            let gender_fits = gender.is_none() || group.gender.is_none() || gender == group.gender;
            let year_fits = birth_year.is_none_or(|year| {
                group.min_birth_year.is_none_or(|min| year >= min) && group.max_birth_year.is_none_or(|max| year <= max)
            });
            gender_fits && year_fits
        })
        .collect();
    eligible.sort_by_key(|group| {
        let group: &'a CompetitionGroup = group;
        let bounded = group.min_birth_year.is_some() || group.max_birth_year.is_some();
        (
            birth_year.is_none() && bounded,
            group.min_birth_year.is_none(),
            Reverse(group.min_birth_year),
            group.max_birth_year.is_none(),
            group.max_birth_year,
            group.name.as_str(),
            group.id.as_str(),
        )
    });
    eligible
}

/// E5: the group of the existing registration if it is still eligible, else the first.
pub fn default_group<'a>(eligible: &[&'a CompetitionGroup], registered: Option<&str>) -> Option<&'a CompetitionGroup> {
    registered
        .and_then(|id| eligible.iter().find(|group| group.id == id))
        .or(eligible.first())
        .copied()
}

/// A payment group that covers the competitor, and at what price.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payer {
    pub group_id: String,
    pub price_cents: i64,
    /// The voucher this payment spends. `None` for a plain group, and for a
    /// voucher group picked at the desk without a voucher.
    pub voucher_id: Option<String>,
}

/// What a competitor's price is and who pays it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    /// P1: the price of the competition group.
    pub full_cents: i64,
    pub payer: Option<Payer>,
}

/// The price a group gives: the member's own price if set, else the group's,
/// else the full price. Never more than the full price.
pub fn payer_price(full_cents: i64, member_override: Option<i64>, group_override: Option<i64>) -> i64 {
    member_override.or(group_override).unwrap_or(full_cents).min(full_cents)
}

/// P3: the payer is the cheapest candidate; on a tie the first in display order.
pub fn quote(full_cents: i64, candidates: &[Payer]) -> Quote {
    // min_by_key keeps the first of equal minima, which is the tie rule.
    Quote { full_cents, payer: candidates.iter().min_by_key(|payer| payer.price_cents).cloned() }
}

impl Quote {
    /// What the competitor owes when a group pays ("other").
    pub fn compensated_cents(&self) -> i64 {
        self.payer.as_ref().map_or(self.full_cents, |payer| payer.price_cents.min(self.full_cents))
    }

    /// P6: the amount to collect unless staff type another. Stebby was paid
    /// outside this system, so nothing is collected.
    pub fn default_paid(&self, method: PaymentMethod) -> i64 {
        match method {
            PaymentMethod::Other => self.compensated_cents(),
            PaymentMethod::Stebby => 0,
            PaymentMethod::Cash | PaymentMethod::Transfer | PaymentMethod::Debt => self.full_cents,
        }
    }
}
