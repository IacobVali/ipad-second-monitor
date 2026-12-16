//! Puts the mouse cursor back after a tap on a connected device.
//!
//! Moonlight sends a tap as "jump the mouse here, press, release", injected into Windows.
//! A low-level hook watches for that jump and returns the cursor once the tap is over.
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, WPARAM},
    UI::WindowsAndMessaging::*,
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
    held: u32,
    done: Option<Instant>,
}

impl Tracker {
    fn event(&mut self, event: Event, pos: Pos, injected: bool, now: Instant) {
        if !injected {
            // The user moved the real mouse: leave it alone.
            *self = Self { at: Some(pos), held: self.held, ..Self::default() };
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

    /// Where to put the cursor, once, when a tap has settled.
    fn due(&mut self, now: Instant) -> Option<Pos> {
        if self.held > 0 || now.duration_since(self.done?) < SETTLE {
            return None;
        }
        self.done = None;
        let origin = self.origin.take()?;
        self.at = Some(origin);
        Some(origin)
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
    if let Some((x, y)) = TRACKER.with_borrow_mut(|t| t.due(Instant::now())) {
        let _ = unsafe { SetCursorPos(x, y) };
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
        assert_eq!(t.due(at(400)), Some((500, 500)));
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
        assert_eq!(t.due(at(2500)), Some((500, 500)));
    }

    #[test]
    fn a_double_tap_returns_to_the_first_position() {
        let mut t = tapped();
        t.event(Event::Up, (2400, 300), true, at(50));
        t.event(Event::Move, (2402, 301), true, at(150));
        t.event(Event::Down, (2402, 301), true, at(160));
        assert_eq!(t.due(at(500)), None);
        t.event(Event::Up, (2402, 301), true, at(510));
        assert_eq!(t.due(at(800)), Some((500, 500)));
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
}
