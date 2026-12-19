// A release build on Windows opens no console window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

use or_tablet::app::{self, App};
use or_tablet::gallery::Gallery;
use or_tablet::{bench, logfile, strings, theme};

enum Root {
    /// The app and the lock on its data directory, held for as long as it runs.
    App(Box<App>, std::fs::File),
    /// `--gallery`: the kit with fake data, the visual reference.
    Gallery(Box<Gallery>),
    /// Another copy of the app holds the data directory, or it cannot be used.
    Refused(String),
}

impl eframe::App for Root {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        match self {
            Root::App(app, _lock) => app.ui(ui),
            Root::Gallery(gallery) => gallery.ui(ui),
            Root::Refused(reason) => {
                if app::notice(ui, reason, "", true) {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }
}

fn main() -> eframe::Result {
    let flag = |name: &str| std::env::args().any(|arg| arg == name);
    let data_dir = app::data_dir();
    if flag("--bench") {
        print!("{}", bench::run(&data_dir));
        return Ok(());
    }
    let lock = if flag("--gallery") {
        Ok(None)
    } else {
        or_store::lock(&data_dir)
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_maximized(!flag("--gallery"))
            .with_title(strings::APP_NAME),
        ..Default::default()
    };
    eframe::run_native(
        strings::APP_NAME,
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx);
            let ctx = cc.egui_ctx.clone();
            Ok(Box::new(match lock {
                _ if flag("--gallery") => Root::Gallery(Box::default()),
                Ok(Some(lock)) => {
                    logfile::install(&data_dir);
                    log::info!("or-tablet {} started", app::VERSION);
                    Root::App(
                        Box::new(App::start(data_dir, move || ctx.request_repaint())),
                        lock,
                    )
                }
                Ok(None) => Root::Refused(strings::ALREADY_RUNNING.to_owned()),
                Err(error) => Root::Refused(format!("{}: {error}", strings::CANNOT_START)),
            }))
        }),
    )
}
