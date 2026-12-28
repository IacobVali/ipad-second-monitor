//! Where the user sets up the controls' pages.
use crate::words::t;
use crate::say;
use crate::{
    backup, front, look, obs::{self, Obs}, picture,
    engine::Device,
    pages::{self, Button, COLORS, Does, GRID, HELD, Icon, LARGEST, MOST, Page, Pages, STEPS, SYMBOLS, WAIT},
    record::Recorder,
    switches, timer,
};
use eframe::egui::{self, accesskit::Role};
use std::sync::{Arc, Mutex};

/// What is being added to a page or to a button.
enum New {
    App { search: String },
    Keys { name: String, held: [bool; 4], key: usize, record: Option<Recorder> },
    Link { name: String, what: String },
    Switch,
    Obs,
    Timer { name: String, minutes: u64 },
    /// A program that brings the page to the front.
    Program,
}

/// A page, and a button on it.
type At = (usize, Option<usize>);
/// A chosen file, for which device's pages and where.
type Chosen = (String, At, Result<String, String>);

pub struct Editor {
    pages: Pages,
    /// Whose pages to change, when each device has its own.
    device: String,
    /// The button that is open.
    open: Option<(usize, usize)>,
    adding: Option<(At, New)>,
    /// The button being dragged: its page and place.
    dragged: Option<(usize, usize)>,
    /// The button that the keys moved, which keeps the focus.
    focused: Option<(usize, usize)>,
    /// The PC's apps, read once.
    apps: Arc<Mutex<Option<Arc<Vec<Button>>>>>,
    /// The programs with a window.
    programs: Vec<String>,
    /// From Windows' window for choosing files.
    chosen: Arc<Mutex<Option<Chosen>>>,
    error: String,
    keys: Vec<(String, u16)>,
}

/// A button that is only a symbol, with a name for who can't see it.
fn symbol(ui: &mut egui::Ui, on: bool, symbol: &str, about: String) -> bool {
    let button = ui.add_enabled(on, egui::Button::new(symbol)).on_hover_text(&about);
    button.widget_info(|| egui::WidgetInfo::labeled(Role::Button, on, &about));
    button.clicked()
}

fn field(ui: &mut egui::Ui, name: &str, text: &mut String, hint: &str) {
    ui.horizontal(|ui| {
        let label = ui.add_sized([70.0, 20.0], egui::Label::new(name));
        let field = egui::TextEdit::singleline(text).hint_text(hint).desired_width(300.0).margin(egui::vec2(8.0, 6.0));
        ui.add(field).labelled_by(label.id);
    });
}

/// A timer's minutes, to drag or to type.
fn length(ui: &mut egui::Ui, minutes: &mut u64) {
    let field = egui::DragValue::new(minutes).range(1..=timer::LONGEST).speed(0.2);
    ui.add(field).widget_info(|| egui::WidgetInfo::labeled(Role::SpinButton, true, t("Minutes")));
    ui.label(t("minutes"));
}

fn numbers(ui: &mut egui::Ui, id: impl std::hash::Hash + std::fmt::Debug, about: &str, most: usize, now: &mut usize) {
    let list = egui::ComboBox::from_id_salt(id).width(56.0).selected_text(now.to_string());
    list.show_ui(ui, |ui| {
        for n in 1..=most {
            ui.selectable_value(now, n, n.to_string());
        }
    }).response.widget_info(|| egui::WidgetInfo::labeled(Role::ComboBox, true, about));
}

/// Where a dragged row goes: past each row whose middle the pointer has passed.
fn landing(middles: &[f32], from: usize, pointer: f32) -> usize {
    let above = middles[..from].iter().filter(|m| pointer < **m).count();
    let below = middles[from + 1..].iter().filter(|m| pointer > **m).count();
    from + below - above
}

/// What Windows can open: an address without its beginning is a website.
fn whole(what: &str) -> String {
    let what = what.trim().trim_matches('"');
    if what.contains(':') || what.starts_with('\\') { what.into() } else { format!("https://{what}") }
}

impl Editor {
    pub fn new() -> Self {
        let pages = Pages::read();
        pages.clean();
        Self {
            pages, device: String::new(), open: None, adding: None, dragged: None, focused: None, apps: Default::default(), programs: vec![],
            chosen: Default::default(), error: String::new(), keys: pages::keys(),
        }
    }

    /// Whose pages were open last.
    pub fn device(&self) -> &str {
        &self.device
    }

    pub fn title(&self) -> &'static str {
        if self.open.is_some() { t("Button") } else { t("Pages") }
    }

    /// Leaves the open button. False when there is none.
    pub fn close(&mut self) -> bool {
        (self.adding, self.error) = (None, String::new());
        self.open.take().is_some()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, devices: &[Device]) {
        let before = self.pages.clone();
        self.take_chosen();
        if !self.error.is_empty() {
            look::card(ui, false, |ui| ui.colored_label(look::palette(ui).bad, &self.error));
        }
        let button = self.open.and_then(|(page, i)| self.pages.of(&self.device).get(page)?.buttons.get(i).cloned());
        if let (Some(at), Some(button)) = (self.open, button) {
            self.button(ui, at, button);
        } else {
            self.open = None;
            self.list(ui, devices);
        }
        if self.pages != before {
            self.pages.save();
        }
    }

    fn list(&mut self, ui: &mut egui::Ui, devices: &[Device]) {
        self.choices(ui, devices);
        let device = self.device.clone();
        let list = self.pages.of(&device).to_vec();
        for (at, page) in list.iter().enumerate() {
            look::card(ui, false, |ui| self.page(ui, &device, at, page));
        }
        if list.len() < MOST {
            if look::main_button(ui, &format!("{}  {}", look::ADD, t("Add a page"))).clicked() {
                let name = say!("Page {}", list.len() + 1);
                self.pages.edit(&device).push(Page { name, grid: GRID, programs: vec![], buttons: vec![] });
            }
        } else {
            look::note(ui, say!("{} pages is the most that fit.", MOST));
        }
    }

    /// Puts a file chosen in Windows' window where it belongs, if that is still there.
    fn take_chosen(&mut self) {
        let Some((device, (page, button), file)) = self.chosen.lock().unwrap().take() else { return };
        let file = match file {
            Ok(file) => file,
            Err(error) => {
                self.error = error;
                return;
            }
        };
        if device != self.device || page >= self.pages.of(&device).len() {
            return;
        }
        let page = &mut self.pages.edit(&device)[page];
        match button {
            None if !page.programs.contains(&file) => page.programs.push(file),
            Some(i) if i < page.buttons.len() => page.buttons[i].icon = Icon::Picture(file),
            _ => {}
        }
    }

    /// Opens Windows' window for choosing a file: a program for a page, or a picture for a button.
    fn choose(&mut self, ctx: &egui::Context, at: At) {
        self.error.clear();
        let (chosen, device, ctx) = (self.chosen.clone(), self.device.clone(), ctx.clone());
        std::thread::spawn(move || {
            let program = at.1.is_none();
            let Some(path) = picture::choose(if program { picture::Files::Program } else { picture::Files::Picture }) else { return };
            let file = if program { Ok(crate::media::file(&path)) } else { picture::keep(&path) };
            *chosen.lock().unwrap() = Some((device, at, file));
            ctx.request_repaint();
        });
    }

    /// Saves one page in a file, for a friend.
    fn share(&mut self, ctx: &egui::Context, at: usize, page: &Page) {
        self.error.clear();
        let (chosen, device, page, ctx) = (self.chosen.clone(), self.device.clone(), page.clone(), ctx.clone());
        std::thread::spawn(move || {
            if let Err(error) = backup::save(&Pages::only(&page), None, &format!("{}.json", page.name)) {
                *chosen.lock().unwrap() = Some((device, (at, None), Err(error)));
                ctx.request_repaint();
            }
        });
    }

    fn choices(&mut self, ui: &mut egui::Ui, devices: &[Device]) {
        look::card(ui, false, |ui| {
            ui.label(t("Change the page with"));
            let ways = [(true, false), (false, true), (true, true)];
            let on = ways.iter().position(|way| *way == (self.pages.tabs, self.pages.swipe));
            if let Some(i) = look::choices(ui, &[t("Page buttons"), t("Swiping"), t("Both")].map(String::from), 3, on) {
                (self.pages.tabs, self.pages.swipe) = ways[i];
            }
            look::note(ui, t("The grid of a page is for the full-screen controls. Beside a monitor, the buttons are in one row or two columns."));
            ui.add_space(6.0);
            let about = t("Off: all devices show the same pages.");
            if look::switch(ui, &mut self.pages.own, t("Each device has its own pages"), about) {
                self.adding = None;
            }
            if self.pages.own {
                if !devices.iter().any(|d| d.id == self.device) {
                    self.device = devices.first().map(|d| d.id.clone()).unwrap_or_default();
                }
                let names: Vec<_> = devices.iter().map(|d| d.name.clone()).collect();
                let on = devices.iter().position(|d| d.id == self.device);
                if let Some(i) = look::choices(ui, &names, 3, on) {
                    (self.device, self.adding) = (devices[i].id.clone(), None);
                }
            }
        });
    }

    fn page(&mut self, ui: &mut egui::Ui, device: &str, at: usize, page: &Page) {
        let mut name = page.name.clone();
        let (remove, share) = look::row(ui, |ui| {
            let label = ui.label(t("Page"));
            let field = egui::TextEdit::singleline(&mut name).char_limit(24).desired_width(200.0);
            ui.add(field.margin(egui::vec2(8.0, 6.0))).labelled_by(label.id);
        }, |ui| {
            let remove = symbol(ui, true, look::DELETE, say!("Remove the page {}", page.name));
            (remove, symbol(ui, true, look::SHARE, say!("Save the page {} in a file, for a friend", page.name)))
        });
        if share {
            self.share(ui.ctx(), at, page);
        }
        if remove {
            self.pages.edit(device).remove(at);
            self.adding = None;
            return;
        }
        if name != page.name {
            self.pages.edit(device)[at].name = name;
        }
        ui.horizontal(|ui| {
            ui.label(t("Grid"));
            for (side, about) in [t("across"), t("down")].into_iter().enumerate() {
                let mut count = page.grid[side];
                numbers(ui, (at, side), &say!("Buttons {}", about), LARGEST[side], &mut count);
                ui.label(about);
                if count != page.grid[side] {
                    self.pages.edit(device)[at].grid[side] = count;
                }
            }
        });
        for (i, program) in page.programs.iter().enumerate() {
            let text = say!("Shows while {} is in front", program.trim_end_matches(".exe"));
            if look::row(ui, |ui| look::note(ui, text), |ui| symbol(ui, true, look::DELETE, say!("Don't follow {}", program))) {
                self.pages.edit(device)[at].programs.remove(i);
                return;
            }
        }
        let mut middles = vec![];
        for (i, button) in page.buttons.iter().enumerate() {
            let top = ui.cursor().top();
            let about = button.steps.iter().map(|s| self.about(s)).collect::<Vec<_>>().join(", ");
            let mut moved = None;
            let (edit, remove) = look::row(ui, |ui| {
                moved = self.grip(ui, (at, i), page.buttons.len(), &button.name);
                ui.label(if button.name.is_empty() { t("No name") } else { &button.name });
                ui.add(egui::Label::new(egui::RichText::new(about).size(12.0).color(look::palette(ui).quiet)).truncate());
            }, |ui| {
                let remove = symbol(ui, true, look::DELETE, say!("Remove {}", button.name));
                (symbol(ui, true, look::EDIT, say!("Change {}", button.name)), remove)
            });
            middles.push((top + ui.min_rect().bottom()) / 2.0);
            let buttons = &mut self.pages.edit(device)[at].buttons;
            if remove {
                buttons.remove(i);
                return;
            }
            if let Some(to) = moved {
                buttons.swap(i, to);
                self.focused = Some((at, to));
                return;
            }
            if edit {
                (self.open, self.adding) = (Some((at, i)), None);
                self.read_apps(ui.ctx());
                return;
            }
        }
        if let (Some((_, from)), Some(pointer)) = (self.dragged.filter(|(p, _)| *p == at), ui.input(|i| i.pointer.hover_pos())) {
            let to = landing(&middles, from, pointer.y);
            if to != from {
                let buttons = &mut self.pages.edit(device)[at].buttons;
                let button = buttons.remove(from);
                buttons.insert(to, button);
                self.dragged = Some((at, to));
            }
        }
        if self.adding.as_ref().is_some_and(|(to, _)| *to == (at, None)) {
            ui.separator();
            if matches!(self.adding, Some((_, New::Program))) {
                self.program(ui, device, at);
            } else if let Some((name, does)) = self.add(ui) {
                self.pages.edit(device)[at].buttons.push(Button::new(&name, does));
            }
            return;
        }
        self.adders(ui, (at, None));
        if ui.button(format!("{}  {}", look::ADD, t("Show with a program"))).clicked() {
            self.programs = front::open();
            self.adding = Some(((at, None), New::Program));
        }
    }

    /// The handle to drag a button by. The arrow keys work too: where it goes then.
    fn grip(&mut self, ui: &mut egui::Ui, at: (usize, usize), count: usize, name: &str) -> Option<usize> {
        let color = if self.dragged == Some(at) { look::palette(ui).accent } else { look::palette(ui).quiet };
        let grip = egui::Button::new(egui::RichText::new(look::GRIP).color(color)).sense(egui::Sense::click_and_drag());
        let about = say!("Move {}: drag it, or use the up and down keys", name);
        let grip = ui.add(grip).on_hover_cursor(egui::CursorIcon::Grab).on_hover_text(&about);
        grip.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, &about));
        if grip.drag_started() {
            (self.dragged, self.adding) = (Some(at), None);
        }
        // The dragged one changes its place, so any row can see the end.
        if !ui.input(|i| i.pointer.any_down()) {
            self.dragged = None;
        }
        if self.focused == Some(at) {
            self.focused = None;
            grip.request_focus();
            return None;
        }
        if !grip.has_focus() {
            return None;
        }
        let keys = egui::EventFilter { vertical_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(grip.id, keys));
        let (up, down) = ui.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown)));
        if up { at.1.checked_sub(1) } else { (down && at.1 + 1 < count).then_some(at.1 + 1) }
    }

    /// One button's name, looks and steps.
    fn button(&mut self, ui: &mut egui::Ui, (page, i): (usize, usize), mut button: Button) {
        let before = button.clone();
        look::card(ui, false, |ui| {
            field(ui, t("Name"), &mut button.name, "");
            ui.add_space(6.0);
            ui.label(t("Color"));
            ui.horizontal_wrapped(|ui| {
                for (c, (name, color)) in COLORS.iter().enumerate() {
                    if look::pick(ui, Some(*color), "", button.color == c, t(name)) {
                        button.color = c;
                    }
                }
            });
            ui.add_space(6.0);
            ui.label(t("Icon"));
            let on = match button.icon {
                Icon::Own => 0,
                Icon::Symbol(_) => 1,
                Icon::Picture(_) => 2,
            };
            match look::choices(ui, &[t("Automatic"), t("Symbol"), t("My picture")].map(String::from), 3, Some(on)) {
                Some(0) => button.icon = Icon::Own,
                Some(1) if on != 1 => button.icon = Icon::Symbol(SYMBOLS[0].0),
                Some(2) => self.choose(ui.ctx(), (page, Some(i))),
                _ => {}
            }
            match button.icon {
                Icon::Own => look::note(ui, t("The app's own icon, or a symbol for what the button does.")),
                Icon::Symbol(now) => _ = ui.horizontal_wrapped(|ui| {
                    for (symbol, name) in SYMBOLS {
                        if look::pick(ui, None, &symbol.to_string(), now == symbol, t(name)) {
                            button.icon = Icon::Symbol(symbol);
                        }
                    }
                }),
                Icon::Picture(_) => look::note(ui, t("The app keeps a small copy. Click My picture to choose another.")),
            }
        });
        look::card(ui, false, |ui| {
            look::name(ui, t("When you tap it"));
            let mut change = None;
            for (n, step) in button.steps.iter_mut().enumerate() {
                let about = self.about(step);
                let (up, remove) = look::row(ui, |ui| {
                    ui.label(format!("{}.", n + 1));
                    if let Does::Timer(minutes) = step {
                        ui.label(t("Timer"));
                        length(ui, minutes);
                    } else if let Does::Wait(seconds) = step {
                        let mut now = *seconds as usize;
                        ui.label(t("Wait"));
                        numbers(ui, ("wait", n), t("Seconds to wait"), WAIT as usize, &mut now);
                        ui.label(t("seconds"));
                        *seconds = now as u64;
                    } else {
                        ui.add(egui::Label::new(&about).truncate());
                    }
                }, |ui| {
                    let remove = symbol(ui, true, look::DELETE, say!("Remove step {}", n + 1));
                    (symbol(ui, n > 0, look::UP, say!("Move step {} up", n + 1)), remove)
                });
                if up || remove {
                    change = Some((n, remove));
                }
            }
            match change {
                Some((n, true)) => _ = button.steps.remove(n),
                Some((n, false)) => button.steps.swap(n, n - 1),
                None => {}
            }
            if button.steps.is_empty() {
                look::note(ui, t("Nothing yet. Add what it should do."));
            }
            if button.asks() {
                look::note(ui, t("Asks for a second tap, because it can disconnect a device that uses this PC's hotspot."));
            }
            if self.adding.is_some() {
                ui.separator();
                if let Some((_, does)) = self.add(ui) {
                    button.steps.push(does);
                    self.adding = None;
                }
            } else if button.steps.len() < STEPS {
                ui.add_space(4.0);
                self.adders(ui, (page, Some(i)));
                if ui.button(format!("{}  {}", look::ADD, t("Wait"))).clicked() {
                    button.steps.push(Does::Wait(1));
                }
                look::note(ui, t("Steps run one after another. After an app, add a wait before a shortcut for it."));
            } else {
                look::note(ui, say!("{} steps is the most.", STEPS));
            }
        });
        if button != before {
            let device = self.device.clone();
            self.pages.edit(&device)[page].buttons[i] = button;
        }
    }

    fn about(&self, does: &Does) -> String {
        match does {
            Does::Open(what) if what.starts_with("shell:") => {
                let apps = self.apps.lock().unwrap();
                let app = apps.iter().flat_map(|a| a.iter()).find(|a| a.steps.first() == Some(does));
                app.map_or(t("Open an app").into(), |a| say!("Open {}", a.name))
            }
            _ => does.about(),
        }
    }

    /// The buttons that begin a new button, or a new step.
    fn adders(&mut self, ui: &mut egui::Ui, at: At) {
        ui.horizontal_wrapped(|ui| {
            for (name, new) in [
                (t("App"), New::App { search: String::new() }),
                (t("Shortcut"), New::Keys { name: String::new(), held: [true, false, false, false], key: 0, record: None }),
                (t("Website or file"), New::Link { name: String::new(), what: String::new() }),
                (t("Switch"), New::Switch),
                (t("Timer"), New::Timer { name: String::new(), minutes: 25 }),
                ("OBS", New::Obs),
            ] {
                if matches!(new, New::Obs) && !obs::connected() {
                    continue;
                }
                if ui.button(format!("{}  {name}", look::ADD)).clicked() {
                    self.adding = Some((at, new));
                    self.read_apps(ui.ctx());
                }
            }
        });
    }

    /// Windows takes a moment to list them.
    fn read_apps(&self, ctx: &egui::Context) {
        if self.apps.lock().unwrap().is_none() {
            let (apps, ctx) = (self.apps.clone(), ctx.clone());
            std::thread::spawn(move || {
                let list = pages::apps().unwrap_or_default();
                *apps.lock().unwrap() = Some(Arc::new(list));
                ctx.request_repaint();
            });
        }
    }

    /// Choosing the program that brings a page to the front.
    fn program(&mut self, ui: &mut egui::Ui, device: &str, at: usize) {
        ui.label(t("Show this page while a program is in front:"));
        let mut picked = None;
        ui.horizontal_wrapped(|ui| {
            for name in &self.programs {
                if ui.button(name.trim_end_matches(".exe")).clicked() {
                    picked = Some(name.clone());
                }
            }
        });
        look::note(ui, t("These are open now. When you leave the program, the page from before comes back."));
        ui.horizontal(|ui| {
            if ui.button(t("Choose a file")).clicked() {
                self.choose(ui.ctx(), (at, None));
                self.adding = None;
            }
            if ui.button(t("Cancel")).clicked() {
                self.adding = None;
            }
        });
        if let Some(name) = picked {
            let programs = &mut self.pages.edit(device)[at].programs;
            if !programs.contains(&name) {
                programs.push(name);
            }
            self.adding = None;
        }
    }

    /// The new button's name and what it does, once the user has made it.
    fn add(&mut self, ui: &mut egui::Ui) -> Option<(String, Does)> {
        let ((_, step), new) = self.adding.as_mut()?;
        // A step needs no name of its own.
        let named = step.is_none();
        let (mut made, mut close) = (None, false);
        match new {
            New::App { search } => {
                field(ui, t("Find"), search, t("Name of the app"));
                let apps = self.apps.lock().unwrap().clone();
                let Some(apps) = apps else {
                    ui.spinner();
                    return None;
                };
                let wanted = search.trim().to_lowercase();
                let found: Vec<_> = apps.iter().filter(|a| a.name.to_lowercase().contains(&wanted)).collect();
                egui::ScrollArea::vertical().max_height(220.0).id_salt("apps").show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for app in &found {
                        if ui.button(&app.name).clicked() {
                            made = app.steps.first().map(|does| (app.name.clone(), does.clone()));
                        }
                    }
                });
                if found.is_empty() {
                    look::note(ui, t("Not found. For a program that isn't in the Start menu, use Website or file."));
                }
                close = ui.button(t("Done")).clicked();
            }
            New::Keys { name, held, key, record } => {
                if let Some(heard) = record.as_ref().and_then(Recorder::done) {
                    *record = None;
                    if let Some((with, code)) = heard {
                        *held = with;
                        *key = self.keys.iter().position(|(_, c)| *c == code).unwrap_or(*key);
                    }
                }
                // The keyboard belongs to whatever the user goes to.
                if !ui.input(|i| i.focused) {
                    *record = None;
                }
                ui.horizontal(|ui| {
                    if record.is_some() {
                        ui.spinner();
                        ui.label(t("Press the keys now. Esc stops."));
                    } else if ui.button(format!("{}  {}", look::KEYBOARD, t("Record"))).clicked() {
                        let ctx = ui.ctx().clone();
                        *record = Recorder::start(move || ctx.request_repaint());
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let line = egui::Stroke::new(1.0, look::palette(ui).quiet);
                    ui.visuals_mut().widgets.inactive.bg_stroke = line;
                    for (on, (name, _)) in held.iter_mut().zip(HELD) {
                        ui.checkbox(on, name);
                    }
                    ui.label("+");
                    let list = egui::ComboBox::from_id_salt("key").selected_text(&self.keys[*key].0);
                    list.show_ui(ui, |ui| {
                        for (i, (name, _)) in self.keys.iter().enumerate() {
                            ui.selectable_value(key, i, name);
                        }
                    }).response.widget_info(|| egui::WidgetInfo::labeled(Role::ComboBox, true, t("Key")));
                });
                let names = held.iter().zip(HELD).filter(|(on, _)| **on).map(|(_, (name, _))| name);
                let keys = names.chain([self.keys[*key].0.as_str()]).collect::<Vec<_>>().join("+");
                if named {
                    field(ui, t("Name"), name, &keys);
                }
                look::note(ui, t("Goes to the window you're using on the PC, unless that one runs as administrator."));
                ui.horizontal(|ui| {
                    if look::main_button(ui, t("Add")).clicked() {
                        let name = if name.trim().is_empty() { keys.clone() } else { name.trim().into() };
                        made = Some((name, Does::Keys(keys)));
                    }
                    close = made.is_some() || ui.button(t("Cancel")).clicked();
                });
            }
            New::Link { name, what } => {
                field(ui, t("Address"), what, t("example.com or C:\\folder\\file"));
                if named {
                    field(ui, t("Name"), name, "");
                }
                ui.horizontal(|ui| {
                    let ready = !what.trim().is_empty() && (!named || !name.trim().is_empty());
                    if ui.add_enabled_ui(ready, |ui| look::main_button(ui, t("Add"))).inner.clicked() {
                        made = Some((name.trim().into(), Does::Open(whole(what))));
                    }
                    close = made.is_some() || ui.button(t("Cancel")).clicked();
                });
            }
            New::Switch => {
                ui.horizontal_wrapped(|ui| {
                    for (switch, _, name) in switches::ALL {
                        if ui.button(t(name)).clicked() {
                            made = Some((t(name).into(), Does::Switch(switch)));
                        }
                    }
                });
                look::note(ui, t("Sound here plays the PC's sound on the device you tap, while it is open as a display. Away off means Home. Microphone mutes it for every program. Window here sends the window you're using to the device, and back with a second tap. Next speaker changes where the PC's own sound plays. A switch is blue while it's on, a muted microphone red."));
                close = made.is_some() || ui.button(t("Cancel")).clicked();
            }
            New::Obs => {
                let scenes = obs::now().map(|s| s.scenes);
                ui.horizontal_wrapped(|ui| {
                    for (what, _, name) in obs::ALL {
                        if ui.button(t(name)).clicked() {
                            made = Some((t(name).into(), Does::Obs(what)));
                        }
                    }
                });
                if let Some(scenes) = &scenes {
                    ui.label(t("Scenes"));
                    ui.horizontal_wrapped(|ui| {
                        for scene in scenes {
                            if ui.button(scene).clicked() {
                                made = Some((scene.clone(), Does::Obs(Obs::Scene(scene.clone()))));
                            }
                        }
                    });
                } else {
                    look::note(ui, t("Open OBS to see its scenes here."));
                }
                // OBS can open or change its scenes meanwhile.
                ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                look::note(ui, t("Red while recording or streaming, blue for the scene that shows. Stream needs a second tap to start and to stop."));
                close = made.is_some() || ui.button(t("Cancel")).clicked();
            }
            New::Timer { name, minutes } => {
                ui.horizontal(|ui| length(ui, minutes));
                let usual = say!("{} min", minutes);
                if named {
                    field(ui, t("Name"), name, &usual);
                }
                look::note(ui, t("Counts down on the button, then rings where the PC's sound plays. Tap twice to stop it early."));
                ui.horizontal(|ui| {
                    if look::main_button(ui, t("Add")).clicked() {
                        let name = if name.trim().is_empty() { usual } else { name.trim().into() };
                        made = Some((name, Does::Timer(*minutes)));
                    }
                    close = made.is_some() || ui.button(t("Cancel")).clicked();
                });
            }
            New::Program => {}
        }
        if close {
            self.adding = None;
        }
        made
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_dragged_button_lands_where_the_pointer_is() {
        let middles = [10.0, 30.0, 50.0, 70.0];
        let to = |from, y| super::landing(&middles, from, y);
        assert_eq!([to(1, 30.0), to(1, 55.0), to(0, 100.0), to(3, 0.0), to(2, 25.0)], [1, 2, 3, 0, 1]);
    }

    #[test]
    fn a_bare_address_is_a_website() {
        assert_eq!(super::whole(" example.com "), "https://example.com");
        for same in ["https://example.com", r"C:\Games\game.exe", r"\\server\share"] {
            assert_eq!(super::whole(same), same);
        }
        assert_eq!(super::whole(r#""C:\a b.exe""#), r"C:\a b.exe");
    }
}
