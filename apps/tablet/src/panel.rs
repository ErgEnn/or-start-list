//! The registration screen (docs/rewrite/research/06-ux.md §3.1). It takes the
//! whole window and shows every field at once: who, course and group, then
//! how it is paid, the amount and Save, in a column at the right (landscape)
//! or below (portrait). Where large text makes a part scroll, it says so. It renders a
//! `DraftView` and calls the draft's setters; every rule lives in `or-core`.

use egui::scroll_area::{ScrollBarVisibility, ScrollSource};
use egui::text::{LayoutJob, TextFormat};
use egui::{
    Align, Align2, Color32, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use or_core::{Birth, CourseChoice, Date, Draft, DraftView, Gender, Model, PaymentMethod, Problem};

use crate::app::{date_text, hhmm};
use crate::icons::{self, Icon};
use crate::keyboard::{self, KeyAction, KeyLayout, KeyboardState};
use crate::layout::PANEL_FOOTER;
use crate::main_screen::{caption, color32, names};
use crate::strings;
use crate::theme::{self, GAP, PAD, RADIUS, SECTION_GAP, color, regular, semibold};
use crate::widgets::{self, ButtonKind, CourseOption, region};

/// The numeric field the pad types into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Amount,
    /// New competitor: an EOL code typed by hand.
    Code,
    /// New competitor: four digits.
    BirthYear,
    /// Correction: `PPKKAAAA`, or the year alone.
    BirthDate,
}

impl Field {
    fn max_length(self) -> usize {
        match self {
            Field::Amount | Field::BirthDate => 8,
            Field::Code => 7,
            Field::BirthYear => 4,
        }
    }
}

pub struct Panel {
    pub draft: Draft,
    /// The draft as it was opened: what [`Panel::dirty`] compares with.
    pristine: Draft,
    field: Option<Field>,
    /// What was typed into `field`.
    typed: String,
    /// The typed year or date does not exist.
    typed_invalid: bool,
    /// "Paranda andmeid" is open.
    fixing: bool,
    /// Save was tapped with something missing: say what.
    tried: bool,
    /// Scroll the active field, or the first problem, into view.
    reveal: bool,
    /// The save the store has not answered yet.
    pub saving: Option<u64>,
    /// The store could not record the save: its reason.
    pub failed: Option<String>,
    pad: KeyboardState,
    /// Hardware-keyboard input for the active field, handed over by the screen.
    pub(crate) keys: Vec<KeyAction>,
    /// Where the number pad was drawn last frame, if it is up.
    pub pad_rect: Option<Rect>,
    /// Where the form was drawn last frame: a toast goes there, clear of the
    /// amount and Save.
    pub(crate) form_rect: Rect,
    /// Not drawn yet: the body starts at its top, wherever the last panel was left.
    fresh: bool,
}

/// What the panel needs from the app for one frame.
pub(crate) struct Env<'a> {
    pub model: &'a Model,
    pub s: f32,
    pub landscape: bool,
    pub this_year: i16,
    /// The open event is not today's: its date, for the note above Save.
    pub wrong_date: Option<String>,
}

pub(crate) enum Action {
    Close,
    Save,
    Remove,
    /// The typed code belongs to someone: open that person instead.
    Open(String),
}

/// A tap, applied to the draft after the frame is drawn (the view borrows it).
enum Edit {
    Course(CourseChoice),
    Group(String),
    Method(PaymentMethod),
    Payer(Option<String>),
    Gender(Gender),
    Code(String),
    ResetPaid,
    Activate(Field),
    ToggleFixing,
}

impl Panel {
    pub fn new(draft: Draft, model: &Model) -> Panel {
        let view = draft.view(model);
        // Missing data is asked for right away.
        let fixing = !view.is_new && (view.gender.is_none() || view.birth.is_none());
        Panel {
            pristine: draft.clone(),
            draft,
            field: None,
            typed: String::new(),
            typed_invalid: false,
            fixing,
            tried: false,
            reveal: false,
            saving: None,
            failed: None,
            pad: KeyboardState::default(),
            keys: Vec::new(),
            pad_rect: None,
            form_rect: Rect::NOTHING,
            fresh: true,
        }
    }

    pub(crate) fn show_problems(&mut self) {
        self.tried = true;
        self.reveal = true;
    }

    /// Staff chose or typed something that closing the panel would lose.
    pub fn dirty(&self) -> bool {
        self.saving.is_some() || self.draft != self.pristine || !self.typed.is_empty()
    }

    /// A year alone is a whole birth value, but `2005` may also be the start
    /// of `20.05.…`: it is taken as the year when the field is left or Save is
    /// tapped with just those four digits in it.
    pub(crate) fn settle(&mut self, this_year: i16) {
        if self.field == Some(Field::BirthDate)
            && let Some(year) = typed_year(&self.typed, this_year)
        {
            self.entered(Birth::Year(year));
        }
    }

    /// Applies key presses to the active field and, through it, to the draft.
    fn type_keys(&mut self, keys: &[KeyAction], this_year: i16) {
        let Some(field) = self.field else { return };
        if keys.is_empty() {
            return;
        }
        for &key in keys {
            match key {
                KeyAction::Char(c) => {
                    let separator = field == Field::Amount && matches!(c, ',' | '.');
                    if (c.is_ascii_digit() || separator) && self.typed.len() < field.max_length() {
                        self.typed.push(c);
                    }
                }
                KeyAction::Backspace => {
                    self.typed.pop();
                }
                KeyAction::Clear => self.typed.clear(),
                KeyAction::Hide => {}
            }
        }
        self.typed_invalid = false;
        let complete = self.typed.len() == field.max_length();
        let number = |range: std::ops::Range<usize>| {
            self.typed
                .get(range)
                .and_then(|digits| digits.parse::<i16>().ok())
        };
        let plausible = |year: &i16| (1900..=this_year).contains(year);
        match field {
            Field::Amount => self
                .draft
                .set_paid_text((!self.typed.is_empty()).then_some(self.typed.as_str())),
            Field::Code => self.draft.set_code(&self.typed),
            Field::BirthYear if complete => match number(0..4).filter(plausible) {
                Some(year) => self.entered(Birth::Year(year)),
                None => self.typed_invalid = true,
            },
            // Four digits that cannot start a date (`1980`: no month 80) are a year.
            Field::BirthDate if self.typed.len() == 4 => {
                let starts_a_date = number(0..2)
                    .zip(number(2..4))
                    .is_some_and(|(day, month)| Date::new(2000, month as u8, day as u8).is_some());
                if !starts_a_date && let Some(year) = typed_year(&self.typed, this_year) {
                    self.entered(Birth::Year(year));
                }
            }
            Field::BirthDate if complete => {
                let date = number(4..8)
                    .filter(plausible)
                    .zip(number(2..4))
                    .zip(number(0..2))
                    .and_then(|((year, month), day)| Date::new(year, month as u8, day as u8));
                match date {
                    Some(date) => self.entered(Birth::Date(date)),
                    None => self.typed_invalid = true,
                }
            }
            Field::BirthYear | Field::BirthDate => {}
        }
    }

    /// The last digit of a birth value: record it and put the pad away.
    fn entered(&mut self, birth: Birth) {
        self.draft.set_birth(birth);
        self.field = None;
        self.typed.clear();
    }

    fn apply(&mut self, edit: Edit, new_without_birth: bool, this_year: i16) {
        // A changed price basis resets a typed amount (the draft drops it too).
        let leave_amount = |panel: &mut Panel| {
            if panel.field == Some(Field::Amount) {
                panel.field = None;
                panel.typed.clear();
            }
        };
        match edit {
            Edit::Course(course) => self.draft.set_course(course),
            Edit::Group(id) => {
                self.draft.set_group(&id);
                leave_amount(self);
            }
            Edit::Method(method) => {
                self.draft.set_method(method);
                leave_amount(self);
            }
            Edit::Payer(id) => {
                self.draft.pick_payer(id.as_deref());
                leave_amount(self);
            }
            Edit::Gender(gender) => {
                self.draft.set_gender(gender);
                // New competitor: the birth year comes next, its pad opens by itself.
                if new_without_birth {
                    self.activate(Field::BirthYear);
                }
            }
            Edit::Code(code) => {
                self.draft.set_code(&code);
                self.field = None;
                self.typed.clear();
            }
            Edit::ResetPaid => {
                self.draft.set_paid_text(None);
                self.field = None;
                self.typed.clear();
            }
            Edit::Activate(field) => {
                let again = self.field == Some(field);
                self.settle(this_year);
                if again {
                    // Tapping the active field again puts the pad away.
                    self.field = None;
                } else {
                    self.activate(field);
                }
            }
            Edit::ToggleFixing => {
                self.settle(this_year);
                self.fixing = !self.fixing;
                if !self.fixing && self.field == Some(Field::BirthDate) {
                    self.field = None;
                }
            }
        }
    }

    fn activate(&mut self, field: Field) {
        self.field = Some(field);
        self.typed.clear();
        self.typed_invalid = false;
        // The amount is pinned; the other fields may be scrolled out of sight.
        self.reveal = field != Field::Amount;
        if field == Field::Code {
            self.typed = self.draft.competitor_id().to_owned();
        }
    }
}

/// `2005` typed into the birth field: a year someone can have been born in.
fn typed_year(typed: &str, this_year: i16) -> Option<i16> {
    let year = typed.parse::<i16>().ok().filter(|_| typed.len() == 4)?;
    (1900..=this_year).contains(&year).then_some(year)
}

pub(crate) fn method_label(method: PaymentMethod) -> &'static str {
    match method {
        PaymentMethod::Cash => strings::PAYMENT_CASH,
        PaymentMethod::Transfer => strings::PAYMENT_TRANSFER,
        PaymentMethod::Debt => strings::PAYMENT_DEBT,
        PaymentMethod::Other => strings::PAYMENT_OTHER,
        PaymentMethod::Stebby => strings::PAYMENT_STEBBY,
    }
}

fn birth_text(birth: Birth) -> String {
    match birth {
        Birth::Year(year) => year.to_string(),
        Birth::Date(date) => date_text(date),
    }
}

/// `15031987` as typed so far: `15.03.19`. Up to four digits may still be a
/// year and are shown as typed.
fn dotted(digits: &str) -> String {
    if digits.len() <= 4 {
        return digits.to_owned();
    }
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at == 2 || at == 4 {
            out.push('.');
        }
        out.push(digit);
    }
    out
}

/// Text wrapped at the ui's width.
fn wrapped(ui: &mut Ui, mut job: LayoutJob, width: f32) {
    job.wrap.max_width = width;
    let galley = ui.painter().layout_job(job);
    let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
    ui.painter().galley(rect.min, galley, color::INK_900);
}

/// A field the number pad types into. Shows `text`, or `hint` while empty.
fn number_field(
    ui: &mut Ui,
    s: f32,
    label: &str,
    text: &str,
    hint: &str,
    active: bool,
    bad: bool,
) -> egui::Response {
    let size = vec2(ui.available_width().min(420.0), theme::control_height(s));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let outline = match (bad, active) {
        (true, _) => color::DANGER,
        (false, true) => color::ACCENT,
        (false, false) => color::LINE_STRONG,
    };
    let fill = if response.is_pointer_button_down_on() {
        theme::pressed(color::SURFACE)
    } else {
        color::SURFACE
    };
    let painter = ui.painter();
    let width = if bad || active { 2.0 } else { 1.0 };
    painter.rect(
        rect,
        RADIUS,
        fill,
        Stroke::new(width, outline),
        StrokeKind::Inside,
    );
    let font = theme::content_size(s);
    let at = pos2(rect.left() + PAD, rect.center().y);
    let shown = if text.is_empty() {
        painter.text(at, Align2::LEFT_CENTER, hint, regular(font), color::INK_500);
        at.x
    } else {
        painter
            .text(
                at,
                Align2::LEFT_CENTER,
                text,
                theme::mono(font),
                color::INK_900,
            )
            .right()
            + 3.0
    };
    if active {
        painter.vline(
            shown,
            rect.y_range().shrink(12.0),
            Stroke::new(2.0, color::ACCENT),
        );
    }
    response
}

/// `✎ Paranda andmeid`: text in the accent colour, as tall as a badge but with
/// a full-size tap target around it.
fn link(ui: &mut Ui, s: f32, icon: Icon, label: &str) -> bool {
    let size = theme::secondary_size(s);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), semibold(size), color::ACCENT);
    let (rect, _) = ui.allocate_exact_size(
        vec2(size + 6.0 + galley.size().x, size + 12.0),
        Sense::hover(),
    );
    let target = rect.expand2(vec2(GAP, (theme::TOUCH_MIN - rect.height()).max(0.0) / 2.0));
    let response = widgets::tap_target(ui, target, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let painter = ui.painter();
    if response.is_pointer_button_down_on() {
        painter.rect_filled(rect.expand(4.0), RADIUS, color::ACCENT_TINT);
    }
    icons::paint(
        painter,
        icon,
        pos2(rect.left() + size / 2.0, rect.center().y),
        size,
        color::ACCENT,
    );
    painter.galley(
        pos2(
            rect.left() + size + 6.0,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color::ACCENT,
    );
    response.clicked()
}

/// Draws the panel in `rect`. Returns what staff asked for.
pub(crate) fn show(ui: &mut Ui, rect: Rect, panel: &mut Panel, env: &Env<'_>) -> Option<Action> {
    let s = env.s;
    let f = theme::content_size(s);
    let small = theme::secondary_size(s);
    let saving = panel.saving.is_some();

    let painter = ui.painter().clone();
    painter.rect_filled(rect, 0, color::SURFACE);
    let (bar, rest) = rect.split_top_bottom_at_y(rect.top() + 56.0);
    let side_width = if env.landscape {
        (0.36 * rect.width()).clamp(400.0, 480.0).round()
    } else {
        rest.width()
    };

    // Pinned, bottom up: the buttons (with the wrong-date note), the amount
    // to pay, the "not saved" banner, the pad.
    let note_height = if env.wrong_date.is_some() { 28.0 } else { 0.0 };
    let price_height = amount_size(f) + small + 3.0 * GAP;
    // NOT SAVED, what to do, and the reason as the store gave it: wrapped, never cut off.
    let banner_text = panel.failed.as_deref().map(|reason| {
        let mut job = LayoutJob::default();
        job.wrap.max_width = side_width - 2.0 * PAD;
        let headline = format!("{} · {}\n", strings::NOT_SAVED, strings::FAILED_SAVE_RETRY);
        job.append(
            &headline,
            0.0,
            TextFormat::simple(semibold(theme::CAPTION_FONT), Color32::WHITE),
        );
        job.append(
            reason,
            0.0,
            TextFormat::simple(regular(theme::LABEL_FONT), Color32::WHITE),
        );
        painter.layout_job(job)
    });
    let banner_height = banner_text
        .as_ref()
        .map_or(0.0, |text| text.size().y + 2.0 * GAP);
    let pad_size = panel.field.map_or(Vec2::ZERO, |_| {
        keyboard::numpad_size(side_width - 2.0 * PAD)
    });
    // Next to the amount and Save, where staff look last before handing over the map.
    let waterproof_height = if panel.draft.view(env.model).waterproof_map {
        waterproof_height(f) + GAP
    } else {
        0.0
    };
    let pinned = PANEL_FOOTER
        + note_height
        + price_height
        + waterproof_height
        + banner_height
        + pad_size.y;
    // Landscape: the form at the left, the amount and Save in a column at the
    // right. Portrait: the form on top, the amount and Save across the bottom.
    let (top, side) = if env.landscape {
        rest.split_left_right_at_x(rest.right() - side_width)
    } else {
        rest.split_top_bottom_at_y((rest.bottom() - pinned).max(rest.top()))
    };
    panel.form_rect = top;
    painter.rect_filled(side, 0, color::SURFACE_ALT);
    if env.landscape {
        painter.vline(side.left() + 0.5, side.y_range(), theme::divider());
    } else {
        painter.hline(side.x_range(), side.top() + 0.5, theme::divider());
    }
    let mut slice = side.bottom();
    let mut take = |height: f32| {
        let bottom = slice;
        slice = (slice - height).max(side.top());
        Rect::from_min_max(pos2(side.left(), slice), pos2(side.right(), bottom))
    };
    let footer = take(PANEL_FOOTER + note_height);
    let price_row = take(price_height);
    let waterproof_row = take(waterproof_height);
    let banner = take(banner_height);
    let pad_row = take(pad_size.y);
    // Landscape: how it is paid, above the amount.
    let payment_rect = Rect::from_min_max(side.min, pos2(side.right(), slice));

    // Keys first, so this frame already shows what they did.
    let mut keys = std::mem::take(&mut panel.keys);
    panel.pad_rect = panel
        .field
        .map(|_| Rect::from_center_size(pad_row.center(), pad_size));
    if let Some(pad) = panel.pad_rect.filter(|_| !saving) {
        keys.extend(keyboard::keyboard(
            ui,
            pad,
            KeyLayout::Numpad,
            &mut panel.pad,
        ));
        panel.type_keys(&keys, env.this_year);
    }

    let Panel {
        draft,
        field,
        typed,
        typed_invalid,
        fixing,
        tried,
        reveal,
        fresh,
        ..
    } = &mut *panel;
    let view = draft.view(env.model);
    let field = *field;
    let has = |problem: Problem| view.problems.contains(&problem);
    let missing =
        |problem: Problem, message: &'static str| (*tried && has(problem)).then_some(message);
    let mut edits: Vec<Edit> = Vec::new();
    let mut action = None;
    let to_top = std::mem::take(fresh);
    if widgets::page_header(ui, bar, strings::REGISTRATION, true) {
        action = Some(Action::Close);
    }
    // Scrolls a rect of the body into view once, when asked to.
    let mut reveal_rect = |ui: &Ui, rect: Rect| {
        if std::mem::take(reveal) {
            ui.scroll_to_rect(rect.expand(PAD), Some(Align::Center));
        }
    };

    let margin = if env.landscape { SECTION_GAP } else { PAD };
    region(ui, "panel", top.shrink2(vec2(margin, 0.0)), |ui| {
        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
        ui.add_space(PAD);
        // Who: name, then the facts staff check against the person in front of them.
        let name_width = ui.available_width();
        let title_font = amount_size(f);
        let mut name = LayoutJob::default();
        match &view.competitor {
            Some(row) => {
                let (last_name, first_name) = names(row);
                name.append(
                    &last_name.to_uppercase(),
                    0.0,
                    TextFormat::simple(semibold(title_font), color::INK_900),
                );
                name.append(
                    &format!(" {first_name}"),
                    0.0,
                    TextFormat::simple(regular(title_font), color::INK_900),
                );
            }
            None => name.append(
                strings::ADD_NEW_COMPETITOR,
                0.0,
                TextFormat::simple(semibold(title_font), color::INK_900),
            ),
        }
        wrapped(ui, name, name_width);

        // `(text, is a number)`: numbers are set in the monospaced font.
        let mut facts: Vec<(String, bool)> = Vec::new();
        let mut fact = |label: &str, number: &str| {
            if !facts.is_empty() {
                facts.push((" · ".to_owned(), false));
            }
            facts.push((label.to_owned(), false));
            facts.push((number.to_owned(), true));
        };
        if !draft.competitor_id().trim().is_empty() {
            fact("EOL ", draft.competitor_id().trim());
        }
        if !view.is_new {
            match view.gender {
                Some(Gender::Male) => fact(strings::GENDER_SHORT_M, ""),
                Some(Gender::Female) => fact(strings::GENDER_SHORT_F, ""),
                None => {}
            }
            if let Some(birth) = view.birth {
                fact("", &birth_text(birth));
            }
        }
        if let Some(row) = &view.competitor {
            if !row.competitor.club.is_empty() {
                fact(&row.competitor.club, "");
            }
            for card in &row.competitor.si_cards {
                fact(&format!("{} ", strings::SI_READER), card);
            }
        }
        if !facts.is_empty() {
            let mut job = LayoutJob::default();
            for (text, number) in &facts {
                let font = if *number {
                    theme::mono(small)
                } else {
                    regular(small)
                };
                job.append(text, 0.0, TextFormat::simple(font, color::INK_700));
            }
            wrapped(ui, job, name_width);
        }

        // Rows as tall as a badge, not as a button: the link brings its own tap target.
        let button_height = std::mem::take(&mut ui.spacing_mut().interact_size.y);
        ui.horizontal_wrapped(|ui| {
            for group in view
                .candidates
                .iter()
                .filter_map(|payer| env.model.payment_group(&payer.group_id))
            {
                widgets::badge(
                    ui,
                    s,
                    Some(group.color.map_or(color::LINE_STRONG, color32)),
                    None,
                    &group.name,
                );
            }
            if let Some(registration) = view.existing {
                widgets::badge(
                    ui,
                    s,
                    None,
                    Some(Icon::Check),
                    &strings::registered_at(&hhmm(registration.changed_at_ms)),
                );
            }
            if !view.is_new && link(ui, s, Icon::Pencil, strings::FIX_DATA) {
                edits.push(Edit::ToggleFixing);
            }
        });
        ui.spacing_mut().interact_size.y = button_height;

        scrolling(ui, "body", to_top, |ui| {
            let body_top = ui.cursor().top();
            let viewport = ui.clip_rect().height();
            let mut grid_height = 0.0;
            ui.add_space(PAD);

            if view.is_new {
                // Who they are: a code, then gender and birth year.
                let code = draft.competitor_id();
                let free = env.model.free_codes();
                let code_problem = if has(Problem::CodeTaken) {
                    Some(strings::EOL_IN_USE)
                } else {
                    missing(Problem::NoCode, strings::EOL_NUMBER_REQUIRED)
                };
                let label = ui.cursor().min;
                widgets::section_label(ui, strings::RESERVED_CODE, code_problem);
                if code_problem.is_some() {
                    reveal_rect(ui, Rect::from_min_size(label, vec2(1.0, 40.0)));
                }
                if has(Problem::CodeTaken) {
                    let size = vec2(ui.available_width().min(280.0), theme::TOUCH_MIN);
                    if widgets::button(
                        ui,
                        size,
                        ButtonKind::Secondary,
                        None,
                        strings::OPEN_COMPETITOR,
                        theme::CHROME_SCALE,
                    )
                    .clicked()
                    {
                        action = Some(Action::Open(code.trim().to_owned()));
                    }
                }
                if free.is_empty() {
                    caption(ui, strings::NO_RESERVED_CODES, color::INK_700);
                } else {
                    // Two rows of codes and a sliver of the third, so it shows that it scrolls.
                    let chip_row = theme::control_height(s) - GAP + GAP;
                    ScrollArea::vertical()
                        .id_salt("codes")
                        .max_height(2.4 * chip_row)
                        .scroll_source(ScrollSource::ALL)
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for reserved in &free {
                                    if widgets::chip(ui, s, None, reserved, code == *reserved)
                                        .clicked()
                                    {
                                        edits.push(Edit::Code((*reserved).to_owned()));
                                    }
                                }
                            });
                        });
                }
                let manual = if free.contains(&code) { "" } else { code };
                let response = number_field(
                    ui,
                    s,
                    strings::MANUAL_EOL,
                    manual,
                    strings::MANUAL_EOL,
                    field == Some(Field::Code),
                    has(Problem::CodeTaken),
                );
                if field == Some(Field::Code) {
                    reveal_rect(ui, response.rect);
                }
                if response.clicked() {
                    edits.push(Edit::Activate(Field::Code));
                }

                ui.add_space(SECTION_GAP - GAP);
                // Landscape has the width for gender and birth year side by
                // side, which keeps the course and the group on the screen.
                let (layout, width) = if env.landscape {
                    let half = (ui.available_width() - PAD) / 2.0;
                    (egui::Layout::left_to_right(Align::Min), half)
                } else {
                    (egui::Layout::top_down(Align::Min), ui.available_width())
                };
                let size = vec2(ui.available_width(), 0.0);
                ui.allocate_ui_with_layout(size, layout, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        widgets::section_label(ui, strings::GENDER, None);
                        gender_buttons(ui, s, view.gender, &mut edits);
                    });
                    if env.landscape {
                        ui.add_space(PAD - GAP);
                    } else {
                        ui.add_space(SECTION_GAP - GAP);
                    }
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        let bad = field == Some(Field::BirthYear) && *typed_invalid;
                        widgets::section_label(
                            ui,
                            strings::BIRTH_YEAR,
                            bad.then_some(strings::BIRTH_YEAR_INVALID),
                        );
                        let year = view
                            .birth
                            .map(|birth| birth.year().to_string())
                            .unwrap_or_default();
                        let active = field == Some(Field::BirthYear);
                        let shown = if active {
                            typed.as_str()
                        } else {
                            year.as_str()
                        };
                        let response =
                            number_field(ui, s, strings::BIRTH_YEAR, shown, "AAAA", active, bad);
                        if active {
                            reveal_rect(ui, response.rect);
                        }
                        if response.clicked() {
                            edits.push(Edit::Activate(Field::BirthYear));
                        }
                    });
                });
                ui.add_space(SECTION_GAP - GAP);
            } else if *fixing {
                // Corrections: gender and birth date, even when values exist.
                let data_missing = view.gender.is_none() || view.birth.is_none();
                let known = view.competitor.as_ref().map(|row| (row.gender, row.birth));
                let corrected = known.is_some_and(|known| known != (view.gender, view.birth));
                let fill = if data_missing {
                    theme::tint(color::WARN, 0.3)
                } else {
                    color::SURFACE_ALT
                };
                egui::Frame::new()
                    .fill(fill)
                    .corner_radius(RADIUS)
                    .inner_margin(GAP)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if data_missing {
                            caption(ui, strings::DATA_MISSING, color::WARN_INK);
                        }
                        widgets::section_label(ui, strings::GENDER, None);
                        gender_buttons(ui, s, view.gender, &mut edits);
                        let bad = field == Some(Field::BirthDate) && *typed_invalid;
                        widgets::section_label(
                            ui,
                            strings::DOB,
                            bad.then_some(strings::DOB_INVALID),
                        );
                        let active = field == Some(Field::BirthDate);
                        let shown = if active {
                            dotted(typed)
                        } else {
                            view.birth.map(birth_text).unwrap_or_default()
                        };
                        let response = number_field(
                            ui,
                            s,
                            strings::DOB,
                            &shown,
                            strings::DOB_FORMAT_HINT,
                            active,
                            bad,
                        );
                        if active {
                            reveal_rect(ui, response.rect);
                        }
                        if response.clicked() {
                            edits.push(Edit::Activate(Field::BirthDate));
                        }
                        if corrected {
                            let note = format!(
                                "{} · {}",
                                strings::CORRECTED_TAG,
                                strings::CORRECTION_NOTE
                            );
                            caption(ui, &note, color::INK_700);
                        }
                    });
                ui.add_space(SECTION_GAP - GAP);
            }

            let label = ui.cursor().min;
            let no_course = missing(Problem::NoCourse, strings::COURSE_REQUIRED);
            widgets::section_label(ui, strings::COURSE, no_course);
            if no_course.is_some() {
                reveal_rect(ui, Rect::from_min_size(label, vec2(1.0, 40.0)));
            }
            if view.courses.is_empty() {
                caption(ui, strings::NO_COURSES, color::INK_700);
            }
            let chosen = match &view.course {
                Some(CourseChoice::Course(id)) => {
                    view.courses.iter().position(|course| course.id == *id)
                }
                Some(CourseChoice::Undecided) => Some(view.courses.len()),
                None => None,
            };
            let lengths: Vec<Option<String>> = view
                .courses
                .iter()
                .map(|course| course.length_m.map(strings::km))
                .collect();
            let preferred = view.preferred_course.map(|course| course.id.as_str());
            let mut options: Vec<CourseOption<'_>> =
                (view.courses.iter().zip(&lengths).enumerate())
                    .map(|(at, (course, length))| CourseOption {
                        name: &course.name,
                        length: length.as_deref(),
                        preferred: preferred == Some(course.id.as_str()),
                        // M2: a map preference fixes the course; the others cannot be chosen.
                        locked: view.course_locked && chosen != Some(at),
                    })
                    .collect();
            options.push(CourseOption {
                name: strings::COURSE_UNDECIDED,
                length: None,
                preferred: false,
                locked: view.course_locked && chosen != Some(view.courses.len()),
            });
            let mut selected = chosen;
            // Portrait has the height for rows of fewer, bigger buttons.
            // Four across while they fit: the usual six courses and "?" are 4 + 3
            // large buttons. More courses than fit that way take more columns.
            let min_cell = (ui.available_width() - 3.0 * GAP) / 4.0;
            // The grid gets what the rest of the form left of the screen last
            // frame, so that with many courses the buttons shrink before anything scrolls.
            let budget_id = ui.scope_id().with("course-budget");
            let rest: Option<f32> = ui.data(|data| data.get_temp(budget_id));
            // (`rest` counts the spacing under the grid.)
            let budget = rest.map_or(0.5 * viewport, |rest| viewport - rest) - GAP;
            let grid_top = ui.cursor().top();
            let changed = widgets::course_grid(ui, s, min_cell, budget, &options, &mut selected);
            grid_height += ui.cursor().top() - grid_top;
            if changed && let Some(at) = selected {
                let course = view
                    .courses
                    .get(at)
                    .map_or(CourseChoice::Undecided, |course| {
                        CourseChoice::Course(course.id.clone())
                    });
                edits.push(Edit::Course(course));
            }
            if view.course_locked {
                caption(ui, strings::COURSE_LOCKED, color::INK_700);
            }

            ui.add_space(SECTION_GAP - GAP);
            let label = ui.cursor().min;
            let no_group = missing(Problem::NoGroup, strings::COMPETITION_GROUP_REQUIRED);
            widgets::section_label(ui, strings::COMPETITION_GROUP, no_group);
            if no_group.is_some() {
                reveal_rect(ui, Rect::from_min_size(label, vec2(1.0, 40.0)));
            }
            if view.groups.is_empty() {
                caption(ui, strings::NO_GROUPS, color::INK_700);
            }
            ui.horizontal_wrapped(|ui| {
                for group in &view.groups {
                    let selected = view.group.is_some_and(|chosen| chosen.id == group.id);
                    if widgets::chip(ui, s, None, &group.name, selected).clicked() && !selected {
                        edits.push(Edit::Group(group.id.clone()));
                    }
                }
            });

            if !env.landscape {
                ui.add_space(SECTION_GAP - GAP);
                payment(ui, s, &view, env.model, &mut edits);
            }

            if view.existing.is_some() {
                ui.add_space(SECTION_GAP - GAP);
                let size = vec2(ui.available_width().min(15.0 * f), theme::control_height(s));
                if widgets::button(
                    ui,
                    size,
                    ButtonKind::Danger,
                    Some(Icon::Trash),
                    strings::REMOVE_REGISTRATION,
                    s.min(1.75),
                )
                .clicked()
                {
                    action = Some(Action::Remove);
                }
            }
            ui.add_space(PAD);
            let now = ui.cursor().top() - body_top - grid_height;
            if rest.is_none_or(|rest| (rest - now).abs() > 0.5) {
                ui.data_mut(|data| data.insert_temp(budget_id, now));
                ui.ctx().request_repaint();
            }
        });
    });

    if env.landscape {
        region(ui, "payment", payment_rect.shrink2(vec2(PAD, 0.0)), |ui| {
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            scrolling(ui, "payment", to_top, |ui| {
                ui.add_space(PAD);
                payment(ui, s, &view, env.model, &mut edits);
                ui.add_space(PAD);
            });
        });
    }

    if let Some(text) = banner_text {
        // Red and in the way, until the next try.
        let painter = ui.painter_at(banner);
        painter.rect_filled(banner, 0, color::DANGER);
        painter.galley(banner.min + vec2(PAD, GAP), text, Color32::WHITE);
    }

    if view.waterproof_map {
        let rect = waterproof_row.shrink2(vec2(PAD, 0.0)).with_max_y(waterproof_row.bottom() - GAP);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| waterproof_block(ui, s));
    }
    price(ui, price_row, s, &view, field, typed, &mut edits);

    region(ui, "panel-footer", footer, |ui| {
        if let Some(date) = &env.wrong_date {
            let at = pos2(footer.right() - PAD, footer.top() + 6.0 + note_height / 2.0);
            let note = strings::wrong_date_save_note(date);
            ui.painter().text(
                at,
                Align2::RIGHT_CENTER,
                note,
                semibold(theme::CAPTION_FONT),
                color::WARN_INK,
            );
        }
        let buttons = Rect::from_min_max(
            pos2(footer.left() + PAD, footer.bottom() - PANEL_FOOTER + GAP),
            footer.max - vec2(PAD, GAP),
        );
        region(ui, "buttons", buttons, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                let save_width = ((buttons.width() - GAP) * 0.62).round();
                let size = vec2(buttons.width() - GAP - save_width, theme::SAVE_HEIGHT);
                let cancel = widgets::button(
                    ui,
                    size,
                    ButtonKind::Secondary,
                    None,
                    strings::CANCEL,
                    s.min(1.75),
                );
                if cancel.clicked() && !saving {
                    action = Some(Action::Close);
                }
                let kind = if env.wrong_date.is_some() {
                    ButtonKind::Warn
                } else {
                    ButtonKind::Primary
                };
                let label = match view.paid {
                    _ if saving => strings::SAVING.to_owned(),
                    Some(cents) => strings::save_with_amount(&strings::eur(cents)),
                    None => strings::SAVE.to_owned(),
                };
                let size = vec2(save_width, theme::SAVE_HEIGHT);
                if saving {
                    ui.multiply_opacity(0.5);
                }
                if widgets::button(ui, size, kind, None, &label, s.min(1.75)).clicked() && !saving {
                    action = Some(Action::Save);
                }
            });
        });
    });

    let new_without_birth = view.is_new && view.birth.is_none();
    if saving {
        // Nothing changes under a save that is on its way to the disk.
        edits.clear();
        action = None;
    }
    if !edits.is_empty() {
        ui.ctx().request_repaint();
    }
    for edit in edits {
        panel.apply(edit, new_without_birth, env.this_year);
    }
    action
}

fn gender_buttons(ui: &mut Ui, s: f32, gender: Option<Gender>, edits: &mut Vec<Edit>) {
    let mut selected = gender.map(|gender| {
        Gender::ALL
            .iter()
            .position(|known| *known == gender)
            .unwrap_or(0)
    });
    if widgets::segmented(ui, s, &[strings::MALE, strings::FEMALE], &mut selected)
        && let Some(at) = selected
    {
        edits.push(Edit::Gender(Gender::ALL[at]));
    }
}

/// A part of the form that scrolls when it has to (large text, a new
/// competitor's extra fields). Then it shows: the bar is always drawn, and
/// while fields are hidden below, a button on the bottom edge says so and
/// scrolls to them.
fn scrolling(ui: &mut Ui, salt: &str, to_top: bool, add_contents: impl FnOnce(&mut Ui)) {
    let scroll = &mut ui.spacing_mut().scroll;
    scroll.floating = false;
    scroll.bar_width = 8.0;
    // The bar's handle: grey, not as heavy as the selected buttons beside it.
    let widgets = &mut ui.visuals_mut().widgets;
    for state in [
        &mut widgets.inactive,
        &mut widgets.hovered,
        &mut widgets.active,
    ] {
        state.fg_stroke.color = color::INK_500;
    }
    let mut area = ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink(false)
        .scroll_bar_visibility(ScrollBarVisibility::VisibleWhenNeeded)
        .scroll_source(ScrollSource::ALL);
    // Where the button under the fields asked to scroll to, last frame.
    let jump = ui.scope_id().with((salt, "jump"));
    let target = ui.data_mut(|data| data.remove_temp::<f32>(jump));
    if let Some(offset) = if to_top { Some(0.0) } else { target } {
        area = area.vertical_scroll_offset(offset);
    }
    let out = area.show(ui, add_contents);
    let view = out.inner_rect;
    let offset = out.state.clamped_offset().y;
    let hidden = out.content_size.y - offset - view.height();
    if hidden <= GAP {
        return;
    }
    let label = widgets::text(
        ui,
        strings::MORE_BELOW,
        semibold(theme::CAPTION_FONT),
        Color32::WHITE,
    );
    let size = vec2(label.size().x + 20.0 + 3.0 * PAD, 40.0);
    let pill = Rect::from_center_size(
        pos2(view.center().x, view.bottom() - GAP - size.y / 2.0),
        size,
    );
    let target = pill.expand2(vec2(0.0, (theme::TOUCH_MIN - size.y) / 2.0));
    let response = widgets::tap_target(ui, target, Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, strings::MORE_BELOW));
    let fill = if response.is_pointer_button_down_on() {
        color::PRIMARY_PRESSED
    } else {
        color::PRIMARY
    };
    let painter = ui.painter();
    painter.rect_filled(pill, 20, fill);
    icons::paint(
        painter,
        Icon::ChevronDown,
        pos2(pill.left() + PAD + 10.0, pill.center().y),
        20.0,
        Color32::WHITE,
    );
    widgets::paint_left(
        painter,
        pos2(pill.left() + PAD + 20.0 + GAP, pill.center().y),
        label,
    );
    if response.clicked() {
        let next = offset + (0.8 * view.height()).min(hidden);
        ui.data_mut(|data| data.insert_temp(jump, next));
        ui.ctx().request_repaint();
    }
}

/// How it is paid: the method, and the payment group that pays. Every group
/// is offered for everyone: a membership may be newer than what the portal sent.
fn payment(ui: &mut Ui, s: f32, view: &DraftView<'_>, model: &Model, edits: &mut Vec<Edit>) {
    widgets::section_label(ui, strings::PAYMENT_METHOD, None);
    let labels: Vec<&str> = PaymentMethod::ALL
        .iter()
        .map(|method| method_label(*method))
        .collect();
    let mut method = PaymentMethod::ALL
        .iter()
        .position(|method| *method == view.method);
    if widgets::segmented(ui, s, &labels, &mut method)
        && let Some(at) = method
    {
        edits.push(Edit::Method(PaymentMethod::ALL[at]));
    }

    let groups: Vec<&or_core::PaymentGroup> = model
        .payment_groups()
        .filter(|group| !group.auto_from_registrations)
        .collect();
    if groups.is_empty() {
        return;
    }
    ui.add_space(SECTION_GAP - 2.0 * GAP);
    widgets::section_label(ui, strings::PAYMENT_GROUP, None);
    let payer = view.payer.map(|group| group.id.as_str());
    ui.horizontal_wrapped(|ui| {
        if widgets::chip(ui, s, None, strings::NO_PAYMENT_GROUP, payer.is_none()).clicked()
            && payer.is_some()
        {
            // A group pays only with "Muu": without one it is cash again.
            edits.push(Edit::Method(PaymentMethod::Cash));
            edits.push(Edit::Payer(None));
        }
        for group in groups {
            let swatch = Some(group.color.map_or(color::LINE_STRONG, color32));
            let selected = payer == Some(group.id.as_str());
            if widgets::chip(ui, s, swatch, &group.name, selected).clicked() && !selected {
                edits.push(Edit::Payer(Some(group.id.clone())));
            }
        }
    });
    // Picked by hand: said, because saving makes it a membership.
    if view.payer.is_some_and(|payer| {
        !payer.uses_vouchers && view.pickable.iter().any(|group| group.id == payer.id)
    }) {
        caption(ui, strings::ADD_TO_GROUP_HINT, color::INK_700);
    }
}

fn waterproof_height(f: f32) -> f32 {
    (2.4 * f).max(56.0)
}

/// The map preference says "waterproof": a block nobody at the desk can miss.
fn waterproof_block(ui: &mut Ui, s: f32) {
    let f = theme::content_size(s);
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), waterproof_height(f)),
        Sense::hover(),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, true, strings::WATERPROOF_MAP)
    });
    let painter = ui.painter();
    painter.rect_filled(rect, RADIUS, color::WATERPROOF);
    let label = widgets::fitted(
        ui,
        &strings::WATERPROOF_MAP.to_uppercase(),
        semibold(1.25 * f),
        Color32::WHITE,
        rect.width() - 3.0 * PAD - 1.4 * f,
    );
    let icon = 1.4 * f;
    let left = rect.center().x - (icon + GAP + label.size().x) / 2.0;
    icons::paint(
        painter,
        Icon::Drop,
        pos2(left + icon / 2.0, rect.center().y),
        icon,
        Color32::WHITE,
    );
    widgets::paint_left(painter, pos2(left + icon + GAP, rect.center().y), label);
}

/// Size of the amount to pay: the biggest number on the screen.
fn amount_size(f: f32) -> f32 {
    (1.75 * f).min(56.0)
}

/// The pinned amount: `Tasuda` and the full price (or "restore" after a typed
/// amount) at the left, the amount to pay, large, at the right. Tapping the
/// amount opens the pad.
fn price(
    ui: &mut Ui,
    row: Rect,
    s: f32,
    view: &DraftView<'_>,
    field: Option<Field>,
    typed: &str,
    edits: &mut Vec<Edit>,
) {
    let rect = row.shrink2(vec2(PAD, GAP));
    let f = theme::content_size(s);
    let small = theme::secondary_size(s);
    let y = rect.center().y;
    let editing = field == Some(Field::Amount);
    let bad = view.problems.contains(&Problem::BadAmount);

    // Right: `2,00 € ✎` in a box, as a field that can be typed into.
    let amount = match (editing, view.paid_text, view.paid) {
        (true, _, _) if !typed.is_empty() => typed.to_owned(),
        (_, Some(text), None) => text.to_owned(),
        (_, _, Some(cents)) => strings::eur(cents).trim_end_matches(" €").to_owned(),
        _ => "–".to_owned(),
    };
    let ink = match (bad, editing && typed.is_empty()) {
        (true, _) => color::DANGER,
        (false, true) => color::INK_500,
        (false, false) => color::INK_900,
    };
    let label = format!("{} {amount} €", strings::TO_PAY);
    let galley =
        (ui.painter()).layout_no_wrap(format!("{amount} €"), semibold(amount_size(f)), ink);
    let pencil = f * 0.9;
    let box_rect = Rect::from_min_max(
        pos2(
            rect.right() - galley.size().x - pencil - 5.0 * GAP,
            rect.top(),
        ),
        rect.max,
    );
    let response = region(ui, "amount", box_rect, |ui| {
        widgets::tap_target(ui, box_rect, Sense::click())
    });
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    if view.quote.is_some() && response.clicked() {
        edits.push(Edit::Activate(Field::Amount));
    }
    let painter = ui.painter().clone();
    let outline = match (bad, editing) {
        (true, _) => Stroke::new(2.0, color::DANGER),
        (false, true) => Stroke::new(2.0, color::ACCENT),
        (false, false) => theme::outline(),
    };
    let fill = if response.is_pointer_button_down_on() {
        theme::pressed(color::SURFACE)
    } else {
        color::SURFACE
    };
    painter.rect(box_rect, RADIUS, fill, outline, StrokeKind::Inside);
    painter.galley(
        pos2(box_rect.left() + 2.0 * GAP, y - galley.size().y / 2.0),
        galley,
        ink,
    );
    icons::paint(
        &painter,
        Icon::Pencil,
        pos2(box_rect.right() - 2.0 * GAP - pencil / 2.0, y),
        pencil,
        color::INK_700,
    );

    // Left: `Tasuda` over the full price, struck through when less is
    // collected. After a typed amount: the way back to the default.
    let left = Rect::from_min_max(rect.min, pos2(box_rect.left() - PAD, rect.bottom()));
    if let (Some(_), Some(default)) = (view.paid_text, view.default_paid) {
        let label = strings::reset_amount(&strings::eur(default));
        let size = vec2(left.width().min(240.0), left.height().min(64.0));
        let button = Rect::from_min_size(pos2(left.left(), y - size.y / 2.0), size);
        let reset = region(ui, "reset", button, |ui| {
            widgets::button(
                ui,
                size,
                ButtonKind::Secondary,
                Some(Icon::Undo),
                &label,
                (s * 0.8).max(1.0),
            )
            .clicked()
        });
        if reset {
            edits.push(Edit::ResetPaid);
        }
    } else {
        let lower = (view.quote.as_ref())
            .is_some_and(|quote| view.paid.is_some_and(|paid| paid < quote.full_cents));
        let format = TextFormat {
            strikethrough: if lower {
                Stroke::new(1.5, color::INK_700)
            } else {
                Stroke::NONE
            },
            ..TextFormat::simple(regular(small), color::INK_700)
        };
        // Large text: the number alone, or nothing, rather than a cut-off label.
        let full = view.quote.as_ref().and_then(|quote| {
            let amount = strings::eur(quote.full_cents);
            [format!("{} {amount}", strings::FULL_PRICE), amount]
                .into_iter()
                .map(|text| painter.layout_job(LayoutJob::single_section(text, format.clone())))
                .find(|galley| galley.size().x <= left.width())
        });
        let title = widgets::fitted(
            ui,
            strings::TO_PAY,
            semibold(f),
            color::INK_900,
            left.width(),
        );
        let shift = full
            .as_ref()
            .map_or(0.0, |full| (full.size().y + 2.0) / 2.0);
        let title_height = title.size().y;
        widgets::paint_left(&painter, pos2(left.left(), y - shift), title);
        if let Some(full) = full {
            painter.galley(
                pos2(left.left(), y - shift + title_height / 2.0 + 2.0),
                full,
                color::INK_700,
            );
        }
    }
    if bad {
        painter.text(
            pos2(box_rect.right(), row.top()),
            Align2::RIGHT_BOTTOM,
            strings::AMOUNT_INVALID,
            semibold(theme::LABEL_FONT),
            color::DANGER,
        );
    }
}
