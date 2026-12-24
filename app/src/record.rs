//! Listening to the keyboard for one shortcut, while the user records it.
use crate::pages;
use std::sync::{Arc, Mutex, mpsc::channel};
use windows::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::WindowsAndMessaging::*,
};

/// Stops by itself, so that a forgotten one can't hold the keyboard.
const LONGEST: u32 = 10_000;

/// Which of `pages::HELD` are down, and the key pressed with them.
pub type Heard = ([bool; 4], u16);

/// The keys held now, the ones kept from other programs, and what was heard.
#[derive(Default)]
struct Ears {
    held: [bool; 4],
    kept: Vec<u16>,
    heard: Option<Heard>,
    over: bool,
}

static EARS: Mutex<Option<Ears>> = Mutex::new(None);

/// Records until it is dropped, heard something or waited too long.
pub struct Recorder {
    thread: u32,
    done: Arc<Mutex<Option<Option<Heard>>>>,
}

impl Recorder {
    /// `ready` is called once there is a result.
    pub fn start(ready: impl Fn() + Send + 'static) -> Option<Self> {
        let done = Arc::new(Mutex::new(None));
        let (result, (sender, started)) = (done.clone(), channel());
        std::thread::spawn(move || unsafe {
            *EARS.lock().unwrap() = Some(Ears::default());
            let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0) else { return };
            SetTimer(None, 0, LONGEST, None);
            let _ = sender.send(GetCurrentThreadId());
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() && msg.message != WM_TIMER {}
            let _ = UnhookWindowsHookEx(hook);
            let ears = EARS.lock().unwrap().take();
            *result.lock().unwrap() = Some(ears.and_then(|e| e.heard));
            ready();
        });
        Some(Self { thread: started.recv().ok()?, done })
    }

    /// Something once it is over: the shortcut, or nothing.
    pub fn done(&self) -> Option<Option<Heard>> {
        *self.done.lock().unwrap()
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if self.done().is_none() {
            let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
    }
}

unsafe extern "system" fn hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        let next = || CallNextHookEx(None, code, w, l);
        if code < 0 {
            return next();
        }
        let key = (*(l.0 as *const KBDLLHOOKSTRUCT)).vkCode as u16;
        let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        // Not locked any more when the next program gets the key.
        let (keep, over) = EARS.lock().unwrap().as_mut().map_or((false, false), |e| (e.hear(key, down), e.over));
        if over {
            PostQuitMessage(0);
        }
        if keep { LRESULT(1) } else { next() }
    }
}

impl Ears {
    /// True when other programs must not get this key.
    fn hear(&mut self, key: u16, down: bool) -> bool {
        if !down {
            if let Some(i) = held(key) {
                self.held[i] = false;
            }
            // One pressed before all this must come up again everywhere.
            let kept = self.kept.contains(&key);
            self.kept.retain(|k| *k != key);
            return kept;
        }
        if !self.kept.contains(&key) {
            self.kept.push(key);
        }
        if let Some(i) = held(key) {
            self.held[i] = true;
        } else if self.over {
            // Only its first key counts.
        } else if key == ESC && self.held == [false; 4] {
            self.over = true;
        } else if pages::keys().iter().any(|(_, code)| *code == key) {
            (self.heard, self.over) = (Some((self.held, key)), true);
        }
        true
    }
}

const ESC: u16 = 0x1B;

/// Left or right, it is the same one of `pages::HELD`.
fn held(key: u16) -> Option<usize> {
    match key {
        0x11 | 0xA2 | 0xA3 => Some(0),
        0x10 | 0xA0 | 0xA1 => Some(1),
        0x12 | 0xA4 | 0xA5 => Some(2),
        0x5B | 0x5C => Some(3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hear(keys: &[(u16, bool)]) -> Ears {
        let mut ears = Ears::default();
        for (key, down) in keys {
            ears.hear(*key, *down);
        }
        ears
    }

    #[test]
    fn it_hears_one_shortcut() {
        // Ctrl down and up, then Shift+Win+M.
        let ears = hear(&[(0xA2, true), (0xA2, false), (0xA0, true), (0x5B, true), (0x4D, true), (0x4E, true)]);
        assert_eq!(ears.heard, Some(([false, true, false, true], 0x4D)));
        // AltGr comes as Ctrl and Alt.
        assert_eq!(hear(&[(0xA2, true), (0xA5, true), (0x51, true)]).heard, Some(([true, false, true, false], 0x51)));
        let esc = hear(&[(ESC, true)]);
        assert!(esc.over && esc.heard.is_none());
        assert_eq!(hear(&[(0xA2, true), (ESC, true)]).heard, Some(([true, false, false, false], ESC)));
    }

    #[test]
    fn a_key_held_from_before_is_let_go() {
        let mut ears = Ears::default();
        assert!(!ears.hear(0x0D, false));
        assert!(ears.hear(0x4D, true) && ears.hear(0x4D, false));
    }
}
