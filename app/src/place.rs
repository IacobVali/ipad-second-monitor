//! Home and Away: each remembers the hotspot, where the sound plays and how the controls look.
use crate::words::{said, t};
use crate::{engine::{Device, EDGES, Engine, Result, Strip}, soundtest, system};
use serde_json::{Value, json};

pub const NAMES: [&str; 2] = [said("Home"), said("Away")];
const KEPT: [&str; 2] = ["place-home", "place-away"];

pub fn now() -> usize {
    (system::setting("place") == "away") as usize
}

fn keep(devices: &[Device]) -> String {
    let strip = |d: &Device| (d.id.clone(), pack(&d.strip));
    let strips: serde_json::Map<_, _> = devices.iter().map(strip).collect();
    json!({"hotspot": system::setting("hotspot"), "sound": system::setting("sound"), "strips": strips}).to_string()
}

pub fn pack(strip: &Strip) -> Value {
    json!([strip.percent, strip.edge, strip.hide])
}

pub fn unpack(kept: &Value) -> Option<Strip> {
    let [percent, edge, hide] = kept.as_array()?.as_slice() else { return None };
    Some(Strip {
        // The sizes that the app lets the user choose.
        percent: percent.as_u64()?.clamp(6, 35) as u32,
        edge: EDGES.into_iter().find(|e| edge == e)?,
        hide: hide.as_bool()?,
    })
}

/// The controls a device had there, if they were different.
fn change(kept: &Value, d: &Device) -> Option<Strip> {
    let strip = unpack(&kept["strips"][&d.id])?;
    (strip != d.strip).then_some(strip)
}

/// Goes to a place and brings back what it had; the first time, everything stays as it is.
pub fn go(to: usize) -> Result<()> {
    let from = now();
    if to == from {
        return Ok(());
    }
    // The test has the sound for a moment, which must not be remembered.
    if soundtest::busy() {
        return Err(t("A sound test is running").into());
    }
    let engine = Engine::new()?;
    let devices = engine.devices()?;
    system::set_setting(KEPT[from], &keep(&devices));
    if let Ok(kept) = serde_json::from_str::<Value>(&system::setting(KEPT[to])) {
        for d in &devices {
            if let Some(strip) = change(&kept, d) {
                engine.save_strip(&d.id, &strip)?;
            }
        }
        for name in ["hotspot", "sound"] {
            system::set_setting(name, kept[name].as_str().unwrap_or_default());
        }
    }
    // Last: whoever sees the new place also sees its settings.
    system::set_setting("place", if to == 1 { "away" } else { "" });
    engine.route_sound(&devices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_brings_back_only_what_differs() {
        let mut d = Device::default();
        d.id = "1".into();
        let kept: Value = serde_json::from_str(&keep(&[d.clone()])).unwrap();
        assert!(change(&kept, &d).is_none());
        d.strip = Strip { percent: 20, edge: "left", hide: true };
        assert!(change(&kept, &d).is_some_and(|s| s == Strip::default()));
        // A device added since then keeps its own.
        d.id = "2".into();
        assert!(change(&kept, &d).is_none());
    }
}
