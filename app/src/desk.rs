//! The screens as they stand on the desk, in inches. Windows places them by pixels, so a small sharp
//! tablet counts as a big screen there.
use crate::system;
use serde_json::{Map, Value, json};

/// Whether the mouse follows the desk.
pub const ON: &str = "desk";
/// The sizes the user gave, by screen.
pub const SIZES: &str = "desk-sizes";
/// Where the screens stand, by which ones there are.
const PLACES: &str = "desk-places";

pub const SMALLEST: f64 = 3.0;
pub const LARGEST: f64 = 120.0;
/// Dropped this close to another screen's edge, it goes there.
const SNAP: f64 = 0.4;
/// Two screens must be beside each other for this long, or the mouse hardly finds the way.
const SHARED: f64 = 0.3;

type Point = (f64, f64);

/// One of Windows' monitors.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Screen {
    /// The device's, or Windows' name for the monitor's plug.
    pub id: String,
    pub name: String,
    /// Windows' name for where it draws.
    pub source: String,
    pub device: bool,
    pub main: bool,
    /// In Windows' pixels.
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    /// Without the taskbar: left, top, right and bottom.
    pub work: [i32; 4],
    /// All of the device's screen, which can also have controls beside the monitor.
    pub glass: Point,
    /// Where the monitor begins on it.
    pub inset: Point,
    /// The diagonal as the monitor tells it.
    pub told: Option<f64>,
}

impl Screen {
    /// The diagonal in inches: the user's word counts more than the monitor's.
    pub fn inches(&self) -> Option<f64> {
        read(SIZES)[&self.id].as_f64().or(self.told).filter(|i| (SMALLEST..=LARGEST).contains(i))
    }

    /// Something to draw and to start from, until the user tells.
    pub fn guess(&self) -> f64 {
        match self.device {
            _ if !self.device => 24.0,
            _ if self.name.to_lowercase().contains("phone") => 6.1,
            _ => 11.0,
        }
    }

    /// Pixels per inch.
    pub fn density(&self) -> f64 {
        self.glass.0.hypot(self.glass.1) / self.inches().unwrap_or_else(|| self.guess())
    }

    /// Width and height in inches.
    pub fn size(&self) -> Point {
        let density = self.density();
        (self.glass.0 / density, self.glass.1 / density)
    }
}

fn read(name: &str) -> Value {
    serde_json::from_str(&system::setting(name)).unwrap_or_default()
}

fn write(name: &str, key: &str, value: Value) {
    let mut all = match read(name) {
        Value::Object(all) => all,
        _ => Map::new(),
    };
    all.insert(key.into(), value);
    system::set_setting(name, &Value::Object(all).to_string());
}

pub fn save_size(screen: &Screen, inches: f64) {
    write(SIZES, &screen.id, json!(inches.clamp(SMALLEST, LARGEST)));
}

/// The same screens in another order are the same desk; a turned tablet makes another one.
fn key(screens: &[Screen]) -> String {
    let mut ids: Vec<_> = screens.iter().map(|s| format!("{}{}", s.id, if s.glass.1 > s.glass.0 { "^" } else { "" })).collect();
    ids.sort();
    ids.join("|")
}

/// The top left corner of each screen, in inches.
pub fn places(screens: &[Screen]) -> Vec<Point> {
    let saved = &read(PLACES)[key(screens)];
    let place = |s: &Screen| Some((saved[&s.id][0].as_f64()?, saved[&s.id][1].as_f64()?));
    match screens.iter().map(place).collect::<Option<Vec<_>>>() {
        // A size given later can make them cover each other.
        Some(saved) if !cover(screens, &saved) => saved,
        _ => as_in_windows(screens),
    }
}

pub fn save_places(screens: &[Screen], places: &[Point]) {
    let all: Map<_, _> = screens.iter().zip(places).map(|(s, (x, y))| (s.id.clone(), json!([x, y]))).collect();
    write(PLACES, &key(screens), all.into());
}

fn cover(screens: &[Screen], places: &[Point]) -> bool {
    let all: Vec<_> = screens.iter().zip(places).map(|(s, at)| (*at, s.size())).collect();
    all.iter().enumerate().any(|(i, a)| all[i + 1..].iter().any(|b| covers(*a, *b)))
}

fn covers((a, size): (Point, Point), (b, other): (Point, Point)) -> bool {
    const TOUCH: f64 = 0.001;
    a.0 + size.0 > b.0 + TOUCH && b.0 + other.0 > a.0 + TOUCH && a.1 + size.1 > b.1 + TOUCH && b.1 + other.1 > a.1 + TOUCH
}

/// Each one at the side of the main screen where Windows has it, in real size.
fn as_in_windows(screens: &[Screen]) -> Vec<Point> {
    let mut places = vec![(0.0, 0.0); screens.len()];
    let Some(main) = screens.iter().position(|s| s.main) else { return places };
    let m = &screens[main];
    let mut done = vec![main];
    for (i, s) in screens.iter().enumerate().filter(|(i, _)| *i != main) {
        let (size, all) = (s.size(), m.size());
        // How far its middle is along the main screen.
        let along = |at: i32, long: i32, from: i32, of: i32| f64::from(2 * at + long - 2 * from) / f64::from(2 * of.max(1));
        let x = along(s.left, s.width, m.left, m.width) * all.0 - size.0 / 2.0;
        let y = along(s.top, s.height, m.top, m.height) * all.1 - size.1 / 2.0;
        let at = if s.top >= m.top + m.height {
            (x, all.1)
        } else if s.top + s.height <= m.top {
            (x, -size.1)
        } else if s.left >= m.left {
            (all.0, y)
        } else {
            (-size.0, y)
        };
        let others: Vec<_> = done.iter().map(|o| (places[*o], screens[*o].size())).collect();
        places[i] = settle(at, size, &others);
        done.push(i);
    }
    places
}

/// The nearest place to `at` that covers no other screen, at an edge if one is near.
pub fn settle(at: Point, size: Point, others: &[(Point, Point)]) -> Point {
    let options = |at: f64, size: f64, others: &[(f64, f64)]| {
        let mut all = vec![(at, SNAP)];
        for (from, long) in others {
            let near = [from - size, from + long, *from, from + long - size, from + (long - size) / 2.0];
            all.extend(near.map(|to| (to, (to - at).abs())));
        }
        all
    };
    let across = options(at.0, size.0, &others.iter().map(|(p, s)| (p.0, s.0)).collect::<Vec<_>>());
    let down = options(at.1, size.1, &others.iter().map(|(p, s)| (p.1, s.1)).collect::<Vec<_>>());
    let all = across.iter().flat_map(|x| down.iter().map(move |y| ((x.0, y.0), x.1 + y.1)));
    all.filter(|(place, _)| !others.iter().any(|other| covers((*place, size), *other)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(at, |(place, _)| place)
}

/// A screen that the mouse can be on.
#[derive(Clone, Debug, PartialEq)]
struct Spot {
    /// In pixels.
    left: f64,
    top: f64,
    wide: f64,
    high: f64,
    density: f64,
    /// In inches.
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Spot {
    fn pixel(&self, (x, y): Point) -> (i32, i32) {
        let pixel = |at: f64, from: f64, long: f64| (from + (at * self.density).floor().clamp(0.0, long - 1.0)) as i32;
        (pixel(x - self.x, self.left, self.wide), pixel(y - self.y, self.top, self.high))
    }

    /// Whether they are beside or above each other, so the mouse can go straight over.
    fn meets(&self, other: &Self) -> bool {
        let shared = |a: f64, long: f64, b: f64, other: f64| (a + long).min(b + other) - a.max(b) >= SHARED;
        shared(self.x, self.w, other.x, other.w) || shared(self.y, self.h, other.y, other.h)
    }
}

/// The mouse's way over the desk.
#[derive(Clone, Debug, PartialEq)]
pub struct Desk {
    spots: Vec<Spot>,
    /// Pixels of the main screen per inch: how far the hand's movement goes.
    speed: f64,
    /// The mouse's exact place: a slow movement on a coarse screen is less than a pixel.
    on: usize,
    at: Point,
}

impl Desk {
    /// None if a size is missing or the mouse couldn't reach every screen.
    pub fn new(screens: &[Screen], places: &[Point]) -> Option<Self> {
        if screens.len() < 2 || screens.iter().any(|s| s.inches().is_none()) {
            return None;
        }
        let spot = |(s, at): (&Screen, &Point)| {
            let density = s.density();
            let (wide, high) = (f64::from(s.width), f64::from(s.height));
            Spot {
                left: s.left.into(), top: s.top.into(), wide, high, density,
                x: at.0 + s.inset.0 / density, y: at.1 + s.inset.1 / density, w: wide / density, h: high / density,
            }
        };
        let spots: Vec<_> = screens.iter().zip(places).map(spot).collect();
        let mut seen = vec![0];
        for i in 0..spots.len() {
            let from = *seen.get(i)?;
            for to in 0..spots.len() {
                if !seen.contains(&to) && spots[from].meets(&spots[to]) {
                    seen.push(to);
                }
            }
        }
        let speed = screens.iter().find(|s| s.main)?.density();
        Some(Self { spots, speed, on: 0, at: (f64::NAN, f64::NAN) })
    }

    /// Whether both have the same screens at the same places, wherever the mouse is.
    pub fn same(&self, other: &Self) -> bool {
        self.spots == other.spots && self.speed == other.speed
    }

    /// All of Windows' desktop: left, top, width and height.
    pub fn bounds(&self) -> [i32; 4] {
        let edge = |of: fn(&Spot) -> f64, better: fn(f64, f64) -> f64| self.spots.iter().map(of).reduce(better).unwrap_or(0.0);
        let (left, top) = (edge(|s| s.left, f64::min), edge(|s| s.top, f64::min));
        let (right, bottom) = (edge(|s| s.left + s.wide, f64::max), edge(|s| s.top + s.high, f64::max));
        [left, top, right - left, bottom - top].map(|n| n as i32)
    }

    /// Where the mouse goes from pixel `from` when Windows would move it to `to`.
    pub fn follow(&mut self, from: (i32, i32), to: (i32, i32)) -> Option<(i32, i32)> {
        if self.at.0.is_nan() || self.spots[self.on].pixel(self.at) != from {
            let (x, y) = (f64::from(from.0), f64::from(from.1));
            self.on = self.spots.iter().position(|s| {
                (s.left..s.left + s.wide).contains(&x) && (s.top..s.top + s.high).contains(&y)
            })?;
            let s = &self.spots[self.on];
            self.at = (s.x + (x - s.left + 0.5) / s.density, s.y + (y - s.top + 0.5) / s.density);
        }
        self.go((f64::from(to.0 - from.0) / self.speed, f64::from(to.1 - from.1) / self.speed));
        Some(self.spots[self.on].pixel(self.at))
    }

    /// From edge to edge. Where no screen stands behind an edge, it slides along.
    fn go(&mut self, (mut dx, mut dy): Point) {
        // Each turn ends the movement, one direction of it, or a screen.
        for _ in 0..2 * self.spots.len() + 2 {
            let s = &self.spots[self.on];
            // The part of the movement until an edge.
            let part = |by: f64, at: f64, from: f64, long: f64| match by {
                0.0 => f64::INFINITY,
                _ if by > 0.0 => ((from + long - at) / by).max(0.0),
                _ => ((from - at) / by).max(0.0),
            };
            let (across, down) = (part(dx, self.at.0, s.x, s.w), part(dy, self.at.1, s.y, s.h));
            let now = across.min(down).min(1.0);
            self.at = (self.at.0 + dx * now, self.at.1 + dy * now);
            if across.min(down) >= 1.0 {
                return;
            }
            (dx, dy) = (dx * (1.0 - now), dy * (1.0 - now));
            let side = across < down;
            let gap = |o: &Spot| match side {
                true if dx > 0.0 => o.x - s.x - s.w,
                true => s.x - o.x - o.w,
                false if dy > 0.0 => o.y - s.y - s.h,
                false => s.y - o.y - o.h,
            };
            let behind = |o: &Spot| {
                let there = if side { (o.y..o.y + o.h).contains(&self.at.1) } else { (o.x..o.x + o.w).contains(&self.at.0) };
                there && gap(o) > -0.01
            };
            let next = (0..self.spots.len()).filter(|i| *i != self.on && behind(&self.spots[*i]));
            let next = next.min_by(|a, b| gap(&self.spots[*a]).total_cmp(&gap(&self.spots[*b])));
            match next {
                Some(i) => {
                    let o = &self.spots[i];
                    if side {
                        self.at.0 = if dx > 0.0 { o.x } else { o.x + o.w };
                    } else {
                        self.at.1 = if dy > 0.0 { o.y } else { o.y + o.h };
                    }
                    self.on = i;
                }
                None if side => dx = 0.0,
                None => dy = 0.0,
            }
        }
    }
}

/// Windows' scales, in percent.
pub const SCALES: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];

/// The scale that makes text about as big as on the main screen, of those up to `most`.
pub fn best_scale(screen: &Screen, main: &Screen, scale: u32, most: u32) -> u32 {
    let ideal = f64::from(scale) * screen.density() / main.density();
    let far = |s: &u32| (f64::from(*s) - ideal).abs();
    SCALES.into_iter().filter(|s| *s <= most).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(100)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(id: &str, at: (i32, i32), size: (i32, i32), inches: f64) -> Screen {
        Screen {
            id: id.into(), main: id == "monitor", device: id != "monitor",
            left: at.0, top: at.1, width: size.0, height: size.1,
            glass: (size.0.into(), size.1.into()), told: Some(inches), ..Screen::default()
        }
    }

    /// A 34 inch monitor and an 11 inch tablet below its middle, as Windows has them.
    fn two() -> Vec<Screen> {
        vec![screen("monitor", (0, 0), (3440, 1440), 34.2), screen("tablet", (551, 1440), (2360, 1640), 10.9)]
    }

    fn desk(screens: &[Screen]) -> Desk {
        Desk::new(screens, &as_in_windows(screens)).unwrap()
    }

    #[test]
    fn the_mouse_goes_down_only_above_the_tablet() {
        let screens = two();
        let (at, size, dense) = (as_in_windows(&screens)[1], screens[1].size(), screens[0].density());
        let (left, right) = ((at.0 * dense) as i32, ((at.0 + size.0) * dense) as i32);
        assert!((1200..1280).contains(&left) && (2180..2260).contains(&right), "{left} to {right}");
        let go = |from: (i32, i32), by: (i32, i32)| desk(&two()).follow(from, (from.0 + by.0, from.1 + by.1)).unwrap();
        assert_eq!(go((600, 1430), (0, 50)), (600, 1439));
        assert_eq!(go((left - 9, 1439), (0, 50)).1, 1439);
        let (x, y) = go((left + 5, 1430), (0, 50));
        assert!(x < 580 && y > 1440, "{x}, {y}");
        let (x, y) = go((right - 5, 1430), (0, 50));
        assert!(x > 2880 && y > 1440, "{x}, {y}");
        // A flick doesn't jump over it, and its other edges are the end.
        assert_eq!(go((1720, 1430), (0, 9000)).1, 3079);
        assert_eq!(go((560, 2000), (-300, 0)), (551, 2000));
        // Back at the same spot. Almost in the middle became the middle.
        let (x, y) = go((1731, 1450), (0, -300));
        assert!((x - 1720).abs() < 4 && y < 1440, "{x}, {y}");
        // Inside the monitor nothing changes.
        assert_eq!(go((10, 10), (7, 9)), (17, 19));
    }

    #[test]
    fn the_same_hand_movement_goes_equally_far() {
        let mut d = desk(&two());
        let mut at = (1000, 2000);
        // An inch on the monitor, one pixel at a time.
        for _ in 0..109 {
            at = d.follow(at, (at.0 + 1, at.1)).unwrap();
        }
        assert!((at.0 - 1264).abs() < 4 && at.1 == 2000, "{at:?}");
        // A monitor with half the density needs two of them for a pixel.
        let mut d = desk(&[screen("monitor", (0, 0), (2000, 1000), 10.0), screen("old", (2000, 0), (1000, 500), 10.0)]);
        let mut at = (2500, 250);
        for _ in 0..100 {
            at = d.follow(at, (at.0 - 1, at.1)).unwrap();
        }
        assert!((at.0 - 2450).abs() < 2, "{at:?}");
    }

    #[test]
    fn it_jumps_a_gap_and_never_leaves_the_screens() {
        let mut screens = two();
        screens.push(screen("phone", (3440, 0), (1179, 2556), 6.1));
        // The phone stands far to the right of the tablet, which touches nothing.
        let places = [(0.0, 0.0), (11.0, 14.0), (28.0, 15.0)];
        let mut d = Desk::new(&screens, &places).unwrap();
        assert!(d.follow((2900, 2000), (3300, 2000)).unwrap().0 >= 3440);
        assert_eq!(d.bounds(), [0, 0, 4619, 3080]);
        let (mut seed, mut at) = (7u32, (100, 100));
        let mut visited = [false; 3];
        for _ in 0..200_000 {
            let mut next = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 16) as i32 % 1200 - 600
            };
            at = d.follow(at, (at.0 + next(), at.1 + next())).unwrap();
            let on = screens.iter().position(|s| {
                (s.left..s.left + s.width).contains(&at.0) && (s.top..s.top + s.height).contains(&at.1)
            });
            visited[on.expect("on a screen")] = true;
        }
        assert_eq!(visited, [true; 3]);
    }

    #[test]
    fn a_desk_without_a_way_or_a_size_is_left_to_windows() {
        let mut screens = two();
        assert!(Desk::new(&screens, &[(0.0, 0.0), (40.0, 20.0)]).is_none());
        assert!(Desk::new(&screens, &[(0.0, 0.0), (40.0, 2.0)]).is_some());
        assert!(Desk::new(&screens[..1], &[(0.0, 0.0)]).is_none());
        // Outside every screen, too.
        assert_eq!(desk(&screens).follow((-50, 5), (-40, 5)), None);
        screens[1].told = None;
        assert!(Desk::new(&screens, &[(0.0, 0.0), (0.0, 14.0)]).is_none());
    }

    #[test]
    fn controls_beside_the_monitor_take_room_on_the_glass() {
        let mut screens = two();
        // At the top, 200 of the 1640 pixels.
        (screens[1].height, screens[1].inset) = (1440, (0.0, 200.0));
        let (all, d) = (screens[1].size(), desk(&screens));
        assert!((all.1 - 1640.0 / screens[1].density()).abs() < 1e-9);
        let spot = &d.spots[1];
        assert!((spot.y - screens[0].size().1 - 200.0 / spot.density).abs() < 1e-9 && spot.h < all.1);
    }

    #[test]
    fn a_dropped_screen_goes_to_the_nearest_free_edge() {
        let monitor = ((0.0, 0.0), (30.0, 13.0));
        assert_eq!(settle((10.0, 13.2), (9.0, 6.0), &[monitor]).1, 13.0);
        // Mostly outside already, so it goes on down.
        assert_eq!(settle((5.0, 11.0), (9.0, 6.0), &[monitor]), (5.0, 13.0));
        // Far away is fine: a screen can stand apart.
        assert_eq!(settle((5.0, 20.0), (9.0, 6.0), &[monitor]), (5.0, 20.0));
        // Not on the one that is there already.
        let (x, y) = settle((11.0, 13.0), (9.0, 6.0), &[monitor, ((10.0, 13.0), (9.0, 6.0))]);
        assert!(!covers(((x, y), (9.0, 6.0)), ((10.0, 13.0), (9.0, 6.0))) && y >= 13.0, "{x}, {y}");
    }

    #[test]
    fn the_scale_matches_the_real_size() {
        let screens = two();
        assert_eq!(best_scale(&screens[1], &screens[0], 100, 500), 250);
        assert_eq!(best_scale(&screens[1], &screens[0], 100, 225), 225);
        assert_eq!(best_scale(&screens[0], &screens[0], 125, 500), 125);
    }
}
