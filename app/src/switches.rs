//! What a button on a device can change in this app itself.
use crate::{engine::{Engine, LAPTOP, Result}, hotspot, mic, place, soundtest, system, timer};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Switch {
    /// The PC's sound on the tapped device, or back on the PC.
    Sound,
    /// On is Away, off is Home.
    Place,
    Hotspot,
    /// On is muted, for every program.
    Microphone,
}

/// Each with the word it is saved as and its name.
pub const ALL: [(Switch, &str, &str); 4] = [
    (Switch::Sound, "sound", "Sound here"), (Switch::Place, "place", "Away"), (Switch::Hotspot, "hotspot", "Hotspot"),
    (Switch::Microphone, "microphone", "Microphone"),
];

/// How everything is set now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub sound: String,
    pub away: bool,
    /// The hotspot is switched on, and Windows really started it.
    pub hotspot: (bool, bool),
    /// Whether the microphones are muted, if there are any and a button shows it.
    pub mic: Option<bool>,
    pub timers: Vec<timer::Shown>,
}

impl Now {
    pub fn read(mic: bool) -> Self {
        Self {
            sound: system::setting("sound"),
            away: place::now() == 1,
            hotspot: (system::setting("hotspot") == "on", hotspot::shared()),
            mic: if mic { mic::muted() } else { None },
            timers: timer::now(),
        }
    }

    /// Whether it is on for this device, and why it can't be used or isn't there yet.
    pub fn of(&self, switch: Switch, device: &str, display: bool) -> (bool, Option<&'static str>) {
        match switch {
            // The full-screen controls leave the sound on the PC.
            Switch::Sound if !display => (false, Some("No display")),
            Switch::Sound => (self.sound == device, None),
            Switch::Place => (self.away, None),
            Switch::Hotspot if self.hotspot == (true, false) => (true, Some("Not on yet")),
            Switch::Hotspot => (self.hotspot.0, None),
            Switch::Microphone => (self.mic == Some(true), if self.mic.is_none() { Some("No mic") } else { None }),
        }
    }
}

pub fn flip(switch: Switch, device: &str) -> Result<()> {
    match switch {
        Switch::Sound => {
            // The test has the sound for a moment and gives it back itself.
            if soundtest::busy() {
                return Err("A sound test is running".into());
            }
            let there = system::setting("sound") == device;
            system::set_setting("sound", if there { LAPTOP } else { device });
            let engine = Engine::new()?;
            engine.route_sound(&engine.devices()?)
        }
        Switch::Place => place::go(1 - place::now()),
        Switch::Hotspot => {
            let on = system::setting("hotspot") == "on";
            system::set_setting("hotspot", if on { "" } else { "on" });
            Ok(())
        }
        Switch::Microphone => mic::mute(mic::muted() == Some(false)).map_err(|e| e.message()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_tells_whether_it_is_on() {
        let now = Now { sound: "tablet".into(), away: false, hotspot: (true, false), ..Default::default() };
        assert_eq!(now.of(Switch::Sound, "tablet", true), (true, None));
        assert_eq!(now.of(Switch::Sound, "phone", true), (false, None));
        assert!(now.of(Switch::Sound, "tablet", false).1.is_some());
        assert_eq!(now.of(Switch::Place, "tablet", true), (false, None));
        assert!(now.of(Switch::Hotspot, "tablet", true).1.is_some());
        assert_eq!(Now { hotspot: (true, true), ..now }.of(Switch::Hotspot, "tablet", true), (true, None));
    }
}
