//! Muting the PC's microphones for every program at once.
use crate::audio::{self, Output};
use std::sync::Mutex;
use windows::{
    Win32::{Media::Audio::{Endpoints::IAudioEndpointVolume, eCapture}, System::Com::CLSCTX_ALL},
    core::{HSTRING, Result},
};

/// The microphones this app muted. Empty once they are on again.
static OURS: Mutex<Vec<String>> = Mutex::new(vec![]);

/// The real ones: the tablet's sound goes through the cable, which Windows also counts as a microphone.
fn all() -> Result<Vec<(String, bool)>> {
    let real = audio::devices(eCapture)?.into_iter().filter(|d| !d.is_virtual());
    real.map(|Output { id, .. }| Ok((id.clone(), unsafe { volume(&id)?.GetMute()? }.as_bool()))).collect()
}

fn volume(id: &str) -> Result<IAudioEndpointVolume> {
    unsafe { audio::enumerator()?.GetDevice(&HSTRING::from(id))?.Activate(CLSCTX_ALL, None) }
}

fn set(id: &str, muted: bool) -> Result<()> {
    unsafe { volume(id)?.SetMute(muted, std::ptr::null()) }
}

/// Whether all are muted; none without a microphone.
pub fn muted() -> Option<bool> {
    let all = all().ok()?;
    if all.is_empty() { None } else { Some(all.iter().all(|(_, muted)| *muted)) }
}

pub fn mute(on: bool) -> Result<()> {
    let mut ours = OURS.lock().unwrap();
    let all = all()?;
    // One that fails doesn't keep the others on.
    let results: Vec<_> = all.iter().map(|(id, _)| set(id, on)).collect();
    *ours = if on { all.into_iter().map(|(id, _)| id).collect() } else { vec![] };
    results.into_iter().collect()
}

/// Also mutes a microphone plugged in later. Call every few seconds.
pub fn keep() {
    let mut ours = OURS.lock().unwrap();
    if ours.is_empty() {
        return;
    }
    let Ok(all) = all() else { return };
    let new = added(&mut ours, &all);
    for id in new {
        let _ = set(&id, true);
    }
}

/// The ones to mute now. None when somebody switched one of ours on again.
fn added(ours: &mut Vec<String>, all: &[(String, bool)]) -> Vec<String> {
    if all.iter().any(|(id, muted)| !muted && ours.contains(id)) {
        ours.clear();
        return vec![];
    }
    let new: Vec<_> = all.iter().map(|(id, _)| id.clone()).filter(|id| !ours.contains(id)).collect();
    ours.extend(new.clone());
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_microphone_is_muted_until_the_user_wants_them_on() {
        let mic = |id: &str, muted| (id.to_owned(), muted);
        let mut ours = vec!["a".to_owned()];
        assert_eq!(added(&mut ours, &[mic("a", true), mic("b", false)]), ["b"]);
        assert!(added(&mut ours, &[mic("a", true), mic("b", true)]).is_empty());
        // Switched on in Windows: nothing is muted against that.
        assert!(added(&mut ours, &[mic("a", false), mic("b", true), mic("c", false)]).is_empty());
        assert!(ours.is_empty());
    }

    #[test]
    fn the_cable_is_no_microphone() {
        let named = |name: &str| Output { id: String::new(), name: name.into() }.is_virtual();
        assert!(named("CABLE Output (VB-Audio Virtual Cable)") && !named("Microphone (Realtek(R) Audio)"));
    }
}
