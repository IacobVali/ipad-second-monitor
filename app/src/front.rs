//! Which program is in front, and which ones are open.
use crate::media;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        UI::WindowsAndMessaging::{
            EnumChildWindows, EnumWindows, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindowLongW, GetWindowTextLengthW,
            GetWindowThreadProcessId, IsWindowVisible, WS_EX_TOOLWINDOW,
        },
    },
    core::BOOL,
};

/// The program in front, as [`media::file`] names it; empty when Windows doesn't tell.
pub fn now() -> String {
    program(unsafe { GetForegroundWindow() }).unwrap_or_default()
}

fn process(window: HWND) -> u32 {
    let mut id = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut id)) };
    id
}

fn program(window: HWND) -> Option<String> {
    unsafe extern "system" fn other(window: HWND, found: LPARAM) -> BOOL {
        let found = unsafe { &mut *(found.0 as *mut (u32, u32)) };
        let id = process(window);
        if id != found.0 {
            found.1 = id;
        }
        (found.1 == 0).into()
    }
    let id = process(window);
    let name = media::file(&media::program(id)?);
    if name != "applicationframehost.exe" {
        return Some(name);
    }
    // Windows draws the frame of apps from its store; the app itself is a window inside.
    let mut found = (id, 0u32);
    unsafe {
        let _ = EnumChildWindows(Some(window), Some(other), LPARAM(&mut found as *mut _ as isize));
    }
    media::program(found.1).map(|path| media::file(&path))
}

const OWN: &str = "secondscreen.exe";

/// Whether a window is one on the taskbar.
fn shown(window: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe {
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
        let tool = GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
        IsWindowVisible(window).as_bool() && cloaked == 0 && !tool && GetWindowTextLengthW(window) > 0
    }
}

/// Every window on the taskbar with its program, the one in front first.
pub fn windows() -> Vec<(isize, String)> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        if shown(window) && let Some(name) = program(window).filter(|name| name != OWN) {
            unsafe { (*(list.0 as *mut Vec<(isize, String)>)).push((window.0 as isize, name)) };
        }
        true.into()
    }
    let mut all: Vec<(isize, String)> = vec![];
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)) };
    all
}

/// The window in front, if it is one that can be moved: not the desktop, the taskbar or this app's.
pub fn current() -> Option<HWND> {
    let window = unsafe { GetForegroundWindow() };
    let name = program(window)?;
    let mut class = [0u16; 32];
    let length = unsafe { GetClassNameW(window, &mut class) } as usize;
    let class = String::from_utf16_lossy(&class[..length]);
    (shown(window) && name != OWN && !["Progman", "WorkerW"].contains(&class.as_str())).then_some(window)
}

/// Every program with a window on the taskbar, by name.
pub fn open() -> Vec<String> {
    let mut all: Vec<_> = windows().into_iter().map(|(_, name)| name).collect();
    all.sort();
    all.dedup();
    all
}
