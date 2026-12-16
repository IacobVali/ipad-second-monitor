//! The window.
use crate::{hotspot, engine::{Device, Engine, LAPTOP, Request, Result}, install, system, tray};
use eframe::egui::{self, Color32, RichText};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc::{Receiver, RecvTimeoutError, Sender, channel}},
    time::{Duration, Instant},
};

pub const TITLE: &str = "Second Screen";
const GREEN: Color32 = Color32::from_rgb(70, 190, 110);

/// Two overlapping screens, drawn here so there is no image file to ship.
pub fn icon() -> (Vec<u8>, u32) {
    let mut pixels = Vec::new();
    for y in 0..32 {
        for x in 0..32 {
            let front = (13..30).contains(&x) && (13..27).contains(&y);
            let back = (2..24).contains(&x) && (5..20).contains(&y);
            let color: [u8; 4] = if front { [90, 170, 255, 255] } else if back { [225, 230, 240, 255] } else { [0; 4] };
            pixels.extend(color);
        }
    }
    (pixels, 32)
}

#[derive(Clone, Default)]
struct State {
    checked: bool,
    engine: bool,
    cable: bool,
    running: bool,
    busy: bool,
    devices: Vec<Device>,
    requests: Vec<Request>,
    addresses: Vec<String>,
    /// Mbps going to each device now.
    rates: HashMap<String, f64>,
    hotspot: bool,
    error: String,
}

enum Action {
    Install,
    Pair { request: String, pin: String, name: String },
    Disconnect(String),
    Forget(String),
    Sound,
}

/// Does everything that can take time, so the window never freezes.
fn work(state: &Mutex<State>, actions: &Receiver<Action>, ctx: &egui::Context) {
    let mut sent: HashMap<String, (u64, Instant)> = HashMap::new();
    loop {
        let refresh = (|| -> Result<()> {
            let engine = Engine::new()?;
            let (devices, requests) = (engine.devices()?, engine.requests()?);
            // Addresses change when a hotspot or another Wi-Fi comes up.
            let addresses = engine.addresses()?;
            let (now, hotspot) = (Instant::now(), hotspot::is_on().unwrap_or(false));
            let mut s = state.lock().unwrap();
            for d in &devices {
                if let Some((before, at)) = sent.insert(d.id.clone(), (d.sent, now)) {
                    let mbit = d.sent.saturating_sub(before) as f64 * 8.0 / 1e6;
                    s.rates.insert(d.id.clone(), mbit / now.duration_since(at).as_secs_f64().max(0.1));
                }
            }
            s.hotspot = hotspot;
            (s.devices, s.requests, s.addresses) = (devices, requests, addresses);
            Ok(())
        })();
        {
            let mut s = state.lock().unwrap();
            s.running = refresh.is_ok();
            if !s.running {
                (s.devices, s.requests, s.addresses) = Default::default();
            }
        }
        if !state.lock().unwrap().checked {
            let (engine, cable) = (install::engine_ready(), install::cable_ready());
            let mut s = state.lock().unwrap();
            (s.engine, s.cable, s.checked, s.busy) = (engine, cable, true, false);
        }
        ctx.request_repaint();
        let action = match actions.recv_timeout(Duration::from_secs(2)) {
            Ok(action) => action,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let result = match action {
            Action::Install => {
                state.lock().unwrap().busy = true;
                ctx.request_repaint();
                let result = install::request();
                state.lock().unwrap().checked = false;
                result
            }
            Action::Pair { request, pin, name } => Engine::new().and_then(|e| e.pair(&request, &pin, &name)),
            Action::Disconnect(id) => Engine::new().and_then(|e| e.disconnect(&id)),
            Action::Forget(id) => Engine::new().and_then(|e| e.forget(&id)),
            Action::Sound => Engine::new().and_then(|e| e.route_sound(&e.devices()?)),
        };
        state.lock().unwrap().error = result.err().unwrap_or_default();
    }
}

struct App {
    state: Arc<Mutex<State>>,
    actions: Sender<Action>,
    pins: HashMap<String, (String, String)>,
    forget: Option<(String, Instant)>,
    sound: String,
    autostart: bool,
    keep_focus: bool,
    want_hotspot: bool,
}

impl App {
    fn send(&self, action: Action) {
        let _ = self.actions.send(action);
    }

    fn parts(&self, ui: &mut egui::Ui, s: &State) {
        ui.heading("Setup");
        for (ready, name) in [(s.engine, "Screen streaming (Rubylight)"), (s.cable, "Sound cable (VB-CABLE)")] {
            let (mark, color) = if ready { ("Installed", GREEN) } else { ("Missing", Color32::ORANGE) };
            ui.horizontal(|ui| {
                ui.label(name);
                ui.colored_label(color, mark);
            });
        }
        if s.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Installing. Windows may ask for permission, and the screen may flicker.");
            });
        } else if !(s.engine && s.cable) && ui.button("Install what's missing").clicked() {
            self.send(Action::Install);
        }
        if s.engine && !s.cable {
            ui.label("If VB-CABLE was just installed, restart Windows.");
        }
    }

    fn sound(&mut self, ui: &mut egui::Ui, s: &State) {
        ui.heading("Sound plays on");
        let mut options = vec![(LAPTOP.to_owned(), "This PC".to_owned())];
        options.extend(s.devices.iter().map(|d| {
            (d.id.clone(), if d.connected { d.name.clone() } else { format!("{} (when connected)", d.name) })
        }));
        for (id, name) in options {
            if ui.radio_value(&mut self.sound, id, name).clicked() {
                system::set_setting("sound", &self.sound);
                self.send(Action::Sound);
            }
        }
    }

    fn devices(&mut self, ui: &mut egui::Ui, s: &State) {
        ui.heading("Devices");
        if s.devices.is_empty() {
            ui.label("None yet.");
        }
        for d in &s.devices {
            ui.horizontal(|ui| {
                let (text, color) = if d.connected { ("Connected", GREEN) } else { ("Not connected", Color32::GRAY) };
                ui.label(RichText::new(&d.name).strong());
                ui.colored_label(color, text);
                ui.label(&d.stream);
                if d.limit > 0 {
                    let now = s.rates.get(&d.id).copied().unwrap_or(0.0);
                    ui.label(format!("{now:.1} Mbps now, limit {}", d.limit));
                }
                if d.connected && ui.button("Disconnect").clicked() {
                    self.send(Action::Disconnect(d.id.clone()));
                }
                let sure = self.forget.as_ref().is_some_and(|(id, at)| *id == d.id && at.elapsed().as_secs() < 5);
                if ui.button(if sure { "Really remove?" } else { "Remove" }).clicked() {
                    self.forget = if sure { None } else { Some((d.id.clone(), Instant::now())) };
                    if sure {
                        self.send(Action::Forget(d.id.clone()));
                    }
                }
            });
        }
    }

    fn pairing(&mut self, ui: &mut egui::Ui, s: &State) {
        ui.heading("Add a device");
        for r in &s.requests {
            let (pin, name) = self.pins.entry(r.id.clone()).or_insert_with(|| (String::new(), r.name.clone()));
            let mut pair = false;
            ui.group(|ui| {
                ui.label(format!("A device at {} wants to connect.", r.address));
                ui.horizontal(|ui| {
                    let label = ui.label("Name");
                    ui.add(egui::TextEdit::singleline(name).desired_width(120.0)).labelled_by(label.id);
                    let label = ui.label("PIN it shows");
                    ui.add(egui::TextEdit::singleline(pin).char_limit(4).desired_width(50.0)).labelled_by(label.id);
                    let ready = pin.len() == 4 && pin.bytes().all(|b| b.is_ascii_digit());
                    pair = ui.add_enabled(ready, egui::Button::new("Allow")).clicked();
                });
            });
            if pair {
                let action = Action::Pair { request: r.id.clone(), pin: pin.clone(), name: name.trim().into() };
                let _ = self.actions.send(action);
            }
        }
        ui.label("1. Install Moonlight on the device (App Store or Google Play).");
        ui.label("2. Put it on the same Wi-Fi, or on this PC's hotspot.");
        ui.label("3. In Moonlight, add this PC by address:");
        for address in &s.addresses {
            ui.horizontal(|ui| {
                ui.monospace(address);
                if ui.small_button("Copy").clicked() {
                    ui.ctx().copy_text(address.clone());
                }
                if address.starts_with("192.168.137.") {
                    ui.label("(hotspot)");
                }
            });
        }
        ui.label("4. Type the PIN it shows here, then open \"Remote Monitor\" in Moonlight.");
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let s = self.state.lock().unwrap().clone();
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                if !s.error.is_empty() {
                    ui.colored_label(Color32::LIGHT_RED, &s.error);
                }
                if !s.checked {
                    ui.spinner();
                } else if !(s.engine && s.cable) || s.busy {
                    self.parts(ui, &s);
                }
                if s.running {
                    self.devices(ui, &s);
                    ui.separator();
                    self.sound(ui, &s);
                    ui.separator();
                    self.pairing(ui, &s);
                } else if s.checked && s.engine {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Starting…");
                    });
                }
                ui.separator();
                if ui.checkbox(&mut self.autostart, "Start with Windows").clicked() {
                    if let Err(e) = system::start_with_windows(self.autostart) {
                        self.state.lock().unwrap().error = e;
                        self.autostart = !self.autostart;
                    }
                }
                ui.horizontal(|ui| {
                    if ui.checkbox(&mut self.want_hotspot, "Laptop hotspot").clicked() {
                        system::set_setting("hotspot", if self.want_hotspot { "on" } else { "" });
                    }
                    ui.label(match (self.want_hotspot, s.hotspot) {
                        (_, true) => "On",
                        (true, false) => "Not on yet. This PC must be online.",
                        (false, false) => "Off",
                    });
                });
                let mut give_back = !self.keep_focus;
                if ui.checkbox(&mut give_back, "After a tap, go back to the window I was using").clicked() {
                    self.keep_focus = !give_back;
                    system::set_setting("keep-taps-focus", if self.keep_focus { "yes" } else { "" });
                }
                ui.horizontal(|ui| {
                    if ui.button("Quit").clicked() {
                        std::process::exit(tray::QUIT);
                    }
                    ui.label("Stops all screens. Closing the window keeps them running.");
                });
            });
        });
    }
}

pub fn run() {
    let (pixels, size) = icon();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([560.0, 620.0])
            .with_icon(egui::IconData { rgba: pixels, width: size, height: size }),
        ..Default::default()
    };
    let _ = eframe::run_native(TITLE, options, Box::new(|cc| {
        let state = Arc::new(Mutex::new(State::default()));
        let (actions, inbox) = channel();
        let (shared, ctx) = (state.clone(), cc.egui_ctx.clone());
        std::thread::spawn(move || work(&shared, &inbox, &ctx));
        Ok(Box::new(App {
            state,
            actions,
            pins: HashMap::new(),
            forget: None,
            sound: system::setting("sound"),
            autostart: system::starts_with_windows(),
            keep_focus: !system::setting("keep-taps-focus").is_empty(),
            want_hotspot: system::setting("hotspot") == "on",
        }))
    }));
}
