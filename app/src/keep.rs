//! Which screens are on and which is the main one: the user decides that, not a device that comes or goes.
use std::{collections::HashMap, time::{Duration, Instant}};

pub type Point = (i32, i32);

/// After screens went on or off, Windows picks a main one by itself. A change this soon is not the user's.
/// shortcut: choosing another main screen this fast after that needs a second try.
const SETTLING: Duration = Duration::from_secs(6);

/// A screen that is on. The main one is at 0, 0.
#[derive(Clone, Debug)]
pub struct Spot {
    /// The device's, or else Windows' name for the monitor.
    pub id: String,
    pub path: String,
    pub device: bool,
    pub at: Point,
}

#[derive(Default)]
pub struct Seen {
    pub on: Vec<Spot>,
    /// Plugged in, but dark: Windows' names.
    pub off: Vec<String>,
}

impl Seen {
    fn main(&self) -> Option<&Spot> {
        self.on.iter().find(|s| s.at == (0, 0))
    }
    fn is_on(&self, id: &str) -> bool {
        self.on.iter().any(|s| s.id == id)
    }
}

#[derive(Debug, PartialEq)]
pub enum Fix {
    /// A screen of the user's went dark: turn all on, then look again.
    Light,
    /// These screens at these places, and no others.
    Arrange(Vec<(String, Point)>),
}

#[derive(Default)]
pub struct Keeper {
    /// The device the user made the main screen; it is that again each time it connects.
    pub chosen: Option<String>,
    /// Where each device's screen was, seen from the main one.
    pub places: HashMap<String, Point>,
    /// The PC's own main screen.
    main: String,
    /// The PC's own screens as the user left them.
    on: Vec<Spot>,
    off: Vec<String>,
    last: Vec<String>,
    last_main: String,
    moved: Option<Instant>,
}

impl Keeper {
    pub fn new(chosen: Option<String>, places: HashMap<String, Point>) -> Self {
        Self { chosen, places, ..Self::default() }
    }

    /// What to undo. `changing`: a device came or went a moment ago.
    pub fn check(&mut self, seen: &Seen, changing: bool, now: Instant) -> Option<Fix> {
        let main = seen.main()?.clone();
        let mut ids: Vec<_> = seen.on.iter().map(|s| s.id.clone()).collect();
        ids.sort();
        if ids != self.last {
            (self.last, self.moved) = (ids, Some(now));
        }
        // Started while a device was already connected, or for the first time.
        if self.main.is_empty() {
            self.learn(seen, &main);
            return None;
        }
        let settling = self.moved.is_some_and(|at| now.duration_since(at) < SETTLING);
        let devices = seen.on.iter().any(|s| s.device);
        if !changing && !(settling && devices) {
            // The same screens and another main one: the user chose it.
            if main.id != self.last_main && !self.last_main.is_empty() && devices {
                self.chosen = main.device.then(|| main.id.clone());
            }
            self.learn(seen, &main);
            return None;
        }
        self.last_main.clear();
        let dark: Vec<_> = if changing { self.off.clone() } else { vec![] };
        if changing && self.on.iter().any(|s| seen.off.contains(&s.path)) {
            return Some(Fix::Light);
        }
        let keep: Vec<_> = seen.on.iter().filter(|s| !dark.contains(&s.path)).collect();
        let on = |id: &String| keep.iter().find(|s| s.id == *id).copied();
        let wanted = self.chosen.as_ref().and_then(on).or_else(|| on(&self.main))
            .or_else(|| if main.device { keep.iter().find(|s| !s.device).copied() } else { on(&main.id) })
            .or_else(|| keep.first().copied())?;
        if keep.len() == seen.on.len() && wanted.id == main.id {
            return None;
        }
        let own = |id: &str| self.on.iter().find(|s| s.id == id).map(|s| s.at);
        let place = |s: &Spot| {
            // Places are remembered from the PC's own main screen.
            let known = (wanted.id == self.main).then(|| own(&s.id).or_else(|| self.places.get(&s.id).copied())).flatten();
            known.filter(|at| *at != (0, 0)).unwrap_or((s.at.0 - wanted.at.0, s.at.1 - wanted.at.1))
        };
        Some(Fix::Arrange(
            keep.iter().map(|s| (s.path.clone(), if s.id == wanted.id { (0, 0) } else { place(s) })).collect(),
        ))
    }

    fn learn(&mut self, seen: &Seen, main: &Spot) {
        self.last_main = main.id.clone();
        self.off = seen.off.clone();
        let devices = seen.on.iter().any(|s| s.device);
        // While its monitor sleeps, another main screen is only for now.
        if !main.device && (!devices || seen.is_on(&self.main) || self.main.is_empty()) {
            self.main = main.id.clone();
        }
        if main.id == self.main {
            self.on = seen.on.iter().filter(|s| !s.device).cloned().collect();
            self.places.extend(seen.on.iter().filter(|s| s.device).map(|s| (s.id.clone(), s.at)));
        } else {
            self.on.retain(|s| seen.is_on(&s.id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(on: &[(&str, Point)], off: &[&str]) -> Seen {
        let spot = |(id, at): &(&str, Point)| Spot { id: id.to_string(), path: format!("path-{id}"), device: id.starts_with('i'), at: *at };
        Seen { on: on.iter().map(spot).collect(), off: off.iter().map(|id| format!("path-{id}")).collect() }
    }

    fn arrange(all: &[(&str, Point)]) -> Option<Fix> {
        Some(Fix::Arrange(all.iter().map(|(id, at)| (format!("path-{id}"), *at)).collect()))
    }

    /// Only the monitor is on, and the laptop's own screen is dark.
    fn desk() -> (Keeper, impl Fn(u64) -> Instant) {
        let (mut k, t) = (Keeper::default(), Instant::now());
        let at = move |s| t + Duration::from_secs(s);
        for s in [0, 10] {
            assert_eq!(k.check(&seen(&[("monitor", (0, 0))], &["laptop"]), false, at(s)), None);
        }
        (k, at)
    }

    #[test]
    fn a_device_neither_lights_the_laptop_nor_becomes_the_main_screen() {
        let (mut k, at) = desk();
        // What Windows made of it on the user's PC.
        let all = seen(&[("laptop", (0, 0)), ("ipad", (1920, 0)), ("monitor", (4280, 0))], &[]);
        assert_eq!(k.check(&all, true, at(20)), arrange(&[("ipad", (-2360, 0)), ("monitor", (0, 0))]));
        assert_eq!(k.check(&seen(&[("ipad", (-2360, 0)), ("monitor", (0, 0))], &["laptop"]), true, at(22)), None);
        // The user moves it below, and it is there again the next time.
        let good = seen(&[("ipad", (551, 1440)), ("monitor", (0, 0))], &["laptop"]);
        assert_eq!(k.check(&good, false, at(50)), None);
        assert_eq!(k.check(&seen(&[("monitor", (0, 0))], &["laptop"]), true, at(60)), None);
        assert_eq!(k.check(&all, true, at(70)), arrange(&[("ipad", (551, 1440)), ("monitor", (0, 0))]));
    }

    #[test]
    fn choosing_only_the_external_screens_keeps_the_main_one() {
        let (mut k, at) = desk();
        let all = seen(&[("monitor", (0, 0)), ("ipad", (551, 1440)), ("laptop", (3440, 0))], &[]);
        for s in [40, 50] {
            assert_eq!(k.check(&all, false, at(s)), None, "the user turned the laptop's screen on");
        }
        let ipad = seen(&[("ipad", (0, 0)), ("monitor", (2360, 0))], &["laptop"]);
        assert_eq!(k.check(&ipad, false, at(60)), arrange(&[("ipad", (551, 1440)), ("monitor", (0, 0))]));
        assert_eq!(k.chosen, None);
    }

    #[test]
    fn the_users_own_main_screen_stays() {
        let (mut k, at) = desk();
        let monitor = seen(&[("ipad", (551, 1440)), ("monitor", (0, 0))], &["laptop"]);
        let ipad = seen(&[("ipad", (0, 0)), ("monitor", (-551, -1440))], &["laptop"]);
        for s in [20, 30] {
            assert_eq!(k.check(&monitor, false, at(s)), None);
        }
        for s in [40, 42, 60] {
            assert_eq!(k.check(&ipad, false, at(s)), None);
        }
        assert_eq!(k.chosen.as_deref(), Some("ipad"));
        // It leaves and comes back as the main one; the monitor is that meanwhile.
        for s in [70, 90] {
            assert_eq!(k.check(&seen(&[("monitor", (0, 0))], &["laptop"]), s == 70, at(s)), None);
        }
        assert_eq!(k.check(&monitor, true, at(100)), arrange(&[("ipad", (0, 0)), ("monitor", (-551, -1440))]));
        assert_eq!(k.check(&ipad, false, at(120)), None);
        // And back to the monitor.
        assert_eq!(k.check(&monitor, false, at(130)), None);
        assert_eq!(k.chosen, None);
        assert_eq!(k.check(&ipad, true, at(140)), arrange(&[("ipad", (551, 1440)), ("monitor", (0, 0))]));
    }

    #[test]
    fn a_monitor_that_slept_is_the_main_one_again() {
        let (mut k, at) = desk();
        let both = seen(&[("ipad", (551, 1440)), ("monitor", (0, 0))], &["laptop"]);
        for s in [20, 30] {
            assert_eq!(k.check(&both, false, at(s)), None);
        }
        for s in [40, 42, 100, 200] {
            assert_eq!(k.check(&seen(&[("ipad", (0, 0))], &["laptop"]), false, at(s)), None, "nothing else is on");
        }
        let ipad = seen(&[("ipad", (0, 0)), ("monitor", (2360, 0))], &["laptop"]);
        assert_eq!(k.check(&ipad, false, at(210)), arrange(&[("ipad", (551, 1440)), ("monitor", (0, 0))]));
        assert_eq!(k.chosen, None);
    }

    #[test]
    fn a_dark_screen_of_the_users_goes_on_again() {
        let (mut k, at) = desk();
        for s in [20, 30] {
            assert_eq!(k.check(&seen(&[("monitor", (0, 0)), ("laptop", (3440, 0))], &[]), false, at(s)), None);
        }
        assert_eq!(k.check(&seen(&[("ipad", (0, 0)), ("monitor", (2360, 0))], &["laptop"]), true, at(40)), Some(Fix::Light));
    }
}
