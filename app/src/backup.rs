//! The user's setup, or one page of it, in a file for another PC or a friend.
use crate::words::t;
use crate::say;
use crate::{
    desk, extras, media, moves, picture, place, status, system,
    engine::{Device, Engine, Result},
    pages::{MOST, Pages},
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const VERSION: u64 = 1;
/// Pictures are small, so a real one is far below this.
const LARGEST: u64 = 32 << 20;
/// What goes along with the pages. Never Discord's keys, nor what is only true now, such as where the sound plays.
const KEPT: [&str; 9] =
    [desk::SIZES, moves::PROGRAMS, status::ON, "keep-taps-focus", media::HIDDEN, extras::DISCORD, extras::TEAMSPEAK, extras::LOCK, extras::MICROPHONE];
const PLACES: [&str; 2] = ["place-home", "place-away"];

/// A file that was read and checked, but changed nothing yet.
#[derive(Clone)]
pub struct Import {
    /// Everything, instead of one page.
    pub whole: bool,
    pub pages: Pages,
    settings: Vec<(String, String)>,
    /// By id, what the engine keeps for a device.
    devices: Map<String, Value>,
    pictures: BTreeMap<String, Vec<u8>>,
}

/// The file's text: the whole setup with its devices, or only these pages.
fn text(pages: &Pages, whole: Option<&[Device]>) -> String {
    let read = |name: String| Some((name.clone(), json!(system::base64(&std::fs::read(picture::path(&name)).ok()?))));
    let pictures: Map<_, _> = pages.pictures().into_iter().filter_map(read).collect();
    let mut all = json!({"second-screen": VERSION, "pages": pages.text(), "pictures": pictures});
    if let Some(devices) = whole {
        let settings: Map<_, _> = KEPT.iter().chain(&PLACES).map(|name| (name.to_string(), json!(system::setting(name)))).collect();
        let device = |d: &Device| (d.id.clone(), json!({"name": d.name, "strip": place::pack(&d.strip), "taps_off": d.taps_off}));
        all["settings"] = settings.into();
        all["devices"] = devices.iter().map(device).collect::<Map<_, _>>().into();
    }
    all.to_string()
}

/// Asks where, and saves there. Gives the file's path, or none when the user cancels.
pub fn save(pages: &Pages, whole: Option<&[Device]>, name: &str) -> Result<Option<String>> {
    let Some(path) = picture::save_as(name) else { return Ok(None) };
    std::fs::write(&path, text(pages, whole)).map_err(|e| say!("The file can't be saved: {}", e))?;
    Ok(Some(path))
}

/// Asks which file, and checks it.
pub fn open(devices: &[Device]) -> Result<Option<Import>> {
    let Some(path) = picture::choose(picture::Files::Setup) else { return Ok(None) };
    if std::fs::metadata(&path).map_err(|e| e.to_string())?.len() > LARGEST {
        return Err(t("That file is too large for a setup").into());
    }
    let text = std::fs::read_to_string(&path).map_err(|_| t("That file isn't from Second Screen"))?;
    read(&text, devices).map(Some)
}

fn read(text: &str, now: &[Device]) -> Result<Import> {
    let parse = |text: &str| serde_json::from_str::<Value>(text).map_err(|_| t("That file isn't from Second Screen"));
    let mut text = text.to_owned();
    let first = parse(&text)?;
    match first["second-screen"].as_u64() {
        Some(VERSION) => {}
        Some(newer) if newer > VERSION => return Err(t("That file needs a newer Second Screen. Update it first.").into()),
        _ => return Err(t("That file isn't from Second Screen").into()),
    }
    // The same device has another id on another PC.
    for (id, device) in first["devices"].as_object().into_iter().flatten() {
        let same = now.iter().find(|d| device["name"] == d.name.as_str());
        if let Some(same) = same.filter(|_| id.len() >= 16 && !now.iter().any(|d| d.id == *id)) {
            text = text.replace(id, &same.id);
        }
    }
    let all = parse(&text)?;
    let pages = Pages::parse(all["pages"].as_str().unwrap_or_default()).for_all();
    let setting = |name: &str| all["settings"][name].as_str().map(|value| (name.to_owned(), value.to_owned()));
    let place = |name: &str| {
        let mut kept: Value = serde_json::from_str(all["settings"][name].as_str()?).ok()?;
        if !now.iter().any(|d| kept["sound"] == d.id.as_str()) {
            *kept.get_mut("sound")? = json!("");
        }
        Some((name.to_owned(), kept.to_string()))
    };
    let whole = all["settings"].is_object();
    if !whole && pages.of("").is_empty() {
        return Err(t("There is no page in that file").into());
    }
    Ok(Import {
        whole,
        pages,
        settings: KEPT.iter().filter_map(|n| setting(n)).chain(PLACES.iter().filter_map(|n| place(n))).collect(),
        devices: all["devices"].as_object().cloned().unwrap_or_default(),
        pictures: all["pictures"].as_object().into_iter().flatten()
            .filter_map(|(name, bytes)| Some((name.clone(), system::from_base64(bytes.as_str()?)?)))
            .collect(),
    })
}

/// Puts it in place: a page after the others of this device, a whole setup instead of everything.
pub fn apply(import: &Import, device: &str) -> Result<()> {
    let mut mine = Pages::read();
    if !import.whole && mine.of(device).len() + import.pages.of("").len() > MOST {
        return Err(say!("There is no room: {} pages is the most. Remove one first.", MOST));
    }
    // Under new names, and only what Windows can read as a picture. The rest gets its usual icon.
    let pictures = import.pictures.iter().filter_map(|(name, bytes)| Some((name.clone(), picture::keep_bytes(bytes).ok()?)));
    let mut pages = import.pages.clone();
    pages.rename_pictures(&pictures.collect());
    if !import.whole {
        mine.edit(device).extend(pages.of("").to_vec());
        mine.save();
        return Ok(());
    }
    pages.save();
    for (name, value) in &import.settings {
        system::set_setting(name, value);
    }
    // Before the first setup there is no engine, and no device either.
    let Ok(engine) = Engine::new() else { return Ok(()) };
    for d in engine.devices().unwrap_or_default() {
        let Some(kept) = import.devices.get(&d.id) else { continue };
        if let Some(strip) = place::unpack(&kept["strip"]) {
            engine.save_strip(&d.id, &strip)?;
        }
        engine.save_taps(&d.id, kept["taps_off"] == true)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::{self, Icon};

    fn device(id: &str, name: &str) -> Device {
        let mut d = Device::default();
        (d.id, d.name) = (id.into(), name.into());
        d
    }

    #[test]
    fn a_setup_finds_its_devices_on_another_pc() {
        let (old, new) = ("11111111-aaaa-aaaa", "22222222-bbbb-bbbb");
        let mut pages = pages::examples(true);
        pages.own = true;
        pages.edit(old).truncate(1);
        let file = text(&pages, Some(&[device(old, "iPad")]));
        let import = read(&file, &[device(new, "iPad")]).unwrap();
        assert!(import.whole && import.pages.of(new).len() == 1 && import.pages.of("other").len() == 2);
        assert!(import.devices.contains_key(new));
        assert!(!file.contains("discord-"), "Discord's keys stay here");
        // The same PC again changes no id.
        assert_eq!(read(&file, &[device(old, "iPad"), device(new, "iPad")]).unwrap().pages, pages);
    }

    #[test]
    fn a_strange_file_is_refused() {
        for bad in ["", "{}", "[1]", r#"{"second-screen": 2}"#, r#"{"second-screen": 1, "pages": "{}"}"#] {
            assert!(read(bad, &[]).is_err(), "{bad}");
        }
        // A picture's name can't lead out of the app's folder.
        let file = r#"{"second-screen": 1, "pictures": {}, "pages": "{\"lists\": {\"\": [{\"name\": \"a\", \"buttons\": [
            {\"name\": \"b\", \"open\": \"x\", \"picture\": \"..\\\\..\\\\secret.png\"}]}]}}"}"#.replace('\n', "");
        let mut pages = read(&file, &[]).unwrap().pages;
        pages.rename_pictures(&BTreeMap::new());
        assert_eq!(pages.of("")[0].buttons[0].icon, Icon::Own);
    }
}
