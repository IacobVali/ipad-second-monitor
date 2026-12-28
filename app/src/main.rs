#![windows_subsystem = "windows"]
mod audio;
mod backup;
mod cursor;
mod desk;
mod deskview;
mod discord;
mod display;
mod editor;
mod engine;
mod extras;
mod front;
mod homes;
mod hotspot;
mod install;
mod keep;
mod look;
mod media;
mod mic;
mod moves;
mod obs;
mod pages;
mod paint;
mod picture;
mod place;
mod record;
mod soundtest;
mod status;
mod strip;
mod switches;
mod system;
mod timer;
mod tray;
mod ui;
mod update;
mod words;

fn main() {
    words::refresh();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--ui"] => ui::run(),
        ["--install", password] => std::process::exit(install::run(password.as_ref())),
        ["--tray"] => tray::run(false),
        _ => tray::run(true),
    }
}
