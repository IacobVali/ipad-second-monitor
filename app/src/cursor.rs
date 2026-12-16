//! Puts the mouse cursor and the keyboard focus back after a tap on a connected device.
//!
//! Moonlight sends a tap as "jump the mouse here, press, release", injected into Windows.
//! A low-level hook watches for that jump and returns the cursor once the tap is over.
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    UI::{
        Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput},
        WindowsAndMessaging::*,
    },
};

/// An injected move this far at once is a tap; a shorter one is a trackpad or mouse.
const JUMP: i32 = 80;
/// Waiting this long after the release keeps double taps working.
const SETTLE: Duration = Duration::from_millis(250);

type Pos = (i32, i32);

#[derive(Clone, Copy, PartialEq)]
enum Event {
    Move,
    Down,
    Up,
    Wheel,
}

#[derive(Default)]
struct Tracker {
    at: Option<Pos>,
    origin: Option<Pos>,
    /// The window that was in front before the tap.
    focus: Option<isize>,
    held: u32,
    done: Option<Instant>,
}

impl Tracker {
    fn event(&mut self, event: Event, pos: Pos, injected: bool, now: Instant) {
        if !injected {
            // The user moved the real mouse: leave it alone. A real click also chose a window.
            let focus = self.focus.filter(|_| event != Event::Down);
            let done = self.done.filter(|_| focus.is_some());
            *self = Self { at: Some(pos), held: self.held, focus, done, ..Self::default() };
            return;
        }
        match event {
            Event::Move => {
                if self.held == 0
                    && self.origin.is_none()
                    && let Some(at) = self.at
                    && (at.0 - pos.0).abs().max((at.1 - pos.1).abs()) >= JUMP
                {
                    self.origin = Some(at);
                }
                // A second tap has begun; wait for its release.
                self.done = None;
            }
            Event::Down => {
                self.held += 1;
                self.done = None;
            }
            Event::Up => {
                self.held = self.held.saturating_sub(1);
                if self.held == 0 {
                    self.done = Some(now);
                }
            }
            Event::Wheel => self.done = Some(now),
        }
        self.at = Some(pos);
    }

    /// What to put back, once, when a tap has settled.
    fn due(&mut self, now: Instant) -> Option<(Option<Pos>, Option<isize>)> {
        if self.held > 0 || now.duration_since(self.done?) < SETTLE {
            return None;
        }
        self.done = None;
        let origin = self.origin.take();
        self.at = origin.or(self.at);
        let focus = self.focus.take();
        (origin.is_some() || focus.is_some()).then_some((origin, focus))
    }
}

thread_local!(static TRACKER: RefCell<Tracker> = RefCell::default());

unsafe extern "system" fn hook(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    if code >= 0 {
        let info = unsafe { &*(data.0 as *const MSLLHOOKSTRUCT) };
        let event = match message.0 as u32 {
            WM_MOUSEMOVE => Some(Event::Move),
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => Some(Event::Down),
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => Some(Event::Up),
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => Some(Event::Wheel),
            _ => None,
        };
        if let Some(event) = event {
            let injected = info.flags & LLMHF_INJECTED != 0;
            TRACKER.with_borrow_mut(|t| {
                t.event(event, (info.pt.x, info.pt.y), injected, Instant::now());
                // The hook runs before the click reaches any window.
                if t.origin.is_some() && t.focus.is_none() {
                    t.focus = Some(unsafe { GetForegroundWindow() }.0 as isize);
                }
            });
        }
    }
    unsafe { CallNextHookEx(None, code, message, data) }
}

/// Installs the hook on this thread, which must run a message loop.
pub fn install() -> windows::core::Result<HHOOK> {
    let mut at = POINT::default();
    if unsafe { GetCursorPos(&mut at) }.is_ok() {
        TRACKER.with_borrow_mut(|t| t.at = Some((at.x, at.y)));
    }
    unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(hook), None, 0) }
}

/// Call a few times a second from the same thread.
pub fn tick() {
    let Some((pos, focus)) = TRACKER.with_borrow_mut(|t| t.due(Instant::now())) else { return };
    if let Some((x, y)) = pos {
        let _ = unsafe { SetCursorPos(x, y) };
    }
    if let Some(window) = focus.filter(|_| crate::system::setting("keep-taps-focus").is_empty()) {
        let window = HWND(window as *mut _);
        unsafe {
            if GetForegroundWindow() != window && IsWindow(Some(window)).as_bool() {
                // Windows lets only the program with the latest input change the focus; an empty one counts.
                SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
                let _ = SetForegroundWindow(window);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: u64) -> Instant {
        use std::sync::OnceLock;
        static START: OnceLock<Instant> = OnceLock::new();
        *START.get_or_init(Instant::now) + Duration::from_millis(ms)
    }

    fn tapped() -> Tracker {
        let mut t = Tracker::default();
        t.event(Event::Move, (500, 500), false, at(0));
        t.event(Event::Move, (2400, 300), true, at(10));
        t.event(Event::Down, (2400, 300), true, at(20));
        t
    }

    #[test]
    fn a_tap_returns_the_cursor_once() {
        let mut t = tapped();
        t.event(Event::Up, (2400, 300), true, at(50));
        assert_eq!(t.due(at(100)), None);
        assert_eq!(t.due(at(400)).and_then(|d| d.0), Some((500, 500)));
        assert_eq!(t.due(at(900)), None);
    }

    #[test]
    fn a_volume_drag_is_not_interrupted() {
        let mut t = tapped();
        for i in 0..20 {
            t.event(Event::Move, (2400 + i * 10, 300), true, at(100 + i as u64 * 100));
            assert_eq!(t.due(at(100 + i as u64 * 100)), None);
        }
        t.event(Event::Up, (2590, 300), true, at(2200));
        assert_eq!(t.due(at(2500)).and_then(|d| d.0), Some((500, 500)));
    }

    #[test]
    fn a_double_tap_returns_to_the_first_position() {
        let mut t = tapped();
        t.event(Event::Up, (2400, 300), true, at(50));
        t.event(Event::Move, (2402, 301), true, at(150));
        t.event(Event::Down, (2402, 301), true, at(160));
        assert_eq!(t.due(at(500)), None);
        t.event(Event::Up, (2402, 301), true, at(510));
        assert_eq!(t.due(at(800)).and_then(|d| d.0), Some((500, 500)));
    }

    #[test]
    fn the_real_mouse_and_a_trackpad_are_left_alone() {
        let mut t = tapped();
        t.event(Event::Up, (2400, 300), true, at(50));
        t.event(Event::Move, (2410, 310), false, at(100));
        assert_eq!(t.due(at(900)), None);
        for i in 0..50 {
            t.event(Event::Move, (2410 + i * 5, 310), true, at(1000 + i as u64));
        }
        t.event(Event::Down, (2660, 310), true, at(1100));
        t.event(Event::Up, (2660, 310), true, at(1120));
        assert_eq!(t.due(at(2000)), None);
    }

    #[test]
    fn focus_returns_even_while_the_real_mouse_moves() {
        let mut t = tapped();
        t.focus = Some(7);
        t.event(Event::Up, (2400, 300), true, at(50));
        t.event(Event::Move, (510, 500), false, at(60));
        assert_eq!(t.due(at(400)), Some((None, Some(7))));
        // A real click chose another window.
        let mut t = tapped();
        t.focus = Some(7);
        t.event(Event::Up, (2400, 300), true, at(50));
        t.event(Event::Down, (510, 500), false, at(60));
        assert_eq!(t.due(at(400)), None);
    }
}
