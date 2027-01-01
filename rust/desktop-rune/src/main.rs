//! orc's desktop app on Rune.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod app;
mod icons;
mod peek;
mod prefs;
mod shell;
mod theme;
mod ui;
mod wire;

mod board;
mod bots;
mod chat;
mod composer;
mod inspector;
mod platform;
mod projects;
mod schedules;
mod settings;
mod sidebar;

use rune::AppSpec;

fn main() {
    let spec = AppSpec {
        fonts: theme::FONTS,
        families: ("Geist", "Geist Mono"),
        min_size: Some((400.0, 320.0)),
        on_key: Some(shell::on_key),
        ..AppSpec::new("orc", (1100.0, 720.0), || unreachable!("App::init builds the state"), shell::view)
    };
    platform::run(rune::App::new(spec));
}
