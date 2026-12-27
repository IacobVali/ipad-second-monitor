//! Keeps fingers on a connected device apart from the PC's mouse and keyboard focus.
//!
//! The engine turns a tap into a finger's touch, which leaves the mouse alone. For programs that
//! don't know touch, Windows makes it "jump the mouse here, press, release". A low-level hook keeps
//! those events from the mouse and posts them to the program itself. Where that can't work, and for
//! a trackpad or mouse on the device, it returns the cursor from the jump.
use crate::desk::Desk;
use std::{
    sync::{Mutex, MutexGuard, PoisonError, mpsc},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL},
    UI::{
        HiDpi::{
            GetWindowDpiAwarenessContext, PhysicalToLogicalPointForPerMonitorDPI, SetThreadDpiAwarenessContext,
        },
        Input::KeyboardAndMouse::{
            GetDoubleClickTime, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_MOVE, MOUSEINPUT, SendInput,
        },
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
    /// A finger is down, or was a moment ago: Windows may have hidden the pointer.
    down: bool,
    seen: Option<Instant>,
}

impl Finger {
    fn touch(&mut self, down: bool, now: Instant) {
        (self.down, self.seen) = (down, Some(now));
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

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

static FINGER: Mutex<Finger> = 
    Mutex::new(Finger { front: [None; 2], focus: None, done: None, down: false, seen: None });

/// A finger touched a device's display, or left it.
pub fn finger(down: bool) {
    lock(&FINGER).touch(down, Instant::now());
}

static TRACKER: Mutex<Tracker> =
    Mutex::new(Tracker { at: None, origin: None, held: 0, focus: None, done: None, finger: false });

/// The finger's mouse events on their way to a program that doesn't know touch.
struct Post {
    /// Windows numbers each touch.
    touch: usize,
    /// Who gets them; none leaves them to Windows.
    window: Option<isize>,
    /// The buttons held, as `WM_MOUSEMOVE` tells them.
    held: usize,
    /// The last press, for a double click.
    pressed: Option<(u32, isize, Pos, Instant)>,
}

static POST: Mutex<Post> = Mutex::new(Post { touch: 0, window: None, held: 0, pressed: None });

impl Post {
    /// The window, message and buttons to post. A press keeps its window until the release, and
    /// follows its move: the mouse is still elsewhere, and so would be a press left to Windows.
    fn next(
        &mut self,
        (touch, message, at): (usize, u32, Pos),
        now: Instant,
        double: Duration,
        under: impl FnOnce() -> Option<isize>,
    ) -> Option<(isize, u32, usize)> {
        if self.touch != touch {
            (self.touch, self.held) = (touch, 0);
        }
        if message == WM_MOUSEMOVE && self.held == 0 {
            self.window = under();
        }
        let window = self.window?;
        let button = match message {
            WM_LBUTTONDOWN | WM_LBUTTONUP => 1,
            WM_RBUTTONDOWN | WM_RBUTTONUP => 2,
            WM_MBUTTONDOWN | WM_MBUTTONUP => 0x10,
            _ => 0,
        };
        let mut sent = message;
        if matches!(message, WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN) {
            self.held |= button;
            let twice = self.pressed.take().is_some_and(|(last, of, (x, y), when)| {
                (last, of) == (message, window)
                    && now.duration_since(when) <= double
                    && (x - at.0).abs().max((y - at.1).abs()) <= WIDE
            });
            if twice {
                // Each button's double click follows its press and release.
                sent += 2;
            } else {
                self.pressed = Some((message, window, at, now));
            }
        } else {
            self.held &= !button;
        }
        Some((window, sent, self.held))
    }
}

/// A finger's double tap lands this close together.
const WIDE: i32 = 24;

/// The window under a finger, if it can take posted mouse events: not a title bar or a menu,
/// which follow the real mouse, nor a program running as administrator.
fn under(at: Pos) -> Option<isize> {
    unsafe {
        let window = WindowFromPoint(POINT { x: at.0, y: at.1 });
        let mut name = [0; 16];
        let length = GetClassNameW(window, &mut name) as usize;
        if String::from_utf16_lossy(&name[..length]) == "#32768" {
            return None;
        }
        let mut part = HTCLIENT as usize;
        // Windows waits 300 ms for a hook; past that the press would land at the mouse.
        SendMessageTimeoutW(window, WM_NCHITTEST, WPARAM(0), both(at), SMTO_ABORTIFHUNG | SMTO_BLOCK, 50, Some(&mut part));
        let takes = part == HTCLIENT as usize && PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0)).is_ok();
        takes.then_some(window.0 as isize)
    }
}

/// A place as mouse messages carry it.
fn both((x, y): Pos) -> LPARAM {
    LPARAM(((y as u16 as u32) << 16 | x as u16 as u32) as i32 as isize)
}

/// Gives a finger's mouse event to the program under it; false leaves it to Windows.
fn post(message: u32, info: &MSLLHOOKSTRUCT) -> bool {
    let at = (info.pt.x, info.pt.y);
    let double = Duration::from_millis(unsafe { GetDoubleClickTime() }.into());
    let mut post = lock(&POST);
    // Windows gives a press the mouse's own place, which didn't move.
    let at = match message {
        WM_MOUSEMOVE => at,
        _ => lock(&PLACE).unwrap_or(at),
    };
    *lock(&PLACE) = Some(at);
    let event = (info.dwExtraInfo, message, at);
    let Some((window, mut message, held)) = post.next(event, Instant::now(), double, || under(at)) else {
        return false;
    };
    let window = HWND(window as *mut _);
    let wheel = matches!(message, WM_MOUSEWHEEL | WM_MOUSEHWHEEL);
    unsafe {
        let doubles = GetClassLongPtrW(window, GCL_STYLE) & CS_DBLCLKS.0 as usize != 0;
        if !doubles && matches!(message, WM_LBUTTONDBLCLK | WM_RBUTTONDBLCLK | WM_MBUTTONDBLCLK) {
            message -= 2;
        }
        let mut place = POINT { x: at.0, y: at.1 };
        if !wheel {
            // In the window's own pixels, which Windows may stretch.
            let before = SetThreadDpiAwarenessContext(GetWindowDpiAwarenessContext(window));
            let _ = PhysicalToLogicalPointForPerMonitorDPI(Some(window), &mut place);
            let _ = ScreenToClient(window, &mut place);
            SetThreadDpiAwarenessContext(before);
        }
        let turned = if wheel { info.mouseData as usize & 0xFFFF_0000 } else { 0 };
        // A lost event is better than one at the mouse.
        let _ = PostMessageW(Some(window), message, WPARAM(turned | held), both((place.x, place.y)));
    }
    true
}

/// The desk that the user's own mouse follows; none leaves it to Windows.
static DESK: Mutex<Option<Desk>> = Mutex::new(None);

pub fn set_desk(desk: Option<Desk>) {
    let mut now = lock(&DESK);
    // The same one knows the mouse's exact place.
    if !matches!((&*now, &desk), (Some(a), Some(b)) if a.same(b)) {
        *now = desk;
    }
}

/// Where the user's mouse goes instead of `to`.
fn follow(to: Pos) -> Option<Pos> {
    let mut desk = lock(&DESK);
    let desk = desk.as_mut()?;
    let (mut from, mut held) = (POINT::default(), RECT::default());
    let bounds = desk.bounds();
    unsafe {
        // Screens came or went a moment ago.
        let all = [SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN];
        if all.map(|m| GetSystemMetrics(m)) != bounds {
            return None;
        }
        GetCursorPos(&mut from).ok()?;
        GetClipCursor(&mut held).ok()?;
    }
    // A game holds the mouse in its window.
    if held.right - held.left < bounds[2] || held.bottom - held.top < bounds[3] {
        return None;
    }
    desk.follow((from.x, from.y), to).filter(|place| *place != to)
}

/// Where the finger is.
static PLACE: Mutex<Option<Pos>> = Mutex::new(None);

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
        if let Some(event) = event.filter(|_| info.dwExtraInfo != NUDGE) {
            // Windows signs the mouse events it makes from touch and pen.
            let by = match info.flags & LLMHF_INJECTED != 0 {
                _ if info.dwExtraInfo & 0xFFFF_FF00 == 0xFF51_5700 => By::Finger,
                true => By::Device,
                false => By::User,
            };
            if by == By::User && event == Event::Down {
                // A real click chose a window.
                lock(&FINGER).focus = None;
            }
            if by == By::Finger && post(message.0 as u32, info) {
                return LRESULT(1);
            }
            let at = (info.pt.x, info.pt.y);
            let elsewhere = if by == By::User && event == Event::Move { follow(at) } else { None };
            let mut t = lock(&TRACKER);
            t.event(event, elsewhere.unwrap_or(at), by, Instant::now());
            // The hook runs before the click reaches any window.
            if t.origin.is_some() && t.focus.is_none() && by == By::Device {
                t.focus = Some(unsafe { GetForegroundWindow() }.0 as isize);
            }
            drop(t);
            if let Some((x, y)) = elsewhere {
                let _ = unsafe { SetCursorPos(x, y) };
                return LRESULT(1);
            }
        }
    }
    unsafe { CallNextHookEx(None, code, message, data) }
}

/// The running hook, on a thread of its own: it must always answer Windows in time.
pub struct Hook(u32);

impl Drop for Hook {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

pub fn install() -> Option<Hook> {
    let (sender, started) = mpsc::channel();
    std::thread::spawn(move || unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let mut at = POINT::default();
        if GetCursorPos(&mut at).is_ok() {
            lock(&TRACKER).at = Some((at.x, at.y));
        }
        let Ok(hook) = SetWindowsHookExW(WH_MOUSE_LL, Some(hook), None, 0) else { return };
        let _ = sender.send(GetCurrentThreadId());
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        let _ = UnhookWindowsHookEx(hook);
    });
    started.recv().ok().map(Hook)
}

/// Windows hides the pointer when a finger touches, until the mouse moves: move it there and back.
fn show_pointer() {
    let finger = lock(&FINGER);
    let recent = finger.down || finger.seen.is_some_and(|at| at.elapsed() < Duration::from_secs(1));
    drop(finger);
    let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
    if !recent || unsafe { GetCursorInfo(&mut info) }.is_err() || info.flags != CURSOR_SUPPRESSED {
        return;
    }
    let step = |dx| INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dwFlags: MOUSEEVENTF_MOVE, dwExtraInfo: NUDGE, ..Default::default() } },
    };
    unsafe { SendInput(&[step(1), step(-1)], size_of::<INPUT>() as i32) };
}

/// Marks our own mouse events.
pub const NUDGE: usize = 0x5353_0001;

/// Call a few times a second.
pub fn tick() {
    let front = unsafe { GetForegroundWindow() }.0 as isize;
    show_pointer();
    let touched = lock(&FINGER).due(front, Instant::now());
    let clicked = lock(&TRACKER).due(Instant::now());
    if let Some((x, y)) = clicked.and_then(|(pos, _)| pos) {
        let _ = unsafe { SetCursorPos(x, y) };
    }
    let back = touched.or(clicked.and_then(|(_, focus)| focus));
    if let Some(window) = back.filter(|_| crate::system::setting("keep-taps-focus").is_empty()) {
        focus(HWND(window as *mut _));
    }
}

/// Brings a window back to the front.
pub fn focus(window: HWND) {
    unsafe {
        if GetForegroundWindow() != window && IsWindow(Some(window)).as_bool() {
            // Windows lets only the program with the latest input change the focus; an empty one counts.
            SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(window);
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
    fn a_finger_presses_without_the_mouse() {
        let mut p = Post { touch: 0, window: None, held: 0, pressed: None };
        let double = Duration::from_millis(500);
        let mut go = |touch, message, x, ms, under: Option<isize>| {
            p.next((touch, message, (x, 0)), at(ms), double, || under)
        };
        assert_eq!(go(1, WM_MOUSEMOVE, 10, 0, Some(7)), Some((7, WM_MOUSEMOVE, 0)));
        assert_eq!(go(1, WM_LBUTTONDOWN, 10, 0, None), Some((7, WM_LBUTTONDOWN, 1)));
        // A drag stays with the window it began in.
        assert_eq!(go(1, WM_MOUSEMOVE, 900, 10, Some(8)), Some((7, WM_MOUSEMOVE, 1)));
        assert_eq!(go(1, WM_LBUTTONUP, 900, 20, None), Some((7, WM_LBUTTONUP, 0)));
        assert_eq!(go(2, WM_MOUSEMOVE, 12, 200, Some(7)), Some((7, WM_MOUSEMOVE, 0)));
        assert_eq!(go(2, WM_LBUTTONDOWN, 12, 200, None), Some((7, WM_LBUTTONDBLCLK, 1)));
        // That release got lost; the next touch starts afresh. A title bar is left to Windows, all of it.
        assert_eq!(go(3, WM_MOUSEMOVE, 12, 300, None), None);
        assert_eq!(go(3, WM_LBUTTONDOWN, 12, 300, None), None);
        assert_eq!(both((-2, 3)).0, 0x0003_FFFE);
    }

    #[test]
    fn a_finger_gives_the_focus_back() {
        let mut f = Finger { front: [None; 2], focus: None, done: None, down: false, seen: None };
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
