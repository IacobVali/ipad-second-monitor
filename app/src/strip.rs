//! The music and volume controls on the devices: what is where, what a tap does and the picture.
//! The engine puts the picture into the stream and sends the taps.
use crate::{
    engine::{Engine, Screen, Tap},
    extras::{Extra, Extras, Kind},
    media::{self, Button, PC, Track, Volume, percent},
    paint::{BLUE, DIM, GREY, Painter, Rect, WHITE},
};
use std::{collections::HashMap, time::{Duration, Instant}};

/// A finger this many pixels away from where it landed is swiping.
const SWIPE: i32 = 14;
/// An auto-hidden strip leaves by itself after this long.
const AWAY: Duration = Duration::from_secs(5);
/// Dragging redraws at most this often.
const FRAME: Duration = Duration::from_millis(50);

/// Where everything sits on one screen.
struct Places {
    cover: Rect,
    title: Rect,
    buttons: [Rect; 3],
    extras: Vec<Rect>,
    /// One per volume, the PC's last.
    cells: Vec<Rect>,
    /// Where the programs' cells show; the PC's is outside it.
    window: Rect,
    /// How far the programs can scroll.
    overflow: f32,
    /// Sliders stand up on the full-screen controls and at a side.
    upright: bool,
}

impl Places {
    fn new(width: f32, height: f32, full: bool, volumes: usize, extras: usize, scroll: f32) -> Self {
        let columns = extras.div_ceil(2) as f32;
        // A program's two buttons above each other.
        let grid = |x: f32, y: f32, size: f32| -> Vec<Rect> {
            (0..extras).map(|i| Rect::new(x + (i / 2) as f32 * size, y + (i % 2) as f32 * size, size, size)).collect()
        };
        // At a side: the music at the top, as big as the width allows, and the sliders below.
        let (cover, title, buttons, extras, sliders, least) = if height > width * 3.0 {
            let cover = Rect::new(width * 0.1, width * 0.1, width * 0.8, width * 0.8);
            let title = Rect::new(width * 0.05, cover.bottom() + width * 0.03, width * 0.9, width * 0.22);
            let (button, row) = (width * 0.25, title.bottom() + width * 0.05);
            let buttons = [-1.0, 0.0, 1.0]
                .map(|i: f32| Rect::new(width / 2.0 + i * button * 1.2 - button / 2.0, row, button, button));
            let size = width * 0.3;
            let extra = grid((width - columns * size) / 2.0, row + button + width * 0.05, size);
            let top = extra.iter().map(|r| r.bottom()).fold(row + button, f32::max) + width * 0.15;
            let sliders = Rect::new(width * 0.03, top, width * 0.94, height - top - width * 0.1);
            // Room for three, unless their icons get too small to tap.
            (cover, title, buttons, extra, sliders, (sliders.w / 3.0).max(72.0))
        } else if full {
            // The music on one half, the sliders on the other.
            let wide = width >= height;
            let (w, h) = if wide { (width / 2.0, height) } else { (width, height / 2.0) };
            let some = if extras > 0 { 1.0 } else { 0.0 };
            let side = (h * (0.52 - 0.1 * some)).min(w * 0.7);
            let button = (h * 0.16).min(w * 0.2);
            let size = (h * 0.15).min(w * 0.18);
            let top = (h - side - button * 2.1 - size * some) / 2.0;
            let cover = Rect::new((w - side) / 2.0, top, side, side);
            let title = Rect::new(w * 0.08, top + side, w * 0.84, button * 0.9);
            let row = top + side + button * 1.0;
            let buttons = [-1.0, 0.0, 1.0]
                .map(|i: f32| Rect::new(w / 2.0 + i * button * 1.5 - button / 2.0, row, button, button));
            let extra = (0..extras)
                .map(|i| Rect::new(w / 2.0 + (i as f32 - extras as f32 / 2.0) * size, row + button * 1.1, size, size))
                .collect();
            let sliders = if wide {
                Rect::new(w, height * 0.06, w * 0.96, height * 0.88)
            } else {
                Rect::new(width * 0.04, h, width * 0.92, h * 0.94)
            };
            (cover, title, buttons, extra, sliders, width.min(height) * 0.17)
        } else {
            let pad = height * 0.1;
            let side = height - pad * 2.0;
            let cover = Rect::new(pad * 1.5, pad, side, side);
            let (left, button) = (cover.right() + pad * 1.5, height * 0.56);
            let title = Rect::new(left, pad * 0.6, button * 3.0, height * 0.27);
            let buttons = [0.0, 1.0, 2.0].map(|i| Rect::new(left + i * button, height - button - pad * 0.6, button, button));
            let (mut start, size) = (left + button * 3.0 + pad * 2.0, height * 0.44);
            let mut extra = grid(start, (height - size * 2.0) / 2.0, size);
            if extras > 0 {
                start += columns * size + pad;
            }
            if let (true, Some(last)) = (extras % 2 == 1, extra.last_mut()) {
                last.y = (height - size) / 2.0;
            }
            (cover, title, buttons, extra, Rect::new(start, 0.0, width - start - pad, height), height * 2.2)
        };
        let fits = (sliders.w / least + 0.01).floor().max(2.0);
        let cell = sliders.w / fits.min(volumes as f32).max(1.0);
        let window = Rect { w: sliders.w - cell, ..sliders };
        let programs = volumes.saturating_sub(1);
        let overflow = (cell * programs as f32 - window.w).max(0.0);
        let scroll = scroll.clamp(0.0, overflow);
        let cells = (0..volumes)
            .map(|i| {
                let x = if i == programs { window.right() } else { window.x + cell * i as f32 - scroll };
                Rect::new(x, sliders.y, cell, sliders.h)
            })
            .collect();
        Self { cover, title, buttons, extras, cells, window, overflow, upright: full }
    }

    /// A cell's icon, its slider's line and the place for its number.
    fn parts(&self, cell: Rect) -> (Rect, Rect, Rect) {
        if self.upright {
            let icon = (cell.w * 0.6).min(cell.h * 0.12);
            let middle = cell.x + cell.w / 2.0;
            let (top, bottom) = (cell.y + icon * 1.0, cell.bottom() - icon * 1.6);
            (
                Rect::new(middle - icon / 2.0, cell.bottom() - icon, icon, icon),
                Rect::new(middle - cell.w * 0.05, top, cell.w * 0.1, bottom - top),
                Rect::new(cell.x, cell.y, cell.w, icon * 0.6),
            )
        } else {
            let icon = (cell.h * 0.36).min(cell.w * 0.2);
            let (x, middle) = (cell.x + cell.h * 0.18, cell.h / 2.0);
            let (start, end) = (x + icon * 1.45, cell.right() - icon * 1.35);
            (
                Rect::new(x, middle - icon / 2.0, icon, icon),
                Rect::new(start, middle - cell.h * 0.03, end - start, cell.h * 0.06),
                Rect::new(end + icon * 0.2, middle - icon / 2.0, icon * 1.1, icon),
            )
        }
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        for (rect, button) in self.buttons.iter().zip([Button::Previous, Button::Play, Button::Next]) {
            if rect.contains(x, y) {
                return Hit::Button(button);
            }
        }
        if let Some(i) = self.extras.iter().position(|r| r.contains(x, y)) {
            return Hit::Extra(i);
        }
        let seen = |i: usize| i + 1 == self.cells.len() || self.window.contains(x, y);
        let Some(i) = self.cells.iter().enumerate().position(|(i, c)| c.contains(x, y) && seen(i)) else {
            return Hit::Nothing;
        };
        let (_, line, _) = self.parts(self.cells[i]);
        // Easy to hit: the whole height beside the icon.
        let near = if self.upright { y < line.bottom() + line.w } else { x > line.x - line.h * 3.0 };
        if near { Hit::Slider(i) } else { Hit::Icon(i) }
    }

    /// The volume at this spot of a slider, 0 to 1.
    fn level(&self, i: usize, x: f32, y: f32) -> f32 {
        let (_, line, _) = self.parts(self.cells[i]);
        let at = if self.upright { (line.bottom() - y) / line.h } else { (x - line.x) / line.w };
        (at.clamp(0.0, 1.0) * 100.0).round() / 100.0
    }
}

#[derive(Debug, PartialEq)]
enum Hit {
    Button(Button),
    Extra(usize),
    Slider(usize),
    Icon(usize),
    Nothing,
}

enum Press {
    /// An upright slider or an empty place: the first movement tells a swipe from a change.
    Maybe(Option<String>),
    /// Lifting here without moving mutes or unmutes.
    Icon(String),
    Slider(String),
    Swipe(f32),
}

/// One device's controls.
struct View {
    screen: Screen,
    scroll: f32,
    press: Option<(Press, i32, i32)>,
    /// The last picture sent; empty while the strip is away.
    sent: Vec<u8>,
    touched: Instant,
    /// What `sent` shows, to skip drawing the same again.
    shows: Option<(Track, Vec<Volume>, Vec<Extra>, f32)>,
}

#[derive(Default)]
pub struct Strips {
    views: HashMap<String, View>,
    track: Track,
    volumes: Vec<Volume>,
    extras: Extras,
    read: Option<Instant>,
    painter: Option<Painter>,
}

impl Strips {
    /// Waits up to a second for taps and answers them.
    pub fn serve(&mut self, engine: &Engine) -> crate::engine::Result<()> {
        let (screens, taps) = engine.strip_wait()?;
        for tap in &taps {
            match tap.kind.as_str() {
                "finger-down" => crate::cursor::finger(true),
                "finger-up" => crate::cursor::finger(false),
                _ => {}
            }
        }
        self.views.retain(|id, _| screens.iter().any(|s| s.id == *id));
        if screens.is_empty() {
            // The drawing libraries take memory; nobody needs them now.
            *self = Self::default();
            return Ok(());
        }
        for screen in screens {
            let view = self.views.entry(screen.id.clone()).or_insert_with(|| View {
                screen: screen.clone(),
                scroll: 0.0,
                press: None,
                sent: vec![],
                touched: Instant::now(),
                shows: None,
            });
            view.screen = screen;
        }
        if self.read.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            self.look();
        }
        for tap in &taps {
            match self.views.get_mut(&tap.id) {
                Some(view) if tap.kind == "outside" => view.leave(engine),
                _ => self.tap(tap),
            }
        }
        let painter = match &mut self.painter {
            Some(painter) => painter,
            empty => empty.insert(Painter::new().map_err(|e| e.message())?),
        };
        for view in self.views.values_mut() {
            if view.screen.hide && view.press.is_none() && view.touched.elapsed() > AWAY {
                view.leave(engine);
            }
            if view.screen.hide && view.touched.elapsed() > AWAY {
                continue;
            }
            let shows = (self.track.clone(), self.volumes.clone(), self.extras.shown.clone(), view.scroll);
            if view.shows.as_ref() == Some(&shows) && !view.sent.is_empty() {
                continue;
            }
            let started = Instant::now();
            let picture = view.draw(painter, &self.track, &self.volumes, &self.extras.shown).map_err(|e| e.message())?;
            // A failed send is drawn again in full.
            let before = std::mem::take(&mut view.sent);
            if let Some((first, rows)) = changed(&before, &picture, view.screen.width as usize * 4) {
                engine.strip_draw(&view.screen.id, first, rows)?;
            }
            (view.sent, view.shows) = (picture, Some(shows));
            if view.press.is_some() {
                std::thread::sleep(FRAME.saturating_sub(started.elapsed()));
            }
        }
        Ok(())
    }

    fn look(&mut self) {
        self.track = media::track().unwrap_or_default();
        if let Ok(volumes) = media::volumes() {
            self.volumes = volumes;
        }
        self.extras.look();
        self.read = Some(Instant::now());
    }

    fn tap(&mut self, tap: &Tap) {
        let Some(view) = self.views.get_mut(&tap.id) else { return };
        let was_away = view.sent.is_empty();
        match tap.kind.as_str() {
            "show" => {
                view.touched = Instant::now();
                return;
            }
            _ if was_away => return,
            _ => view.touched = Instant::now(),
        }
        let places = view.places(self.volumes.len(), self.extras.shown.len());
        let (x, y) = (tap.x as f32, tap.y as f32);
        let set = |volumes: &mut [Volume], key: &str| {
            if let Some(i) = volumes.iter().position(|v| v.key == key) {
                let level = places.level(i, x, y);
                if volumes[i].muted || percent(level) != percent(volumes[i].level) {
                    let _ = volumes[i].set(level);
                }
            }
        };
        match tap.kind.as_str() {
            // Moonlight sends a right click after a long press: not a second tap.
            "down" if tap.finger == 3 => {}
            "down" => {
                let press = match places.hit(x, y) {
                    Hit::Button(button) => {
                        let _ = media::press(button);
                        if button == Button::Play {
                            self.track.playing = !self.track.playing;
                        }
                        return;
                    }
                    Hit::Extra(i) => {
                        self.extras.press(i);
                        // Look again when the finger lifts: Discord needs a moment.
                        self.read = None;
                        return;
                    }
                    Hit::Slider(i) if places.upright => Press::Maybe(Some(self.volumes[i].key.clone())),
                    Hit::Slider(i) => {
                        let key = self.volumes[i].key.clone();
                        set(&mut self.volumes, &key);
                        Press::Slider(key)
                    }
                    Hit::Icon(i) => Press::Icon(self.volumes[i].key.clone()),
                    Hit::Nothing => Press::Maybe(None),
                };
                view.press = Some((press, tap.x, tap.y));
            }
            "move" => {
                let Some((press, from_x, from_y)) = &mut view.press else { return };
                if let Press::Maybe(_) | Press::Icon(_) = press {
                    let (dx, dy) = ((tap.x - *from_x).abs(), (tap.y - *from_y).abs());
                    if dx.max(dy) < SWIPE {
                        return;
                    }
                    *press = match press {
                        Press::Maybe(Some(key)) if dy >= dx => Press::Slider(key.clone()),
                        _ => Press::Swipe(view.scroll),
                    };
                }
                match press {
                    Press::Slider(key) => set(&mut self.volumes, key),
                    Press::Swipe(from) => {
                        view.scroll = (*from - (tap.x - *from_x) as f32).clamp(0.0, places.overflow);
                    }
                    Press::Maybe(_) | Press::Icon(_) => {}
                }
            }
            "up" => match view.press.take() {
                Some((Press::Maybe(Some(key)), ..)) => set(&mut self.volumes, &key),
                Some((Press::Icon(key), ..)) => {
                    if let Some(volume) = self.volumes.iter_mut().find(|v| v.key == key) {
                        let _ = volume.mute(!volume.muted);
                    }
                }
                _ => {}
            },
            "scroll" => view.scroll = (view.scroll + x).clamp(0.0, places.overflow),
            _ => {}
        }
    }
}

impl View {
    fn places(&self, volumes: usize, extras: usize) -> Places {
        let s = &self.screen;
        Places::new(s.width as f32, s.height as f32, s.all || s.height > s.width, volumes, extras, self.scroll)
    }

    fn leave(&mut self, engine: &Engine) {
        if !self.sent.is_empty() && engine.strip_hide(&self.screen.id).is_ok() {
            (self.sent, self.press, self.shows) = (vec![], None, None);
        }
        self.touched = Instant::now().checked_sub(AWAY * 2).unwrap_or(self.touched);
    }

    fn draw(&self, p: &mut Painter, track: &Track, volumes: &[Volume], extras: &[Extra]) -> windows::core::Result<Vec<u8>> {
        let places = self.places(volumes.len(), extras.len());
        p.begin(self.screen.width, self.screen.height)?;
        p.cover(places.cover, track)?;
        let title = places.title;
        let empty = track.title.is_empty() && track.artist.is_empty();
        let name = if empty { "Nothing playing" } else { &track.title };
        // The strip has no room for the artist.
        let lines = if places.upright { 2.0 } else { 1.0 };
        let (color, size) = (if empty { GREY } else { WHITE }, title.h / lines * 0.7);
        p.text(name, Rect { h: title.h / lines, ..title }, size, color, places.upright)?;
        if places.upright {
            p.text(&track.artist, Rect { y: title.y + title.h / 2.0, h: title.h / 2.0, ..title }, size * 0.85, GREY, true)?;
        }
        for (rect, button) in places.buttons.iter().zip([Button::Previous, Button::Play, Button::Next]) {
            p.button(*rect, button, track.playing)?;
        }
        for (rect, extra) in places.extras.iter().zip(extras) {
            let part = |x: f32, y: f32, size: f32| Rect::new(rect.x + rect.w * x, rect.y + rect.h * y, rect.w * size, rect.h * size);
            p.fill(part(0.06, 0.06, 0.88), rect.w * 0.18, DIM)?;
            let lock = extra.kind == Kind::Lock;
            let symbol = match extra.kind {
                Kind::DiscordMic | Kind::SpeakMic => "\u{E720}",
                Kind::DiscordSound | Kind::SpeakSound => "\u{E7F6}",
                Kind::Lock => "\u{E72E}",
            };
            let at = if lock { part(0.25, 0.25, 0.5) } else { part(0.16, 0.16, 0.5) };
            // TeamSpeak can't be muted while it is on no server.
            let ready = extra.muted.is_some() || !matches!(extra.kind, Kind::SpeakMic | Kind::SpeakSound);
            p.symbol(symbol, at, if ready { WHITE } else { GREY })?;
            if extra.muted == Some(true) {
                p.strike(at)?;
            }
            if !lock {
                p.icon(&extra.program, part(0.58, 0.58, 0.32), !ready)?;
            }
        }
        for (i, volume) in volumes.iter().enumerate() {
            let pc = volume.key == PC;
            let cell = places.cells[i];
            if !pc && (cell.right() <= places.window.x || cell.x >= places.window.right()) {
                continue;
            }
            if !pc {
                p.clip(places.window);
            }
            let (icon, line, number) = places.parts(cell);
            if pc {
                p.speaker(icon, if volume.muted { GREY } else { WHITE })?;
            } else {
                p.icon(&volume.key, icon, volume.muted)?;
            }
            if volume.muted {
                p.strike(icon)?;
            }
            let round = line.w.min(line.h) / 2.0;
            p.fill(line, round, DIM)?;
            let (full, knob) = if places.upright {
                let y = line.bottom() - line.h * volume.level;
                (Rect::new(line.x, y, line.w, line.bottom() - y), (line.x + line.w / 2.0, y))
            } else {
                let x = line.w * volume.level;
                (Rect { w: x, ..line }, (line.x + x, line.y + line.h / 2.0))
            };
            p.fill(full, round, if volume.muted { GREY } else { BLUE })?;
            p.dot(knob.0, knob.1, round * 2.6, WHITE)?;
            p.text(&percent(volume.level).to_string(), number, number.h * 0.6, GREY, true)?;
            if !pc {
                p.unclip();
            }
        }
        // More to swipe to.
        for (more, x) in [(self.scroll > 1.0, places.window.x), (self.scroll < places.overflow - 1.0, places.window.right() - 6.0)] {
            if more {
                p.fill(Rect::new(x, places.window.y + places.window.h * 0.3, 6.0, places.window.h * 0.4), 3.0, GREY)?;
            }
        }
        p.finish()
    }
}

/// The first changed row and the rows from there to the last changed one.
fn changed<'a>(before: &[u8], now: &'a [u8], row: usize) -> Option<(usize, &'a [u8])> {
    if before.len() != now.len() {
        return Some((0, now));
    }
    let differs = |(a, b): (&[u8], &[u8])| a != b;
    let first = before.chunks(row).zip(now.chunks(row)).position(differs)?;
    let last = before.chunks(row).zip(now.chunks(row)).rposition(differs)?;
    Some((first, &now[first * row..(last + 1) * row]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sliders_turn_places_into_volumes() {
        for (width, height, full) in [(2360.0, 200.0, false), (2360.0, 1178.0, true), (288.0, 1640.0, true)] {
            let places = Places::new(width, height, full, 3, 0, 0.0);
            for (i, cell) in places.cells.iter().enumerate() {
                let (icon, line, _) = places.parts(*cell);
                assert!(line.w > 0.0 && line.h > 0.0 && cell.right() <= width);
                let (x, y) = (line.x + line.w / 2.0, line.y + line.h / 2.0);
                assert_eq!(places.hit(x, y), Hit::Slider(i));
                assert_eq!(percent(places.level(i, x, y)), 50);
                assert_eq!(percent(places.level(i, line.right(), line.y)), 100);
                assert_eq!(percent(places.level(i, line.x, line.bottom())), 0);
                assert_eq!(places.hit(icon.x + icon.w / 2.0, icon.y + icon.h - 1.0), Hit::Icon(i));
            }
            assert!(places.overflow < 1.0);
        }
    }

    #[test]
    fn the_pc_stays_in_sight_when_programs_scroll() {
        let places = Places::new(2360.0, 200.0, false, 12, 0, 1e9);
        let pc = places.cells[11];
        assert!(places.overflow > 0.0 && (pc.right() - 2340.0).abs() < 1.0);
        assert!((places.cells[10].right() - pc.x).abs() < 1.0);
        // A program scrolled out of sight can't be hit under the buttons.
        assert_eq!(places.hit(places.cells[0].x + 1.0, 100.0), Hit::Nothing);
    }

    #[test]
    fn an_icon_mutes_on_a_tap_and_its_slider_brings_the_sound_back() {
        let mut strips = Strips { volumes: media::examples(), ..Default::default() };
        let screen = Screen { id: "s".into(), width: 2360, height: 200, all: false, hide: false };
        let view = View { screen, scroll: 0.0, press: None, sent: vec![0], touched: Instant::now(), shows: None };
        let places = view.places(strips.volumes.len(), 0);
        strips.views.insert("s".into(), view);
        let (icon, line, _) = places.parts(places.cells[0]);
        let (x, y) = ((icon.x + icon.w / 2.0) as i32, (icon.y + icon.h / 2.0) as i32);
        let mut go = |kind: &str, finger, x, y| {
            strips.tap(&Tap { id: "s".into(), kind: kind.into(), finger, x, y });
            (strips.volumes[0].muted, percent(strips.volumes[0].level))
        };
        go("down", 1, x, y);
        assert_eq!(go("up", 1, x, y), (true, 70));
        // The right click after a long press is not a second tap, and a swipe over an icon is none at all.
        go("down", 3, x, y);
        assert_eq!(go("up", 3, x, y), (true, 70));
        go("down", 1, x, y);
        go("move", 1, x + 200, y);
        assert_eq!(go("up", 1, x + 200, y), (true, 70));
        assert_eq!(go("down", 1, (line.x + line.w / 2.0) as i32, y), (false, 50));
    }

    #[test]
    fn extra_buttons_have_their_own_place() {
        for (width, height, full) in
            [(2360.0, 200.0, false), (1640.0, 192.0, false), (2360.0, 1640.0, true), (1178.0, 2556.0, true), (288.0, 1640.0, true)]
        {
            for count in 1..=5 {
                let places = Places::new(width, height, full, 3, count, 0.0);
                assert_eq!(places.extras.len(), count);
                let others = places.buttons.iter().chain(&places.cells).chain([&places.cover]);
                let all: Vec<_> = places.extras.iter().chain(others).collect();
                for (i, a) in places.extras.iter().enumerate() {
                    assert!(a.x >= 0.0 && a.y >= 0.0 && a.right() <= width && a.bottom() <= height);
                    assert_eq!(places.hit(a.x + a.w / 2.0, a.y + a.h / 2.0), Hit::Extra(i));
                    for b in &all[i + 1..] {
                        let apart = 0.1 - a.right().min(b.right()) + a.x.max(b.x) > 0.0
                            || 0.1 - a.bottom().min(b.bottom()) + a.y.max(b.y) > 0.0;
                        assert!(apart, "{width}x{height} with {count}: button {i} covers something");
                    }
                }
            }
        }
    }

    #[test]
    fn only_changed_rows_are_sent() {
        let before = [0u8; 40];
        let mut now = before;
        assert!(changed(&before, &now, 8).is_none());
        (now[9], now[20]) = (1, 1);
        assert_eq!(changed(&before, &now, 8), Some((1, &now[8..24])));
        assert_eq!(changed(&[], &now, 8).unwrap().1.len(), 40);
    }

    /// Draws what plays on this PC now into `%TEMP%\\second-screen`, as raw pixels to look at.
    #[test]
    #[ignore]
    fn pictures_to_look_at() {
        let (track, volumes) = (media::track().unwrap_or_default(), media::examples());
        let extra = |kind, program: &str, muted| Extra { kind, program: program.into(), muted };
        let extras = [
            extra(Kind::DiscordMic, r"C:\Windows\explorer.exe", None),
            extra(Kind::DiscordSound, r"C:\Windows\explorer.exe", None),
            extra(Kind::SpeakMic, r"C:\Windows\System32\mspaint.exe", Some(true)),
            extra(Kind::SpeakSound, r"C:\Windows\System32\mspaint.exe", Some(false)),
            extra(Kind::Lock, "", None),
        ];
        let mut painter = Painter::new().unwrap();
        for (name, width, height, all) in
            [("strip", 2360, 200, false), ("side", 288, 1640, false), ("pad", 2360, 1640, true), ("phone", 2556, 1178, true), ("upright", 1640, 2360, true)]
        {
            let screen = Screen { id: String::new(), width, height, all, hide: false };
            let view = View { screen, scroll: 0.0, press: None, sent: vec![], touched: Instant::now(), shows: None };
            let started = Instant::now();
            let picture = view.draw(&mut painter, &track, &volumes, &extras).unwrap();
            println!("{name}: {:?}, again {:?}", started.elapsed(), {
                let again = Instant::now();
                view.draw(&mut painter, &track, &volumes, &extras).unwrap();
                again.elapsed()
            });
            std::fs::write(format!("{name}-{width}x{height}.rgba"), picture).unwrap();
        }
    }
}
