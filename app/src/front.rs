//! Which program is in front, and which ones are open.
use crate::media;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        UI::WindowsAndMessaging::{
            EnumChildWindows, EnumWindows, GWL_EXSTYLE, GetForegroundWindow, GetWindowLongW, GetWindowTextLengthW,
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

/// Every program with a window on the taskbar, by name.
pub fn open() -> Vec<String> {
    unsafe extern "system" fn each(window: HWND, list: LPARAM) -> BOOL {
        let mut cloaked = 0u32;
        unsafe {
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&mut cloaked as *mut u32).cast(), 4);
            let tool = GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
            if IsWindowVisible(window).as_bool() && cloaked == 0 && !tool && GetWindowTextLengthW(window) > 0 {
                (*(list.0 as *mut Vec<String>)).extend(program(window));
            }
        }
        true.into()
    }
    let mut all: Vec<String> = vec![];
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&mut all as *mut _ as isize)) };
    all.sort();
    all.dedup();
    all.retain(|name| name != "secondscreen.exe");
    all
}
