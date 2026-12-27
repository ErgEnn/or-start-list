//! Pairing with the portal (docs/rewrite/research/06-ux.md §7): by itself on
//! the first run, when there is nothing to register for yet, and again from
//! settings ("Seo uuesti"). Pairing only replaces the address and the token:
//! what the tablet holds stays, and is uploaded to whatever portal it is paired with.

use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Key, Layout, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use or_store::{KeyboardMode, Lane};
use or_sync::{Blocker, Link, Paired};

use crate::app::{App, Screen};
use crate::keyboard::{self, KeyAction, KeyLayout};
use crate::layout;
use crate::main_screen::caption;
use crate::strings;
use crate::theme::{
    self, CHROME_FONT, CHROME_SCALE, GAP, PAD, RADIUS, RADIUS_BADGE, SECTION_GAP, color, regular,
    semibold,
};
use crate::widgets::{self, ButtonKind};

/// Longer than any code the portal gives (`K7QM-2XPD`): a stop for a leaning finger.
const CODE_LENGTH: usize = 12;

#[derive(Debug, Default)]
pub struct Setup {
    pub url: String,
    pub code: String,
    /// The keyboard types into the code, not the address.
    code_active: bool,
    pub step: Step,
    /// Where leaving goes: the main screen on the first run, else settings.
    back: Option<Screen>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub enum Step {
    /// The two fields, with what went wrong at the last try.
    Form(Option<String>),
    /// The sync thread is asking the portal.
    Connecting,
    /// Paired under this device name; the first download is on its way.
    Downloading(String),
    #[default]
    Closed,
}

/// A field the in-app keyboard types into. `prefix` is shown before the text
/// in grey. A text longer than the field keeps its end, where typing happens,
/// in view. Returns true when tapped.
fn field(ui: &mut Ui, label: &str, prefix: &str, text: &str, active: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let outline = if active {
        color::ACCENT
    } else {
        color::LINE_STRONG
    };
    ui.painter().rect(
        rect,
        RADIUS,
        color::SURFACE,
        Stroke::new(if active { 2.0 } else { 1.0 }, outline),
        StrokeKind::Inside,
    );
    let size = CHROME_FONT + 2.0;
    let mut job = LayoutJob::default();
    job.append(
        prefix,
        0.0,
        TextFormat::simple(regular(size), color::INK_500),
    );
    job.append(
        text,
        0.0,
        TextFormat::simple(semibold(size), color::INK_900),
    );
    let inner = rect.shrink2(vec2(PAD, 0.0));
    let painter = ui.painter_at(inner);
    let galley = painter.layout_job(job);
    let end = (inner.left() + galley.size().x).min(inner.right() - 6.0);
    painter.galley(
        pos2(
            end - galley.size().x,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        color::INK_900,
    );
    if active {
        painter.vline(
            end + 3.0,
            rect.y_range().shrink(14.0),
            Stroke::new(2.0, color::ACCENT),
        );
    }
    response.clicked()
}

/// A message in a tinted box across the column.
fn message(ui: &mut Ui, ink: egui::Color32, text: &str) {
    egui::Frame::new()
        .fill(theme::tint(ink, 0.1))
        .corner_radius(RADIUS)
        .inner_margin(PAD)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new(text)
                    .font(semibold(CHROME_FONT))
                    .color(ink),
            );
        });
}

impl App {
    /// Opens the pairing screen. `back` is where leaving it goes.
    pub(crate) fn open_setup(&mut self, back: Screen) {
        self.setup = Setup {
            url: self.settings.portal_url.clone(),
            code: String::new(),
            // Pairing again: the address is known, the code is what is asked.
            code_active: !self.settings.portal_url.is_empty(),
            step: Step::Form(None),
            back: Some(back),
        };
        self.screen = Screen::Setup;
        self.keyboard_open = true;
    }

    fn leave_setup(&mut self) {
        self.screen = self.setup.back.unwrap_or(Screen::Main);
        self.setup.step = Step::Closed;
        self.keyboard_open = false;
    }

    /// The sync thread's answer to `pair`.
    pub(crate) fn on_paired(&mut self, result: Result<Paired, String>) {
        if self.setup.step != Step::Connecting {
            return;
        }
        self.setup.step = match result {
            Ok(paired) => {
                // A code works once, and what was known about sync was about the old pairing.
                self.setup.code.clear();
                self.sync_status = None;
                Step::Downloading(paired.device_name)
            }
            Err(reason) => Step::Form(Some(format!(
                "{} {}",
                strings::CONNECT_FAILED,
                strings::sync_reason(&reason)
            ))),
        };
    }

    fn connect(&mut self) {
        let setup = &mut self.setup;
        if setup.url.is_empty() || setup.code.is_empty() {
            setup.step = Step::Form(Some(strings::SETUP_INCOMPLETE.to_owned()));
            return;
        }
        setup.step = Step::Connecting;
        if let Some(sync) = &self.sync {
            sync.pair(setup.url.clone(), setup.code.clone());
        }
    }

    fn setup_key(&mut self, key: KeyAction) {
        let setup = &mut self.setup;
        match key {
            KeyAction::Hide => self.keyboard_open = false,
            KeyAction::Char(c) if c.is_whitespace() => {}
            KeyAction::Char(c) if setup.code_active => {
                let fits = setup.code.chars().count() < CODE_LENGTH;
                if fits && (c.is_alphanumeric() || c == '-') {
                    setup.code.extend(c.to_uppercase());
                }
            }
            // The keys print capitals; an address is written in lower case.
            KeyAction::Char(c) => setup.url.extend(c.to_lowercase()),
            edit if setup.code_active => edit.apply(&mut setup.code),
            edit => edit.apply(&mut setup.url),
        }
    }

    pub(crate) fn setup_screen(&mut self, ui: &mut Ui) {
        let screen = ui.max_rect();
        let (header, mut body) = screen.split_top_bottom_at_y(screen.top() + 56.0);
        // The first run has nowhere to go back to: it offers to go on without the portal instead.
        let repairing = self.setup.back == Some(Screen::Settings);
        if widgets::page_header(ui, header, strings::SETUP_TITLE, repairing) {
            return self.leave_setup();
        }
        if let Step::Downloading(device) = &self.setup.step {
            let device = device.clone();
            return self.first_download(ui, body, &device);
        }

        let connecting = self.setup.step == Step::Connecting;
        let mut keys = keyboard::hardware_keys(ui);
        if self.keyboard_open && self.settings.keyboard == KeyboardMode::App {
            let keyboard = layout::setup_keyboard(screen);
            body.max.y = keyboard.top();
            keys.extend(keyboard::keyboard(
                ui,
                keyboard,
                KeyLayout::Setup,
                &mut self.keys,
            ));
        }
        let (enter, tab) =
            ui.input(|input| (input.key_pressed(Key::Enter), input.key_pressed(Key::Tab)));
        if !connecting {
            keys.into_iter().for_each(|key| self.setup_key(key));
            self.setup.code_active ^= tab;
        }

        let (mut tapped, mut connect, mut leave) = (None, enter, false);
        let setup = &self.setup;
        // Landscape leaves little height above the keyboard: the two fields
        // share a line, so the buttons under them stay in sight.
        let wide = body.width() >= 900.0;
        let column = if wide { 884.0 } else { 560.0 };
        widgets::page(ui, "setup", body, column, false, |ui| {
            let intro = if repairing {
                strings::SETUP_REPAIR_INTRO
            } else {
                strings::SETUP_INTRO
            };
            ui.label(egui::RichText::new(intro).font(regular(CHROME_FONT)));
            ui.add_space(GAP);

            let mut entry = |ui: &mut Ui, code: bool| {
                // The sync thread adds `https://` to an address typed without it.
                let typed_scheme = ["http://", "https://"]
                    .iter()
                    .any(|scheme| setup.url.starts_with(scheme));
                let (label, prefix, text) = match (code, typed_scheme) {
                    (true, _) => (strings::PAIRING_CODE, "", &setup.code),
                    (false, true) => (strings::PORTAL_ADDRESS, "", &setup.url),
                    (false, false) => (strings::PORTAL_ADDRESS, "https://", &setup.url),
                };
                widgets::section_label(ui, label, None);
                let active = setup.code_active == code && !connecting;
                if field(ui, label, prefix, text, active) {
                    tapped = Some(code);
                }
                if !code && setup.url.starts_with("http://") {
                    caption(ui, strings::NOT_ENCRYPTED, color::OFFLINE);
                }
            };
            if wide {
                ui.horizontal_top(|ui| {
                    let width = ui.available_width() - GAP;
                    for (code, share) in [(false, 0.62), (true, 0.38)] {
                        ui.allocate_ui_with_layout(
                            vec2((width * share).floor(), 0.0),
                            Layout::top_down(Align::Min),
                            |ui| entry(ui, code),
                        );
                    }
                });
            } else {
                entry(ui, false);
                ui.add_space(GAP);
                entry(ui, true);
            }
            if let Step::Form(Some(error)) = &setup.step {
                message(ui, color::DANGER, error);
            }
            ui.add_space(GAP);

            ui.horizontal(|ui| {
                let mut size = vec2(ui.available_width(), theme::SAVE_HEIGHT);
                if !repairing {
                    size.x = ((size.x - GAP) / 2.0).floor();
                    leave = widgets::button(
                        ui,
                        size,
                        ButtonKind::Secondary,
                        None,
                        strings::CONTINUE_OFFLINE,
                        CHROME_SCALE,
                    )
                    .clicked();
                }
                let label = if connecting {
                    ui.multiply_opacity(0.5);
                    strings::CONNECTING
                } else {
                    strings::CONNECT
                };
                connect |=
                    widgets::button(ui, size, ButtonKind::Primary, None, label, CHROME_SCALE)
                        .clicked();
            });
        });

        if leave {
            return self.leave_setup();
        }
        if connecting {
            return;
        }
        if let Some(code) = tapped {
            self.setup.code_active = code;
            self.keyboard_open = true;
        }
        if connect {
            self.connect();
        }
    }

    /// After pairing: what is being downloaded, until everything is here.
    /// Leaving earlier is fine, the download goes on behind the other screens.
    fn first_download(&mut self, ui: &mut Ui, body: Rect, device: &str) {
        let status = self.sync_status.as_ref();
        if status.is_some_and(|status| status.link == Link::Online) {
            return self.leave_setup();
        }
        // Once paired, "offline" is a failed request; the sync thread tries again by itself.
        let failed =
            status
                .filter(|status| status.link == Link::Offline)
                .map(|status| match status.blocker {
                    Some(Blocker::NeedsUpdate) => strings::NEEDS_UPDATE.to_owned(),
                    Some(Blocker::NeedsPairing) => strings::DEVICE_REJECTED.to_owned(),
                    _ => strings::sync_reason(status.last_error.as_deref().unwrap_or_default()),
                });
        let download = status.and_then(|status| status.download.as_ref());
        // The directory is the long one: how far it is, as a bar.
        let directory = download
            .filter(|download| download.lane == Lane::Directory)
            .map(|download| {
                let done = self.model.competitor_count();
                (done, done + download.remaining as usize)
            });
        let progress = match (download, directory) {
            (_, Some((done, total))) => strings::downloading_directory(done, total),
            (Some(download), None) => {
                let what = match download.lane {
                    Lane::Core => strings::LANE_CORE,
                    Lane::Registrations => strings::LANE_REGISTRATIONS,
                    Lane::Directory => strings::LANE_DIRECTORY,
                };
                strings::downloading(what, download.remaining)
            }
            (None, None) => strings::DOWNLOADING.to_owned(),
        };

        let (mut retry, mut leave) = (false, false);
        widgets::page(ui, "download", body, 560.0, false, |ui| {
            ui.add_space(SECTION_GAP);
            ui.label(
                egui::RichText::new(strings::paired_as(device))
                    .font(semibold(theme::KEY_FONT))
                    .color(color::PRIMARY),
            );
            ui.add_space(GAP);
            if let Some(reason) = &failed {
                let failed = format!("{} {reason}", strings::DOWNLOAD_FAILED);
                message(ui, color::DANGER, failed.trim_end());
            } else {
                ui.label(egui::RichText::new(progress).font(regular(CHROME_FONT)));
                if let Some((done, total)) = directory {
                    let (track, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
                    let share = done as f32 / total.max(1) as f32;
                    let filled = track.with_max_x(track.left() + track.width() * share);
                    ui.painter().rect_filled(track, RADIUS_BADGE, color::LINE);
                    ui.painter()
                        .rect_filled(filled, RADIUS_BADGE, color::PRIMARY);
                }
            }
            caption(ui, strings::DOWNLOAD_BACKGROUND, color::INK_700);
            ui.add_space(PAD);
            ui.horizontal(|ui| {
                let size = vec2(
                    ((ui.available_width() - GAP) / 2.0).floor(),
                    theme::SAVE_HEIGHT,
                );
                leave = widgets::button(
                    ui,
                    size,
                    ButtonKind::Secondary,
                    None,
                    strings::CONTINUE,
                    CHROME_SCALE,
                )
                .clicked();
                if failed.is_some() {
                    retry = widgets::button(
                        ui,
                        size,
                        ButtonKind::Secondary,
                        None,
                        strings::RETRY,
                        CHROME_SCALE,
                    )
                    .clicked();
                }
            });
        });
        if retry && let Some(sync) = &self.sync {
            sync.sync_now();
        }
        if leave {
            self.leave_setup();
        }
    }
}
