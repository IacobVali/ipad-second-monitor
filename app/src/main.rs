#![windows_subsystem = "windows"]
mod audio;
mod cursor;
mod discord;
mod display;
mod editor;
mod engine;
mod extras;
mod front;
mod hotspot;
mod install;
mod look;
mod media;
mod pages;
mod paint;
mod picture;
mod place;
mod soundtest;
mod strip;
mod switches;
mod system;
mod tray;
mod ui;
mod update;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--ui"] => ui::run(),
        ["--install", password] => std::process::exit(install::run(password.as_ref())),
        ["--tray"] => tray::run(false),
        _ => tray::run(true),
    }
}
