//! Windows' monitors. Also undoes what Windows does to them by itself when a device comes or goes:
//! Duplicate, the device's size on the main screen, a laptop's screen that lights up, or another main screen.
use crate::words::t;
use crate::{desk::{SCALES, Screen}, engine::Device, keep::{Fix, Keeper, Point, Seen, Spot}, system};
use serde_json::{Value, json};
use std::{sync::atomic::{AtomicBool, Ordering::Relaxed}, time::{Duration, Instant}};
use windows::{
    Win32::{
        Devices::Display::*,
        Foundation::{ERROR_SUCCESS, LPARAM, POINTL, RECT},
        Graphics::Gdi::*,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_RAW_DPI},
            WindowsAndMessaging::MONITORINFOF_PRIMARY,
        },
    },
    core::{BOOL, PCWSTR},
};

/// Windows and the engine rearrange the screens for this long after a change.
const CHANGING: Duration = Duration::from_secs(15);
/// The device the user made the main screen, and where each device's screen was.
const KEPT: &str = "screens-kept";
/// The engine's monitors have its own maker's code.
const ENGINE: &str = "#RBY";
/// The user turned a screen on or off here, so it is no surprise.
static CHOSEN: AtomicBool = AtomicBool::new(false);

pub struct Guard {
    connected: Vec<String>,
    changed: Option<Instant>,
    /// The user's own choice, read while nothing was changing.
    duplicate: bool,
    /// The main screen and its mode.
    main: Option<(String, DEVMODEW)>,
    keeper: Keeper,
    saved: Value,
}

impl Default for Guard {
    fn default() -> Self {
        let saved: Value = serde_json::from_str(&system::setting(KEPT)).unwrap_or_default();
        let place = |(id, at): (&String, &Value)| {
            Some((id.clone(), (at[0].as_i64()?.try_into().ok()?, at[1].as_i64()?.try_into().ok()?)))
        };
        let places = saved["places"].as_object().into_iter().flatten().filter_map(place).collect();
        let keeper = Keeper::new(saved["main"].as_str().map(Into::into), places);
        Self { connected: vec![], changed: None, duplicate: false, main: None, keeper, saved }
    }
}

impl Guard {
    /// Whether a duplicate or a resized main screen seen now was nobody's choice.
    fn surprise(&mut self, connected: Vec<String>, duplicate: bool, resized: bool, now: Instant) -> bool {
        if connected != self.connected {
            self.connected = connected;
            self.changed = Some(now);
        }
        if self.changing(now) {
            return (duplicate || resized) && !self.duplicate;
        }
        self.duplicate = duplicate;
        false
    }

    fn changing(&self, now: Instant) -> bool {
        self.changed.is_some_and(|at| now.duration_since(at) < CHANGING)
    }

    pub fn check(&mut self, devices: &[Device]) {
        let mut connected: Vec<_> = devices.iter().filter(|d| d.is_screen()).map(|d| d.id.clone()).collect();
        // Windows can show the engine's monitor before the engine tells of the device.
        connected.extend(paths().iter().map(|p| target(p).1).filter(|path| path.contains(ENGINE)));
        connected.sort();
        if CHOSEN.swap(false, Relaxed) {
            (self.connected, self.changed) = (connected.clone(), None);
        }
        let (duplicate, now) = (is_duplicate(), Instant::now());
        let mode = main_mode(ENUM_CURRENT_SETTINGS);
        // A size the user picks is also the saved one; a game's own size was there before the change.
        let mut screens = seen(devices);
        let main = screens.iter().flat_map(|s| &s.on).find(|s| s.at == (0, 0)).map(|s| s.id.clone()).unwrap_or_default();
        let usual = self.main.as_ref().filter(|(id, _)| *id == main).map(|(_, mode)| *mode);
        let resized = [usual, main_mode(ENUM_REGISTRY_SETTINGS)]
            .iter()
            .all(|usual| matches!((usual, &mode), (Some(a), Some(b)) if size(a) != size(b)));
        if self.surprise(connected, duplicate, resized, now) {
            if duplicate {
                extend();
            }
            if let Some(mode) = usual.filter(|_| resized) {
                restore_main(&mode);
            }
            screens = seen(devices);
        } else if let Some(mode) = mode.filter(|_| !duplicate) {
            self.main = Some((main, mode));
        }
        // Which screen is which can't be told while two show one picture.
        if let Some(screens) = screens.filter(|_| !is_duplicate()) {
            self.keep(&screens, now);
        }
    }

    fn keep(&mut self, seen: &Seen, now: Instant) {
        match self.keeper.check(seen, self.changing(now), now) {
            Some(Fix::Light) => extend(),
            Some(Fix::Arrange(screens)) => arrange(&screens),
            None => {}
        }
        let places = self.keeper.places.iter().filter(|(id, _)| !id.contains(ENGINE)).map(|(id, (x, y))| (id.clone(), json!([x, y])));
        let kept = json!({"main": self.keeper.chosen.as_ref().filter(|id| !id.contains(ENGINE)), "places": places.collect::<serde_json::Map<_, _>>()});
        if kept != self.saved {
            system::set_setting(KEPT, &kept.to_string());
            self.saved = kept;
        }
    }
}

/// How Windows leads its pictures to the monitors that are on.
fn paths() -> Vec<DISPLAYCONFIG_PATH_INFO> {
    config(QDC_ONLY_ACTIVE_PATHS).0
}

fn config(which: QUERY_DISPLAY_CONFIG_FLAGS) -> (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>) {
    unsafe {
        let (mut paths, mut modes) = (0, 0);
        if GetDisplayConfigBufferSizes(which, &mut paths, &mut modes) != ERROR_SUCCESS {
            return (vec![], vec![]);
        }
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        if QueryDisplayConfig(which, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), None)
            != ERROR_SUCCESS
        {
            return (vec![], vec![]);
        }
        path.truncate(paths as usize);
        mode.truncate(modes as usize);
        (path, mode)
    }
}

/// The index in the modes of where a path's picture is, if it has one.
fn place(path: &DISPLAYCONFIG_PATH_INFO, modes: &[DISPLAYCONFIG_MODE_INFO]) -> Option<usize> {
    let i = unsafe { path.sourceInfo.Anonymous.modeInfoIdx } as usize;
    (modes.get(i)?.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE).then_some(i)
}

/// The screens that are on, with their places, and those that are plugged in but dark.
fn seen(devices: &[Device]) -> Option<Seen> {
    let (paths, modes) = config(QDC_ONLY_ACTIVE_PATHS);
    let mut devices: Vec<_> = devices.iter().filter(|d| d.is_screen()).collect();
    let mut all = Seen::default();
    for p in &paths {
        let mode = unsafe { modes[place(p, &modes)?].Anonymous.sourceMode };
        let (path, device) = (target(p).1, target(p).1.contains(ENGINE));
        let mut id = path.clone();
        if device && let Some(i) = devices.iter().position(|d| d.monitor == (mode.width, mode.height)) {
            id = devices.remove(i).id.clone();
        }
        all.on.push(Spot { id, path, device, at: (mode.position.x, mode.position.y) });
    }
    let dark = config(QDC_ALL_PATHS).0;
    let dark = dark.iter().filter(|p| p.targetInfo.targetAvailable.as_bool());
    let key = |p: &DISPLAYCONFIG_PATH_INFO| (p.targetInfo.adapterId.HighPart, p.targetInfo.adapterId.LowPart, p.targetInfo.id);
    // Every way to reach a monitor is listed; its name is asked once.
    let mut known: Vec<_> = paths.iter().map(key).collect();
    for p in dark {
        if !known.contains(&key(p)) {
            known.push(key(p));
            all.off.push(target(p).1);
        }
    }
    Some(all)
}

fn is_laptop(path: &DISPLAYCONFIG_PATH_INFO) -> bool {
    [
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
    ].contains(&path.targetInfo.outputTechnology)
}

/// Whether the laptop's own screen is on, and whether another one of the PC's is. None without a laptop screen.
pub fn laptop() -> Option<(bool, bool)> {
    let now = paths();
    let other = now.iter().any(|p| !is_laptop(p) && !target(p).1.contains(ENGINE));
    if now.iter().any(is_laptop) {
        return Some((true, other));
    }
    let there = config(QDC_ALL_PATHS).0.iter().any(|p| is_laptop(p) && p.targetInfo.targetAvailable.as_bool());
    there.then_some((false, other))
}

/// Turns the laptop's own screen on or off, and leaves the others as they are.
pub fn flip_laptop() -> bool {
    let (Some((on, other)), false) = (laptop(), is_duplicate()) else { return false };
    let (paths, modes) = config(QDC_ONLY_ACTIVE_PATHS);
    let mut screens = vec![];
    let mut right = 0;
    for p in &paths {
        let Some(i) = place(p, &modes) else { return false };
        let mode = unsafe { modes[i].Anonymous.sourceMode };
        let (left, top) = (mode.position.x, mode.position.y);
        if !is_laptop(p) || !on {
            screens.push((target(p).1, (left, top)));
        }
        // Beside whatever is level with the main screen.
        if top < 600 && top + mode.height as i32 > 0 {
            right = right.max(left + mode.width as i32);
        }
    }
    if on {
        // Never the last one.
        if !other {
            return false;
        }
        if !screens.iter().any(|(_, at)| *at == (0, 0)) {
            let Some((_, (x, y))) = screens.iter().find(|(path, _)| !path.contains(ENGINE)).cloned() else { return false };
            screens.iter_mut().for_each(|(_, at)| *at = (at.0 - x, at.1 - y));
        }
        CHOSEN.store(true, Relaxed);
    } else {
        CHOSEN.store(true, Relaxed);
        extend();
        let Some(path) = self::paths().iter().find(|p| is_laptop(p)).map(|p| target(p).1) else { return false };
        screens.push((path, (right, 0)));
    }
    arrange(&screens);
    laptop().is_some_and(|(now, _)| now != on)
}

/// Leaves only these screens on, at these places. Windows closes gaps itself, and remembers it for these screens.
fn arrange(screens: &[(String, Point)]) {
    let (paths, modes) = config(QDC_ONLY_ACTIVE_PATHS);
    let (mut kept, mut used) = (vec![], vec![]);
    for mut p in paths {
        let path = target(&p).1;
        let Some((_, at)) = screens.iter().find(|(s, _)| *s == path) else { continue };
        let Some(i) = place(&p, &modes) else { return };
        let Some(glass) = modes.get(unsafe { p.targetInfo.Anonymous.modeInfoIdx } as usize) else { return };
        let mut picture = modes[i];
        picture.Anonymous.sourceMode.position = POINTL { x: at.0, y: at.1 };
        p.sourceInfo.Anonymous.modeInfoIdx = used.len() as u32;
        p.targetInfo.Anonymous.modeInfoIdx = used.len() as u32 + 1;
        used.extend([picture, *glass]);
        kept.push(p);
    }
    // One left meanwhile: look again first.
    if kept.len() == screens.len() {
        let how = SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES | SDC_SAVE_TO_DATABASE;
        unsafe { SetDisplayConfig(Some(&kept), Some(&used), how) };
    }
}

/// Two screens showing one picture share a source.
fn is_duplicate() -> bool {
    let paths = paths();
    let mut sources: Vec<_> =
        paths.iter().map(|p| (p.sourceInfo.adapterId.HighPart, p.sourceInfo.adapterId.LowPart, p.sourceInfo.id)).collect();
    sources.sort();
    sources.dedup();
    sources.len() < paths.len()
}

fn words(text: &[u16]) -> String {
    String::from_utf16_lossy(text.split(|c| *c == 0).next().unwrap_or_default())
}

fn header<T>(kind: i32, info: &DISPLAYCONFIG_PATH_INFO, target: bool) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    let (adapter, id) =
        if target { (info.targetInfo.adapterId, info.targetInfo.id) } else { (info.sourceInfo.adapterId, info.sourceInfo.id) };
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(kind), size: size_of::<T>() as u32, adapterId: adapter, id,
    }
}

/// Windows' name for where a path's picture is drawn, such as `\\.\DISPLAY1`.
fn source(path: &DISPLAYCONFIG_PATH_INFO) -> String {
    type Name = DISPLAYCONFIG_SOURCE_DEVICE_NAME;
    let mut name = Name { header: header::<Name>(DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME.0, path, false), ..Default::default() };
    unsafe { DisplayConfigGetDeviceInfo(&mut name.header) };
    words(&name.viewGdiDeviceName)
}

/// The monitor's own name, and Windows' name for it and its plug.
fn target(path: &DISPLAYCONFIG_PATH_INFO) -> (String, String) {
    type Name = DISPLAYCONFIG_TARGET_DEVICE_NAME;
    let mut name = Name { header: header::<Name>(DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME.0, path, true), ..Default::default() };
    unsafe { DisplayConfigGetDeviceInfo(&mut name.header) };
    (words(&name.monitorFriendlyDeviceName), words(&name.monitorDevicePath))
}

/// Each monitor's place in pixels and what it says of its density.
fn monitors() -> Vec<(MONITORINFOEXW, u32)> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        let (mut x, mut y) = (0, 0);
        unsafe {
            let _ = GetDpiForMonitor(monitor, MDT_RAW_DPI, &mut x, &mut y);
            if GetMonitorInfoW(monitor, &mut info.monitorInfo).as_bool() {
                (*(list.0 as *mut Vec<(MONITORINFOEXW, u32)>)).push((info, x));
            }
        }
        true.into()
    }
    let mut all = vec![];
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut all as *mut _ as isize)) };
    all
}

/// All monitors, the devices' among them. Empty when two show the same picture.
pub fn screens(devices: &[Device]) -> Vec<Screen> {
    if is_duplicate() {
        return vec![];
    }
    let paths: Vec<_> = paths().iter().map(|p| (source(p), target(p))).collect();
    let mut devices: Vec<_> = devices.iter().filter(|d| d.is_screen()).collect();
    let mut all = vec![];
    for (info, density) in monitors() {
        let (rect, work, source) = (info.monitorInfo.rcMonitor, info.monitorInfo.rcWork, words(&info.szDevice));
        let Some((_, (name, path))) = paths.iter().find(|(s, _)| *s == source) else { return vec![] };
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        let pixels = (f64::from(width), f64::from(height));
        let mut screen = Screen {
            id: path.clone(),
            name: if name.is_empty() { t("This PC's screen").into() } else { name.clone() },
            source,
            main: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            left: rect.left,
            top: rect.top,
            width,
            height,
            work: [work.left, work.top, work.right, work.bottom],
            glass: pixels,
            // Anything else is no density a monitor has.
            told: (40..=400).contains(&density).then(|| pixels.0.hypot(pixels.1) / f64::from(density)),
            ..Screen::default()
        };
        if path.contains(ENGINE) {
            // shortcut: two devices of one size may be swapped, until the engine tells whose monitor it is.
            let size = (width as u32, height as u32);
            let Some(i) = devices.iter().position(|d| d.monitor == size) else { return vec![] };
            let d = devices.remove(i);
            (screen.id, screen.name, screen.device, screen.told) = (d.id.clone(), d.name.clone(), true, None);
            (screen.glass, screen.inset) = d.glass();
        }
        all.push(screen);
    }
    all
}

/// Windows has no official way for one monitor's scale. These are what its own settings use.
const GET_SCALE: i32 = -3;
const SET_SCALE: i32 = -4;

/// In steps of `SCALES`, counted from the one Windows recommends.
#[repr(C)]
#[derive(Default)]
struct Scale {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    least: i32,
    now: i32,
    most: i32,
}

#[repr(C)]
struct NewScale {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    to: i32,
}

fn read_scale(name: &str) -> Option<(DISPLAYCONFIG_PATH_INFO, Scale)> {
    let path = paths().into_iter().find(|p| source(p) == name)?;
    let mut scale = Scale { header: header::<Scale>(GET_SCALE, &path, false), ..Default::default() };
    let done = unsafe { DisplayConfigGetDeviceInfo(&mut scale.header) } == 0;
    // Windows shows up to 500%, and some monitors less.
    let fits = scale.least <= 0 && scale.now >= scale.least && scale.now <= scale.most
        && ((scale.most - scale.least) as usize) < SCALES.len();
    (done && fits).then_some((path, scale))
}

/// The scale of the monitor with this source and the highest it can have, in percent.
pub fn scale(source: &str) -> Option<(u32, u32)> {
    let (_, s) = read_scale(source)?;
    Some((SCALES[(s.now - s.least) as usize], SCALES[(s.most - s.least) as usize]))
}

pub fn set_scale(source: &str, percent: u32) -> bool {
    let Some((path, s)) = read_scale(source) else { return false };
    let Some(step) = SCALES.iter().position(|p| *p == percent).map(|i| i as i32 + s.least) else { return false };
    let new = NewScale { header: header::<NewScale>(SET_SCALE, &path, false), to: step };
    // Windows can say yes and do nothing.
    step <= s.most
        && unsafe { DisplayConfigSetDeviceInfo(&new.header) } == 0
        && scale(source).is_some_and(|(now, _)| now == percent)
}

fn extend() {
    unsafe { SetDisplayConfig(None, None, SDC_TOPOLOGY_EXTEND | SDC_APPLY) };
}

/// The main screen's mode: the null name means the main screen.
fn main_mode(which: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut mode = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe { EnumDisplaySettingsW(PCWSTR::null(), which, &mut mode) }.as_bool().then_some(mode)
}

fn size(mode: &DEVMODEW) -> (u32, u32) {
    (mode.dmPelsWidth, mode.dmPelsHeight)
}

fn restore_main(mode: &DEVMODEW) {
    if main_mode(ENUM_CURRENT_SETTINGS).is_some_and(|now| size(&now) != size(mode)) {
        unsafe { ChangeDisplaySettingsExW(PCWSTR::null(), Some(mode), None, CDS_UPDATEREGISTRY, None) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads only.
    #[test]
    #[ignore]
    fn windows_tells_the_screens() {
        let started = Instant::now();
        let seen = seen(&[]).unwrap();
        println!("on {:?}, dark {:?}, in {:?}", seen.on, seen.off, started.elapsed());
    }

    #[test]
    fn only_a_duplicate_nobody_chose_is_undone() {
        let (mut g, t) = (Guard::default(), Instant::now());
        let tablet = || vec!["tablet".to_owned()];
        let at = |s| t + Duration::from_secs(s);
        assert!(!g.surprise(tablet(), false, false, at(0)));
        assert!(!g.surprise(tablet(), false, false, at(20)));
        // The phone left and Windows switched by itself.
        assert!(g.surprise(vec![], true, false, at(30)));
        assert!(!g.surprise(vec![], false, false, at(32)));
        // The phone came back and the laptop got the tablet's size; much later a new size is the user's.
        assert!(g.surprise(tablet(), false, true, at(40)));
        assert!(!g.surprise(tablet(), false, true, at(56)));
        // Later the user picks Duplicate, and a device coming back keeps it.
        assert!(!g.surprise(vec![], false, false, at(60)));
        assert!(!g.surprise(vec![], true, false, at(80)));
        assert!(!g.surprise(tablet(), true, false, at(90)));
    }
}
