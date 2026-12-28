//! Moves windows between the PC's screens and a device's.
use crate::words::t;
use crate::{
    cursor, desk::Screen, display, front, system,
    engine::{Device, Engine, Result},
    homes::{Keeper, Spot, Window},
};
use std::{collections::HashMap, sync::Mutex, thread::sleep, time::{Duration, Instant}};
use windows::Win32::{Foundation::{HWND, RECT}, UI::WindowsAndMessaging::*};

/// The programs whose windows return, named as `media::file` does, with | between them.
pub const PROGRAMS: &str = "windows";
const HOMES: &str = "windows-homes";

/// Each window that was sent to a device: where it was, and whether it filled its screen.
static SENT: Mutex<Option<HashMap<isize, (RECT, bool)>>> = Mutex::new(None);

#[derive(Default)]
pub struct Mover {
    keeper: Option<Keeper>,
    saved: String,
}

impl Mover {
    /// Looks at every window of the ticked programs; without any there is nothing to do.
    pub fn check(&mut self, devices: &[Device]) {
        let programs = system::setting(PROGRAMS);
        if programs.is_empty() {
            *self = Self::default();
            return;
        }
        let screens = display::screens(devices);
        // Not while a monitor belongs to nobody yet.
        if screens.is_empty() {
            return;
        }
        let keeper = self.keeper.get_or_insert_with(|| {
            self.saved = system::setting(HOMES);
            Keeper::read(&self.saved)
        });
        let ticked = |name: &str| programs.split('|').any(|p| p == name);
        let windows: Vec<_> = front::windows().into_iter().filter(|(_, name)| ticked(name))
            .map(|(id, program)| Window { id, program, spot: spot(HWND(id as *mut _), &screens) })
            .collect();
        let here: Vec<_> = screens.iter().filter(|s| s.device).map(|s| s.id.clone()).collect();
        for (id, to) in keeper.check(&here, &windows, Instant::now()) {
            if let Some(screen) = screens.iter().find(|s| s.id == to.screen) {
                put(HWND(id as *mut _), on(screen, to.at), to.full);
            }
        }
        let text = keeper.text();
        if text != self.saved {
            system::set_setting(HOMES, &text);
            self.saved = text;
        }
    }
}

/// Where a window is when it doesn't fill its screen, and whether it does.
fn rect(window: HWND) -> Option<(RECT, bool)> {
    let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    let mut rect = RECT::default();
    unsafe {
        if IsZoomed(window).as_bool() {
            GetWindowPlacement(window, &mut place).ok()?;
            return Some((place.rcNormalPosition, true));
        }
        GetWindowRect(window, &mut rect).ok()?;
    }
    Some((rect, false))
}

/// The screen most of the window is on, going by its middle.
fn screen_of(window: HWND, screens: &[Screen]) -> Option<&Screen> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(window, &mut r) }.ok()?;
    let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    screens.iter().find(|s| (s.left..s.left + s.width).contains(&x) && (s.top..s.top + s.height).contains(&y))
}

fn spot(window: HWND, screens: &[Screen]) -> Option<Spot> {
    if unsafe { IsIconic(window) }.as_bool() {
        return None;
    }
    let screen = screen_of(window, screens)?;
    let (r, full) = rect(window)?;
    Some(Spot { screen: screen.id.clone(), at: share(screen, r), full })
}

fn share(screen: &Screen, r: RECT) -> [f64; 4] {
    let [left, top, right, bottom] = screen.work.map(f64::from);
    let (w, h) = ((right - left).max(1.0), (bottom - top).max(1.0));
    [
        (f64::from(r.left) - left) / w, (f64::from(r.top) - top) / h,
        f64::from(r.right - r.left) / w, f64::from(r.bottom - r.top) / h,
    ]
}

fn on(screen: &Screen, [x, y, w, h]: [f64; 4]) -> RECT {
    let [left, top, right, bottom] = screen.work.map(f64::from);
    let (wide, high) = (right - left, bottom - top);
    let (x, y) = (left + x * wide, top + y * high);
    let n = |v: f64| v.round() as i32;
    RECT { left: n(x), top: n(y), right: n(x + w * wide), bottom: n(y + h * high) }
}

fn put(window: HWND, to: RECT, full: bool) {
    const HOW: SET_WINDOW_POS_FLAGS = SET_WINDOW_POS_FLAGS(SWP_NOACTIVATE.0 | SWP_NOZORDER.0 | SWP_ASYNCWINDOWPOS.0);
    unsafe {
        if IsHungAppWindow(window).as_bool() {
            return;
        }
        let before = GetForegroundWindow();
        if IsZoomed(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_SHOWNOACTIVATE);
        }
        // On a screen with another text size the window changes its own size after the first time.
        for _ in 0..2 {
            let _ = SetWindowPos(window, None, to.left, to.top, to.right - to.left, to.bottom - to.top, HOW);
            sleep(Duration::from_millis(80));
        }
        if full {
            let _ = ShowWindowAsync(window, SW_MAXIMIZE);
            sleep(Duration::from_millis(80));
            cursor::focus(before);
        }
    }
}

/// In the middle of a screen, as big as it really was on the other one, or as fits.
fn middle(from: &Screen, r: RECT, to: &Screen) -> RECT {
    let scale = to.density() / from.density();
    let [left, top, right, bottom] = to.work;
    let size = |length: i32, most: i32| ((f64::from(length) * scale).round() as i32).clamp(1, most.max(1));
    let (w, h) = (size(r.right - r.left, right - left), size(r.bottom - r.top, bottom - top));
    let (x, y) = (left + (right - left - w) / 2, top + (bottom - top - h) / 2);
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

/// Sends the window in front to this device, or back when it is there.
pub fn send(device: &str) -> Result<()> {
    let window = front::current().ok_or(t("No window is in front"))?;
    let screens = display::screens(&Engine::new()?.devices()?);
    let to = screens.iter().find(|s| s.id == device).ok_or(t("The device is no display now"))?;
    let from = screen_of(window, &screens).ok_or(t("The window is on no screen"))?;
    let (r, full) = rect(window).ok_or(t("The window can't be read"))?;
    let (key, mut sent) = (window.0 as isize, SENT.lock().unwrap());
    let sent = sent.get_or_insert_default();
    sent.retain(|id, _| unsafe { IsWindow(Some(HWND(*id as *mut _))) }.as_bool());
    if from.id != to.id {
        sent.insert(key, (r, full));
        put(window, middle(from, r, to), full);
        return Ok(());
    }
    let main = screens.iter().find(|s| s.main && !s.device).or(screens.iter().find(|s| !s.device)).ok_or(t("No other screen"))?;
    // Its old place can be gone with its screen.
    let seen = |r: &RECT| screens.iter().any(|s| !s.device && r.left < s.left + s.width && r.right > s.left && r.top < s.top + s.height && r.bottom > s.top);
    let (back, full) = sent.remove(&key).filter(|(r, _)| seen(r)).unwrap_or((middle(from, r, main), full));
    put(window, back, full);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(left: i32, width: i32, height: i32, inches: f64) -> Screen {
        let glass = (width.into(), height.into());
        Screen { left, width, height, glass, told: Some(inches), work: [left, 0, left + width, height - 40], ..Default::default() }
    }

    #[test]
    fn a_window_keeps_its_place_and_its_real_size() {
        let (monitor, tablet) = (screen(0, 3440, 1440, 34.2), screen(3440, 2360, 1640, 11.0));
        let r = RECT { left: 100, top: 100, right: 600, bottom: 500 };
        assert_eq!(on(&monitor, share(&monitor, r)), r);
        // 500 pixels are 4.6 inches on the monitor.
        let there = middle(&monitor, r, &tablet);
        assert!(((there.right - there.left) as f64 / tablet.density() - 500.0 / monitor.density()).abs() < 0.01);
        // One wider than the tablet gets all of its width.
        let there = middle(&monitor, RECT { right: 3000, ..r }, &tablet);
        assert_eq!((there.left, there.right), (3440, 5800));
    }
}
