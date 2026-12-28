//! The window.
use crate::words::{self, said, t};
use crate::say;
use crate::{
    audio, backup::{self, Import}, desk, deskview::{DeskView, Seen}, discord, display, editor::Editor, extras, front, hotspot,
    engine::{Device, EDGES, Engine, LAPTOP, Request, Result, Strip}, install, look, media, moves, obs, pages::Pages, place, soundtest,
    status, system, tray, update::{self, Update},
};
use eframe::egui::{self, RichText};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc::{Receiver, RecvTimeoutError, Sender, channel}},
    time::{Duration, Instant},
};

pub const TITLE: &str = "Second Screen";
/// Each extra button's setting, name and explanation.
const EXTRAS: [(&str, &str, &str); 4] = [
    (extras::MICROPHONE, said("Mute the microphone"), said("For every program at once.")),
    (extras::DISCORD, said("Discord mute and deafen"), said("Shown while Discord is open.")),
    (extras::TEAMSPEAK, said("TeamSpeak mute and deafen"), said("Shown while TeamSpeak 3 is open. Works while you're on a server.")),
    (extras::LOCK, said("Lock this PC"), ""),
];

/// Where Moonlight is, and the camera's code for that address.
const STORES: [(&str, &str, &[u64]); 2] = [
    (said("iPad or iPhone"), "https://apps.apple.com/app/id1000551566", &[
        0x1fc23f7f, 0x104d6541, 0x174f595d, 0x174f345d, 0x174fa45d, 0x10533241, 0x1fd5557f, 0x12f00,
        0x12dd82a0, 0x159ccde9, 0x14d616ee, 0x1091f1c6, 0x19cb49eb, 0x4bf1f80, 0x8f11c7f, 0x617a92a,
        0x145fdda2, 0x72f4969, 0x17ed9853, 0x3bcbde3, 0x11c941f4, 0x178317, 0x1fccc552, 0x1057a51d,
        0x174149f3, 0x1753585e, 0x1745cb9d, 0x104c2b82, 0x1fd09d1a,
    ]),
    ("Android", "https://play.google.com/store/apps/details?id=com.limelight", &[
        0x1fde8fa7f, 0x10509c641, 0x17410475d, 0x175c6835d, 0x1745c255d, 0x104c5f941, 0x1fd55557f, 0x190d600,
        0x16e75ca4b, 0x73f1736f, 0x84b4d77b, 0xaaef502a, 0x18c92a7b8, 0x13b50292a, 0x155f5695c, 0x159f71ec4,
        0x17cc93ddc, 0x1596a8759, 0x1be171076, 0x62a386d1, 0x9e72e92e, 0x10b15f349, 0x5ac5f67, 0x809552b9,
        0x1178ca5f1, 0x1a76b1a, 0x1fdf12b50, 0x105b71f1e, 0x174987ff5, 0x175920429, 0x175dfd664, 0x1047fc5b1,
        0x1fd70ca94,
    ]),
];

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
    /// All monitors, on the PC and on the devices.
    screens: Vec<Seen>,
    /// Mbps going to each device now.
    rates: HashMap<String, f64>,
    hotspot: bool,
    /// Home or Away, where the sound plays and the hotspot's switch, as saved now.
    saved: (usize, String, String),
    /// The programs with a slider now.
    programs: Vec<String>,
    update: Option<Update>,
    updating: bool,
    /// An opened setup file that waits for the user's yes.
    import: Option<Arc<Import>>,
    /// Counts the setups put in place, each of which changed what this window shows.
    applied: u32,
    /// Where the setup was saved.
    kept: String,
    /// Waiting for the user's OK in Discord.
    asking_discord: bool,
    asking_obs: bool,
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
    Place(usize),
    /// Puts a setup file in place; a page goes to this device.
    Import(Arc<Import>, String),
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
        Action::Place(to) => place::go(to),
        Action::Import(import, device) => backup::apply(&import, &device),
    }
}

/// Does everything that can take time, so the window never freezes.
fn work(state: &Mutex<State>, actions: &Receiver<Action>, ctx: &egui::Context) {
    let mut sent: HashMap<String, (u64, Instant)> = HashMap::new();
    loop {
        let refresh = (|| -> Result<()> {
            let engine = Engine::new()?;
            // Before the devices: a new place is saved after what it changes.
            let saved = (place::now(), system::setting("sound"), system::setting("hotspot"));
            let (devices, requests) = (engine.devices()?, engine.requests()?);
            // Addresses change when a hotspot or another Wi-Fi comes up.
            let addresses = engine.addresses()?;
            let screens = display::screens(&devices).into_iter().map(|s| {
                let scale = display::scale(&s.source);
                (s, scale)
            });
            let screens = screens.collect();
            let (now, hotspot) = (Instant::now(), hotspot::is_on().unwrap_or(false));
            let mut s = state.lock().unwrap();
            for d in &devices {
                if let Some((before, at)) = sent.insert(d.id.clone(), (d.sent, now)) {
                    let mbit = d.sent.saturating_sub(before) as f64 * 8.0 / 1e6;
                    s.rates.insert(d.id.clone(), mbit / now.duration_since(at).as_secs_f64().max(0.1));
                }
            }
            (s.hotspot, s.saved, s.screens) = (hotspot, saved, screens);
            (s.devices, s.requests, s.addresses) = (devices, requests, addresses);
            Ok(())
        })();
        {
            let mut s = state.lock().unwrap();
            s.running = refresh.is_ok();
            if !s.running {
                (s.devices, s.requests, s.addresses, s.screens) = Default::default();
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
            // And this.
            Action::Import(import, device) => {
                let result = backup::apply(&import, &device);
                state.lock().unwrap().applied += 1;
                result
            }
            action => act(action),
        };
        state.lock().unwrap().error = result.err().unwrap_or_default();
    }
}

/// What the window shows.
#[derive(Clone, PartialEq)]
enum Page {
    Main,
    Add,
    /// Setting up Discord's buttons.
    Discord,
    Obs,
    /// The controls' own pages.
    Pages,
    /// Where the screens stand.
    Desk,
    /// Which programs get a slider.
    Sliders,
    /// Which programs' windows return to a device.
    Windows,
    /// Which speakers the button for them goes through.
    Speakers,
    /// One device's settings.
    Device(String),
}

struct App {
    page: Page,
    state: Arc<Mutex<State>>,
    actions: Sender<Action>,
    pins: HashMap<String, (String, String)>,
    forget: Option<(String, Instant)>,
    sound: String,
    autostart: bool,
    keep_focus: bool,
    /// The switches of `EXTRAS`.
    extras: [bool; 4],
    /// The Client ID and Secret being typed.
    discord: (String, String),
    /// The controls have the PC's status page.
    status: bool,
    /// 0 is like Windows.
    language: usize,
    want_hotspot: bool,
    /// The saved settings this window last took over.
    seen: (usize, String, String),
    editor: Editor,
    desk: DeskView,
    /// The programs without a slider.
    hidden: Vec<String>,
    /// The programs whose windows return.
    returning: Vec<String>,
    /// The programs with a window, and the PC's speakers, when their screen was opened.
    open: Vec<String>,
    speakers: Vec<audio::Output>,
    skipped: Vec<String>,
    /// The last of `State::applied` that this window took over.
    applied: u32,
    /// Which of `STORES` shows its code.
    store: usize,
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
        look::card(ui, true, |ui| {
            look::name(ui, t("Finish the setup"));
            for (ready, name) in [(s.engine, t("Screen streaming (Rubylight)")), (s.cable, t("Sound cable (VB-CABLE)"))] {
                let mark = if ready { t("Installed") } else { t("Missing") };
                look::row(ui, |ui| _ = ui.label(name), |ui| look::pill(ui, mark, ready));
            }
            if s.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t("Installing. Windows may ask for permission, and the screen may flicker."));
                });
            } else if !(s.engine && s.cable) && look::main_button(ui, t("Install what's missing")).clicked() {
                self.send(Action::Install);
            }
            if s.engine && !s.cable {
                look::note(ui, t("If VB-CABLE was just installed, restart Windows."));
            }
        });
    }

    fn update(&self, ui: &mut egui::Ui, s: &State) {
        let Some(update) = &s.update else { return };
        look::card(ui, true, |ui| {
            if s.updating {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t("Downloading the new version…"));
                });
                return;
            }
            let about = |ui: &mut egui::Ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(say!("Version {} is ready", update.version));
                    look::note(ui, t("Restarts the app. Screens disconnect for a moment."));
                });
            };
            if look::row(ui, about, |ui| look::main_button(ui, &say!("Update to {}", update.version)).clicked()) {
                self.send(Action::Update(update.clone()));
            }
        });
    }

    fn sound(&mut self, ui: &mut egui::Ui, s: &State) {
        look::section(ui, t("Sound plays on"));
        look::card(ui, false, |ui| {
            let mut ids = vec![LAPTOP.to_owned()];
            let mut names = vec![format!("{}  {}", look::PC, t("This PC"))];
            for d in &s.devices {
                ids.push(d.id.clone());
                names.push(format!("{}  {}", picture(d), d.name));
            }
            let on = ids.iter().position(|id| *id == self.sound);
            if let Some(i) = look::choices(ui, &names, 3, on) {
                self.choose_sound(ids[i].clone());
                self.send(Action::Sound);
            }
            if s.devices.iter().any(|d| d.id == self.sound && !d.is_screen()) {
                look::note(ui, t("Plays on this PC until that device is open as a display."));
            }
        });
    }

    fn strip(&mut self, ui: &mut egui::Ui, d: &Device) {
        let now = self.strips.entry(d.id.clone()).or_insert_with(|| d.strip.clone());
        let before = now.clone();
        let presets = [(8, t("Small")), (12, t("Medium")), (17, t("Large"))];
        ui.label(t("Size"));
        let on = presets.iter().position(|(percent, _)| *percent == now.percent);
        if let Some(i) = look::choices(ui, &presets.map(|(_, name)| name.to_owned()), 3, on) {
            now.percent = presets[i].0;
        }
        ui.horizontal(|ui| {
            let label = ui.label(t("Custom"));
            ui.add(egui::Slider::new(&mut now.percent, 6..=35).suffix(t("% of the screen"))).labelled_by(label.id);
        });
        ui.add_space(6.0);
        ui.label(t("Place"));
        let on = EDGES.iter().position(|edge| *edge == now.edge);
        if let Some(i) = look::choices(ui, &[t("Bottom"), t("Top"), t("Left"), t("Right")].map(String::from), 4, on) {
            now.edge = EDGES[i];
        }
        ui.add_space(6.0);
        look::switch(ui, &mut now.hide, t("Hide by itself"), t("Like the Windows taskbar. Tap that edge to bring it back."));
        let changed = *now != before;
        let now = now.clone();
        if changed {
            self.send(Action::Strip(d.id.clone(), now));
        }
        ui.add_space(4.0);
        look::note(ui, t("Used the next time the device opens Display + Controls."));
    }

    fn taps(&mut self, ui: &mut egui::Ui, d: &Device, text: &str, about: &str) {
        // Shows a click at once, before the engine has answered.
        let off = self.taps.get(&d.id).copied().unwrap_or(d.taps_off);
        let mut on = !off;
        if look::switch(ui, &mut on, text, about) {
            self.taps.insert(d.id.clone(), !on);
            self.send(Action::Taps(d.id.clone(), !on));
        }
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

    /// What to do when the sound stayed robotic.
    fn advice(&mut self, ui: &mut egui::Ui, s: &State) {
        let Some(d) = self.advice.clone() else { return };
        look::card(ui, true, |ui| {
            look::name(ui, &say!("Still robotic at 5 Mbps on {}", d.name));
            ui.label(t("Lower the bitrate on the device itself:"));
            ui.label(t("1. Close the screen in Moonlight and open its Settings (the gear)."));
            ui.label(t("2. Set \"Bitrate\" to 5 Mbps or lower. 60 FPS instead of 120 also helps."));
            ui.label(t("3. Open the screen again and repeat the test, closer to this PC."));
            if let Some(delay) = s.devices.iter().find(|now| now.id == d.id).and_then(|now| now.delay) {
                let verdict = if delay > 40.0 { t("slow: the Wi-Fi is the likely cause") } else { t("normal") };
                ui.label(say!("Wi-Fi delay now: {} ms ({}).", format!("{:.0}", delay), verdict));
            }
            if ui.button(t("Close")).clicked() {
                self.advice = None;
            }
        });
    }

    fn testing(&mut self, ui: &mut egui::Ui, s: &State) {
        let Some(test) = &self.test else { return };
        // Gone in the middle: nothing to learn any more.
        if !s.devices.iter().any(|d| d.id == test.device.id && d.connected) {
            if let Some(end) = self.end_test(None) {
                self.send(end);
            }
            return;
        }
        let mbps = test.steps[test.at];
        let [sharp, robotic, cancel] = look::card(ui, true, |ui| {
            look::name(ui, &say!("Sound test on {}", test.device.name));
            ui.label(say!("A melody plays there now at {} Mbps. Listen for a few seconds: how does it sound?", mbps));
            ui.horizontal(|ui| [t("Sharp"), t("Robotic"), t("Cancel")].map(|name| ui.button(name).clicked())).inner
        });
        let (at, device) = (test.at, Box::new(test.device.clone()));
        let (first, next) = (test.steps[0], test.steps.get(at + 1).copied());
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
    }

    fn devices(&mut self, ui: &mut egui::Ui, s: &State) {
        if look::row(ui, |ui| look::title(ui, t("Your screens")), |ui| {
            ui.button(format!("{}  {}", look::ADD, t("Add a device"))).clicked()
        }) {
            self.page = Page::Add;
        }
        if s.devices.is_empty() {
            look::card(ui, false, |ui| {
                look::name(ui, t("No devices yet"));
                ui.label(t("Turn an iPad, a phone or another tablet into a screen for this PC."));
                if look::main_button(ui, t("Add your first device")).clicked() {
                    self.page = Page::Add;
                }
            });
        }
        for pair in s.devices.chunks(2) {
            ui.columns(if s.devices.len() == 1 { 1 } else { 2 }, |columns| {
                for (ui, d) in columns.iter_mut().zip(pair) {
                    look::card(ui, d.connected, |ui| self.device_card(ui, s, d));
                }
            });
        }
    }

    fn desk_line(&mut self, ui: &mut egui::Ui) {
        look::section(ui, t("Your desk"));
        look::card(ui, false, |ui| {
            let on = system::setting(desk::ON) == "on";
            let about = if on { t("On: the mouse goes to each screen where it really stands.") } else { t("Off: the mouse goes by Windows' own picture.") };
            if line(ui, t("The mouse follows your desk"), about) {
                self.page = Page::Desk;
            }
            ui.add_space(8.0);
            let about = match self.returning.len() {
                0 => t("Off. Choose programs that go back to a device when it connects.").into(),
                1 => t("On for 1 program.").into(),
                n => say!("On for {} programs.", n),
            };
            if line(ui, t("Programs return"), &about) {
                (self.open, self.page) = (front::open(), Page::Windows);
            }
        });
    }

    fn device_card(&mut self, ui: &mut egui::Ui, s: &State, d: &Device) {
        let p = look::palette(ui);
        let color = if d.connected { p.accent } else { p.quiet };
        look::row(ui, |ui| _ = ui.label(RichText::new(picture(d)).size(24.0).color(color)), |ui| {
            look::pill(ui, if d.connected { t("Connected") } else { t("Not connected") }, d.connected)
        });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            look::name(ui, &d.name);
            look::note(ui, match (d.connected, d.is_screen()) {
                (false, _) => t("Open Moonlight to connect").into(),
                (true, false) => t("Controls only").into(),
                (true, true) => {
                    let (size, now) = (d.stream.split(" at ").next().unwrap_or(""), s.rates.get(&d.id).copied());
                    format!("{size}, {:.1} Mbps", now.unwrap_or(0.0))
                }
            });
        });
        ui.add_space(4.0);
        self.taps(ui, d, t("Taps"), "");
        ui.add_space(4.0);
        let mut disconnect = false;
        let more = look::row(ui, |ui| disconnect = d.connected && ui.button(t("Disconnect")).clicked(), |ui| {
            let more = ui.button(look::MORE).on_hover_text(t("Settings and Remove"));
            more.widget_info(|| {
                egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, say!("Settings for {}", d.name))
            });
            more.clicked()
        });
        if disconnect {
            self.send(Action::Disconnect(d.id.clone()));
        }
        if more {
            self.page = Page::Device(d.id.clone());
        }
    }

    fn back(&mut self, ui: &mut egui::Ui, title: &str) {
        ui.horizontal(|ui| {
            let back = ui.button(look::BACK).on_hover_text(t("Back"));
            back.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, t("Back")));
            if back.clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                // From one button back to its page.
                if self.page != Page::Pages || !self.editor.close() {
                    self.page = Page::Main;
                }
            }
            look::title(ui, title);
        });
    }

    fn device(&mut self, ui: &mut egui::Ui, s: &State, d: &Device) {
        self.back(ui, &d.name);
        look::card(ui, d.connected, |ui| {
            let stream = if d.stream.is_empty() { t("Screen") } else { &d.stream };
            let disconnect = look::row(ui, |ui| _ = ui.label(stream), |ui| {
                let clicked = d.connected && ui.button(t("Disconnect")).clicked();
                look::pill(ui, if d.connected { t("Connected") } else { t("Not connected") }, d.connected);
                clicked
            });
            if disconnect {
                self.send(Action::Disconnect(d.id.clone()));
            }
            if d.limit > 0 {
                let now = s.rates.get(&d.id).copied().unwrap_or(0.0);
                look::note(ui, say!("{} Mbps now, limit {}", format!("{:.1}", now), d.limit));
            }
            ui.add_space(4.0);
            self.taps(ui, d, t("Taps work on its display"), t("Like a finger on a touchscreen. The controls work either way."));
        });
        look::section(ui, t("Sound quality"));
        look::card(ui, false, |ui| {
            if d.is_screen() && d.limit > 0 {
                let test = look::row(ui, |ui| _ = ui.label(t("Does its sound seem robotic?")), |ui| {
                    ui.add_enabled(self.test.is_none(), egui::Button::new(t("Test sound"))).clicked()
                });
                if test {
                    self.start_test(d);
                }
            } else {
                ui.label(t("Open it as a display to test its sound."));
            }
            if let Some(saved) = d.saved {
                let remove = look::row(ui, |ui| _ = ui.label(say!("Sharp up to {} Mbps", saved)), |ui| {
                    let about = t("Moonlight's own setting counts again the next time this device connects.");
                    ui.button(t("Remove this limit")).on_hover_text(about).clicked()
                });
                if remove {
                    self.send(Action::NoLimit(d.id.clone()));
                }
            }
        });
        look::section(ui, t("Controls in Display + Controls"));
        look::card(ui, false, |ui| self.strip(ui, d));
        ui.add_space(10.0);
        let sure = self.forget.as_ref().is_some_and(|(id, at)| *id == d.id && at.elapsed().as_secs() < 5);
        let text = if sure { t("Really remove?") } else { t("Remove this device") };
        if ui.button(RichText::new(text).color(look::palette(ui).bad)).clicked() {
            self.forget = if sure { None } else { Some((d.id.clone(), Instant::now())) };
            if sure {
                self.send(Action::Forget(d.id.clone()));
                self.page = Page::Main;
            }
        }
    }

    /// Devices that ask to connect.
    fn requests(&mut self, ui: &mut egui::Ui, s: &State) {
        for r in &s.requests {
            let (pin, name) = self.pins.entry(r.id.clone()).or_insert_with(|| (String::new(), r.name.clone()));
            let mut pair = false;
            look::card(ui, true, |ui| {
                look::name(ui, t("A device wants to connect"));
                look::note(ui, say!("From {}. Type the PIN it shows.", r.address));
                ui.horizontal(|ui| {
                    let label = ui.label(t("Name"));
                    let name_box = egui::TextEdit::singleline(name).desired_width(150.0);
                    ui.add(name_box.margin(egui::vec2(8.0, 6.0))).labelled_by(label.id);
                    let label = ui.label("PIN");
                    let pin_box = egui::TextEdit::singleline(pin).char_limit(4).desired_width(50.0);
                    ui.add(pin_box.margin(egui::vec2(8.0, 6.0))).labelled_by(label.id);
                    let ready = pin.len() == 4 && pin.bytes().all(|b| b.is_ascii_digit());
                    pair = ui.add_enabled_ui(ready, |ui| look::main_button(ui, t("Allow"))).inner.clicked();
                });
            });
            if pair {
                let action = Action::Pair { request: r.id.clone(), pin: pin.clone(), name: name.trim().into() };
                let _ = self.actions.send(action);
            }
        }
    }

    fn add(&mut self, ui: &mut egui::Ui, s: &State) {
        self.back(ui, t("Add a device"));
        look::card(ui, false, |ui| {
            look::name(ui, t("1. Get Moonlight"));
            ui.label(t("Point the device's camera at this code to get Moonlight, the free app that shows the screen."));
            if let Some(i) = look::choices(ui, &STORES.map(|(name, ..)| name.to_owned()), 2, Some(self.store)) {
                self.store = i;
            }
            let (name, address, rows) = STORES[self.store];
            ui.vertical_centered(|ui| look::code(ui, rows, &say!("Code for Moonlight on {}: {}", name, address)));
            look::note(ui, t("Or search for Moonlight Game Streaming in the App Store or Google Play."));
        });
        look::card(ui, false, |ui| {
            look::name(ui, t("2. Join the same network"));
            ui.label(t("Put the device on the same Wi-Fi as this PC, or on this PC's hotspot."));
        });
        look::card(ui, false, |ui| {
            look::name(ui, t("3. Add this PC in Moonlight"));
            ui.label(t("Use one of these addresses:"));
            for address in &s.addresses {
                let hotspot = address.starts_with("192.168.137.");
                let show = |ui: &mut egui::Ui| {
                    ui.label(address);
                    if hotspot {
                        look::note(ui, t("on this PC's hotspot"));
                    }
                };
                if look::row(ui, show, |ui| ui.button(format!("{}  {}", look::COPY, t("Copy"))).clicked()) {
                    ui.ctx().copy_text(address.clone());
                }
            }
        });
        look::card(ui, false, |ui| {
            look::name(ui, t("4. Type the PIN here"));
            ui.label(t("Moonlight shows a PIN, and this window asks for it."));
            ui.label(t("Then open \"Second Display\", \"Controls\" or \"Display + Controls\" in Moonlight."));
        });
    }

    /// Which programs get a slider.
    fn sliders(&mut self, ui: &mut egui::Ui, s: &State) {
        self.back(ui, t("Volume sliders"));
        look::card(ui, false, |ui| {
            look::note(ui, t("Programs with sound that is open now, and the ones you turned off. This PC always has its slider."));
            let mut names: Vec<_> = s.programs.iter().chain(&self.hidden).cloned().collect();
            names.sort();
            names.dedup();
            ui.spacing_mut().item_spacing.y = 14.0;
            for name in names {
                let mut on = !self.hidden.contains(&name);
                if look::switch(ui, &mut on, name.trim_end_matches(".exe"), "") {
                    flip(&mut self.hidden, name, !on, media::HIDDEN);
                }
            }
        });
    }

    /// Which programs' windows go to a device and back.
    fn windows(&mut self, ui: &mut egui::Ui) {
        self.back(ui, t("Programs return"));
        look::card(ui, false, |ui| {
            look::note(ui, t("When a device connects as a display, the windows of these programs go back to where they were on it. When it leaves, they return to this PC's screens."));
            let mut names: Vec<_> = self.open.iter().chain(&self.returning).cloned().collect();
            names.sort();
            names.dedup();
            ui.spacing_mut().item_spacing.y = 14.0;
            for name in names {
                let mut on = self.returning.contains(&name);
                if look::switch(ui, &mut on, name.trim_end_matches(".exe"), "") {
                    flip(&mut self.returning, name, on, moves::PROGRAMS);
                }
            }
            look::note(ui, t("These are open now or turned on. To set a place, move the window there once and leave it for a few seconds. Programs running as administrator can't be moved."));
        });
    }

    fn choose_speakers(&mut self, ui: &mut egui::Ui) {
        self.back(ui, t("Speakers"));
        look::card(ui, false, |ui| {
            look::note(ui, t("The Next speaker button goes through these. Add it to one of your pages, under Switch."));
            ui.spacing_mut().item_spacing.y = 14.0;
            for speaker in &self.speakers {
                let mut on = !self.skipped.contains(&speaker.id);
                if look::switch(ui, &mut on, &speaker.name, "") {
                    flip(&mut self.skipped, speaker.id.clone(), !on, audio::SKIPPED);
                }
            }
        });
    }

    fn read_programs(&self, ctx: &egui::Context) {
        let (state, ctx) = (self.state.clone(), ctx.clone());
        std::thread::spawn(move || {
            let programs = media::volumes().unwrap_or_default();
            let names = programs.iter().filter(|v| v.key != media::PC).map(|v| media::file(&v.key)).collect();
            state.lock().unwrap().programs = names;
            ctx.request_repaint();
        });
    }

    fn controls(&mut self, ui: &mut egui::Ui) {
        look::section(ui, t("The controls"));
        look::card(ui, false, |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;
            if line(ui, t("Pages"), t("Your own buttons for apps, shortcuts, websites and more.")) {
                (self.editor, self.page) = (Editor::new(), Page::Pages);
            }
            if line(ui, t("Volume sliders"), t("Choose which programs have one.")) {
                self.read_programs(ui.ctx());
                self.page = Page::Sliders;
            }
            if line(ui, t("Speakers"), t("Choose which ones the Next speaker button goes through.")) {
                self.speakers = audio::speakers().map(|(all, _)| all).unwrap_or_default();
                self.page = Page::Speakers;
            }
            let about = if obs::connected() { t("Connected: its buttons are in Pages.") } else { t("Record, stream and change scenes with buttons.") };
            if line(ui, "OBS", about) {
                self.page = Page::Obs;
            }
            if look::switch(ui, &mut self.status, t("PC status page"), t("Processor, graphics, memory, network and battery, measured only while the page shows.")) {
                system::set_setting(status::ON, if self.status { "on" } else { "" });
            }
        });
    }

    fn extra_buttons(&mut self, ui: &mut egui::Ui) {
        look::section(ui, t("Extra buttons in the controls"));
        look::card(ui, false, |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;
            for (on, (name, text, about)) in self.extras.iter_mut().zip(EXTRAS) {
                if look::switch(ui, on, t(text), t(about)) {
                    system::set_setting(name, if *on { "on" } else { "" });
                }
                if *on && name == extras::DISCORD {
                    let about = if discord::connected() {
                        t("Connected: the buttons show when you're muted.")
                    } else {
                        t("Needs a short setup in Discord, once.")
                    };
                    if look::row(ui, |ui| look::note(ui, about), |ui| ui.button(t("Set up Discord")).clicked()) {
                        self.page = Page::Discord;
                    }
                }
            }
        });
    }

    fn set_up_discord(&mut self, ui: &mut egui::Ui, s: &State) {
        self.back(ui, t("Discord buttons"));
        look::card(ui, false, |ui| {
            look::name(ui, t("Make them work"));
            ui.label(t("In Discord, open Settings, Keybinds, and click Add a Keybind."));
            ui.label(t("1. Choose \"Toggle Mute\", click Record Keybind, then tap the Discord microphone on your device."));
            ui.label(t("2. Do the same with \"Toggle Deafen\" and the headphones."));
        });
        look::card(ui, false, |ui| {
            look::name(ui, t("Show when you're muted"));
            if discord::connected() {
                self.discord = Default::default();
                let disconnect = look::row(ui, |ui| look::pill(ui, t("Connected"), true), |ui| ui.button(t("Disconnect")).clicked());
                if disconnect {
                    discord::disconnect();
                }
                return;
            }
            look::note(ui, t("Discord tells this only to an application of your own. It's free."));
            if look::row(ui, |ui| _ = ui.label(t("1. On Discord's website, click New Application. Any name will do.")),
                |ui| ui.button(t("Open website")).clicked())
            {
                let _ = std::process::Command::new("explorer.exe").arg(discord::SITE).spawn();
            }
            let redirect = say!("2. On its OAuth2 page, add the redirect {} and save.", discord::REDIRECT);
            if look::row(ui, |ui| _ = ui.label(redirect), |ui| ui.button(format!("{}  {}", look::COPY, t("Copy"))).clicked()) {
                ui.ctx().copy_text(discord::REDIRECT.into());
            }
            ui.label(t("3. Copy the Client ID and the Client Secret from that page. The secret is saved only on this PC."));
            let (id, secret) = &mut self.discord;
            for (name, text, hidden) in [("Client ID", id, false), ("Client Secret", secret, true)] {
                ui.horizontal(|ui| {
                    let label = ui.add_sized([100.0, 20.0], egui::Label::new(name));
                    ui.add(egui::TextEdit::singleline(text).password(hidden).desired_width(280.0)).labelled_by(label.id);
                });
            }
            if s.asking_discord {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t("Now click Authorize in Discord."));
                });
                return;
            }
            let ready = self.discord.0.trim() != "" && self.discord.1.trim() != "";
            if ui.add_enabled_ui(ready, |ui| look::main_button(ui, t("Connect"))).inner.clicked() {
                let (id, secret) = (self.discord.0.trim().to_owned(), self.discord.1.trim().to_owned());
                let (state, ctx) = (self.state.clone(), ui.ctx().clone());
                state.lock().unwrap().asking_discord = true;
                std::thread::spawn(move || {
                    let result = discord::connect(&id, &secret);
                    let mut s = state.lock().unwrap();
                    (s.asking_discord, s.error) = (false, result.err().unwrap_or_default());
                    ctx.request_repaint();
                });
            }
        });
    }

    fn set_up_obs(&mut self, ui: &mut egui::Ui, s: &State) {
        self.back(ui, "OBS");
        look::card(ui, false, |ui| {
            if obs::connected() {
                if look::row(ui, |ui| look::pill(ui, t("Connected"), true), |ui| ui.button(t("Disconnect")).clicked()) {
                    obs::disconnect();
                }
                look::note(ui, t("Add the buttons in Pages, under OBS. They work while OBS is open."));
                return;
            }
            ui.label(t("1. In OBS, open Tools, then WebSocket Server Settings."));
            ui.label(t("2. Turn on Enable WebSocket server and click OK."));
            ui.label(t("3. Click Connect here."));
            look::note(ui, t("Connect reads the port and the password from OBS's settings on this PC. The password isn't copied, and never leaves this PC."));
            if s.asking_obs {
                ui.spinner();
                return;
            }
            if look::main_button(ui, t("Connect")).clicked() {
                let (state, ctx) = (self.state.clone(), ui.ctx().clone());
                state.lock().unwrap().asking_obs = true;
                std::thread::spawn(move || {
                    let result = obs::connect();
                    let mut s = state.lock().unwrap();
                    (s.asking_obs, s.error) = (false, result.err().unwrap_or_default());
                    ctx.request_repaint();
                });
            }
        });
    }

    /// Runs something with a file window beside this one.
    fn with_file(&self, ui: &egui::Ui, work: impl FnOnce(&[Device]) -> Result<Box<dyn FnOnce(&mut State)>> + Send + 'static) {
        let (state, ctx) = (self.state.clone(), ui.ctx().clone());
        std::thread::spawn(move || {
            let devices = {
                let mut s = state.lock().unwrap();
                (s.error, s.kept) = Default::default();
                s.devices.clone()
            };
            let result = work(&devices);
            let mut s = state.lock().unwrap();
            match result {
                Ok(change) => change(&mut s),
                Err(e) => s.error = e,
            }
            ctx.request_repaint();
        });
    }

    fn setup(&mut self, ui: &mut egui::Ui, s: &State) {
        look::section(ui, t("Your setup"));
        look::card(ui, false, |ui| {
            let (open, save) = look::row(ui, |ui| _ = ui.label(t("Pages, buttons and settings in one file")), |ui| {
                (ui.button(t("Open a file")).clicked(), ui.button(t("Save")).clicked())
            });
            look::note(ui, t("For another PC, or as a copy. A page from a friend opens here too. Discord's secret and your devices' pairing are never in the file."));
            if !s.kept.is_empty() {
                look::note(ui, say!("Saved: {}", s.kept));
            }
            if save {
                self.with_file(ui, |devices| {
                    let path = backup::save(&Pages::read(), Some(devices), "Second Screen setup.json")?.unwrap_or_default();
                    Ok(Box::new(move |s| s.kept = path))
                });
            }
            if open {
                self.with_file(ui, |devices| {
                    let import = backup::open(devices)?.map(Arc::new);
                    Ok(Box::new(|s| s.import = import))
                });
            }
        });
    }

    /// Shows what an opened file has, and asks.
    fn import(&mut self, ui: &mut egui::Ui, s: &State, import: &Arc<Import>) {
        look::title(ui, if import.whole { t("Open this setup?") } else { t("Add this page?") });
        look::card(ui, false, |ui| {
            ui.label(t("Its buttons can start programs on this PC. Only continue if you trust who made the file, and look at what they do:"));
            for (_, page) in import.pages.all() {
                ui.add_space(6.0);
                look::name(ui, &page.name);
                if !page.programs.is_empty() {
                    look::note(ui, say!("Shows with {}", page.programs.join(", ")));
                }
                for button in &page.buttons {
                    let steps = button.steps.iter().map(|s| s.about()).collect::<Vec<_>>().join("\n");
                    ui.label(&button.name);
                    look::note(ui, steps);
                }
            }
        });
        // Each device may have its own pages: it goes to the one chosen on that screen, else to the first.
        let own = Pages::read().own;
        let device = s.devices.iter().find(|d| d.id == self.editor.device()).or(s.devices.first()).filter(|_| own);
        look::card(ui, false, |ui| {
            if import.whole {
                ui.label(t("This replaces your pages, buttons and settings. Save your own setup first if you want to go back."));
            } else if let Some(d) = device {
                ui.label(say!("The page goes to {}. To choose another device, open Pages first.", d.name));
            }
            ui.horizontal(|ui| {
                let yes = look::main_button(ui, if import.whole { t("Replace my setup") } else { t("Add the page") }).clicked();
                if yes {
                    self.send(Action::Import(import.clone(), device.map(|d| d.id.clone()).unwrap_or_default()));
                }
                if ui.button(t("Cancel")).clicked() || yes {
                    self.state.lock().unwrap().import = None;
                }
            });
        });
    }

    fn this_pc(&mut self, ui: &mut egui::Ui, s: &State) {
        look::section(ui, t("This PC"));
        look::card(ui, false, |ui| {
            ui.spacing_mut().item_spacing.y = 14.0;
            // A sound test has the sound for a moment, which must not be remembered.
            let free = s.running && self.test.is_none();
            let place = ui.add_enabled_ui(free, |ui| look::choices(ui, &place::NAMES.map(|name| t(name).to_owned()), 2, Some(self.seen.0)));
            if let Some(to) = place.inner {
                self.send(Action::Place(to));
            }
            look::note(ui, t("Each place remembers the hotspot, where the sound plays and how the controls look."));
            if look::switch(ui, &mut self.autostart, t("Start with Windows"), "")
                && let Err(e) = system::start_with_windows(self.autostart)
            {
                self.state.lock().unwrap().error = e;
                self.autostart = !self.autostart;
            }
            let about = match (self.want_hotspot, s.hotspot) {
                (_, true) => t("On"),
                (true, false) => t("Not on yet. This PC must be online."),
                (false, false) => t("Off"),
            };
            if look::switch(ui, &mut self.want_hotspot, t("Laptop hotspot"), about) {
                system::set_setting("hotspot", if self.want_hotspot { "on" } else { "" });
            }
            ui.label(t("Language"));
            let names = [t("Like Windows")].into_iter().chain(words::LANGUAGES.map(|(.., name)| name)).map(String::from).collect::<Vec<_>>();
            if let Some(i) = look::choices(ui, &names, 4, Some(self.language)) {
                self.language = i;
                words::choose(i.checked_sub(1));
            }
            let mut give_back = !self.keep_focus;
            if look::switch(ui, &mut give_back, t("After a tap, go back to the window I was using"), "") {
                self.keep_focus = !give_back;
                system::set_setting("keep-taps-focus", if self.keep_focus { "yes" } else { "" });
            }
        });
    }
}

/// Something that has a screen of its own. True when it should open.
fn line(ui: &mut egui::Ui, text: &str, about: &str) -> bool {
    let words = |ui: &mut egui::Ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(text);
            look::note(ui, about);
        });
    };
    look::row(ui, words, |ui| {
        let button = ui.button(t("Change"));
        button.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, say!("Change: {}", text)));
        button.clicked()
    })
}

/// A setting with names, | between them.
fn list(name: &str) -> Vec<String> {
    system::setting(name).split('|').filter(|h| !h.is_empty()).map(Into::into).collect()
}

/// Puts a name in a list or takes it out, and saves the list.
fn flip(list: &mut Vec<String>, name: String, there: bool, setting: &str) {
    list.retain(|n| *n != name);
    if there {
        list.push(name);
    }
    system::set_setting(setting, &list.join("|"));
}

/// A picture of the kind of device its name suggests.
fn picture(d: &Device) -> &'static str {
    if d.name.to_lowercase().contains("phone") { look::PHONE } else { look::TABLET }
}

impl eframe::App for App {
    /// Closing the window ends a running test.
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        self.desk.undo();
        if let Some(end) = self.end_test(None) {
            let _ = act(end);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let s = self.state.lock().unwrap().clone();
        if s.running && s.saved != self.seen {
            // Changed here, on a device or from the icon near the clock. What was read may be old already.
            if s.saved.0 != self.seen.0 {
                self.strips.clear();
            }
            self.seen = s.saved.clone();
            self.sound = system::setting("sound");
            self.want_hotspot = system::setting("hotspot") == "on";
        }
        if s.applied != self.applied {
            self.applied = s.applied;
            self.editor = Editor::new();
            self.extras = EXTRAS.map(|(name, ..)| system::setting(name) == "on");
            self.keep_focus = !system::setting("keep-taps-focus").is_empty();
            self.status = system::setting(status::ON) == "on";
            (self.hidden, self.returning) = (list(media::HIDDEN), list(moves::PROGRAMS));
            self.strips.clear();
            self.taps.clear();
        }
        let margin = egui::Margin { left: 20, right: 6, top: 16, bottom: 0 };
        let frame = egui::Frame::central_panel(ui.style()).inner_margin(margin);
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).id_salt(match &self.page {
                Page::Main => "main",
                Page::Add => "add",
                Page::Device(id) => id,
                Page::Discord => "discord",
                Page::Pages => self.editor.title(),
                Page::Sliders => "sliders",
                Page::Windows => "windows",
                Page::Obs => "obs",
                Page::Speakers => "speakers",
                Page::Desk => "desk",
            }).show(ui, |ui| {
                // Beside the scroll bar, and not wider than reads well.
                ui.set_max_width((ui.available_width() - 14.0).min(760.0));
                ui.spacing_mut().item_spacing.y = 10.0;
                if !s.error.is_empty() {
                    look::card(ui, false, |ui| ui.colored_label(look::palette(ui).bad, &s.error));
                }
                if let Some(import) = &s.import {
                    self.import(ui, &s, import);
                    ui.add_space(16.0);
                    return;
                }
                if self.page != Page::Desk && self.desk.asks() {
                    self.desk.undo();
                }
                self.update(ui, &s);
                if !s.checked {
                    ui.spinner();
                } else if !(s.engine && s.cable) || s.busy {
                    self.parts(ui, &s);
                }
                if s.running {
                    self.requests(ui, &s);
                    self.advice(ui, &s);
                    self.testing(ui, &s);
                    let device = match &self.page {
                        Page::Device(id) => s.devices.iter().find(|d| d.id == *id),
                        _ => None,
                    };
                    match (&self.page, device) {
                        (Page::Add, _) => self.add(ui, &s),
                        (Page::Discord, _) => self.set_up_discord(ui, &s),
                        (Page::Sliders, _) => self.sliders(ui, &s),
                        (Page::Obs, _) => self.set_up_obs(ui, &s),
                        (Page::Windows, _) => self.windows(ui),
                        (Page::Speakers, _) => self.choose_speakers(ui),
                        (Page::Desk, _) => {
                            self.back(ui, t("Your desk"));
                            self.desk.ui(ui, &s.screens);
                        }
                        (Page::Pages, _) => {
                            self.back(ui, self.editor.title());
                            self.editor.ui(ui, &s.devices);
                        }
                        (_, Some(d)) => self.device(ui, &s, d),
                        _ => {
                            self.page = Page::Main;
                            self.devices(ui, &s);
                            self.sound(ui, &s);
                            self.desk_line(ui);
                        }
                    }
                } else if s.checked && s.engine {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(t("Starting…"));
                    });
                }
                if !s.running || self.page == Page::Main {
                    self.controls(ui);
                    self.extra_buttons(ui);
                    self.this_pc(ui, &s);
                    self.setup(ui, &s);
                    let quit = look::row(ui, |ui| look::note(ui, say!("Version {}", update::VERSION)), |ui| {
                        let about = t("Stops all screens. Closing the window keeps them running.");
                        ui.button(format!("{}  {}", look::POWER, t("Quit"))).on_hover_text(about).clicked()
                    });
                    if quit {
                        std::process::exit(tray::QUIT);
                    }
                    look::note(ui, t("Closing this window keeps the screens running. Quit stops them."));
                }
                ui.add_space(16.0);
            });
        });
    }
}

pub fn run() {
    let (pixels, size) = icon();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([600.0, 690.0])
            .with_min_inner_size([460.0, 400.0])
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
        look::set_up(&cc.egui_ctx);
        Ok(Box::new(App {
            page: Page::Main,
            state,
            actions,
            pins: HashMap::new(),
            forget: None,
            sound: system::setting("sound"),
            autostart: system::starts_with_windows(),
            extras: EXTRAS.map(|(name, ..)| system::setting(name) == "on"),
            discord: Default::default(),
            status: system::setting(status::ON) == "on",
            keep_focus: !system::setting("keep-taps-focus").is_empty(),
            language: words::chosen().map_or(0, |i| i + 1),
            want_hotspot: system::setting("hotspot") == "on",
            seen: (place::now(), system::setting("sound"), system::setting("hotspot")),
            editor: Editor::new(),
            desk: DeskView::default(),
            hidden: list(media::HIDDEN),
            returning: list(moves::PROGRAMS),
            open: vec![],
            speakers: vec![],
            skipped: list(audio::SKIPPED),
            applied: 0,
            store: 0,
            strips: HashMap::new(),
            taps: HashMap::new(),
            test: None,
            advice: None,
        }))
    }));
}
