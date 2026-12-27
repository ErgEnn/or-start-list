//! Settings (docs/rewrite/research/06-ux.md §8), with the sync status at the
//! top: the header's sync chip opens this screen too. Changes apply at once,
//! there is no Save.

use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, Sense, Stroke, Ui, vec2};
use or_store::{KeyboardMode, Lane, Setting};
use or_sync::{Blocker, Link, SyncStatus};

use crate::app::{self, App, Screen, date_of, hhmm};
use crate::icons::Icon;
use crate::main_screen::caption;
use crate::strings;
use crate::theme::{
    self, CAPTION_FONT, CHROME_FONT, CHROME_SCALE, GAP, PAD, RADIUS, SECTION_GAP, color, regular,
    semibold,
};
use crate::widgets::{self, ButtonKind, RowData};

/// The text sizes on offer, as the stored percentage of the designed size:
/// the kit's 1.0 to 2.5 in quarters.
const TEXT_STEPS: [u32; 7] = [67, 83, 100, 117, 133, 150, 167];

/// The state of sync in a sentence, what to do about it if anything, and
/// whether it needs the organiser.
fn sync_words(status: Option<&SyncStatus>) -> (&'static str, Option<&'static str>, bool) {
    let Some(status) = status else {
        return (strings::SYNC_WAITING, None, false);
    };
    match (status.blocker, status.link) {
        (Some(Blocker::NotPaired), _) => {
            (strings::NOT_PAIRED, Some(strings::NOT_PAIRED_ADVICE), false)
        }
        (Some(Blocker::NeedsPairing), _) => (
            strings::DEVICE_REJECTED,
            Some(strings::DEVICE_REJECTED_ADVICE),
            true,
        ),
        (Some(Blocker::NeedsUpdate), _) => (
            strings::NEEDS_UPDATE,
            Some(strings::NEEDS_UPDATE_ADVICE),
            true,
        ),
        (None, Link::Syncing) => (strings::SYNC_RUNNING, None, false),
        (None, Link::Online) => (strings::SYNC_OK, None, false),
        (None, Link::Offline) => (strings::SYNC_NO_LINK, None, false),
    }
}

fn line(ui: &mut Ui, text: &str, ink: Color32) {
    ui.label(
        egui::RichText::new(text)
            .font(regular(CHROME_FONT))
            .color(ink),
    );
}

/// A fact of the device: its name small, the value under it.
fn fact(ui: &mut Ui, label: &str, value: &str) {
    let mut job = LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    // A path has no spaces to wrap at.
    job.wrap.break_anywhere = true;
    job.append(
        &format!("{label}\n"),
        0.0,
        TextFormat::simple(regular(CAPTION_FONT), color::INK_700),
    );
    let value = if value.is_empty() { "–" } else { value };
    job.append(
        value,
        0.0,
        TextFormat::simple(regular(CHROME_FONT), color::INK_900),
    );
    let galley = ui.painter().layout_job(job);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{label}: {value}"))
    });
    ui.painter().galley(rect.min, galley, color::INK_900);
}

/// A white card across the column.
fn card(ui: &mut Ui, fill: Color32, add_contents: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(RADIUS)
        .inner_margin(PAD)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn button(ui: &mut Ui, width: f32, kind: ButtonKind, icon: Option<Icon>, label: &str) -> bool {
    widgets::button(ui, vec2(width, 56.0), kind, icon, label, CHROME_SCALE).clicked()
}

impl App {
    pub(crate) fn settings_screen(&mut self, ui: &mut Ui) {
        let screen = ui.max_rect();
        let (header, body) = screen.split_top_bottom_at_y(screen.top() + 56.0);
        if widgets::page_header(ui, header, strings::SETTINGS, true) {
            self.screen = Screen::Main;
            return;
        }
        let to_top = std::mem::take(&mut self.scroll_top);
        let mut pair = false;
        // Where pairing is the cure, its button sits with the advice instead of at the end.
        let blocker = self.sync_status.as_ref().and_then(|status| status.blocker);
        let must_pair = matches!(blocker, Some(Blocker::NotPaired | Blocker::NeedsPairing));
        widgets::page(ui, "settings", body, 720.0, to_top, |ui| {
            pair = self.sync_section(ui, must_pair);
            ui.add_space(SECTION_GAP - GAP);
            self.text_size_section(ui);
            ui.add_space(SECTION_GAP - GAP);
            self.keyboard_section(ui);
            ui.add_space(SECTION_GAP - GAP);
            pair |= self.device_section(ui, !must_pair);
        });
        if pair {
            self.open_setup(Screen::Settings);
        }
    }

    /// `14:32`, with the day when that was not today.
    pub(crate) fn when(&self, ms: i64) -> String {
        let date = date_of(ms);
        if date == self.today {
            hhmm(ms)
        } else {
            strings::day_time(date.day, date.month, &hhmm(ms))
        }
    }

    /// Returns true when "Seo uuesti" was tapped.
    fn sync_section(&mut self, ui: &mut Ui, must_pair: bool) -> bool {
        widgets::section_label(ui, strings::SYNC_TITLE, None);
        let status = self.sync_status.as_ref();
        let (state, advice, alarming) = sync_words(status);
        let pending = status.map_or(0, |status| status.pending);
        let last_ok = status
            .and_then(|status| status.last_ok_ms)
            .map_or(strings::NEVER.to_owned(), |ms| self.when(ms));
        let error = status.and_then(|status| status.last_error.as_deref());
        let download = status
            .and_then(|status| status.download.as_ref())
            .map(|download| {
                let what = match download.lane {
                    Lane::Core => strings::LANE_CORE,
                    Lane::Registrations => strings::LANE_REGISTRATIONS,
                    Lane::Directory => strings::LANE_DIRECTORY,
                };
                strings::downloading(what, download.remaining)
            });

        let fill = if alarming {
            theme::tint(color::DANGER, 0.1)
        } else {
            color::SURFACE
        };
        card(ui, fill, |ui| {
            let ink = if alarming {
                color::DANGER
            } else {
                color::INK_900
            };
            ui.label(
                egui::RichText::new(state)
                    .font(semibold(CHROME_FONT))
                    .color(ink),
            );
            if let Some(advice) = advice {
                line(ui, advice, color::INK_900);
            }
            if let Some(download) = &download {
                line(ui, download, color::INK_900);
            }
            line(ui, &strings::pending_changes(pending), color::INK_900);
            line(ui, &strings::last_sync(&last_ok), color::INK_900);
            if let Some(error) = error {
                let error = strings::last_error(&strings::sync_reason(error));
                line(ui, &error, color::DANGER);
            }
            // What the portal refuses does not go up when the network returns.
            if advice.is_none() {
                caption(ui, strings::SYNC_SAFE_NOTE, color::INK_700);
            }
        });
        let pair = must_pair && {
            let width = ui.available_width();
            button(ui, width, ButtonKind::Primary, None, strings::REPAIR)
        };
        if let Some(error) = &self.journal_error {
            card(ui, theme::tint(color::WARN, 0.3), |ui| {
                ui.label(
                    egui::RichText::new(strings::BACKUP_FAILED)
                        .font(semibold(CHROME_FONT))
                        .color(color::WARN_INK),
                );
                line(ui, strings::BACKUP_FAILED_ADVICE, color::WARN_INK);
                caption(ui, error, color::WARN_INK);
            });
        }

        let (mut sync_now, mut refresh) = (false, false);
        ui.horizontal(|ui| {
            let width = ((ui.available_width() - GAP) / 2.0).floor();
            let (kind, icon) = (ButtonKind::Secondary, Some(Icon::Sync));
            sync_now = button(ui, width, kind, icon, strings::FORCE_SYNC);
            if button(ui, width, kind, None, strings::REFRESH_ALL) {
                self.confirm_refresh = true;
            }
        });
        if self.confirm_refresh {
            // Asked in place, as on the event list.
            card(ui, theme::tint(color::WARN, 0.3), |ui| {
                line(ui, strings::REFRESH_CONFIRM, color::WARN_INK);
                ui.horizontal(|ui| {
                    let width = ((ui.available_width() - GAP) / 2.0).floor();
                    refresh = button(ui, width, ButtonKind::Warn, None, strings::REFRESH_YES);
                    if button(ui, width, ButtonKind::Secondary, None, strings::CANCEL) {
                        self.confirm_refresh = false;
                    }
                });
            });
        }
        if refresh {
            self.confirm_refresh = false;
        }
        if let Some(sync) = &self.sync {
            if sync_now {
                sync.sync_now();
            }
            if refresh {
                sync.refresh_all();
            }
        }
        pair
    }

    fn text_size_section(&mut self, ui: &mut Ui) {
        widgets::section_label(ui, strings::TEXT_SIZE, None);
        let percent = self.settings.text_scale_percent;
        let at = TEXT_STEPS
            .iter()
            .position(|step| *step >= percent)
            .unwrap_or(TEXT_STEPS.len() - 1);
        let mut step = None;
        ui.horizontal(|ui| {
            // A− and A+: the letter in the size it leads to would not fit a button, so signs.
            for (label, name, to) in [
                ("A−", strings::TEXT_SMALLER, at.checked_sub(1)),
                ("A+", strings::TEXT_LARGER, Some(at + 1)),
            ] {
                let to = to.and_then(|to| TEXT_STEPS.get(to));
                ui.scope(|ui| {
                    if to.is_none() {
                        ui.multiply_opacity(0.4);
                    }
                    let size = vec2(96.0, 56.0);
                    let response =
                        widgets::button(ui, size, ButtonKind::Secondary, None, label, CHROME_SCALE);
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(egui::Role::Button, to.is_some(), name)
                    });
                    if response.clicked() {
                        step = step.or(to.copied());
                    }
                });
            }
            ui.add_space(GAP);
            line(ui, &strings::percent(TEXT_STEPS[at]), color::INK_900);
        });
        if let Some(percent) = step {
            // Shown at once; the store's echo follows.
            self.settings.text_scale_percent = percent;
            self.store.set_setting(Setting::TextScalePercent(percent));
        }

        // A list row as it will look.
        let (last_name, first_name) = strings::SAMPLE_ROW;
        egui::Frame::new()
            .fill(color::SURFACE)
            .stroke(Stroke::new(1.0, color::LINE))
            .show(ui, |ui| {
                let sample = RowData {
                    eol: "10234",
                    last_name,
                    first_name,
                    ..Default::default()
                };
                let s = self.text_scale();
                let names = [last_name.to_owned(), first_name.to_owned()];
                let columns = widgets::list_columns(
                    ui,
                    ui.available_width(),
                    s,
                    &names[..1],
                    &names[1..],
                    &mut std::iter::empty(),
                );
                widgets::list_row(ui, s, &columns, &sample);
            });
    }

    fn keyboard_section(&mut self, ui: &mut Ui) {
        widgets::section_label(ui, strings::KEYBOARD, None);
        let modes = [KeyboardMode::App, KeyboardMode::System];
        let mut selected = modes
            .iter()
            .position(|mode| *mode == self.settings.keyboard);
        let labels = [strings::KEYBOARD_APP, strings::KEYBOARD_NONE];
        if widgets::segmented(ui, CHROME_SCALE, &labels, &mut selected)
            && let Some(mode) = selected.map(|at| modes[at])
        {
            self.settings.keyboard = mode;
            self.store.set_setting(Setting::Keyboard(mode));
        }
    }

    /// Returns true when "Seo uuesti" was tapped.
    fn device_section(&mut self, ui: &mut Ui, pair: bool) -> bool {
        widgets::section_label(ui, strings::ADVANCED, None);
        card(ui, color::SURFACE, |ui| {
            fact(ui, strings::DEVICE_NAME, &self.settings.device_name);
            fact(ui, strings::PORTAL_ADDRESS, &self.settings.portal_url);
            let reader = match &self.si_port {
                Some(port) => strings::connected_on(port),
                None => strings::NOT_CONNECTED.to_owned(),
            };
            fact(ui, strings::SI_READER_TITLE, &reader);
            let version = strings::version(app::VERSION, app::BUILD);
            fact(ui, strings::VERSION, &version);
            fact(ui, strings::DATA_DIR, &self.data_dir.to_string_lossy());
        });
        let width = ui.available_width().min(356.0);
        pair && button(ui, width, ButtonKind::Secondary, None, strings::REPAIR)
    }
}
