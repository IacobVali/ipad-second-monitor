//! Windows' monitors. Also undoes what Windows does to them by itself when a device comes or goes:
//! Duplicate, or the device's size on the main screen.
use crate::{desk::{SCALES, Screen}, engine::Device};
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Devices::Display::*,
        Foundation::{ERROR_SUCCESS, LPARAM, RECT},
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

#[derive(Default)]
pub struct Guard {
    connected: Vec<String>,
    changed: Option<Instant>,
    /// The user's own choice, read while nothing was changing.
    duplicate: bool,
    main: Option<DEVMODEW>,
}

impl Guard {
    /// Whether a duplicate or a resized main screen seen now was nobody's choice.
    fn surprise(&mut self, connected: Vec<String>, duplicate: bool, resized: bool, now: Instant) -> bool {
        if connected != self.connected {
            self.connected = connected;
            self.changed = Some(now);
        }
        if self.changed.is_some_and(|at| now.duration_since(at) < CHANGING) {
            return (duplicate || resized) && !self.duplicate;
        }
        self.duplicate = duplicate;
        false
    }

    pub fn check(&mut self, connected: Vec<String>) {
        let duplicate = is_duplicate();
        let mode = main_mode(ENUM_CURRENT_SETTINGS);
        // A size the user picks is also the saved one; a game's own size was there before the change.
        let resized = [self.main, main_mode(ENUM_REGISTRY_SETTINGS)]
            .iter()
            .all(|usual| matches!((usual, &mode), (Some(a), Some(b)) if size(a) != size(b)));
        if self.surprise(connected, duplicate, resized, Instant::now()) {
            if duplicate {
                extend();
            }
            if let Some(mode) = &self.main {
                restore_main(mode);
            }
        } else if !duplicate && mode.is_some() {
            self.main = mode;
        }
    }
}

/// How Windows leads its pictures to the monitors that are on.
fn paths() -> Vec<DISPLAYCONFIG_PATH_INFO> {
    unsafe {
        let (mut paths, mut modes) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) != ERROR_SUCCESS {
            return vec![];
        }
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), None)
            != ERROR_SUCCESS
        {
            return vec![];
        }
        path.truncate(paths as usize);
        path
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
        let (rect, source) = (info.monitorInfo.rcMonitor, words(&info.szDevice));
        let Some((_, (name, path))) = paths.iter().find(|(s, _)| *s == source) else { return vec![] };
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        let pixels = (f64::from(width), f64::from(height));
        let mut screen = Screen {
            id: path.clone(),
            name: if name.is_empty() { "This PC's screen".into() } else { name.clone() },
            source,
            main: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
            left: rect.left,
            top: rect.top,
            width,
            height,
            glass: pixels,
            // Anything else is no density a monitor has.
            told: (40..=400).contains(&density).then(|| pixels.0.hypot(pixels.1) / f64::from(density)),
            ..Screen::default()
        };
        // The engine's monitors have its own maker's code.
        if path.contains("#RBY") {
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
