//! Undoes what Windows does to the screens by itself when a device comes or goes:
//! Duplicate, or the device's size on the main screen.
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Devices::Display::*,
        Foundation::ERROR_SUCCESS,
        Graphics::Gdi::*,
    },
    core::PCWSTR,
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

/// Two screens showing one picture share a source.
fn is_duplicate() -> bool {
    unsafe {
        let (mut paths, mut modes) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) != ERROR_SUCCESS {
            return false;
        }
        let mut path = vec![DISPLAYCONFIG_PATH_INFO::default(); paths as usize];
        let mut mode = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), None)
            != ERROR_SUCCESS
        {
            return false;
        }
        let mut sources: Vec<_> = path[..paths as usize]
            .iter()
            .map(|p| (p.sourceInfo.adapterId.HighPart, p.sourceInfo.adapterId.LowPart, p.sourceInfo.id))
            .collect();
        let all = sources.len();
        sources.sort();
        sources.dedup();
        sources.len() < all
    }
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
