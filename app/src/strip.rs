//! The music and volume controls on the devices: what is where, what a tap does and the picture.
//! The engine puts the picture into the stream and sends the taps.
use crate::words::{said, t};
use crate::{
    engine::{Engine, Screen, Tap},
    extras::{Extra, Extras, Kind},
    media::{self, Button, PC, Track, Volume, percent},
    front,
    pages::{self, Button as Own, COLORS, Does, Icon, Page, Pages},
    paint::{self, BACK, BLUE, DIM, GREY, Painter, Rect, WHITE},
    picture,
    switches::{Now, Switch},
    extras, mic, obs::{self, Obs}, status::{Load, Meter, SECONDS}, system, timer,
};
use std::{collections::HashMap, time::{Duration, Instant}};
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

/// A finger this many pixels away from where it landed is swiping.
const SWIPE: i32 = 14;
/// Swiping this far sideways changes the page.
const TURN: i32 = 70;
/// An auto-hidden strip leaves by itself after this long.
const AWAY: Duration = Duration::from_secs(5);
/// How long a button waits for its second tap, or tells why it does nothing.
const SAYS: Duration = Duration::from_secs(3);
const AGAIN: &str = said("Tap again");
/// Dragging redraws at most this often.
const FRAME: Duration = Duration::from_millis(50);

/// Where everything sits on one screen.
#[derive(Default)]
struct Places {
    cover: Rect,
    title: Rect,
    buttons: [Rect; 3],
    extras: Vec<Rect>,
    /// One per page, the music first; none when that is the only one.
    tabs: Vec<Rect>,
    /// The places for buttons on the user's own page, which has nothing else. The last ones may be empty.
    tiles: Vec<Rect>,
    /// One per volume, the PC's last.
    cells: Vec<Rect>,
    /// Where the programs' cells or the tiles show; the PC's is outside it.
    window: Rect,
    /// How far they can scroll.
    overflow: f32,
    /// Sliders stand up on the full-screen controls and at a side.
    upright: bool,
}

impl Places {
    fn new(width: f32, height: f32, full: bool, volumes: usize, extras: usize, scroll: f32) -> Self {
        let columns = extras.div_ceil(2) as f32;
        // Everything in a strip grows with its height; in a high one that would not fit beside each other.
        let fitting = width / (6.2 + 0.44 * columns);
        if !full && height > fitting {
            let mut places = Self::new(width, fitting, full, volumes, extras, scroll);
            places.shift(0.0, (height - fitting) / 2.0);
            return places;
        }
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
            let size = (h * 0.15).min(w * 0.18).min(w * 0.96 / extras.max(1) as f32);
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
        Self { cover, title, buttons, extras, cells, window, overflow, upright: full, ..Self::default() }
    }

    /// One of the user's own pages on a whole screen: the grid they chose, and more of the same to the side.
    fn grid(width: f32, height: f32, [across, down]: [usize; 2], count: usize, scroll: f32) -> Self {
        let side = (width / across as f32).min(height / down as f32).min(width.min(height) * 0.4);
        let size = (across as f32 * side, down as f32 * side);
        let window = Rect::new((width - size.0) / 2.0, (height - size.1) / 2.0, size.0, size.1);
        let sheets = count.div_ceil(across * down).max(1);
        let overflow = (sheets - 1) as f32 * window.w;
        let scroll = scroll.clamp(0.0, overflow);
        let tiles = (0..sheets * across * down)
            .map(|i| {
                let (sheet, i) = (i / (across * down), i % (across * down));
                let x = window.x + sheet as f32 * window.w + (i % across) as f32 * side - scroll;
                Rect::new(x, window.y + (i / across) as f32 * side, side, side)
            })
            .collect();
        Self { tiles, window, overflow, upright: true, ..Self::default() }
    }

    /// The same page in a strip beside a monitor: one row, or two columns.
    fn row(width: f32, height: f32, full: bool, count: usize, scroll: f32) -> Self {
        // In a high strip as big as all of them fit without scrolling, but never tiny.
        let all = |rows: usize| (height / rows as f32).min(width / (count.div_ceil(rows).max(1) as f32 * 1.15));
        let low = (1..=3).map(all).fold(width * 0.16, f32::max).min(height);
        let (w, h) = if full { (width * 0.48, width * 0.48) } else { (low * 1.15, low) };
        let rows = (height / h + 0.001).floor().max(1.0) as usize;
        let fits = (width / w + 0.001).floor().max(1.0) as usize;
        let columns = count.div_ceil(rows).max(count.min(fits)).max(1);
        let size = (columns.min(fits) as f32 * w, count.div_ceil(columns) as f32 * h);
        let window = Rect::new((width - size.0) / 2.0, (height - size.1) / 2.0, size.0, size.1);
        let overflow = columns as f32 * w - window.w;
        let scroll = scroll.clamp(0.0, overflow);
        let tiles = (0..count)
            .map(|i| {
                // What needs scrolling fills the visible part first.
                let (x, y) = if overflow > 1.0 { (i / rows, i % rows) } else { (i % columns, i / columns) };
                Rect::new(window.x + x as f32 * w - scroll, window.y + y as f32 * h, w, h)
            })
            .collect();
        Self { tiles, window, overflow, upright: full, ..Self::default() }
    }

    /// The page buttons, or only dots, and the place they leave: beside them on a low strip, below them elsewhere.
    fn tabs(width: f32, height: f32, full: bool, count: usize, dots: bool) -> (Vec<Rect>, Rect) {
        let side = full && height > width * 3.0;
        let (columns, w, h) = match (full, side, dots) {
            (false, _, false) => {
                let w = (height * 0.9).min(width * 0.3 / count.div_ceil(2) as f32);
                (count.div_ceil(2), w, w / 1.8)
            }
            (false, _, true) => (1, height * 0.2, height / count as f32),
            (true, true, false) => (2, width / 2.0, width * 0.28),
            (true, true, true) => (count, width / count as f32, width * 0.14),
            (true, false, false) => (count, (width / count as f32).min(width.min(height) * 0.3), width.min(height) * 0.08),
            (true, false, true) => (count, width.min(height) * 0.04, width.min(height) * 0.04),
        };
        let (wide, high) = (columns as f32 * w, count.div_ceil(columns) as f32 * h);
        let left = if full { (width - wide) / 2.0 } else { 0.0 };
        let top = if full { 0.0 } else { (height - high) / 2.0 };
        let tabs = (0..count).map(|i| Rect::new(left + (i % columns) as f32 * w, top + (i / columns) as f32 * h, w, h)).collect();
        let rest = if full { Rect::new(0.0, high, width, height - high) } else { Rect::new(wide, 0.0, width - wide, height) };
        (tabs, rest)
    }

    fn shift(&mut self, x: f32, y: f32) {
        let one = [&mut self.cover, &mut self.title, &mut self.window];
        let many = [&mut self.extras, &mut self.tiles, &mut self.cells];
        for r in one.into_iter().chain(&mut self.buttons).chain(many.into_iter().flatten()) {
            (r.x, r.y) = (r.x + x, r.y + y);
        }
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
            let (x, middle) = (cell.x + cell.h * 0.18, cell.y + cell.h / 2.0);
            let (start, end) = (x + icon * 1.45, cell.right() - icon * 1.35);
            (
                Rect::new(x, middle - icon / 2.0, icon, icon),
                Rect::new(start, middle - cell.h * 0.03, end - start, cell.h * 0.06),
                Rect::new(end + icon * 0.2, middle - icon / 2.0, icon * 1.1, icon),
            )
        }
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        if let Some(i) = self.tabs.iter().position(|r| r.contains(x, y)) {
            return Hit::Tab(i);
        }
        if let Some(i) = self.tiles.iter().position(|r| r.contains(x, y) && self.window.contains(x, y)) {
            return Hit::Tile(i);
        }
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
    Tab(usize),
    Tile(usize),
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
    /// Lifting here without moving does what the button is for.
    Tile(usize),
    Slider(String),
    /// Where it was scrolled before.
    Swipe(f32),
}

/// One device's controls.
struct View {
    screen: Screen,
    /// The music is 0, then the user's own.
    page: usize,
    /// The program in front that this view last turned to, and the page from before.
    followed: String,
    back: Option<usize>,
    /// What a button says instead of its name: its page, its place, and since when.
    says: Option<(usize, usize, &'static str, Instant)>,
    scroll: f32,
    press: Option<(Press, i32, i32)>,
    /// The last picture sent; empty while the strip is away.
    sent: Vec<u8>,
    touched: Instant,
    /// What `sent` shows, to skip drawing the same again.
    shows: Option<Shows>,
}

type Shows = (Track, Vec<Volume>, Vec<Extra>, Pages, Now, (usize, Option<usize>, Option<(usize, &'static str)>, f32));

#[derive(Default)]
pub struct Strips {
    views: HashMap<String, View>,
    track: Track,
    volumes: Vec<Volume>,
    extras: Extras,
    pages: Option<Pages>,
    now: Now,
    /// The program in front, and the one seen last: leaving counts when it is seen twice.
    front: String,
    seen: String,
    read: Option<Instant>,
    /// Only while a device shows the PC's status.
    meter: Option<Meter>,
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
            let view = self.views.entry(screen.id.clone()).or_insert_with(|| View::new(screen.clone()));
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
            let pages = self.pages.get_or_insert_with(Pages::read);
            view.page = view.page.min(pages.last(&view.screen.id));
            view.follow(pages.of(&view.screen.id), &self.front);
            self.now.timers = timer::now();
            let mut now = self.now.clone();
            if !pages.is_status(view.page, &view.screen.id) {
                now.load = Load::default();
            }
            let shows = (
                self.track.clone(), self.volumes.clone(), self.extras.shown.clone(), pages.clone(), now.clone(),
                (view.page, view.pressed(), view.saying(), view.scroll),
            );
            if view.shows.as_ref() == Some(&shows) && !view.sent.is_empty() {
                continue;
            }
            let started = Instant::now();
            let picture = view.draw(painter, &self.track, &self.volumes, &self.extras.shown, pages, &now).map_err(|e| e.message())?;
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
            let hidden = system::setting(media::HIDDEN);
            let hidden = |key: &str| hidden.split('|').any(|name| name == media::file(key));
            self.volumes = volumes.into_iter().filter(|v| v.key == PC || !hidden(&v.key)).collect();
        }
        let pages = Pages::read();
        if pages.follow() {
            let now = front::now();
            // Switching windows brings Windows' own to the front for a moment.
            if now == self.seen || pages.has(&now) {
                self.front = now.clone();
            }
            self.seen = now;
        }
        self.now = Now::read(|s| pages.uses(s) || (s == Switch::Microphone && system::setting(extras::MICROPHONE) == "on"));
        if pages.uses_obs() {
            self.now.obs = obs::now();
        }
        if self.views.values().any(|v| pages.is_status(v.page, &v.screen.id) && !v.sent.is_empty()) {
            self.now.load = self.meter.get_or_insert_with(Meter::start).load();
        } else {
            self.meter = None;
        }
        self.pages = Some(pages);
        self.extras.look(self.now.mic);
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
        let pages = self.pages.get_or_insert_with(Pages::read);
        let own = pages.of(&tap.id);
        let last = pages.last(&tap.id);
        view.page = view.page.min(last);
        let places = view.places(self.volumes.len(), self.extras.shown.len(), pages);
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
                    Hit::Tab(i) => {
                        view.turn(i);
                        return;
                    }
                    Hit::Tile(i) => Press::Tile(i),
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
                if let Press::Maybe(_) | Press::Icon(_) | Press::Tile(_) = press {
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
                    Press::Maybe(_) | Press::Icon(_) | Press::Tile(_) => {}
                }
            }
            "up" => match view.press.take() {
                Some((Press::Maybe(Some(key)), ..)) => set(&mut self.volumes, &key),
                Some((Press::Icon(key), ..)) => {
                    if let Some(volume) = self.volumes.iter_mut().find(|v| v.key == key) {
                        let _ = volume.mute(!volume.muted);
                    }
                }
                Some((Press::Tile(i), ..)) => {
                    let page = view.page.checked_sub(1).and_then(|p| own.get(p));
                    if let Some(button) = page.and_then(|p| p.buttons.get(i)) {
                        let blocked = self.now.shows(button, &tap.id, !view.screen.all).1;
                        let again = view.saying() == Some((i, AGAIN));
                        view.says = None;
                        if let Some(timer) = timer::now().iter().find(|t| t.on(button)) {
                            if again || timer.rings {
                                timer::stop(button);
                            } else {
                                view.says = Some((view.page, i, AGAIN, Instant::now()));
                            }
                            return;
                        }
                        if let (Some(why), true) = (blocked, button.switch() != Some(Switch::Hotspot)) {
                            view.says = Some((view.page, i, why, Instant::now()));
                        } else if button.asks() && !again {
                            view.says = Some((view.page, i, AGAIN, Instant::now()));
                        } else if let (Some(Switch::Microphone), Some(muted)) = (button.switch(), self.now.mic) {
                            // Quick, and it must show at once.
                            if mic::mute(!muted).is_ok() {
                                self.now.mic = Some(!muted);
                            }
                        } else {
                            pages::press(button, &tap.id);
                        }
                    }
                }
                // Past the end of what scrolls comes the next page.
                Some((Press::Swipe(from), from_x, from_y)) if pages.swipe => {
                    let (dx, dy) = (tap.x - from_x, tap.y - from_y);
                    let page = if dx.abs() < TURN.max(dy.abs()) {
                        view.page
                    } else if dx > 0 && from < 1.0 {
                        view.page.saturating_sub(1)
                    } else if dx < 0 && from > places.overflow - 1.0 {
                        (view.page + 1).min(last)
                    } else {
                        view.page
                    };
                    if page != view.page {
                        view.turn(page);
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
    fn new(screen: Screen) -> Self {
        Self {
            screen, page: 0, followed: String::new(), back: None, says: None, scroll: 0.0, press: None, sent: vec![],
            touched: Instant::now(), shows: None,
        }
    }

    /// The user goes to another page, and stays there.
    fn turn(&mut self, page: usize) {
        (self.page, self.scroll, self.back) = (page, 0.0, None);
    }

    /// Shows the page that belongs to the program in front, and afterwards the one from before.
    fn follow(&mut self, own: &[Page], front: &str) {
        // Not under a finger.
        if self.press.is_some() || self.followed == front {
            return;
        }
        self.followed = front.into();
        let before = self.page;
        if let Some(i) = own.iter().position(|p| p.programs.iter().any(|name| name == front)) {
            self.back.get_or_insert(before);
            self.page = i + 1;
        } else if let Some(back) = self.back.take() {
            self.page = back;
        }
        if self.page != before {
            self.scroll = 0.0;
        }
    }

    /// What one button on this page says now instead of its name.
    fn saying(&self) -> Option<(usize, &'static str)> {
        self.says.filter(|(page, .., since)| *page == self.page && since.elapsed() < SAYS).map(|(_, i, text, _)| (i, text))
    }

    fn places(&self, volumes: usize, extras: usize, pages: &Pages) -> Places {
        let (width, height) = (self.screen.width as f32, self.screen.height as f32);
        let full = self.screen.all || height > width;
        let own = pages.of(&self.screen.id);
        let last = pages.last(&self.screen.id);
        let (tabs, rest) = if last == 0 {
            (vec![], Rect::new(0.0, 0.0, width, height))
        } else {
            Places::tabs(width, height, full, last + 1, !pages.tabs)
        };
        let mut places = match self.page.checked_sub(1).and_then(|p| own.get(p)) {
            Some(page) if self.screen.all => Places::grid(rest.w, rest.h, page.grid, page.buttons.len(), self.scroll),
            Some(page) => Places::row(rest.w, rest.h, full, page.buttons.len(), self.scroll),
            None if pages.is_status(self.page, &self.screen.id) => {
                Places { window: Rect::new(0.0, 0.0, rest.w, rest.h), upright: full, ..Places::default() }
            }
            None => Places::new(rest.w, rest.h, full, volumes, extras, self.scroll),
        };
        places.shift(rest.x, rest.y);
        Places { tabs, ..places }
    }

    /// The tile under the finger.
    fn pressed(&self) -> Option<usize> {
        match self.press {
            Some((Press::Tile(i), ..)) => Some(i),
            _ => None,
        }
    }

    fn leave(&mut self, engine: &Engine) {
        if !self.sent.is_empty() && engine.strip_hide(&self.screen.id).is_ok() {
            (self.sent, self.press, self.shows) = (vec![], None, None);
        }
        self.touched = Instant::now().checked_sub(AWAY * 2).unwrap_or(self.touched);
    }

    fn draw(
        &self, p: &mut Painter, track: &Track, volumes: &[Volume], extras: &[Extra], pages: &Pages, now: &Now,
    ) -> windows::core::Result<Vec<u8>> {
        let places = self.places(volumes.len(), extras.len(), pages);
        let own = pages.of(&self.screen.id);
        p.begin(self.screen.width, self.screen.height)?;
        for (i, tab) in places.tabs.iter().enumerate() {
            let on = i == self.page;
            if !pages.tabs {
                let radius = tab.w.min(tab.h) * 0.22;
                p.dot(tab.x + tab.w / 2.0, tab.y + tab.h / 2.0, radius, if on { WHITE } else { DIM })?;
                continue;
            }
            let gap = tab.h * 0.07;
            let inside = Rect::new(tab.x + gap, tab.y + gap, tab.w - gap * 2.0, tab.h - gap * 2.0);
            p.fill(inside, inside.h * 0.25, if on { BLUE } else { DIM })?;
            let name = if i == 0 { t("Music") } else { own.get(i - 1).map_or("PC", |p| &p.name) };
            let words = Rect::new(inside.x + gap * 2.0, inside.y, inside.w - gap * 4.0, inside.h);
            p.text(name, words, inside.h * 0.36, if on { BACK } else { WHITE }, true)?;
        }
        if let Some(page) = self.page.checked_sub(1).and_then(|i| own.get(i)) {
            self.draw_page(p, page, &places, now)?;
            self.draw_more(p, &places)?;
            return p.finish();
        }
        if pages.is_status(self.page, &self.screen.id) {
            Self::draw_status(p, places.window, &now.load)?;
            return p.finish();
        }
        p.cover(places.cover, track)?;
        let title = places.title;
        let empty = track.title.is_empty() && track.artist.is_empty();
        let name = if empty { t("Nothing playing") } else { &track.title };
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
            let lock = matches!(extra.kind, Kind::Lock | Kind::Mic);
            let symbol = match extra.kind {
                Kind::DiscordMic | Kind::SpeakMic | Kind::Mic => "\u{E720}",
                Kind::DiscordSound | Kind::SpeakSound => "\u{E7F6}",
                Kind::Lock => "\u{E72E}",
            };
            let at = if lock { part(0.25, 0.25, 0.5) } else { part(0.16, 0.16, 0.5) };
            // TeamSpeak can't be muted while it is on no server, nor a PC without a microphone.
            let ready = extra.muted.is_some() || !matches!(extra.kind, Kind::SpeakMic | Kind::SpeakSound | Kind::Mic);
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
        self.draw_more(p, &places)?;
        p.finish()
    }

    fn draw_page(&self, p: &mut Painter, page: &Page, places: &Places, now: &Now) -> windows::core::Result<()> {
        if page.buttons.is_empty() {
            let (w, h) = (self.screen.width as f32, self.screen.height as f32);
            let size = (h * 0.2).min(w * 0.04).max(18.0);
            return p.text(t("Add buttons in Second Screen on the PC"), Rect::new(0.0, 0.0, w, h), size, GREY, true);
        }
        p.clip(places.window);
        for (i, (tile, button)) in places.tiles.iter().zip(page.buttons.iter().map(Some).chain(std::iter::repeat(None))).enumerate() {
            if tile.right() <= places.window.x || tile.x >= places.window.right() {
                continue;
            }
            let part = |x: f32, y: f32, w: f32, h: f32| {
                Rect::new(tile.x + tile.w * x, tile.y + tile.h * y, tile.w * w, tile.h * h)
            };
            let inside = part(0.04, 0.04, 0.92, 0.92);
            let Some(button) = button else {
                p.fill(inside, tile.h * 0.12, D2D1_COLOR_F { a: 0.3, ..DIM })?;
                continue;
            };
            let (on, blocked) = now.shows(button, &self.screen.id, !self.screen.all);
            let timer = now.timers.iter().find(|t| t.on(button));
            let muted = on && button.switch() == Some(Switch::Microphone);
            let live = on && matches!(button.steps[..], [Does::Obs(Obs::Record | Obs::Stream)]);
            let on = on || timer.is_some_and(|t| !t.rings);
            // Muted, recording and streaming are red, and a timer that rings blinks in yellow.
            let color = if muted || live { 1 } else if timer.is_some_and(|t| t.lit) { 3 } else { button.color };
            let (on, (_, rgb)) = (on && !muted && !live, COLORS[color]);
            let fill = if on || (color == 0 && self.pressed() == Some(i)) { BLUE } else { paint::color(rgb) };
            p.fill(inside, tile.h * 0.12, fill)?;
            if color != 0 && self.pressed() == Some(i) {
                p.fill(inside, tile.h * 0.12, D2D1_COLOR_F { a: 0.3, ..WHITE })?;
            }
            // Light on the dark colors: gray, red and purple.
            let ink = if !on && matches!(color, 0 | 1 | 6) { WHITE } else { BACK };
            let side = tile.h * 0.44;
            let icon = Rect::new(tile.x + (tile.w - side) / 2.0, tile.y + tile.h * 0.15, side, side);
            Self::draw_icon(p, button, icon, if blocked.is_some() { D2D1_COLOR_F { a: 0.5, ..ink } } else { ink })?;
            if muted {
                p.strike_in(icon, paint::color(rgb), WHITE)?;
            }
            let name = match self.saying() {
                Some((at, text)) if at == i => t(text),
                _ if timer.is_some() => timer.map_or("", |t| &t.text),
                _ if muted => t("Muted"),
                // On its way, such as a hotspot that Windows hasn't started.
                _ if button.switch() == Some(Switch::Speaker) && !now.speaker.is_empty() => &now.speaker,
                _ if on && blocked.is_some() => blocked.map_or("", t),
                _ => &button.name,
            };
            p.text(name, part(0.09, 0.66, 0.82, 0.24), tile.h * 0.135, ink, true)?;
        }
        p.unclip();
        Ok(())
    }

    /// Each number with its last minute, in cards that fill the page.
    fn draw_status(p: &Painter, window: Rect, load: &Load) -> windows::core::Result<()> {
        let cards = load.cards();
        for (card, at) in cards.iter().zip(cells(window, cards.len())) {
            let gap = at.w.min(at.h) * 0.04;
            let card_at = Rect::new(at.x + gap, at.y + gap, at.w - gap * 2.0, at.h - gap * 2.0);
            p.fill(card_at, gap * 2.0, DIM)?;
            let line = (card_at.h * 0.16).min(card_at.w * 0.11);
            let (x, w) = (card_at.x + line * 0.6, card_at.w - line * 1.2);
            let row = |from: f32, lines: f32| Rect::new(x, card_at.y + line * from, w, line * lines);
            p.text(t(card.name), row(0.3, 1.0), line * 0.7, GREY, false)?;
            p.text(&card.value, row(1.2, 1.7), line * 1.3, WHITE, false)?;
            p.text(&card.about, row(2.8, 1.0), line * 0.7, GREY, false)?;
            let (top, bottom, step) = (card_at.y + line * 4.0, card_at.bottom() - line * 0.5, w / SECONDS as f32);
            for (i, share) in card.curve.iter().rev().enumerate() {
                let h = ((bottom - top) * share.clamp(0.0, 1.0)).max(2.0);
                p.fill(Rect::new(x + w - step * (i + 1) as f32, bottom - h, step * 0.75, h), 0.0, BLUE)?;
            }
        }
        Ok(())
    }

    fn draw_icon(p: &mut Painter, button: &Own, at: Rect, ink: D2D1_COLOR_F) -> windows::core::Result<()> {
        let symbol = match (&button.icon, button.main()) {
            (Icon::Symbol(symbol), _) => *symbol,
            (Icon::Picture(name), _) => {
                if p.picture_file(&picture::path(name), at)? {
                    return Ok(());
                }
                '\u{E722}'
            }
            (Icon::Own, Some(Does::Open(what))) if what.contains("://") => '\u{E774}',
            (Icon::Own, Some(Does::Open(what))) => {
                if p.picture_of(what, at)? {
                    return Ok(());
                }
                '\u{E8A7}'
            }
            (Icon::Own, Some(Does::Switch(Switch::Sound))) => '\u{E767}',
            (Icon::Own, Some(Does::Switch(Switch::Place))) => '\u{E709}',
            (Icon::Own, Some(Does::Switch(Switch::Hotspot))) => '\u{E701}',
            (Icon::Own, Some(Does::Switch(Switch::Microphone))) => '\u{E720}',
            (Icon::Own, Some(Does::Switch(Switch::Window))) => '\u{E7F4}',
            (Icon::Own, Some(Does::Switch(Switch::Laptop))) => '\u{E7F8}',
            (Icon::Own, Some(Does::Switch(Switch::Speaker))) => '\u{E7F5}',
            (Icon::Own, Some(Does::Obs(Obs::Record))) => '\u{E7C8}',
            (Icon::Own, Some(Does::Obs(Obs::Stream))) => '\u{E704}',
            (Icon::Own, Some(Does::Obs(Obs::Pause))) => '\u{E769}',
            (Icon::Own, Some(Does::Obs(Obs::Scene(_)))) => '\u{E714}',
            (Icon::Own, Some(Does::Timer(_))) => '\u{E916}',
            (Icon::Own, _) => '\u{E765}',
        };
        p.symbol(&symbol.to_string(), at, ink)
    }

    /// Marks where there is more to swipe to.
    fn draw_more(&self, p: &Painter, places: &Places) -> windows::core::Result<()> {
        for (more, x) in [(self.scroll > 1.0, places.window.x), (self.scroll < places.overflow - 1.0, places.window.right() - 6.0)] {
            if more {
                p.fill(Rect::new(x, places.window.y + places.window.h * 0.3, 6.0, places.window.h * 0.4), 3.0, GREY)?;
            }
        }
        Ok(())
    }
}

/// Splits a place among cards, with the columns that make them largest.
fn cells(all: Rect, count: usize) -> Vec<Rect> {
    let size = |columns: usize| (all.w / columns as f32, all.h / count.div_ceil(columns) as f32);
    let room = |columns: &usize| (size(*columns).0 / 1.4).min(size(*columns).1);
    let columns = (1..=count).max_by(|a, b| room(a).total_cmp(&room(b))).unwrap_or(1);
    let (w, h) = size(columns);
    (0..count).map(|i| Rect::new(all.x + (i % columns) as f32 * w, all.y + (i / columns) as f32 * h, w, h)).collect()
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
        let view = View { sent: vec![0], ..View::new(screen) };
        let none = Pages::parse("");
        let places = view.places(strips.volumes.len(), 0, &none);
        strips.pages = Some(none);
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
            [(2360.0, 200.0, false), (1640.0, 192.0, false), (2360.0, 504.0, false), (2360.0, 584.0, false), (1640.0, 840.0, false), (2360.0, 1640.0, true), (1178.0, 2556.0, true), (2556.0, 1178.0, true), (288.0, 1640.0, true)]
        {
            for count in 1..=6 {
                let places = Places::new(width, height, full, 3, count, 0.0);
                assert_eq!(places.extras.len(), count);
                let pc = places.cells[2];
                assert!(places.window.w > 0.0 && places.parts(pc).1.w > 0.0 && pc.right() <= width, "{width}x{height}: no room for sliders");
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
    fn own_pages_open_by_a_tap_or_a_swipe() {
        for (width, height, all) in
            [(2360, 200, false), (1640, 130, false), (2360, 504, false), (1640, 400, false), (1640, 840, false), (2360, 1640, true), (1178, 2556, true), (2556, 1178, true), (288, 1640, false)]
        {
            for tabs in [true, false] {
                let mut strips = Strips { volumes: media::examples(), pages: Some(pages::examples(tabs)), ..Default::default() };
                let screen = Screen { id: "s".into(), width, height, all, hide: false };
                let view = View { sent: vec![0], ..View::new(screen) };
                strips.views.insert("s".into(), view);
                let places = |strips: &Strips| {
                    strips.views["s"].places(strips.volumes.len(), 0, strips.pages.as_ref().unwrap())
                };
                let go = |strips: &mut Strips, kind: &str, x: f32, y: f32| {
                    strips.tap(&Tap { id: "s".into(), kind: kind.into(), finger: 1, x: x as i32, y: y as i32 });
                    strips.views["s"].page
                };
                let middle = |r: Rect| (r.x + r.w / 2.0, r.y + r.h / 2.0);
                // The page buttons cover nothing, and the music stays on the screen.
                let music = places(&strips);
                assert_eq!(music.tabs.len(), 3);
                // Programs past the window's edge wait for a swipe.
                let (pc, programs) = music.cells.split_last().unwrap();
                let shown = programs.iter().filter(|r| r.right() <= music.window.right() + 0.1);
                assert!(shown.clone().count() > 0);
                for r in shown.chain([pc, &music.cover]).chain(&music.buttons) {
                    assert!(r.right() <= width as f32 + 0.1 && r.bottom() <= height as f32 + 0.1);
                    for tab in &music.tabs {
                        assert!(tab.right() <= r.x + 0.1 || tab.bottom() <= r.y + 0.1, "{width}x{height}: a page button covers something");
                    }
                }
                let (x, y) = middle(music.tabs[1]);
                assert_eq!(go(&mut strips, "down", x, y), 1);
                let games = places(&strips);
                assert_eq!((games.tiles.len(), games.cells.len()), (if all { 6 } else { 5 }, 0));
                for (i, tile) in games.tiles.iter().enumerate() {
                    let (x, y) = middle(*tile);
                    assert_eq!(games.hit(x, y), Hit::Tile(i));
                    assert!(tile.x >= -0.1 && tile.right() <= width as f32 + 0.1 && tile.bottom() <= height as f32 + 0.1);
                }
                // Swiping over a button turns the page instead of pressing it.
                let (x, y) = middle(games.tiles[1]);
                let swipe = |strips: &mut Strips, by: f32| {
                    go(strips, "down", x, y);
                    go(strips, "move", x + by, y);
                    assert!(strips.views["s"].pressed().is_none());
                    go(strips, "up", x + by, y)
                };
                assert_eq!(swipe(&mut strips, -100.0), 2);
                assert_eq!(swipe(&mut strips, 100.0), 1);
                assert_eq!(swipe(&mut strips, 100.0), 0);
            }
        }
    }

    #[test]
    fn a_page_follows_its_program() {
        let mut pages = pages::examples(true);
        pages.edit("")[0].programs = vec!["game.exe".into()];
        pages.edit("")[1].programs = vec!["notes.exe".into()];
        let own = pages.of("");
        let mut view = View::new(Screen { id: "s".into(), width: 800, height: 600, all: true, hide: false });
        let go = |view: &mut View, front: &str| {
            view.follow(own, front);
            view.page
        };
        // There and back, also through another one.
        assert_eq!([go(&mut view, "game.exe"), go(&mut view, "notes.exe"), go(&mut view, "other.exe")], [1, 2, 0]);
        // The user's own choice stays, until the next program with a page.
        go(&mut view, "game.exe");
        view.turn(2);
        assert_eq!([go(&mut view, "game.exe"), go(&mut view, "other.exe"), go(&mut view, "game.exe")], [2, 2, 1]);
        assert_eq!(go(&mut view, "other.exe"), 2);
        // Not under a finger.
        view.press = Some((Press::Tile(0), 0, 0));
        assert_eq!(go(&mut view, "game.exe"), 2);
        view.press = None;
        assert_eq!(go(&mut view, "game.exe"), 1);
    }

    #[test]
    fn a_risky_button_wants_a_second_tap() {
        let mut pages = pages::examples(true);
        // Only the asking is tested: the waits are over before anything is switched.
        let hotspot = pages.edit("")[1].buttons[2].clone();
        let sound = pages.edit("")[1].buttons[0].clone();
        pages.edit("")[1].buttons = vec![hotspot, sound];
        let mut strips = Strips { pages: Some(pages), ..Default::default() };
        let screen = Screen { id: "s".into(), width: 2360, height: 1640, all: true, hide: false };
        strips.views.insert("s".into(), View { sent: vec![0], page: 2, ..View::new(screen) });
        let mut tap = |i: usize| {
            let r = strips.views["s"].places(0, 0, strips.pages.as_ref().unwrap()).tiles[i];
            for kind in ["down", "up"] {
                let (x, y) = ((r.x + r.w / 2.0) as i32, (r.y + r.h / 2.0) as i32);
                strips.tap(&Tap { id: "s".into(), kind: kind.into(), finger: 1, x, y });
            }
            strips.views["s"].saying()
        };
        assert_eq!(tap(0), Some((0, AGAIN)));
        // Another button takes the question back.
        assert_eq!(tap(1), Some((1, "No display")));
        assert_eq!(tap(0), Some((0, AGAIN)));
    }

    #[test]
    fn a_long_page_scrolls_before_it_turns() {
        // Three across and two down, the rest beside them.
        let grid = Places::grid(2000.0, 1500.0, [3, 2], 7, 0.0);
        assert_eq!((grid.tiles.len(), grid.overflow), (12, grid.window.w));
        assert!(grid.tiles[2].y == grid.tiles[0].y && grid.tiles[3].x == grid.tiles[0].x && grid.tiles[3].y > grid.tiles[0].y);
        assert_eq!(grid.hit(grid.tiles[6].x + 5.0, grid.tiles[6].y + 5.0), Hit::Nothing);
        let places = Places::row(2000.0, 200.0, false, 40, 0.0);
        assert!(places.overflow > 0.0);
        let end = Places::row(2000.0, 200.0, false, 40, 1e9);
        assert!((end.tiles[39].right() - end.window.right()).abs() < 1.0);
        // The first ones are in sight, whatever the shape.
        let side = Places::row(288.0, 1400.0, true, 40, 0.0);
        assert!((0..20).all(|i| side.tiles[i].right() <= side.window.right() + 0.1 && side.tiles[i].bottom() <= 1400.0));
        // Out of sight can't be pressed.
        assert_eq!(end.hit(end.tiles[0].x + 5.0, 100.0), Hit::Nothing);
    }

    #[test]
    fn the_status_page_comes_last_and_fills_any_shape() {
        let mut pages = pages::examples(true);
        pages.status = true;
        assert!(pages.last("") == 3 && pages.is_status(3, "") && !pages.is_status(2, ""));
        for (w, h, columns) in [(2300.0, 200.0, 5), (2360.0, 1500.0, 3), (288.0, 1500.0, 1)] {
            let cells = cells(Rect::new(10.0, 20.0, w, h), 5);
            assert_eq!(cells.iter().filter(|c| c.y == 20.0).count(), columns);
            assert!(cells.iter().all(|c| c.right() <= w + 10.1 && c.bottom() <= h + 20.1));
        }
        assert!(cells(Rect::default(), 0).is_empty());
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
            extra(Kind::Mic, "", Some(true)),
            extra(Kind::Lock, "", None),
        ];
        timer::start(&Own::new("Tea", Does::Timer(4)), 4);
        let mut painter = Painter::new().unwrap();
        for (name, width, height, all) in
            [("strip", 2360, 200, false), ("medium", 2360, 288, false), ("large", 2360, 504, false), ("high", 1640, 840, false), ("side", 288, 1640, false), ("pad", 2360, 1640, true), ("phone", 2556, 1178, true), ("upright", 1640, 2360, true)]
        {
            let screen = Screen { id: String::new(), width, height, all, hide: false };
            for (page, tabs) in [(0, true), (1, true), (2, false), (3, true)] {
                let (screen, mut pages) = (screen.clone(), pages::examples(tabs));
                pages.status = true;
                let now = Now { sound: screen.id.clone(), away: true, hotspot: (true, false), mic: Some(true), laptop: Some((true, true)), speaker: "Headphones".into(), timers: timer::now(), load: Load::example(), ..Default::default() };
                let view = View { page, ..View::new(screen) };
                let started = Instant::now();
                let picture = view.draw(&mut painter, &track, &volumes, &extras, &pages, &now).unwrap();
                println!("{name} {page}: {:?}, again {:?}", started.elapsed(), {
                    let again = Instant::now();
                    view.draw(&mut painter, &track, &volumes, &extras, &pages, &now).unwrap();
                    again.elapsed()
                });
                std::fs::write(format!("{name}{page}-{width}x{height}.rgba"), picture).unwrap();
            }
        }
    }
}
