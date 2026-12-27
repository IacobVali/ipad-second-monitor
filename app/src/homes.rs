//! Decides where the windows of the programs the user ticked belong when a device comes or goes.
use serde_json::{Map, Value, json};
use std::{collections::{BTreeMap, HashMap}, time::{Duration, Instant}};

/// Windows and the engine move screens and windows for this long after a device came or went.
const ARRIVING: Duration = Duration::from_secs(15);
/// Some programs put their windows back themselves; no fight with them.
const TRIES: u8 = 2;

/// A window's place, as shares of its screen without the taskbar, so that it fits any size.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub screen: String,
    /// Left, top, width and height.
    pub at: [f64; 4],
    /// It fills the screen, and `at` is its size otherwise.
    pub full: bool,
}

impl Spot {
    fn near(&self, other: &Self) -> bool {
        let close = self.at.iter().zip(other.at).all(|(a, b)| (a - b).abs() < 0.02);
        self.screen == other.screen && self.full == other.full && (close || self.full)
    }
}

#[derive(Clone, Debug)]
pub struct Window {
    pub id: isize,
    /// As `media::file` names it.
    pub program: String,
    /// None while it is minimized.
    pub spot: Option<Spot>,
}

/// By device and program, the places of its windows, in Windows' order of them.
/// shortcut: two windows of one program can swap, until something tells them apart.
type Homes = BTreeMap<String, BTreeMap<String, Vec<Spot>>>;

#[derive(Default)]
pub struct Keeper {
    homes: Homes,
    devices: Vec<String>,
    changed: Option<Instant>,
    /// Where each window was on the PC's own screens last.
    before: HashMap<isize, Spot>,
    /// The windows that were on a device last.
    away: Vec<isize>,
    tries: HashMap<isize, u8>,
}

impl Keeper {
    pub fn read(text: &str) -> Self {
        let all: Value = serde_json::from_str(text).unwrap_or_default();
        let spot = |screen: &str, v: &Value| {
            let at: Vec<f64> = v["at"].as_array()?.iter().filter_map(Value::as_f64).collect();
            Some(Spot { screen: screen.into(), at: at.try_into().ok()?, full: v["full"] == true })
        };
        let mut homes = Homes::new();
        for (device, programs) in all.as_object().into_iter().flatten() {
            for (program, spots) in programs.as_object().into_iter().flatten() {
                let spots = spots.as_array().into_iter().flatten().filter_map(|v| spot(device, v)).collect();
                homes.entry(device.clone()).or_default().insert(program.clone(), spots);
            }
        }
        Self { homes, ..Self::default() }
    }

    pub fn text(&self) -> String {
        let spots = |s: &Vec<Spot>| s.iter().map(|s| json!({"at": s.at.map(|n| (n * 1e4).round() / 1e4), "full": s.full})).collect();
        let programs = |p: &BTreeMap<String, Vec<Spot>>| Value::Object(p.iter().map(|(name, s)| (name.clone(), Value::Array(spots(s)))).collect());
        Value::Object(self.homes.iter().map(|(device, p)| (device.clone(), programs(p))).collect::<Map<_, _>>()).to_string()
    }

    /// The windows to move now. `devices`: those with a monitor; `windows`: only of ticked programs.
    pub fn check(&mut self, devices: &[String], windows: &[Window], now: Instant) -> Vec<(isize, Spot)> {
        if devices != self.devices {
            (self.devices, self.changed) = (devices.to_vec(), Some(now));
            self.tries.clear();
        }
        if !self.changed.is_some_and(|at| now.duration_since(at) < ARRIVING) {
            self.learn(windows);
            return vec![];
        }
        let mut moves = vec![];
        let mut count: HashMap<&str, usize> = HashMap::new();
        for w in windows {
            let n = count.entry(&w.program).or_default();
            let nth = *n;
            *n += 1;
            let home = devices.iter().find_map(|d| self.homes.get(d)?.get(&w.program)?.get(nth));
            let back = || self.before.get(&w.id).filter(|_| self.away.contains(&w.id));
            let (Some(to), Some(is)) = (home.or_else(back), &w.spot) else { continue };
            let tries = self.tries.entry(w.id).or_default();
            if to.near(is) {
                // It arrived; from now on it's the user's.
                *tries = TRIES;
            } else if *tries < TRIES {
                *tries += 1;
                moves.push((w.id, to.clone()));
            }
        }
        moves
    }

    fn learn(&mut self, windows: &[Window]) {
        self.before.retain(|id, _| windows.iter().any(|w| w.id == *id));
        self.away.retain(|id| windows.iter().any(|w| w.id == *id && w.spot.is_none()));
        for w in windows {
            match &w.spot {
                Some(spot) if self.devices.contains(&spot.screen) => self.away.push(w.id),
                Some(spot) => _ = self.before.insert(w.id, spot.clone()),
                None => {}
            }
        }
        for device in &self.devices {
            let mut programs: Vec<_> = windows.iter().map(|w| &w.program).collect();
            programs.dedup();
            for program in programs {
                let own = || windows.iter().filter(|w| w.program == *program);
                // A minimized window doesn't tell where it belongs.
                if own().all(|w| w.spot.is_some()) {
                    let there = own().filter_map(|w| w.spot.clone()).filter(|s| s.screen == *device).collect();
                    self.homes.entry(device.clone()).or_default().insert(program.clone(), there);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(screen: &str, x: f64) -> Spot {
        Spot { screen: screen.into(), at: [x, 0.1, 0.5, 0.5], full: false }
    }

    fn brave(spot: Spot) -> [Window; 1] {
        [Window { id: 7, program: "brave.exe".into(), spot: Some(spot) }]
    }

    #[test]
    fn a_window_goes_to_the_device_and_back() {
        let (mut k, t) = (Keeper::default(), Instant::now());
        let s = |s| t + Duration::from_secs(s);
        let ipad = ["ipad".to_owned()];
        assert!(k.check(&[], &brave(at("monitor", 0.2)), s(0)).is_empty());
        // The first time nothing is known; then the user puts it on the device.
        assert!(k.check(&ipad, &brave(at("monitor", 0.2)), s(10)).is_empty());
        assert!(k.check(&ipad, &brave(at("ipad", 0.3)), s(60)).is_empty());
        // The device leaves and Windows drops the window somewhere.
        assert_eq!(k.check(&[], &brave(at("monitor", 0.0)), s(70)), [(7, at("monitor", 0.2))]);
        assert!(k.check(&[], &brave(at("monitor", 0.2)), s(72)).is_empty());
        // It arrived, so the user can move it at once.
        assert!(k.check(&[], &brave(at("monitor", 0.4)), s(74)).is_empty());
        assert!(k.check(&[], &brave(at("monitor", 0.4)), s(90)).is_empty());
        // And there again, also after the app was closed and with a new window.
        let mut k = Keeper { before: k.before.clone(), ..Keeper::read(&k.text()) };
        assert_eq!(k.check(&ipad, &brave(at("monitor", 0.4)), s(100)), [(7, at("ipad", 0.3))]);
        // A program that insists gets its way after two tries.
        assert_eq!(k.check(&ipad, &brave(at("monitor", 0.4)), s(102)).len(), 1);
        assert!(k.check(&ipad, &brave(at("monitor", 0.4)), s(104)).is_empty());
    }

    #[test]
    fn what_the_user_moved_away_stays_away() {
        let (mut k, t) = (Keeper::default(), Instant::now());
        let s = |s| t + Duration::from_secs(s);
        let ipad = ["ipad".to_owned()];
        k.check(&ipad, &brave(at("ipad", 0.3)), s(0));
        k.check(&ipad, &brave(at("ipad", 0.3)), s(20));
        k.check(&ipad, &brave(at("monitor", 0.1)), s(40));
        // Minimized or closed, it still belongs on the PC.
        k.check(&ipad, &[Window { spot: None, ..brave(at("ipad", 0.3))[0].clone() }], s(50));
        k.check(&ipad, &[], s(52));
        k.check(&[], &[], s(60));
        assert!(k.check(&ipad, &brave(at("monitor", 0.1)), s(80)).is_empty());
    }

    #[test]
    fn a_window_that_stayed_on_the_pc_is_left_alone() {
        let (mut k, t) = (Keeper::default(), Instant::now());
        let s = |s| t + Duration::from_secs(s);
        let ipad = ["ipad".to_owned()];
        k.check(&ipad, &brave(at("monitor", 0.1)), s(0));
        k.check(&ipad, &brave(at("monitor", 0.1)), s(20));
        assert!(k.check(&[], &brave(at("monitor", 0.6)), s(30)).is_empty());
    }
}
