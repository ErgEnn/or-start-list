//! The registration panel as a pure state machine.
//!
//! A [`Draft`] holds only what staff chose. Everything shown (defaults, the
//! eligible groups, the price, who pays, what is missing) is derived from the
//! draft and the model by [`Draft::view`], and [`Draft::commit`] records exactly
//! what that view shows. The GUI renders the view and calls the setters.

use crate::domain::*;
use crate::event::LocalEvent;
use crate::model::{Model, RowView};
use crate::money::{format_euros, parse_euros};
use crate::rules::{self, Payer, Quote};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CourseChoice {
    /// The "?" button: registered, course decided later.
    Undecided,
    /// A course id.
    Course(String),
}

/// Why a draft cannot be saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// No event is selected, or not the one this draft was opened for.
    NoEvent,
    /// New competitor: the EOL code is empty.
    NoCode,
    /// New competitor: the code is already in the directory. Open that person instead.
    CodeTaken,
    NoCourse,
    NoGroup,
    /// The typed amount is not a valid sum (P9).
    BadAmount,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    event_id: String,
    is_new: bool,
    /// For a new competitor: the code as typed.
    competitor_id: String,
    // Below: what staff chose. `None` means "use the default".
    gender: Option<Gender>,
    birth: Option<Birth>,
    course: Option<CourseChoice>,
    group: Option<String>,
    method: Option<PaymentMethod>,
    payer: Option<String>,
    paid: Option<String>,
}

/// What the panel shows for a draft right now.
#[derive(Debug, Clone)]
pub struct DraftView<'a> {
    pub is_new: bool,
    /// `None` for a new competitor.
    pub competitor: Option<RowView<'a>>,
    /// The registration being edited, if the competitor has one at this event.
    pub existing: Option<&'a Registration>,
    /// Effective values, the draft's corrections included.
    pub gender: Option<Gender>,
    pub birth: Option<Birth>,
    /// The event's courses in portal order. The "?" choice is always offered too.
    pub courses: &'a [Course],
    pub course: Option<CourseChoice>,
    /// M1: a map preference matched a course, so the course buttons are locked.
    pub course_locked: bool,
    pub preferred_course: Option<&'a Course>,
    pub waterproof_map: bool,
    /// E2–E4: the eligible competition groups, in order.
    pub groups: Vec<&'a CompetitionGroup>,
    pub group: Option<&'a CompetitionGroup>,
    pub method: PaymentMethod,
    /// Groups that cover the competitor, in display order.
    pub candidates: Vec<Payer>,
    /// The other groups, which staff may pick by hand.
    pub pickable: Vec<&'a PaymentGroup>,
    /// `None` until a competition group is selected. Its payer is who will be
    /// recorded: set only with method "other".
    pub quote: Option<Quote>,
    pub payer: Option<&'a PaymentGroup>,
    /// For a voucher-group payer: the competitor's vouchers left after this save.
    pub vouchers_left: Option<usize>,
    /// P6: the amount to collect unless staff type another.
    pub default_paid: Option<i64>,
    /// The amount that will be recorded; `None` while something prevents a price.
    pub paid: Option<i64>,
    /// The custom amount as typed, if any.
    pub paid_text: Option<&'a str>,
    pub problems: Vec<Problem>,
}

impl Draft {
    fn blank(model: &Model, competitor_id: &str, is_new: bool) -> Option<Draft> {
        Some(Draft {
            event_id: model.selected_event()?.id.clone(),
            is_new,
            competitor_id: competitor_id.to_owned(),
            gender: None,
            birth: None,
            course: None,
            group: None,
            method: None,
            payer: None,
            paid: None,
        })
    }

    /// Opens the panel for a person: a new registration, or an edit if they
    /// already have one at the selected event. `None` without a selected event.
    pub fn open(model: &Model, competitor_id: &str) -> Option<Draft> {
        let mut draft = Draft::blank(model, competitor_id, false)?;
        if let Some(existing) = model.registration(competitor_id) {
            // An edit keeps who pays (and so its voucher) unless staff change it.
            draft.payer = existing.paying_group_id.clone();
            // An amount that is not today's default was typed, or was collected
            // under other prices. It is what the desk took, so keep showing it.
            if draft.view(model).default_paid != Some(existing.paid_cents) {
                draft.paid = Some(format_euros(existing.paid_cents));
            }
        }
        Some(draft)
    }

    /// Opens the panel for a person who is not in the directory. `code` may be
    /// empty, a reserved code, or what staff searched for.
    pub fn new_competitor(model: &Model, code: &str) -> Option<Draft> {
        Draft::blank(model, code, true)
    }

    pub fn event_id(&self) -> &str {
        &self.event_id
    }

    /// The EOL code; for a new competitor, as typed so far.
    pub fn competitor_id(&self) -> &str {
        &self.competitor_id
    }

    /// New competitor only: the EOL code, typed or picked from the reserved list.
    pub fn set_code(&mut self, code: &str) {
        if self.is_new {
            self.competitor_id = code.to_owned();
        }
    }

    /// The gender for a new competitor, or a correction for a known one.
    pub fn set_gender(&mut self, gender: Gender) {
        self.gender = Some(gender);
    }

    /// The birth year for a new competitor (only the year is recorded), or a
    /// correction for a known one.
    pub fn set_birth(&mut self, birth: Birth) {
        self.birth = Some(birth);
    }

    /// Ignored while the course is locked by a map preference.
    pub fn set_course(&mut self, course: CourseChoice) {
        self.course = Some(course);
    }

    pub fn set_group(&mut self, competition_group_id: &str) {
        self.group = Some(competition_group_id.to_owned());
        self.paid = None;
    }

    pub fn set_method(&mut self, method: PaymentMethod) {
        self.method = Some(method);
        self.paid = None;
    }

    /// Chooses who pays: one of the candidates, or a desk pick from `pickable`.
    /// A group pays only with method "other", so picking one selects it.
    /// `None` goes back to the default.
    pub fn pick_payer(&mut self, payment_group_id: Option<&str>) {
        self.payer = payment_group_id.map(str::to_owned);
        if self.payer.is_some() {
            self.method = Some(PaymentMethod::Other);
        }
        self.paid = None;
    }

    /// The custom amount as typed; `None` returns to the default amount.
    pub fn set_paid_text(&mut self, text: Option<&str>) {
        self.paid = text.map(str::to_owned);
    }

    pub fn view<'a>(&'a self, model: &'a Model) -> DraftView<'a> {
        let id = self.competitor_id.trim();
        let existing = if self.is_new { None } else { model.registration(id) };
        let (known_gender, known_birth) = if self.is_new { (None, None) } else { model.effective(id) };
        let gender = self.gender.or(known_gender);
        let birth = self.birth.or(known_birth);

        let groups = rules::eligible_groups(model.competition_groups(), gender, birth.map(Birth::year));
        let chosen = self.group.as_deref().and_then(|id| groups.iter().find(|group| group.id == id).copied());
        let registered_group = existing.map(|registration| registration.competition_group_id.as_str());
        let group = chosen.or_else(|| rules::default_group(&groups, registered_group));

        let courses = model.courses();
        let preference = model.map_preference(id);
        let preferred = preference.and_then(|preference| {
            courses.iter().find(|course| course.name.to_lowercase() == preference.course_name.to_lowercase())
        });
        let offered = |choice: &CourseChoice| match choice {
            CourseChoice::Undecided => true,
            CourseChoice::Course(id) => courses.iter().any(|course| course.id == *id),
        };
        let registered_course = existing
            .map(|registration| registration.course_id.clone().map_or(CourseChoice::Undecided, CourseChoice::Course));
        let only_course = || match courses {
            [only] => Some(only),
            _ => None,
        };
        let default_course = registered_course
            .filter(offered)
            .or_else(|| preferred.or_else(only_course).map(|course| CourseChoice::Course(course.id.clone())));
        let chosen_course = self.course.clone().filter(|choice| preferred.is_none() && offered(choice));
        let course = chosen_course.or(default_course);

        let full = group.map(|group| group.price_cents);
        let candidates = full.map_or(Vec::new(), |full| model.payers(id, full));
        // The portal may not show a fresh membership yet: any other group can be picked too.
        let pickable: Vec<&PaymentGroup> = model
            .payment_groups()
            .filter(|group| !group.auto_from_registrations)
            .filter(|group| !candidates.iter().any(|candidate| candidate.group_id == group.id))
            .collect();
        // P7
        let covered = if candidates.is_empty() { PaymentMethod::Cash } else { PaymentMethod::Other };
        let method = self.method.or(existing.map(|registration| registration.payment_method)).unwrap_or(covered);

        let quote = full.map(|full| {
            let chosen = self.payer.as_deref();
            let kept = || candidates.iter().find(|payer| Some(payer.group_id.as_str()) == chosen).cloned();
            let picked = || {
                let group = pickable.iter().find(|group| Some(group.id.as_str()) == chosen)?;
                Some(Payer {
                    group_id: group.id.clone(),
                    price_cents: model.desk_price(id, group, full),
                    voucher_id: None,
                })
            };
            let payer = match method {
                PaymentMethod::Other => kept().or_else(picked).or_else(|| rules::quote(full, &candidates).payer),
                _ => None,
            };
            Quote { full_cents: full, payer }
        });
        let payer_of_quote = quote.as_ref().and_then(|quote| quote.payer.as_ref());
        let payer = payer_of_quote.and_then(|payer| model.payment_group(&payer.group_id));
        let vouchers_left = payer.filter(|group| group.uses_vouchers).map(|group| {
            let spent_now = payer_of_quote.is_some_and(|payer| payer.voucher_id.is_some());
            model.free_voucher_count(id, &group.id) - usize::from(spent_now)
        });

        let default_paid = quote.as_ref().map(|quote| quote.default_paid(method));
        let typed = self.paid.as_deref().map(parse_euros);
        let paid = match typed {
            Some(typed) => typed.ok().filter(|_| quote.is_some()),
            None => default_paid,
        };

        let mut problems = Vec::new();
        if model.selected_event().map(|event| event.id.as_str()) != Some(&self.event_id) {
            problems.push(Problem::NoEvent);
        }
        if self.is_new && id.is_empty() {
            problems.push(Problem::NoCode);
        } else if self.is_new && model.idx_of(id).is_some() {
            problems.push(Problem::CodeTaken);
        }
        if course.is_none() {
            problems.push(Problem::NoCourse);
        }
        if group.is_none() {
            problems.push(Problem::NoGroup);
        }
        if matches!(typed, Some(Err(_))) {
            problems.push(Problem::BadAmount);
        }

        DraftView {
            is_new: self.is_new,
            competitor: if self.is_new { None } else { model.idx_of(id).and_then(|idx| model.row(idx)) },
            existing,
            gender,
            birth,
            courses,
            course,
            course_locked: preferred.is_some(),
            preferred_course: preferred,
            waterproof_map: preference.is_some_and(|preference| preference.waterproof_map),
            groups,
            group,
            method,
            candidates,
            pickable,
            quote,
            payer,
            vouchers_left,
            default_paid,
            paid,
            paid_text: self.paid.as_deref(),
            problems,
        }
    }

    /// Save was tapped: the events to record, in dependency order, with the
    /// price exactly as the view shows it. Or what is missing.
    ///
    /// The "not today" warning is the screen's business, not checked here.
    pub fn commit(&self, model: &Model) -> Result<Vec<LocalEvent>, Vec<Problem>> {
        let view = self.view(model);
        if !view.problems.is_empty() {
            return Err(view.problems);
        }
        // A view without problems has all four.
        let (Some(course), Some(group), Some(quote), Some(paid_cents)) = (view.course, view.group, view.quote, view.paid)
        else {
            return Err(view.problems);
        };
        let id = self.competitor_id.trim().to_owned();
        let mut events = Vec::new();

        if self.is_new {
            events.push(LocalEvent::CompetitorAdded {
                competitor_id: id.clone(),
                birth_year: self.birth.map(Birth::year),
                gender: self.gender,
                reserved: model.is_reserved(&id),
            });
        } else {
            let (known_gender, known_birth) = model.effective(&id);
            let gender = self.gender.filter(|gender| Some(*gender) != known_gender);
            let birth = self.birth.filter(|birth| Some(*birth) != known_birth);
            if gender.is_some() || birth.is_some() {
                events.push(LocalEvent::CompetitorCorrected { competitor_id: id.clone(), gender, birth });
            }
        }

        // A plain group picked at the desk gains the competitor as a member. A
        // voucher group does not: an admin settles that payment in the portal.
        if let (Some(payer), Some(payer_group)) = (&quote.payer, view.payer)
            && !payer_group.uses_vouchers
            && !view.candidates.iter().any(|candidate| candidate.group_id == payer.group_id)
        {
            events.push(LocalEvent::GroupMemberAdded {
                payment_group_id: payer.group_id.clone(),
                competitor_id: id.clone(),
            });
        }

        let (paying_group_id, voucher_id) = quote.payer.map_or((None, None), |payer| (Some(payer.group_id), payer.voucher_id));
        events.push(LocalEvent::RegistrationSaved {
            event_id: self.event_id.clone(),
            competitor_id: id,
            course_id: match course {
                CourseChoice::Undecided => None,
                CourseChoice::Course(course_id) => Some(course_id),
            },
            competition_group_id: group.id.clone(),
            price_cents: quote.full_cents,
            paid_cents,
            payment_method: view.method,
            paying_group_id,
            voucher_id,
        });
        Ok(events)
    }
}
