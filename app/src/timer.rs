//! The timers of buttons. They run on without a device, until the app quits.
use crate::words::t;
use crate::say;
use crate::{pages::Button, soundtest};
use std::{sync::{Mutex, OnceLock}, thread::sleep, time::{Duration, Instant}};
use windows::{
    Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_LOOP, SND_MEMORY},
    core::PCWSTR,
};

/// The longest, in minutes.
pub const LONGEST: u64 = 180;
/// It rings this long, unless its button is tapped.
const RINGS: Duration = Duration::from_secs(60);

struct Timer {
    button: Button,
    end: Instant,
}

/// The timers, and whether a thread watches them.
static ALL: Mutex<(Vec<Timer>, bool)> = Mutex::new((vec![], false));

/// What a button with a timer shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    button: Button,
    pub text: String,
    pub rings: bool,
    /// Every other second while it rings.
    pub lit: bool,
}

impl Shown {
    pub fn on(&self, button: &Button) -> bool {
        same(&self.button, button)
    }
}

/// A new color doesn't make it another button.
fn same(a: &Button, b: &Button) -> bool {
    a.name == b.name && a.steps == b.steps
}

pub fn now() -> Vec<Shown> {
    let now = Instant::now();
    let show = |timer: &Timer| {
        let over = now.checked_duration_since(timer.end);
        Shown {
            button: timer.button.clone(),
            text: if over.is_some() { t("Time's up").into() } else { left(timer.end - now) },
            rings: over.is_some(),
            lit: over.is_some_and(|over| over.as_secs() % 2 == 0),
        }
    };
    ALL.lock().unwrap().0.iter().map(show).collect()
}

/// Whole minutes, and seconds only in the last one: each change is a new picture to send.
fn left(time: Duration) -> String {
    let seconds = time.as_millis().div_ceil(1000);
    if seconds > 60 { say!("{} min", seconds.div_ceil(60)) } else { say!("{} s", seconds) }
}

pub fn start(button: &Button, minutes: u64) {
    let mut all = ALL.lock().unwrap();
    all.0.retain(|t| !same(&t.button, button));
    all.0.push(Timer { button: button.clone(), end: Instant::now() + Duration::from_secs(minutes * 60) });
    if !all.1 {
        all.1 = true;
        std::thread::spawn(watch);
    }
}

pub fn stop(button: &Button) {
    ALL.lock().unwrap().0.retain(|t| !same(&t.button, button));
}

fn watch() {
    static SOUND: OnceLock<Vec<u8>> = OnceLock::new();
    let mut plays = false;
    loop {
        let mut all = ALL.lock().unwrap();
        let now = Instant::now();
        all.0.retain(|t| now < t.end + RINGS);
        // The sound test needs the quiet.
        let ring = all.0.iter().any(|t| t.end <= now) && !soundtest::busy();
        if ring != plays {
            // Twice high, then a pause.
            let sound = SOUND.get_or_init(|| soundtest::wav(&[880.0, 1174.66, 0.0, 0.0], 14_000));
            unsafe {
                let _ = if ring {
                    PlaySoundW(PCWSTR(sound.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_LOOP)
                } else {
                    PlaySoundW(None, None, Default::default())
                };
            }
            plays = ring;
        }
        if all.0.is_empty() {
            all.1 = false;
            return;
        }
        drop(all);
        sleep(Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::Does;

    #[test]
    fn it_counts_minutes_and_then_seconds() {
        let text = |s| left(Duration::from_secs(s));
        assert_eq!([text(1500), text(61), text(60), text(1)], ["25 min", "2 min", "60 s", "1 s"]);
    }

    #[test]
    fn a_timer_belongs_to_its_button() {
        let tea = Button::new("Tea", Does::Timer(4));
        let study = Button::new("Study", Does::Timer(4));
        start(&tea, 4);
        start(&tea, 4);
        let red = Button { color: 1, ..tea.clone() };
        assert_eq!(now().iter().filter(|t| t.on(&red)).count(), 1);
        assert!(!now().iter().any(|t| t.on(&study)));
        assert_eq!(now().iter().find(|t| t.on(&tea)).map(|t| (t.text.as_str(), t.rings)), Some(("4 min", false)));
        stop(&tea);
        assert!(!now().iter().any(|t| t.on(&tea)));
    }
}
