//! Puts the mouse cursor and the keyboard focus back after a tap on a connected device.
//!
//! The engine turns a tap into a finger's touch, which leaves the mouse alone. For programs that
//! don't know touch, Windows makes it "jump the mouse here, press, release"; a trackpad or mouse
//! on the device arrives like that too. A low-level hook returns the cursor from such a jump.
use std::{
    cell::RefCell,
    sync::{Mutex, PoisonError},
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

/// A touch reaches a program about this much sooner than this app hears of it.
const LATE: Duration = Duration::from_millis(50);

type Pos = (i32, i32);

/// Who moved the mouse.
#[derive(Clone, Copy, PartialEq)]
enum By {
    User,
    /// Moonlight's mouse.
    Device,
    /// Windows, for a finger on a program that knows only the mouse.
    Finger,
}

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
    /// When to put things back.
    done: Option<Instant>,
    finger: bool,
}

impl Tracker {
    fn event(&mut self, event: Event, pos: Pos, by: By, now: Instant) {
        if by == By::User {
            // It moves on from where the finger is: put it back all the same.
            if event == Event::Move && self.finger && self.origin.is_some() {
                return;
            }
            // The user moved the real mouse: leave it alone. A real click also chose a window.
            let focus = self.focus.filter(|_| event != Event::Down);
            let done = self.done.filter(|_| focus.is_some());
            *self = Self { at: Some(pos), held: self.held, focus, done, ..Self::default() };
            return;
        }
        self.finger = by == By::Finger;
        match event {
            Event::Move => {
                if self.held == 0
                    && self.origin.is_none()
                    && let Some(at) = self.at
                    && (at.0 - pos.0).abs().max((at.1 - pos.1).abs()) >= if self.finger { 1 } else { JUMP }
                {
                    self.origin = Some(at);
                }
                // A second tap has begun; wait for its release. A swipe never presses.
                self.done = (self.finger && self.held == 0).then(|| now + SETTLE);
            }
            Event::Down => {
                self.held += 1;
                self.done = None;
            }
            Event::Up => {
                self.held = self.held.saturating_sub(1);
                if self.held == 0 {
                    self.done = Some(if self.finger { now } else { now + SETTLE });
                }
            }
            Event::Wheel => self.done = Some(now + SETTLE),
        }
        self.at = Some(pos);
    }

    /// What to put back, once, when a tap has settled.
    fn due(&mut self, now: Instant) -> Option<(Option<Pos>, Option<isize>)> {
        if self.held > 0 || now < self.done? {
            return None;
        }
        self.done = None;
        let origin = self.origin.take();
        self.at = origin.or(self.at);
        let focus = self.focus.take();
        (origin.is_some() || focus.is_some()).then_some((origin, focus))
    }
}

/// Who had the focus before a finger touched, also in programs that know touch.
struct Finger {
    /// The window in front lately, newest first.
    front: [Option<(isize, Instant)>; 2],
    focus: Option<isize>,
    done: Option<Instant>,
}

impl Finger {
    fn touch(&mut self, down: bool, now: Instant) {
        self.done = (!down).then_some(now);
        if down && self.focus.is_none() {
            // The newest may already be the touched window.
            let before = self.front.iter().flatten().find(|(_, at)| now.duration_since(*at) >= LATE);
            self.focus = before.map(|(window, _)| *window);
        }
    }

    fn due(&mut self, front: isize, now: Instant) -> Option<isize> {
        if self.focus.is_none() {
            self.front = [Some((front, now)), self.front[0]];
        }
        if now.duration_since(self.done?) < SETTLE {
            return None;
        }
        self.done = None;
        self.focus.take()
    }
}

static FINGER: Mutex<Finger> = Mutex::new(Finger { front: [None; 2], focus: None, done: None });

/// A finger touched a device's display, or left it.
pub fn finger(down: bool) {
    FINGER.lock().unwrap_or_else(PoisonError::into_inner).touch(down, Instant::now());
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
            // Windows signs the mouse events it makes from touch and pen.
            let by = match info.flags & LLMHF_INJECTED != 0 {
                _ if info.dwExtraInfo & 0xFFFF_FF00 == 0xFF51_5700 => By::Finger,
                true => By::Device,
                false => By::User,
            };
            if by == By::User && event == Event::Down {
                // A real click chose a window.
                FINGER.lock().unwrap_or_else(PoisonError::into_inner).focus = None;
            }
            TRACKER.with_borrow_mut(|t| {
                t.event(event, (info.pt.x, info.pt.y), by, Instant::now());
                // The hook runs before the click reaches any window.
                if t.origin.is_some() && t.focus.is_none() && by == By::Device {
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
    let front = unsafe { GetForegroundWindow() }.0 as isize;
    let touched = FINGER.lock().unwrap_or_else(PoisonError::into_inner).due(front, Instant::now());
    let clicked = TRACKER.with_borrow_mut(|t| t.due(Instant::now()));
    if let Some((x, y)) = clicked.and_then(|(pos, _)| pos) {
        let _ = unsafe { SetCursorPos(x, y) };
    }
    let focus = touched.or(clicked.and_then(|(_, focus)| focus));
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
        t.event(Event::Move, (500, 500), By::User, at(0));
        t.event(Event::Move, (2400, 300), By::Device, at(10));
        t.event(Event::Down, (2400, 300), By::Device, at(20));
        t
    }

    #[test]
    fn a_tap_returns_the_cursor_once() {
        let mut t = tapped();
        t.event(Event::Up, (2400, 300), By::Device, at(50));
        assert_eq!(t.due(at(100)), None);
        assert_eq!(t.due(at(400)).and_then(|d| d.0), Some((500, 500)));
        assert_eq!(t.due(at(900)), None);
    }

    #[test]
    fn a_volume_drag_is_not_interrupted() {
        let mut t = tapped();
        for i in 0..20 {
            t.event(Event::Move, (2400 + i * 10, 300), By::Device, at(100 + i as u64 * 100));
            assert_eq!(t.due(at(100 + i as u64 * 100)), None);
        }
        t.event(Event::Up, (2590, 300), By::Device, at(2200));
        assert_eq!(t.due(at(2500)).and_then(|d| d.0), Some((500, 500)));
    }

    #[test]
    fn a_double_tap_returns_to_the_first_position() {
        let mut t = tapped();
        t.event(Event::Up, (2400, 300), By::Device, at(50));
        t.event(Event::Move, (2402, 301), By::Device, at(150));
        t.event(Event::Down, (2402, 301), By::Device, at(160));
        assert_eq!(t.due(at(500)), None);
        t.event(Event::Up, (2402, 301), By::Device, at(510));
        assert_eq!(t.due(at(800)).and_then(|d| d.0), Some((500, 500)));
    }

    #[test]
    fn the_real_mouse_and_a_trackpad_are_left_alone() {
        let mut t = tapped();
        t.event(Event::Up, (2400, 300), By::Device, at(50));
        t.event(Event::Move, (2410, 310), By::User, at(100));
        assert_eq!(t.due(at(900)), None);
        for i in 0..50 {
            t.event(Event::Move, (2410 + i * 5, 310), By::Device, at(1000 + i as u64));
        }
        t.event(Event::Down, (2660, 310), By::Device, at(1100));
        t.event(Event::Up, (2660, 310), By::Device, at(1120));
        assert_eq!(t.due(at(2000)), None);
    }

    #[test]
    fn a_finger_gives_the_mouse_back_as_it_lifts() {
        let mut t = Tracker::default();
        t.event(Event::Move, (500, 500), By::User, at(0));
        t.event(Event::Move, (540, 500), By::Finger, at(10));
        t.event(Event::Down, (540, 500), By::Finger, at(10));
        // The user's hand is on the mouse meanwhile.
        t.event(Event::Move, (541, 501), By::User, at(40));
        assert_eq!(t.due(at(50)), None);
        t.event(Event::Up, (540, 500), By::Finger, at(60));
        assert_eq!(t.due(at(60)), Some((Some((500, 500)), None)));
        // A swipe only moves.
        t.event(Event::Move, (800, 500), By::Finger, at(1000));
        assert_eq!(t.due(at(1100)), None);
        assert_eq!(t.due(at(1300)), Some((Some((500, 500)), None)));
    }

    #[test]
    fn a_finger_gives_the_focus_back() {
        let mut f = Finger { front: [None; 2], focus: None, done: None };
        assert_eq!(f.due(7, at(0)), None);
        // Seen just before this app heard of the touch: already the touched window.
        assert_eq!(f.due(9, at(100)), None);
        f.touch(true, at(105));
        f.touch(false, at(180));
        assert_eq!(f.due(9, at(200)), None);
        assert_eq!(f.due(9, at(450)), Some(7));
        assert_eq!(f.due(7, at(550)), None);
    }

    #[test]
    fn focus_returns_even_while_the_real_mouse_moves() {
        let mut t = tapped();
        t.focus = Some(7);
        t.event(Event::Up, (2400, 300), By::Device, at(50));
        t.event(Event::Move, (510, 500), By::User, at(60));
        assert_eq!(t.due(at(400)), Some((None, Some(7))));
        // A real click chose another window.
        let mut t = tapped();
        t.focus = Some(7);
        t.event(Event::Up, (2400, 300), By::Device, at(50));
        t.event(Event::Down, (510, 500), By::User, at(60));
        assert_eq!(t.due(at(400)), None);
    }
}
