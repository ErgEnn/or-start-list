//! The tablet app. `app` is the shell (threads, inbox, save flow) and its
//! screens are in `main_screen`, `panel`, `events`, `setup`, `settings`,
//! `info` and `registrations`. Underneath is the UI kit: theme, layout maths,
//! touch widgets and the in-app keyboard; `gallery` shows the kit with fake
//! data (`--gallery`).

pub mod app;
pub mod bench;
mod events;
pub mod gallery;
pub mod icons;
mod info;
pub mod keyboard;
pub mod layout;
pub mod logfile;
mod main_screen;
pub mod panel;
mod registrations;
pub mod richtext;
mod settings;
pub mod setup;
pub mod strings;
pub mod theme;
pub mod widgets;
