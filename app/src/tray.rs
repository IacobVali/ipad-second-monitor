//! The part that stays running: tray icon, engine, sound and cursor. The window is a separate
//! process, so its memory is free while it is closed.
use crate::words::{self, t};
use crate::{audio, cursor, desk::{self, Desk}, display, hotspot, engine::{self, Engine}, mic, moves, place, strip, system, ui};
use std::{
    process::{Child, Command},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    thread::sleep,
    time::Duration,
};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM},
        System::Threading::{CreateEventW, SetEvent, WaitForSingleObject},
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, w},
};

/// The window's exit code for its Quit button.
pub const QUIT: i32 = 10;
/// Its exit code once a new version is in place.
pub const UPDATED: i32 = 11;
static CONNECTED: AtomicBool = AtomicBool::new(false);
static PLACE: AtomicUsize = AtomicUsize::new(0);

/// Starts the engine, then keeps the sound where the user chose.
fn worker() {
    let (mut configured, mut hotspot) = (false, false);
    let (mut guard, mut mover) = (display::Guard::default(), moves::Mover::default());
    loop {
        PLACE.store(place::now(), Relaxed);
        // Until it works once, so a PC that comes online later gets its hotspot; then it's the user's.
        let wanted = system::setting("hotspot") == "on";
        if wanted && !hotspot {
            hotspot = hotspot::start().is_ok();
        } else if !wanted {
            if hotspot {
                hotspot::stop();
            }
            hotspot = false;
        }
        if wanted {
            hotspot::look();
        }
        mic::keep();
        words::refresh();
        if let Ok(engine) = Engine::new() {
            if !configured {
                engine::start();
                configured = engine.configure().is_ok();
            }
            match engine.devices() {
                Ok(devices) => {
                    CONNECTED.store(devices.iter().any(|d| d.connected), Relaxed);
                    let _ = engine.route_sound(&devices);
                    let follow = system::setting(desk::ON) == "on";
                    let screens = if follow { display::screens(&devices) } else { vec![] };
                    cursor::set_desk(Desk::new(&screens, &desk::places(&screens)));
                    guard.check(&devices);
                    mover.check(&devices);
                }
                // Stopped or being replaced: start and set it up again.
                Err(_) => {
                    configured = false;
                    CONNECTED.store(false, Relaxed);
                    cursor::set_desk(None);
                    let _ = audio::use_cable(false);
                }
            }
        }
        sleep(Duration::from_secs(2));
    }
}

/// The controls on the devices.
fn controls() {
    let mut strips = strip::Strips::default();
    loop {
        if CONNECTED.load(Relaxed) && let Ok(engine) = Engine::new() {
            while CONNECTED.load(Relaxed) && strips.serve(&engine).is_ok() {}
        }
        strips = strip::Strips::default();
        sleep(Duration::from_secs(1));
    }
}

fn shut_down() {
    hotspot::stop();
    engine::stop();
    let _ = audio::use_cable(false);
}

/// Signing out or shutting down must not leave the PC's sound in the cable.
unsafe extern "system" fn session_window(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_ENDSESSION && w.0 != 0 {
        shut_down();
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

fn open(window: &mut Option<Child>) {
    if window.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
        if let Ok(hwnd) = unsafe { FindWindowW(None, &HSTRING::from(ui::TITLE)) } {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
        return;
    }
    *window = std::env::current_exe().and_then(|exe| Command::new(exe).arg("--ui").spawn()).ok();
}

pub fn run(show: bool) {
    let wake: HANDLE = unsafe {
        let Ok(event) = CreateEventW(None, false, false, w!("Local\\SecondScreenOpen")) else { return };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = SetEvent(event);
            return;
        }
        // Cursor positions must be real pixels on every monitor.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        event
    };
    if system::starts_with_windows() {
        let _ = system::start_with_windows(true);
    }
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(session_window),
            lpszClassName: w!("SecondScreenSession"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let _ = CreateWindowExW(Default::default(), class.lpszClassName, None, WS_OVERLAPPED,
            0, 0, 0, 0, None, None, None, None);
    }
    let (menu, show_item, quit_item) =
        (Menu::new(), MenuItem::new(t("Open"), true, None), MenuItem::new(t("Quit"), true, None));
    PLACE.store(place::now(), Relaxed);
    let places = place::NAMES.map(|name| CheckMenuItem::new(t(name), true, false, None));
    let line = PredefinedMenuItem::separator;
    let _ = menu.append_items(&[&show_item, &line(), &places[0], &places[1], &line(), &quit_item]);
    let (pixels, size) = ui::icon();
    let _tray = TrayIconBuilder::new()
        .with_tooltip(ui::TITLE)
        .with_icon(Icon::from_rgba(pixels, size, size).unwrap())
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build();
    std::thread::spawn(worker);
    std::thread::spawn(controls);

    let (mut window, mut hook, mut updated) = (None, None, false);
    let (mut ticked, mut language) = (None, words::now());
    if show {
        open(&mut window);
    }
    unsafe { SetTimer(None, 0, 100, None) };
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe { DispatchMessageW(&msg) };
        // The hook sees every mouse move, so it is only there while a device is.
        match (CONNECTED.load(Relaxed), hook.is_some()) {
            (true, false) => hook = cursor::install(),
            (false, true) => hook = None,
            _ => {}
        }
        cursor::tick();
        if words::now() != language {
            language = words::now();
            show_item.set_text(t("Open"));
            quit_item.set_text(t("Quit"));
            for (item, name) in places.iter().zip(place::NAMES) {
                item.set_text(t(name));
            }
        }
        let mut quit = false;
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            quit |= event.id == quit_item.id();
            if event.id == show_item.id() {
                open(&mut window);
            }
            if let Some(to) = places.iter().position(|p| event.id == p.id()) {
                // The menu ticked it by itself; it may not work.
                ticked = None;
                std::thread::spawn(move || {
                    let _ = place::go(to);
                    PLACE.store(place::now(), Relaxed);
                });
            }
        }
        let now = PLACE.load(Relaxed);
        if ticked != Some(now) {
            for (i, item) in places.iter().enumerate() {
                item.set_checked(i == now);
            }
            ticked = Some(now);
        }
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                open(&mut window);
            }
        }
        if unsafe { WaitForSingleObject(wake, 0) } == WAIT_OBJECT_0 {
            open(&mut window);
        }
        if let Some(Ok(Some(status))) = window.as_mut().map(|c| c.try_wait()) {
            quit |= status.code() == Some(QUIT);
            updated = status.code() == Some(UPDATED);
            window = None;
        }
        if quit || updated {
            break;
        }
    }
    if let Some(mut window) = window {
        let _ = window.kill();
    }
    shut_down();
    if updated {
        // The new app takes over only when this one no longer counts as running.
        let _ = unsafe { CloseHandle(wake) };
        let _ = std::env::current_exe().and_then(|exe| Command::new(exe).spawn());
    }
}
