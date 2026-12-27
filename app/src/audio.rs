//! Windows playback devices, and which one is the default.
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::PROPERTYKEY,
        Media::Audio::*,
        System::Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, STGM_READ,
        },
    },
    core::{GUID, HRESULT, HSTRING, IUnknown, PCWSTR, Result, interface},
};

#[derive(Clone, Debug, PartialEq)]
pub struct Output {
    pub id: String,
    pub name: String,
}

impl Output {
    /// A speaker nobody hears, or a microphone nobody speaks into.
    pub fn is_virtual(&self) -> bool {
        self.name.contains("VB-Audio") || self.name.contains("Steam Streaming")
    }
}

// Windows has no documented call to change the default device; every volume tool uses this one.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn get_mix_format(&self) -> HRESULT;
    fn get_device_format(&self) -> HRESULT;
    fn reset_device_format(&self) -> HRESULT;
    fn set_device_format(&self) -> HRESULT;
    fn get_processing_period(&self) -> HRESULT;
    fn set_processing_period(&self) -> HRESULT;
    fn get_share_mode(&self) -> HRESULT;
    fn set_share_mode(&self) -> HRESULT;
    fn get_property_value(&self) -> HRESULT;
    fn set_property_value(&self) -> HRESULT;
    fn set_default_endpoint(&self, id: PCWSTR, role: ERole) -> HRESULT;
}
const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

pub fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }
}

pub fn outputs() -> Result<Vec<Output>> {
    devices(eRender)
}

/// The speakers, or the microphones.
pub fn devices(kind: EDataFlow) -> Result<Vec<Output>> {
    unsafe {
        let list = enumerator()?.EnumAudioEndpoints(kind, DEVICE_STATE_ACTIVE)?;
        (0..list.GetCount()?)
            .map(|i| {
                let device = list.Item(i)?;
                let name = device.OpenPropertyStore(STGM_READ)?
                    .GetValue((&PKEY_Device_FriendlyName as *const _) as *const PROPERTYKEY)?
                    .to_string();
                Ok(Output { id: device.GetId()?.to_string()?, name })
            })
            .collect()
    }
}

pub fn default_output() -> Result<String> {
    unsafe {
        let device = enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole)?;
        Ok(device.GetId()?.to_string()?)
    }
}

pub fn set_default_output(id: &str) -> Result<()> {
    enumerator()?;
    unsafe {
        let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
        for role in [eConsole, eMultimedia, eCommunications] {
            policy.set_default_endpoint(PCWSTR(HSTRING::from(id).as_ptr()), role).ok()?;
        }
    }
    Ok(())
}

/// VB-CABLE's speaker, which the engine listens to.
pub fn cable() -> Option<Output> {
    outputs().ok()?.into_iter().find(|o| o.name.starts_with("CABLE Input"))
}

/// The speakers that the button for them leaves out, with | between them.
pub const SKIPPED: &str = "speakers-skipped";

/// The PC's real speakers and headphones, and the one it uses while the sound is not on a device.
pub fn speakers() -> Result<(Vec<Output>, String)> {
    let (all, current) = (outputs()?, default_output()?);
    let now = all.iter().find(|o| o.id == current);
    let now = speaker(&all, now).map(|o| o.id.clone()).unwrap_or_default();
    Ok((all.into_iter().filter(|o| !o.is_virtual()).collect(), now))
}

/// Goes to the next speaker. While the sound is on a device, it is the one for afterwards.
pub fn next_speaker() -> Result<()> {
    let (all, now) = speakers()?;
    let skipped = crate::system::setting(SKIPPED);
    let Some(next) = next(&all, &now, |id| skipped.split('|').any(|s| s == id)) else { return Ok(()) };
    crate::system::set_setting("speaker", &next.id);
    let real = default_output()?;
    if all.iter().any(|o| o.id == real) { set_default_output(&next.id) } else { Ok(()) }
}

fn next<'a>(all: &'a [Output], now: &str, skipped: impl Fn(&str) -> bool) -> Option<&'a Output> {
    let at = all.iter().position(|o| o.id == now).map_or(0, |i| i + 1);
    (0..all.len()).map(|i| &all[(at + i) % all.len()]).find(|o| o.id != now && !skipped(&o.id))
}

/// Sends the PC's sound into the cable, or back to the speaker used before.
pub fn use_cable(on: bool) -> Result<()> {
    let (outputs, current) = (outputs()?, default_output()?);
    let now = outputs.iter().find(|o| o.id == current);
    if let Some(real) = now.filter(|o| !o.is_virtual()) {
        if crate::system::setting("speaker") != real.id {
            crate::system::set_setting("speaker", &real.id);
        }
    }
    let target = if on { outputs.iter().find(|o| o.name.starts_with("CABLE Input")) } else { speaker(&outputs, now) };
    match target {
        Some(target) if target.id != current => set_default_output(&target.id),
        _ => Ok(()),
    }
}

/// The real speaker to use: the current one, else the last one used, else any.
fn speaker<'a>(outputs: &'a [Output], now: Option<&'a Output>) -> Option<&'a Output> {
    let last = crate::system::setting("speaker");
    let real = || outputs.iter().filter(|o| !o.is_virtual());
    now.filter(|o| !o.is_virtual())
        .or_else(|| real().find(|o| o.id == last))
        .or_else(|| real().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_goes_round_the_ticked_speakers() {
        let all = ["a", "b", "c"].map(|id| Output { id: id.into(), name: id.into() });
        let to = |now, skipped: &str| next(&all, now, |id| skipped.contains(id)).map(|o| o.id.as_str());
        assert_eq!([to("a", ""), to("c", ""), to("a", "b"), to("gone", "")], [Some("b"), Some("a"), Some("c"), Some("a")]);
        assert_eq!([to("a", "bc"), to("a", "abc")], [None, None]);
    }

    #[test]
    fn sound_never_returns_to_a_silent_speaker() {
        let out = |id: &str, name: &str| Output { id: id.into(), name: name.into() };
        let all = [out("c", "CABLE Input (VB-Audio Virtual Cable)"), out("s", "Speakers (Realtek)")];
        assert_eq!(speaker(&all, Some(&all[0])).unwrap().id, "s");
        assert_eq!(speaker(&all, Some(&all[1])).unwrap().id, "s");
        assert!(speaker(&all[..1], Some(&all[0])).is_none());
    }
}
