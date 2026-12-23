//! Where the user sets up the controls' pages.
use crate::{engine::Device, look, pages::{self, Button, Does, GRID, HELD, LARGEST, MOST, Page, Pages}};
use eframe::egui::{self, accesskit::Role};
use std::sync::{Arc, Mutex};

/// What is being added to a page.
enum New {
    App { search: String },
    Keys { name: String, held: [bool; 4], key: usize },
    Link { name: String, what: String },
}

pub struct Editor {
    pages: Pages,
    /// Whose pages to change, when each device has its own.
    device: String,
    adding: Option<(usize, New)>,
    /// The PC's apps, read once.
    apps: Arc<Mutex<Option<Arc<Vec<Button>>>>>,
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

/// What Windows can open: an address without its beginning is a website.
fn whole(what: &str) -> String {
    let what = what.trim().trim_matches('"');
    if what.contains(':') || what.starts_with('\\') { what.into() } else { format!("https://{what}") }
}

impl Editor {
    pub fn new() -> Self {
        Self { pages: Pages::read(), device: String::new(), adding: None, apps: Default::default(), keys: pages::keys() }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, devices: &[Device]) {
        let before = self.pages.clone();
        self.choices(ui, devices);
        let device = self.device.clone();
        let list = self.pages.of(&device).to_vec();
        for (at, page) in list.iter().enumerate() {
            look::card(ui, false, |ui| self.page(ui, &device, at, page));
        }
        if list.len() < MOST {
            if look::main_button(ui, &format!("{}  Add a page", look::ADD)).clicked() {
                let name = format!("Page {}", list.len() + 1);
                self.pages.edit(&device).push(Page { name, grid: GRID, buttons: vec![] });
            }
        } else {
            look::note(ui, format!("{MOST} pages is the most that fit."));
        }
        if self.pages != before {
            self.pages.save();
        }
    }

    fn choices(&mut self, ui: &mut egui::Ui, devices: &[Device]) {
        look::card(ui, false, |ui| {
            ui.label("Change the page with");
            let ways = [(true, false), (false, true), (true, true)];
            let on = ways.iter().position(|way| *way == (self.pages.tabs, self.pages.swipe));
            if let Some(i) = look::choices(ui, &["Page buttons", "Swiping", "Both"].map(String::from), 3, on) {
                (self.pages.tabs, self.pages.swipe) = ways[i];
            }
            look::note(ui, "The grid of a page is for the full-screen controls. Beside a monitor, the buttons are in one row or two columns.");
            ui.add_space(6.0);
            let about = "Off: all devices show the same pages.";
            if look::switch(ui, &mut self.pages.own, "Each device has its own pages", about) {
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
        let remove = look::row(ui, |ui| {
            let label = ui.label("Page");
            let field = egui::TextEdit::singleline(&mut name).char_limit(24).desired_width(200.0);
            ui.add(field.margin(egui::vec2(8.0, 6.0))).labelled_by(label.id);
        }, |ui| symbol(ui, true, look::DELETE, format!("Remove the page {}", page.name)));
        if remove {
            self.pages.edit(device).remove(at);
            self.adding = None;
            return;
        }
        if name != page.name {
            self.pages.edit(device)[at].name = name;
        }
        ui.horizontal(|ui| {
            ui.label("Grid");
            for (side, about) in ["across", "down"].into_iter().enumerate() {
                let mut count = page.grid[side];
                let list = egui::ComboBox::from_id_salt((at, side)).width(56.0).selected_text(count.to_string());
                list.show_ui(ui, |ui| {
                    for n in 1..=LARGEST[side] {
                        ui.selectable_value(&mut count, n, n.to_string());
                    }
                }).response.widget_info(|| egui::WidgetInfo::labeled(Role::ComboBox, true, format!("Buttons {about}")));
                ui.label(about);
                if count != page.grid[side] {
                    self.pages.edit(device)[at].grid[side] = count;
                }
            }
        });
        for (i, button) in page.buttons.iter().enumerate() {
            let mut name = button.name.clone();
            let about = match &button.does {
                Does::Open(what) if what.starts_with("shell:") => "App",
                Does::Open(what) | Does::Keys(what) => what,
            };
            let (up, remove) = look::row(ui, |ui| {
                let field = egui::TextEdit::singleline(&mut name).desired_width(170.0).margin(egui::vec2(8.0, 6.0));
                let field = ui.add(field);
                field.widget_info(|| egui::WidgetInfo::labeled(Role::TextInput, true, format!("Name of button {}", i + 1)));
                ui.add(egui::Label::new(egui::RichText::new(about).size(12.0).color(look::palette(ui).quiet)).truncate());
            }, |ui| {
                let remove = symbol(ui, true, look::DELETE, format!("Remove {}", button.name));
                (symbol(ui, i > 0, look::UP, format!("Move {} up", button.name)), remove)
            });
            let buttons = &mut self.pages.edit(device)[at].buttons;
            if name != button.name {
                buttons[i].name = name;
            }
            if remove {
                buttons.remove(i);
                return;
            }
            if up {
                buttons.swap(i, i - 1);
                return;
            }
        }
        if self.adding.as_ref().is_some_and(|(page, _)| *page == at) {
            ui.separator();
            if let Some(button) = self.add(ui) {
                self.pages.edit(device)[at].buttons.push(button);
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(format!("{}  App", look::ADD)).clicked() {
                self.adding = Some((at, New::App { search: String::new() }));
                self.read_apps(ui.ctx());
            }
            if ui.button(format!("{}  Shortcut", look::ADD)).clicked() {
                self.adding = Some((at, New::Keys { name: String::new(), held: [true, false, false, false], key: 0 }));
            }
            if ui.button(format!("{}  Website or file", look::ADD)).clicked() {
                self.adding = Some((at, New::Link { name: String::new(), what: String::new() }));
            }
        });
    }

    /// Windows takes a moment to list them.
    fn read_apps(&self, ctx: &egui::Context) {
        if self.apps.lock().unwrap().is_none() {
            let (apps, ctx) = (self.apps.clone(), ctx.clone());
            std::thread::spawn(move || {
                *apps.lock().unwrap() = Some(Arc::new(pages::apps().unwrap_or_default()));
                ctx.request_repaint();
            });
        }
    }

    /// The new button, once the user has made it.
    fn add(&mut self, ui: &mut egui::Ui) -> Option<Button> {
        let (_, new) = self.adding.as_mut()?;
        let (mut made, mut close) = (None, false);
        match new {
            New::App { search } => {
                field(ui, "Find", search, "Name of the app");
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
                            made = Some((*app).clone());
                        }
                    }
                });
                if found.is_empty() {
                    look::note(ui, "Not found. For a program that isn't in the Start menu, use Website or file.");
                }
                close = ui.button("Done").clicked();
            }
            New::Keys { name, held, key } => {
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
                    }).response.widget_info(|| egui::WidgetInfo::labeled(Role::ComboBox, true, "Key"));
                });
                let names = held.iter().zip(HELD).filter(|(on, _)| **on).map(|(_, (name, _))| name);
                let keys = names.chain([self.keys[*key].0.as_str()]).collect::<Vec<_>>().join("+");
                field(ui, "Name", name, &keys);
                look::note(ui, "Goes to the window you're using on the PC, unless that one runs as administrator.");
                ui.horizontal(|ui| {
                    if look::main_button(ui, "Add").clicked() {
                        let name = if name.trim().is_empty() { keys.clone() } else { name.trim().into() };
                        made = Some(Button { name, does: Does::Keys(keys) });
                    }
                    close = made.is_some() || ui.button("Cancel").clicked();
                });
            }
            New::Link { name, what } => {
                field(ui, "Address", what, r"example.com or C:\folder\file");
                field(ui, "Name", name, "");
                ui.horizontal(|ui| {
                    let ready = !what.trim().is_empty() && !name.trim().is_empty();
                    if ui.add_enabled_ui(ready, |ui| look::main_button(ui, "Add")).inner.clicked() {
                        made = Some(Button { name: name.trim().into(), does: Does::Open(whole(what)) });
                    }
                    close = made.is_some() || ui.button("Cancel").clicked();
                });
            }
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
    fn a_bare_address_is_a_website() {
        assert_eq!(super::whole(" example.com "), "https://example.com");
        for same in ["https://example.com", r"C:\Games\game.exe", r"\\server\share"] {
            assert_eq!(super::whole(same), same);
        }
        assert_eq!(super::whole(r#""C:\a b.exe""#), r"C:\a b.exe");
    }
}
