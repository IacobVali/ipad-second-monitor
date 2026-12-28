//! What a button on a device can change in this app itself.
use crate::words::{self, said, t};
use crate::{audio, display, engine::{Engine, LAPTOP, Result}, hotspot, mic, moves, obs, pages::{Button, Does}, place, status, soundtest, system, timer};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Switch {
    /// The PC's sound on the tapped device, or back on the PC.
    Sound,
    /// On is Away, off is Home.
    Place,
    Hotspot,
    /// On is muted, for every program.
    Microphone,
    /// The window in front goes to the tapped device, or back.
    Window,
    /// The laptop's own screen.
    Laptop,
    /// The next speaker or headphones.
    Speaker,
}

/// Each with the word it is saved as and its name.
pub const ALL: [(Switch, &str, &str); 7] = [
    (Switch::Sound, "sound", said("Sound here")), (Switch::Place, "place", said("Away")), (Switch::Hotspot, "hotspot", said("Hotspot")),
    (Switch::Microphone, "microphone", said("Microphone")),
    (Switch::Window, "window", said("Window here")), (Switch::Laptop, "laptop", said("Laptop screen")),
    (Switch::Speaker, "speaker", said("Next speaker")),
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
    /// Whether the laptop's own screen is on, and whether the PC has another one on.
    pub laptop: Option<(bool, bool)>,
    /// The name of the PC's speaker.
    pub speaker: String,
    pub timers: Vec<timer::Shown>,
    /// The controls are drawn again in another one.
    pub language: usize,
    /// While it runs and a button is about it.
    pub obs: Option<obs::State>,
    /// While a device shows the PC's status.
    pub load: status::Load,
}

impl Now {
    /// `uses`: whether a button shows this switch.
    pub fn read(uses: impl Fn(Switch) -> bool) -> Self {
        let speaker = || {
            let (all, now) = audio::speakers().ok()?;
            // "Headphones (a long name of the chip)"
            all.iter().find(|o| o.id == now).map(|o| o.name.split(" (").next().unwrap_or_default().to_owned())
        };
        Self {
            sound: system::setting("sound"),
            away: place::now() == 1,
            hotspot: (system::setting("hotspot") == "on", hotspot::shared()),
            mic: if uses(Switch::Microphone) { mic::muted() } else { None },
            laptop: if uses(Switch::Laptop) { display::laptop() } else { None },
            speaker: uses(Switch::Speaker).then(speaker).flatten().unwrap_or_default(),
            timers: timer::now(),
            language: words::refresh(),
            ..Self::default()
        }
    }

    /// The same for a button; one with several steps is only pressed.
    pub fn shows(&self, button: &Button, device: &str, display: bool) -> (bool, Option<&'static str>) {
        match &button.steps[..] {
            [Does::Switch(switch)] => self.of(*switch, device, display),
            [Does::Obs(what)] => what.of(self.obs.as_ref()),
            _ => (false, None),
        }
    }

    /// Whether it is on for this device, and why it can't be used or isn't there yet.
    pub fn of(&self, switch: Switch, device: &str, display: bool) -> (bool, Option<&'static str>) {
        match switch {
            // The full-screen controls leave the sound on the PC.
            Switch::Sound | Switch::Window if !display => (false, Some(said("No display"))),
            Switch::Sound => (self.sound == device, None),
            Switch::Place => (self.away, None),
            Switch::Hotspot if self.hotspot == (true, false) => (true, Some(said("Not on yet"))),
            Switch::Hotspot => (self.hotspot.0, None),
            Switch::Window => (false, None),
            Switch::Laptop => match self.laptop {
                Some((true, false)) => (true, Some(said("Only screen"))),
                Some((on, _)) => (on, None),
                None => (false, Some(said("Not there"))),
            },
            Switch::Speaker => (false, if self.speaker.is_empty() { Some(said("No speaker")) } else { None }),
            Switch::Microphone => (self.mic == Some(true), if self.mic.is_none() { Some(said("No mic")) } else { None }),
        }
    }
}

pub fn flip(switch: Switch, device: &str) -> Result<()> {
    match switch {
        Switch::Sound => {
            // The test has the sound for a moment and gives it back itself.
            if soundtest::busy() {
                return Err(t("A sound test is running").into());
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
        Switch::Window => moves::send(device),
        Switch::Laptop => if display::flip_laptop() { Ok(()) } else { Err(t("Windows didn't change the screen").into()) },
        Switch::Speaker => audio::next_speaker().map_err(|e| e.message()),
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
        // The laptop's screen can't go off while it is the only one.
        let laptop = |laptop| Now { laptop, ..now.clone() }.of(Switch::Laptop, "tablet", true);
        assert_eq!([laptop(Some((true, true))), laptop(Some((false, true)))], [(true, None), (false, None)]);
        assert!(laptop(Some((true, false))).1.is_some() && laptop(None).1.is_some());
        assert_eq!(Now { hotspot: (true, true), ..now }.of(Switch::Hotspot, "tablet", true), (true, None));
    }
}
