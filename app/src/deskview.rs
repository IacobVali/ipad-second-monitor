//! The "Your desk" screen: where the screens stand and how big they really are.
use crate::words::t;
use crate::say;
use crate::{desk::{self, Desk, LARGEST, SMALLEST, Screen}, display, look, system};
use eframe::egui::{self, Key, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, accesskit::Role, vec2};
use std::{sync::{Arc, atomic::{AtomicBool, Ordering::Relaxed}}, time::{Duration, Instant}};

/// A screen with its scale and the highest one it can have, in percent.
pub type Seen = (Screen, Option<(u32, u32)>);

/// A new scale goes away by itself, in case nothing can be read with it.
const TRY: Duration = Duration::from_secs(15);

struct Tried {
    source: String,
    before: u32,
    now: u32,
    at: Instant,
}

#[derive(Default)]
pub struct DeskView {
    /// The screen being moved, and where it is now in inches.
    moved: Option<(String, (f64, f64))>,
    tried: Option<Tried>,
    failed: Arc<AtomicBool>,
}

impl DeskView {
    pub fn ui(&mut self, ui: &mut Ui, seen: &[Seen]) {
        self.ask(ui);
        let screens: Vec<_> = seen.iter().map(|(s, _)| s.clone()).collect();
        if screens.len() < 2 {
            look::card(ui, false, |ui| {
                ui.label(t("Open a device as a display first. Then you can show here where it stands."));
            });
            return;
        }
        look::card(ui, false, |ui| {
            let known = screens.iter().all(|s| s.inches().is_some());
            let mut on = system::setting(desk::ON) == "on";
            let about = t("It goes to a screen only where that one stands, and moves equally fast on all of them.");
            ui.add_enabled_ui(known || on, |ui| {
                if look::switch(ui, &mut on, t("The mouse follows your desk"), about) {
                    system::set_setting(desk::ON, if on { "on" } else { "" });
                }
            });
            if !known {
                look::note(ui, t("First give the size of each screen below."));
            } else if Desk::new(&screens, &desk::places(&screens)).is_none() {
                let text = t("Off for now: a screen stands where the mouse can't reach it. Move it beside, above or below another one.");
                ui.colored_label(look::palette(ui).bad, text);
            } else {
                look::note(ui, t("Games that hold the mouse, and programs running as administrator, keep Windows' own rules."));
            }
        });
        look::card(ui, false, |ui| {
            look::note(ui, t("Drag each screen to where it stands, or click it and use the arrow keys."));
            self.draw(ui, &screens);
        });
        look::section(ui, t("Real sizes"));
        look::card(ui, false, |ui| {
            for s in &screens {
                size(ui, s);
            }
            look::note(ui, t("From corner to corner, without the frame."));
        });
        self.text(ui, seen);
    }

    fn draw(&mut self, ui: &mut Ui, screens: &[Screen]) {
        let places = desk::places(screens);
        let sizes: Vec<_> = screens.iter().map(Screen::size).collect();
        // Room to move around them. It stays the same while one is moved.
        const ROOM: f64 = 3.0;
        let least = |of: fn(&(f64, f64)) -> f64| places.iter().map(of).fold(f64::INFINITY, f64::min) - ROOM;
        let (left, top) = (least(|p| p.0), least(|p| p.1));
        let ends = || places.iter().zip(&sizes);
        let wide = ends().map(|(p, s)| p.0 + s.0).fold(0.0, f64::max) + ROOM - left;
        let high = ends().map(|(p, s)| p.1 + s.1).fold(0.0, f64::max) + ROOM - top;
        let room = ui.available_width();
        let scale = (f64::from(room) / wide).min(320.0 / high);
        let (canvas, _) = ui.allocate_exact_size(vec2(room, (high * scale) as f32), Sense::hover());
        let start = canvas.min + vec2((f64::from(room) - wide * scale) as f32 / 2.0, 0.0);
        let p = look::palette(ui);
        for (i, s) in screens.iter().enumerate() {
            let moved = self.moved.as_ref().filter(|(id, _)| *id == s.id).map(|(_, at)| *at);
            let at = moved.unwrap_or(places[i]);
            let point = |x: f64, y: f64| start + vec2(((x - left) * scale) as f32, ((y - top) * scale) as f32);
            let glass = Rect::from_min_max(point(at.0, at.1), point(at.0 + sizes[i].0, at.1 + sizes[i].1)).shrink(1.0);
            let response = ui.interact(glass, ui.scope_id().with(("screen", &s.id)), Sense::click_and_drag());
            let inches = s.inches().map_or(t("size?").into(), |i| say!("{} inch", format!("{:.0}", i)));
            let name = format!("{}, {inches}", s.name);
            response.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, say!("Move {}", name)));
            if response.clicked() || response.drag_started() {
                response.request_focus();
            }
            let mut to = None;
            if response.dragged() {
                let by = response.drag_delta();
                self.moved = Some((s.id.clone(), (at.0 + f64::from(by.x) / scale, at.1 + f64::from(by.y) / scale)));
            } else if response.drag_stopped() {
                to = moved;
            } else if response.has_focus() {
                let arrows = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
                ui.memory_mut(|m| m.set_focus_lock_filter(response.id, arrows));
                // Farther than what goes back to an edge.
                const STEP: f64 = 0.5;
                let keys = [(Key::ArrowLeft, -STEP, 0.0), (Key::ArrowRight, STEP, 0.0), (Key::ArrowUp, 0.0, -STEP), (Key::ArrowDown, 0.0, STEP)];
                to = keys.into_iter().find(|(key, ..)| ui.input(|i| i.key_pressed(*key))).map(|(_, x, y)| (at.0 + x, at.1 + y));
            }
            if let Some(to) = to {
                let others: Vec<_> = (0..screens.len()).filter(|o| *o != i).map(|o| (places[o], sizes[o])).collect();
                let mut places = places.clone();
                places[i] = desk::settle(to, sizes[i], &others);
                desk::save_places(screens, &places);
                self.moved = None;
            }
            let marked = response.has_focus() || response.hovered() || moved.is_some();
            let painter = ui.painter_at(canvas);
            painter.rect_filled(glass, 5.0, if s.device { p.accent.gamma_multiply(0.35) } else { p.button });
            painter.rect_stroke(glass, 5.0, Stroke::new(if marked { 2.0 } else { 1.0 }, if marked { p.accent } else { p.quiet }), StrokeKind::Inside);
            let line = |y: f32, text: &str, size: f32, color| {
                let text = egui::WidgetText::from(egui::RichText::new(text).size(size).color(color));
                let text = text.into_galley(ui, Some(egui::TextWrapMode::Truncate), glass.width() - 8.0, egui::FontId::proportional(size));
                painter.galley(Pos2::new(glass.center().x - text.size().x / 2.0, glass.center().y + y), text, color);
            };
            line(-16.0, &s.name, 13.0, p.text);
            line(2.0, &inches, 12.0, p.text);
        }
    }

    /// The scale that makes text as big as on the main screen.
    fn text(&mut self, ui: &mut Ui, seen: &[Seen]) {
        let Some((main, Some((scale, _)))) = seen.iter().find(|(s, _)| s.main) else { return };
        let known = |s: &Screen| s.inches().is_some();
        let others: Vec<_> = seen.iter().filter(|(s, _)| !s.main && known(s)).filter_map(|(s, own)| Some((s, (*own)?))).collect();
        if others.is_empty() || !known(main) {
            return;
        }
        look::section(ui, t("Text size"));
        look::card(ui, false, |ui| {
            for (s, (now, most)) in others {
                let best = desk::best_scale(s, main, *scale, most);
                if best == now {
                    look::row(ui, |ui| _ = ui.label(format!("{}: {now}%", s.name)), |ui| look::pill(ui, t("Matches"), true));
                    continue;
                }
                let text = say!("{}: {}% now, {}% recommended", s.name, now, best);
                let ready = self.tried.is_none();
                let label = say!("Try {}%", best);
                if look::row(ui, |ui| _ = ui.label(text), |ui| ui.add_enabled(ready, egui::Button::new(label)).clicked()) {
                    self.tried = Some(Tried { source: s.source.clone(), before: now, now: best, at: Instant::now() });
                    let (source, failed, ctx) = (s.source.clone(), self.failed.clone(), ui.ctx().clone());
                    std::thread::spawn(move || {
                        failed.store(!display::set_scale(&source, best), Relaxed);
                        ctx.request_repaint();
                    });
                }
            }
            look::note(ui, say!("Recommended: text about as big as on {}.", main.name));
        });
    }

    /// Whether the new scale is fine. Without an answer the old one comes back.
    fn ask(&mut self, ui: &mut Ui) {
        let Some(tried) = &self.tried else { return };
        if self.failed.load(Relaxed) {
            let (open, close) = look::card(ui, true, |ui| {
                ui.label(say!("Windows didn't take the new size. Choose {}% under Scale in its display settings.", tried.now));
                ui.horizontal(|ui| (look::main_button(ui, t("Open display settings")).clicked(), ui.button(t("Close")).clicked())).inner
            });
            if open {
                let _ = std::process::Command::new("explorer.exe").arg("ms-settings:display").spawn();
            }
            if open || close {
                self.failed.store(false, Relaxed);
                self.tried = None;
            }
            return;
        }
        let left = TRY.saturating_sub(tried.at.elapsed());
        let (keep, back) = look::card(ui, true, |ui| {
            look::name(ui, &say!("Is {}% OK?", tried.now));
            ui.label(say!("It goes back to {}% in {} seconds.", tried.before, left.as_secs() + 1));
            ui.horizontal(|ui| (look::main_button(ui, t("Keep it")).clicked(), ui.button(t("Go back")).clicked())).inner
        });
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        if keep {
            self.tried = None;
        } else if back || left.is_zero() {
            self.undo();
        }
    }

    /// Also when the window closes before an answer.
    pub fn undo(&mut self) {
        if let Some(tried) = self.tried.take() {
            display::set_scale(&tried.source, tried.before);
        }
    }

    /// Whether a new scale waits for an answer.
    pub fn asks(&self) -> bool {
        self.tried.is_some()
    }
}

fn size(ui: &mut Ui, s: &Screen) {
    let known = s.inches();
    look::row(ui, |ui| _ = ui.label(&s.name), |ui| {
        let mut inches = known.unwrap_or_else(|| s.guess());
        // Nobody has to change a guess that is right.
        let right = known.is_none() && look::main_button(ui, t("That's right")).clicked();
        let field = egui::DragValue::new(&mut inches).range(SMALLEST..=LARGEST).speed(0.1).max_decimals(1).suffix(format!(" {}", t("inch")));
        let response = ui.add(field);
        response.widget_info(|| egui::WidgetInfo::labeled(Role::SpinButton, true, say!("Size of {}", s.name)));
        if known.is_none() {
            look::note(ui, t("Is this its size?"));
        }
        if response.changed() || right {
            desk::save_size(s, inches);
        }
    });
}
