//! The window.
use crate::{hotspot, engine::{Device, Engine, LAPTOP, Request, Result, Strip}, install, soundtest, system, tray, update::{self, Update}};
use eframe::egui::{self, Color32, RichText};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc::{Receiver, RecvTimeoutError, Sender, channel}},
    time::{Duration, Instant},
};

pub const TITLE: &str = "Second Screen";
const GREEN: Color32 = Color32::from_rgb(70, 190, 110);

/// Two overlapping screens for the window and the tray; icon.ico is the same picture for the file itself.
pub fn icon() -> (Vec<u8>, u32) {
    let mut pixels = Vec::new();
    for y in 0..32 {
        for x in 0..32 {
            let front = (13..30).contains(&x) && (13..27).contains(&y);
            let back = (2..24).contains(&x) && (5..20).contains(&y);
            let color: [u8; 4] = if front { [90, 170, 255, 255] } else if back { [130, 145, 175, 255] } else { [0; 4] };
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
    update: Option<Update>,
    updating: bool,
    error: String,
}

enum Action {
    Install,
    Update(Update),
    Pair { request: String, pin: String, name: String },
    Disconnect(String),
    Forget(String),
    Sound,
    Strip(String, Strip),
    /// Whether taps on this device's monitor do nothing.
    Taps(String, bool),
    Try { device: Box<Device>, mbps: u32 },
    /// Ends the sound test, with the bitrate to keep or none to change nothing.
    Tried { id: String, keep: Option<u32> },
    NoLimit(String),
}

/// A running sound test.
struct Test {
    device: Device,
    steps: Vec<u32>,
    at: usize,
    /// Where the sound was before.
    sound: String,
}

fn act(action: Action) -> Result<()> {
    let engine = Engine::new()?;
    match action {
        Action::Install => install::request(),
        Action::Update(update) => update::install(&update),
        Action::Pair { request, pin, name } => engine.pair(&request, &pin, &name),
        Action::Disconnect(id) => engine.disconnect(&id),
        Action::Forget(id) => engine.forget(&id),
        Action::Sound => engine.route_sound(&engine.devices()?),
        Action::Strip(id, strip) => engine.save_strip(&id, &strip),
        Action::Try { device, mbps } => {
            engine.route_sound(&engine.devices()?)?;
            soundtest::start(device.monitor);
            engine.set_bitrate(&device.id, mbps)
        }
        Action::Tried { id, keep } => {
            soundtest::stop();
            engine.route_sound(&engine.devices()?)?;
            if let Some(mbps) = keep {
                engine.set_bitrate(&id, mbps)?;
                engine.save_bitrate(&id, keep)?;
            }
            Ok(())
        }
        Action::Taps(id, off) => engine.save_taps(&id, off),
        Action::NoLimit(id) => engine.save_bitrate(&id, None),
    }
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
                // Before there is an engine to talk to.
                let result = install::request();
                state.lock().unwrap().checked = false;
                result
            }
            // Also before there is an engine.
            Action::Update(update) => {
                state.lock().unwrap().updating = true;
                ctx.request_repaint();
                let result = update::install(&update);
                if result.is_ok() {
                    std::process::exit(tray::UPDATED);
                }
                state.lock().unwrap().updating = false;
                result
            }
            action => act(action),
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
    /// The controls' settings being changed, by device.
    strips: HashMap<String, Strip>,
    /// The taps switch as last clicked, by device.
    taps: HashMap<String, bool>,
    test: Option<Test>,
    /// The device whose sound stayed robotic at the lowest bitrate.
    advice: Option<Device>,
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
            (d.id.clone(), if d.is_screen() { d.name.clone() } else { format!("{} (when it is a display)", d.name) })
        }));
        for (id, name) in options {
            if ui.radio_value(&mut self.sound, id, name).clicked() {
                system::set_setting("sound", &self.sound);
                self.send(Action::Sound);
            }
        }
    }

    fn strip(&mut self, ui: &mut egui::Ui, d: &Device) {
        egui::CollapsingHeader::new("Display + Controls settings").id_salt(&d.id).show(ui, |ui| {
            let now = self.strips.entry(d.id.clone()).or_insert_with(|| d.strip.clone());
            let before = now.clone();
            let presets = [(8, "Small"), (12, "Medium"), (17, "Large")];
            ui.horizontal(|ui| {
                ui.label("Size");
                for (percent, name) in presets {
                    ui.selectable_value(&mut now.percent, percent, name);
                }
                let label = ui.label("or custom");
                ui.add(egui::Slider::new(&mut now.percent, 6..=35).suffix("% of the screen")).labelled_by(label.id);
            });
            ui.horizontal(|ui| {
                ui.label("Place");
                ui.selectable_value(&mut now.top, false, "Bottom");
                ui.selectable_value(&mut now.top, true, "Top");
            });
            ui.checkbox(&mut now.hide, "Hide by itself, like the Windows taskbar. Tap that edge to bring it back.");
            let changed = *now != before;
            let now = now.clone();
            if changed {
                self.send(Action::Strip(d.id.clone(), now));
            }
            ui.weak("Used the next time the device opens Display + Controls.");
        });
    }

    fn start_test(&mut self, d: &Device) {
        let test = Test { device: d.clone(), steps: soundtest::steps(d.limit), at: 0, sound: self.sound.clone() };
        self.advice = None;
        self.choose_sound(d.id.clone());
        self.send(Action::Try { device: Box::new(d.clone()), mbps: test.steps[0] });
        self.test = Some(test);
    }

    fn choose_sound(&mut self, id: String) {
        self.sound = id;
        system::set_setting("sound", &self.sound);
    }

    fn end_test(&mut self, keep: Option<u32>) -> Option<Action> {
        let test = self.test.take()?;
        self.choose_sound(test.sound);
        Some(Action::Tried { id: test.device.id, keep })
    }

    fn testing(&mut self, ui: &mut egui::Ui, s: &State) {
        if let Some(d) = &self.advice {
            let (name, close) = (d.name.clone(), ui.button("Close").clicked());
            ui.heading(format!("Still robotic at 5 Mbps on {name}"));
            ui.label("Lower the bitrate on the device itself:");
            ui.label("1. Close the screen in Moonlight and open its Settings (the gear).");
            ui.label("2. Set \"Bitrate\" to 5 Mbps or lower. 60 FPS instead of 120 also helps.");
            ui.label("3. Open the screen again and repeat the test, closer to this PC.");
            if let Some(delay) = s.devices.iter().find(|now| now.id == d.id).and_then(|now| now.delay) {
                let verdict = if delay > 40.0 { "slow: the Wi-Fi is the likely cause" } else { "normal" };
                ui.label(format!("Wi-Fi delay now: {delay:.0} ms ({verdict})."));
            }
            ui.separator();
            if close {
                self.advice = None;
            }
            return;
        }
        let Some(test) = &self.test else { return };
        // Gone in the middle: nothing to learn any more.
        if !s.devices.iter().any(|d| d.id == test.device.id && d.connected) {
            if let Some(end) = self.end_test(None) {
                self.send(end);
            }
            return;
        }
        let mbps = test.steps[test.at];
        ui.heading(format!("Sound test on {}", test.device.name));
        ui.label(format!("A melody plays there now at {mbps} Mbps. Listen for a few seconds: how does it sound?"));
        let (at, device) = (test.at, Box::new(test.device.clone()));
        let (first, next) = (test.steps[0], test.steps.get(at + 1).copied());
        let [sharp, robotic, cancel] = ui
            .horizontal(|ui| ["Sharp", "Robotic", "Cancel"].map(|name| ui.button(name).clicked()))
            .inner;
        let mut keep = None;
        if sharp {
            // Sharp at once: no limit needed.
            keep = (at > 0).then_some(mbps);
        } else if robotic && let Some(mbps) = next {
            self.send(Action::Try { device, mbps });
            self.test.as_mut().unwrap().at += 1;
            return;
        } else if robotic {
            keep = Some(mbps);
            self.advice = Some(*device);
        } else if cancel {
            self.send(Action::Try { device, mbps: first });
        }
        if (sharp || robotic || cancel) && let Some(end) = self.end_test(keep) {
            self.send(end);
        }
        ui.separator();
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
            ui.horizontal(|ui| {
                if d.is_screen() && d.limit > 0 && self.test.is_none() && ui.button("Test sound").clicked() {
                    self.start_test(d);
                }
                if let Some(saved) = d.saved {
                    ui.label(format!("Sharp sound up to {saved} Mbps."));
                    if ui.button("Remove this limit").on_hover_text("Moonlight's own setting counts again the next time this device connects.").clicked() {
                        self.send(Action::NoLimit(d.id.clone()));
                    }
                }
            });
            // Shows a click at once, before the engine has answered.
            let off = self.taps.get(&d.id).copied().unwrap_or(d.taps_off);
            let mut on = !off;
            if ui.checkbox(&mut on, "Taps work on its display, like a finger on a touchscreen").clicked() {
                self.taps.insert(d.id.clone(), !on);
                self.send(Action::Taps(d.id.clone(), !on));
            }
            self.strip(ui, d);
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
        ui.label("4. Type the PIN it shows here, then open \"Second Display\", \"Controls\" or \"Display + Controls\" in Moonlight.");
    }
}

impl eframe::App for App {
    /// Closing the window ends a running test.
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        if let Some(end) = self.end_test(None) {
            let _ = act(end);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let s = self.state.lock().unwrap().clone();
        egui::CentralPanel::default().show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                if !s.error.is_empty() {
                    ui.colored_label(Color32::LIGHT_RED, &s.error);
                }
                if s.updating {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Downloading the new version…");
                    });
                } else if let Some(update) = &s.update {
                    ui.horizontal(|ui| {
                        if ui.button(format!("Update to {}", update.version)).clicked() {
                            self.send(Action::Update(update.clone()));
                        }
                        ui.label("Restarts the app. Screens disconnect for a moment.");
                    });
                }
                if !s.checked {
                    ui.spinner();
                } else if !(s.engine && s.cable) || s.busy {
                    self.parts(ui, &s);
                }
                if s.running {
                    self.testing(ui, &s);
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
                ui.weak(format!("Version {}", update::VERSION));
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
        let (shared, ctx) = (state.clone(), cc.egui_ctx.clone());
        std::thread::spawn(move || {
            update::clean();
            // Without internet there is just no button.
            if let Ok(update) = update::check() {
                shared.lock().unwrap().update = update;
                ctx.request_repaint();
            }
        });
        Ok(Box::new(App {
            state,
            actions,
            pins: HashMap::new(),
            forget: None,
            sound: system::setting("sound"),
            autostart: system::starts_with_windows(),
            keep_focus: !system::setting("keep-taps-focus").is_empty(),
            want_hotspot: system::setting("hotspot") == "on",
            strips: HashMap::new(),
            taps: HashMap::new(),
            test: None,
            advice: None,
        }))
    }));
}
