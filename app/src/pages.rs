//! The controls' own pages: buttons that open something or press keys, as the user set them up.
use crate::{cursor, system};
use serde_json::{Value, json};
use std::{collections::BTreeMap, thread::sleep, time::Duration};
use windows::{
    Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree},
        UI::{
            Input::KeyboardAndMouse::{
                INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
                KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSEINPUT, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
            },
            Shell::{
                BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SEE_MASK_NOASYNC,
                SHELLEXECUTEINFOW, SHGetKnownFolderItem, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
                ShellExecuteExW,
            },
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{HSTRING, PCWSTR, Result},
};

const SETTING: &str = "pages";
/// More than this many don't fit beside each other.
pub const MOST: usize = 6;
/// The largest grid, across and down.
pub const LARGEST: [usize; 2] = [8, 6];
pub const GRID: [usize; 2] = [4, 3];

#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    /// A website, a file, or an app as Windows' list of apps names it.
    Open(String),
    /// Such as "Ctrl+Shift+M".
    Keys(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Button {
    pub name: String,
    pub does: Does,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub name: String,
    /// How many buttons fit across and down a full screen.
    pub grid: [usize; 2],
    pub buttons: Vec<Button>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pages {
    /// A button for each page.
    pub tabs: bool,
    /// Swiping sideways changes the page.
    pub swipe: bool,
    /// Each device has its own pages.
    pub own: bool,
    /// By device; the ones for all devices are under "".
    lists: BTreeMap<String, Vec<Page>>,
}

impl Pages {
    pub fn read() -> Self {
        Self::parse(&system::setting(SETTING))
    }

    pub fn save(&self) {
        system::set_setting(SETTING, &self.text());
    }

    pub fn parse(text: &str) -> Self {
        let all: Value = serde_json::from_str(text).unwrap_or_default();
        let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let button = |b: &Value| Button {
            name: word(&b["name"]),
            does: if b["keys"].is_string() { Does::Keys(word(&b["keys"])) } else { Does::Open(word(&b["open"])) },
        };
        let side = |p: &Value, i: usize| p["grid"][i].as_u64().map_or(GRID[i], |n| (n as usize).clamp(1, LARGEST[i]));
        let page = |p: &Value| Page {
            name: word(&p["name"]),
            grid: [side(p, 0), side(p, 1)],
            buttons: p["buttons"].as_array().into_iter().flatten().map(button).collect(),
        };
        let list = |l: &Value| l.as_array().into_iter().flatten().take(MOST).map(page).collect();
        Self {
            tabs: all["tabs"] != false || all["swipe"] == false,
            swipe: all["swipe"] != false,
            own: all["own"] == true,
            lists: all["lists"].as_object().into_iter().flatten().map(|(id, l)| (id.clone(), list(l))).collect(),
        }
    }

    fn text(&self) -> String {
        let button = |b: &Button| match &b.does {
            Does::Open(what) => json!({"name": b.name, "open": what}),
            Does::Keys(keys) => json!({"name": b.name, "keys": keys}),
        };
        let page = |p: &Page| json!({"name": p.name, "grid": p.grid, "buttons": p.buttons.iter().map(button).collect::<Vec<_>>()});
        let lists: BTreeMap<_, Vec<_>> = self.lists.iter().map(|(id, l)| (id, l.iter().map(page).collect())).collect();
        json!({"tabs": self.tabs, "swipe": self.swipe, "own": self.own, "lists": lists}).to_string()
    }

    pub fn of(&self, device: &str) -> &[Page] {
        let own = if self.own { self.lists.get(device) } else { None };
        own.or(self.lists.get("")).map_or(&[], |l| l)
    }

    /// The pages to change; a device's own begin as a copy of everyone's.
    pub fn edit(&mut self, device: &str) -> &mut Vec<Page> {
        let now = self.of(device).to_vec();
        self.lists.entry(if self.own { device.to_owned() } else { String::new() }).or_insert(now)
    }
}

/// Does what a button is for, without holding up the controls.
pub fn press(button: &Button) {
    let does = button.does.clone();
    std::thread::spawn(move || match does {
        Does::Open(what) => _ = open(&what),
        Does::Keys(keys) => press_keys(&codes(&keys).unwrap_or_default()),
    });
}

fn open(what: &str) -> Result<()> {
    let what = HSTRING::from(what);
    // Windows lets only a program with the latest input bring a new window to the front.
    let still = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dwExtraInfo: cursor::NUDGE, ..Default::default() } },
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        SendInput(&[still], size_of::<INPUT>() as i32);
        ShellExecuteExW(&mut SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // This thread ends right after.
            fMask: SEE_MASK_NOASYNC,
            lpFile: PCWSTR(what.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        })
    }
}

/// Presses the keys in this order and releases them the other way round.
pub fn press_keys(keys: &[VIRTUAL_KEY]) {
    let event = |key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| {
        // Arrows and their neighbours, the Windows key and the music keys; without this they are the number pad's.
        let far = matches!(key.0, 0x21..=0x28 | 0x2C..=0x2E | 0x5B | 0xAD..=0xB3);
        let ki = KEYBDINPUT {
            wVk: key,
            wScan: unsafe { MapVirtualKeyW(key.0 as u32, MAPVK_VK_TO_VSC) } as u16,
            dwFlags: if far { flags | KEYEVENTF_EXTENDEDKEY } else { flags },
            ..Default::default()
        };
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
    };
    let down: Vec<_> = keys.iter().map(|key| event(*key, KEYBD_EVENT_FLAGS(0))).collect();
    let up: Vec<_> = keys.iter().rev().map(|key| event(*key, KEYEVENTF_KEYUP)).collect();
    unsafe {
        SendInput(&down, size_of::<INPUT>() as i32);
        // Long enough for programs that only look at the keyboard now and then.
        sleep(Duration::from_millis(50));
        SendInput(&up, size_of::<INPUT>() as i32);
    }
}

/// Held while the other key is pressed.
pub const HELD: [(&str, u16); 4] = [("Ctrl", 0x11), ("Shift", 0x10), ("Alt", 0x12), ("Win", 0x5B)];

/// Every key a shortcut can end with.
pub fn keys() -> Vec<(String, u16)> {
    let named = [
        ("Enter", 0x0D), ("Esc", 0x1B), ("Tab", 0x09), ("Space", 0x20), ("Backspace", 0x08), ("Delete", 0x2E),
        ("Insert", 0x2D), ("Home", 0x24), ("End", 0x23), ("Page Up", 0x21), ("Page Down", 0x22), ("Left", 0x25),
        ("Up", 0x26), ("Right", 0x27), ("Down", 0x28), ("Print Screen", 0x2C), ("Play/Pause", 0xB3),
        ("Next track", 0xB0), ("Previous track", 0xB1), ("Mute", 0xAD), ("Volume down", 0xAE), ("Volume up", 0xAF),
    ];
    let letters = ('A'..='Z').chain('0'..='9').map(|c| (c.to_string(), c as u16));
    let numbered = (1..=24).map(|n| (format!("F{n}"), 0x6F + n));
    letters.chain(numbered).chain(named.map(|(name, code)| (name.into(), code))).collect()
}

fn codes(text: &str) -> Option<Vec<VIRTUAL_KEY>> {
    let keys = keys();
    let one = |name: &str| {
        let held = HELD.iter().find(|(n, _)| *n == name).map(|(_, code)| *code);
        held.or_else(|| keys.iter().find(|(n, _)| n == name).map(|(_, code)| *code)).map(VIRTUAL_KEY)
    };
    text.split('+').map(one).collect()
}

/// Every app in the Start menu, by name.
pub fn apps() -> Result<Vec<Button>> {
    let mut all = vec![];
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            let _ = list.Next(&mut next, None);
            let [Some(item)] = next else { break };
            let text = |kind: SIGDN| {
                let text = item.GetDisplayName(kind)?;
                let copy = text.to_string().unwrap_or_default();
                CoTaskMemFree(Some(text.0.cast()));
                Result::Ok(copy)
            };
            if let (Ok(name), Ok(id)) = (text(SIGDN_NORMALDISPLAY), text(SIGDN_PARENTRELATIVEPARSING)) {
                all.push(Button { name, does: Does::Open(format!(r"shell:AppsFolder\{id}")) });
            }
        }
    }
    all.sort_by_key(|b| b.name.to_lowercase());
    Ok(all)
}

/// A few pages to draw in tests.
#[cfg(test)]
pub fn examples(tabs: bool) -> Pages {
    let open = |name: &str, what: &str| Button { name: name.into(), does: Does::Open(what.into()) };
    let keys = |name: &str, keys: &str| Button { name: name.into(), does: Does::Keys(keys.into()) };
    let games = vec![
        open("Paint", r"C:\Windows\System32\mspaint.exe"),
        open("Files", r"C:\Windows\explorer.exe"),
        open("A website", "https://example.com"),
        keys("Copy", "Ctrl+C"),
        keys("A longer name than fits", "Ctrl+Shift+M"),
    ];
    let many = (0..40).map(|i| keys(&format!("Key {i}"), "F13")).collect();
    let page = |name: &str, grid, buttons| Page { name: name.into(), grid, buttons };
    Pages {
        tabs,
        swipe: true,
        own: false,
        lists: [(String::new(), vec![page("Games", [3, 2], games), page("Work", GRID, many)])].into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_come_back_as_saved() {
        let pages = examples(false);
        assert_eq!(Pages::parse(&pages.text()), pages);
        let new = Pages::parse("");
        assert!(new.tabs && new.swipe && !new.own && new.of("any").is_empty());
        // Pages from before the grid, and sizes that make no sense.
        let old = Pages::parse(r#"{"lists": {"": [{"name": "a"}, {"name": "b", "grid": [0, 99]}]}}"#);
        assert_eq!((old.of("")[0].grid, old.of("")[1].grid), (GRID, [1, 6]));
        // There is always a way to change the page.
        assert!(Pages::parse(r#"{"tabs": false, "swipe": false}"#).tabs);
    }

    #[test]
    fn a_device_gets_its_own_pages_only_when_wanted() {
        let mut pages = examples(true);
        pages.edit("tablet")[0].name = "All".into();
        assert_eq!(pages.of("phone")[0].name, "All");
        pages.own = true;
        assert_eq!(pages.edit("tablet").len(), 2);
        pages.edit("tablet").clear();
        assert!(pages.of("tablet").is_empty() && pages.of("phone").len() == 2);
        pages.own = false;
        assert_eq!(pages.of("tablet").len(), 2);
    }

    #[test]
    fn shortcuts_become_keys() {
        let codes = |text| codes(text).map(|c| c.into_iter().map(|k| k.0).collect::<Vec<_>>());
        assert_eq!(codes("Ctrl+Shift+M"), Some(vec![0x11, 0x10, 0x4D]));
        assert_eq!(codes("F24"), Some(vec![0x87]));
        assert_eq!(codes("Ctrl+Nothing"), None);
    }

    #[test]
    fn this_pc_has_apps() {
        let apps = apps().unwrap();
        println!("{} apps, such as {:?}", apps.len(), apps.first());
        assert!(!apps.is_empty());
    }
}
