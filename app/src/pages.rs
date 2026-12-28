//! The controls' own pages: buttons that open something or press keys, as the user set them up.
use crate::words::{said, t};
use crate::say;
use crate::{cursor, obs::{self, Obs}, picture, status, switches::{self, Switch}, system, timer};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Mutex, thread::sleep, time::Duration};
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
/// The most steps for one button.
pub const STEPS: usize = 10;
/// The most buttons on one page.
const BUTTONS: usize = 200;
/// The longest wait, in seconds.
pub const WAIT: u64 = 10;
/// A button's colors; the first is the usual one.
pub const COLORS: [(&str, u32); 8] = [
    (said("Gray"), 0x3A4152), (said("Red"), 0xC43547), (said("Orange"), 0xE07A2F), (said("Yellow"), 0xF0C040),
    (said("Green"), 0x2F9E62), (said("Teal"), 0x1F8F99), (said("Purple"), 0x7A54D6), (said("Pink"), 0xD85A9A),
];
/// Symbols that Windows 10 has too.
pub const SYMBOLS: [(char, &str); 40] = [
    ('\u{E80F}', said("Home")), ('\u{E7BE}', said("Study")), ('\u{E82D}', said("Book")), ('\u{E8A5}', said("Document")), ('\u{E8B7}', said("Folder")),
    ('\u{E787}', said("Calendar")), ('\u{E8EF}', said("Calculator")), ('\u{E943}', said("Code")), ('\u{E756}', said("Command line")), ('\u{E765}', said("Keyboard")),
    ('\u{E774}', said("Globe")), ('\u{E715}', said("Mail")), ('\u{E8BD}', said("Message")), ('\u{E716}', said("People")), ('\u{E717}', said("Phone")),
    ('\u{E720}', said("Microphone")), ('\u{E7F6}', said("Headphones")), ('\u{E767}', said("Volume")), ('\u{E74F}', said("Mute")), ('\u{E8D6}', said("Music")),
    ('\u{E768}', said("Play")), ('\u{E769}', said("Pause")), ('\u{E714}', said("Video")), ('\u{E722}', said("Camera")), ('\u{E7FC}', said("Game")),
    ('\u{E734}', said("Star")), ('\u{E945}', said("Lightning")), ('\u{EA80}', said("Light bulb")), ('\u{E706}', said("Sun")), ('\u{E708}', said("Moon")),
    ('\u{E790}', said("Palette")), ('\u{E719}', said("Shop")), ('\u{E721}', said("Search")), ('\u{E74E}', said("Save")), ('\u{E8C8}', said("Copy")),
    ('\u{E713}', said("Settings")), ('\u{E72E}', said("Lock")), ('\u{E7E8}', said("Power")), ('\u{E701}', said("Wi-Fi")), ('\u{E709}', said("Airplane")),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Does {
    /// A website, a file, or an app as Windows' list of apps names it.
    Open(String),
    /// Such as "Ctrl+Shift+M".
    Keys(String),
    /// Seconds, so that a program can open before the next step.
    Wait(u64),
    Switch(Switch),
    Obs(Obs),
    /// Minutes, counted down on the button.
    Timer(u64),
}

impl Does {
    /// In words, with everything it opens or presses.
    pub fn about(&self) -> String {
        match self {
            Self::Open(what) => say!("Open {}", what),
            Self::Keys(keys) => say!("Press {}", keys),
            Self::Wait(seconds) => say!("Wait {} s", seconds),
            Self::Timer(minutes) => say!("Timer {} min", minutes),
            Self::Obs(what) => what.about(),
            Self::Switch(switch) => switches::ALL.iter().find(|(s, ..)| s == switch).map_or("", |(.., name)| t(name)).into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Icon {
    /// What fits its first step.
    #[default]
    Own,
    Symbol(char),
    /// A file that `picture` keeps.
    Picture(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Button {
    pub name: String,
    /// Done one after another.
    pub steps: Vec<Does>,
    pub icon: Icon,
    /// One of `COLORS`.
    pub color: usize,
}

impl Button {
    pub fn new(name: &str, does: Does) -> Self {
        Self { name: name.into(), steps: vec![does], ..Self::default() }
    }

    /// The step that tells what the button is about.
    pub fn main(&self) -> Option<&Does> {
        self.steps.iter().find(|s| !matches!(s, Does::Wait(_)))
    }

    /// The switch, if it is only that.
    pub fn switch(&self) -> Option<Switch> {
        if let [Does::Switch(switch)] = self.steps[..] { Some(switch) } else { None }
    }

    fn uses(&self, switch: Switch) -> bool {
        self.steps.contains(&Does::Switch(switch))
    }

    /// It can disconnect the device it is on, or starts or ends a stream, so it wants a second tap.
    pub fn asks(&self) -> bool {
        self.uses(Switch::Hotspot) || self.uses(Switch::Place) || self.steps.contains(&Does::Obs(Obs::Stream))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub name: String,
    /// How many buttons fit across and down a full screen.
    pub grid: [usize; 2],
    /// It shows by itself while one of these is in front, named as `media::file` does.
    pub programs: Vec<String>,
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
    /// The PC's status comes after the last page. Saved on its own.
    pub status: bool,
    /// By device; the ones for all devices are under "".
    lists: BTreeMap<String, Vec<Page>>,
}

impl Pages {
    pub fn read() -> Self {
        Self { status: system::setting(status::ON) == "on", ..Self::parse(&system::setting(SETTING)) }
    }

    pub fn save(&self) {
        system::set_setting(SETTING, &self.text());
    }

    pub fn parse(text: &str) -> Self {
        let all: Value = serde_json::from_str(text).unwrap_or_default();
        let word = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        let step = |s: &Value| {
            if let Some(keys) = s["keys"].as_str() {
                Some(Does::Keys(keys.into()))
            } else if let Some(seconds) = s["wait"].as_u64() {
                Some(Does::Wait(seconds.clamp(1, WAIT)))
            } else if let Some(minutes) = s["timer"].as_u64() {
                Some(Does::Timer(minutes.clamp(1, timer::LONGEST)))
            } else if let Some(name) = s["switch"].as_str() {
                switches::ALL.iter().find(|(_, saved, _)| *saved == name).map(|(switch, ..)| Does::Switch(*switch))
            } else if let Some(name) = s["obs"].as_str() {
                obs::ALL.iter().find(|(_, saved, _)| *saved == name).map(|(what, ..)| Does::Obs(what.clone()))
            } else if let Some(name) = s["scene"].as_str() {
                Some(Does::Obs(Obs::Scene(name.into())))
            } else {
                s["open"].as_str().map(|what| Does::Open(what.into()))
            }
        };
        let button = |b: &Value| Button {
            name: word(&b["name"]),
            // Version 0.3 had one step, in the button itself.
            steps: b["steps"].as_array().map_or(std::slice::from_ref(b), |s| s).iter().filter_map(step).take(STEPS).collect(),
            icon: match (b["symbol"].as_str().and_then(|s| s.chars().next()), b["picture"].as_str()) {
                (Some(symbol), _) => Icon::Symbol(symbol),
                (None, Some(name)) => Icon::Picture(name.into()),
                _ => Icon::Own,
            },
            color: b["color"].as_u64().map_or(0, |c| c as usize).min(COLORS.len() - 1),
        };
        let side = |p: &Value, i: usize| p["grid"][i].as_u64().map_or(GRID[i], |n| (n as usize).clamp(1, LARGEST[i]));
        let page = |p: &Value| Page {
            name: word(&p["name"]),
            grid: [side(p, 0), side(p, 1)],
            programs: p["programs"].as_array().into_iter().flatten().map(word).collect(),
            buttons: p["buttons"].as_array().into_iter().flatten().take(BUTTONS).map(button).collect(),
        };
        let list = |l: &Value| l.as_array().into_iter().flatten().take(MOST).map(page).collect();
        Self {
            tabs: all["tabs"] != false || all["swipe"] == false,
            swipe: all["swipe"] != false,
            own: all["own"] == true,
            status: false,
            lists: all["lists"].as_object().into_iter().flatten().map(|(id, l)| (id.clone(), list(l))).collect(),
        }
    }

    pub fn text(&self) -> String {
        let step = |s: &Does| match s {
            Does::Open(what) => json!({"open": what}),
            Does::Keys(keys) => json!({"keys": keys}),
            Does::Wait(seconds) => json!({"wait": seconds}),
            Does::Obs(Obs::Scene(name)) => json!({"scene": name}),
            Does::Obs(what) => json!({"obs": obs::ALL.iter().find(|(o, ..)| o == what).map(|(_, name, _)| name)}),
            Does::Timer(minutes) => json!({"timer": minutes}),
            Does::Switch(switch) => json!({"switch": switches::ALL.iter().find(|(s, ..)| s == switch).map(|(_, name, _)| name)}),
        };
        let button = |b: &Button| {
            let mut all = json!({"name": b.name, "steps": b.steps.iter().map(step).collect::<Vec<_>>(), "color": b.color});
            match &b.icon {
                Icon::Own => {}
                Icon::Symbol(symbol) => all["symbol"] = json!(symbol),
                Icon::Picture(name) => all["picture"] = json!(name),
            }
            all
        };
        let page = |p: &Page| json!({"name": p.name, "grid": p.grid, "programs": p.programs, "buttons": p.buttons.iter().map(button).collect::<Vec<_>>()});
        let lists: BTreeMap<_, Vec<_>> = self.lists.iter().map(|(id, l)| (id, l.iter().map(page).collect())).collect();
        json!({"tabs": self.tabs, "swipe": self.swipe, "own": self.own, "lists": lists}).to_string()
    }

    pub fn of(&self, device: &str) -> &[Page] {
        let own = if self.own { self.lists.get(device) } else { None };
        own.or(self.lists.get("")).map_or(&[], |l| l)
    }

    /// The last page's number on a device; the music is 0.
    pub fn last(&self, device: &str) -> usize {
        self.of(device).len() + usize::from(self.status)
    }

    pub fn is_status(&self, page: usize, device: &str) -> bool {
        self.status && page == self.last(device)
    }

    /// Whether any page belongs to a program.
    pub fn follow(&self) -> bool {
        self.lists.values().flatten().any(|p| !p.programs.is_empty())
    }

    pub fn has(&self, program: &str) -> bool {
        self.lists.values().flatten().any(|p| p.programs.iter().any(|name| name == program))
    }

    fn buttons(&self) -> impl Iterator<Item = &Button> {
        self.lists.values().flatten().flat_map(|p| &p.buttons)
    }

    pub fn uses(&self, switch: Switch) -> bool {
        self.buttons().any(|b| b.uses(switch))
    }

    pub fn uses_obs(&self) -> bool {
        self.buttons().flat_map(|b| &b.steps).any(|s| matches!(s, Does::Obs(_)))
    }

    pub fn pictures(&self) -> Vec<String> {
        self.buttons().filter_map(|b| if let Icon::Picture(name) = &b.icon { Some(name.clone()) } else { None }).collect()
    }

    /// Gives the pictures their new names. A button whose picture has none loses it.
    pub fn rename_pictures(&mut self, new: &BTreeMap<String, String>) {
        for b in self.lists.values_mut().flatten().flat_map(|p| &mut p.buttons) {
            if let Icon::Picture(name) = &b.icon {
                b.icon = new.get(name).cloned().map_or(Icon::Own, Icon::Picture);
            }
        }
    }

    /// Only this page, for everyone.
    pub fn only(page: &Page) -> Self {
        Self { lists: [(String::new(), vec![page.clone()])].into(), ..Self::parse("") }
    }

    /// Devices without pages of their own get the first ones there are.
    pub fn for_all(mut self) -> Self {
        if let (false, Some(first)) = (self.lists.contains_key(""), self.lists.values().next().cloned()) {
            self.lists.insert(String::new(), first);
        }
        self
    }

    /// Every page, with whose it is.
    pub fn all(&self) -> impl Iterator<Item = (&str, &Page)> {
        self.lists.iter().flat_map(|(id, pages)| pages.iter().map(|p| (id.as_str(), p)))
    }

    /// Deletes the pictures that no button has any more.
    pub fn clean(&self) {
        // No pages at all may mean that Windows didn't give them.
        if !self.lists.is_empty() {
            picture::clean(&self.pictures());
        }
    }

    /// The pages to change; a device's own begin as a copy of everyone's.
    pub fn edit(&mut self, device: &str) -> &mut Vec<Page> {
        let now = self.of(device).to_vec();
        self.lists.entry(if self.own { device.to_owned() } else { String::new() }).or_insert(now)
    }
}

/// Does what a button on a device is for, without holding up the controls. Again only once it is done.
pub fn press(button: &Button, device: &str) {
    static BUSY: Mutex<Vec<Vec<Does>>> = Mutex::new(vec![]);
    let (steps, button, device) = (button.steps.clone(), button.clone(), device.to_owned());
    let mut busy = BUSY.lock().unwrap();
    if busy.contains(&steps) {
        return;
    }
    busy.push(steps.clone());
    std::thread::spawn(move || {
        for step in &steps {
            // One that fails doesn't stop the rest.
            match step {
                Does::Open(what) => _ = open(what),
                Does::Keys(keys) => press_keys(&codes(keys).unwrap_or_default()),
                Does::Wait(seconds) => sleep(Duration::from_secs(*seconds)),
                Does::Switch(switch) => _ = switches::flip(*switch, &device),
                Does::Obs(what) => _ = obs::press(what),
                Does::Timer(minutes) => timer::start(&button, *minutes),
            }
        }
        BUSY.lock().unwrap().retain(|s| *s != steps);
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
        let far = matches!(key.0, 0x21..=0x28 | 0x2C..=0x2E | 0x5B | 0x5D | 0x6F | 0xAD..=0xB3);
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
        // As on an American keyboard; others have their own letters there.
        ("Comma", 0xBC), ("Period", 0xBE), ("Minus", 0xBD), ("Equals", 0xBB), ("Semicolon", 0xBA), ("Slash", 0xBF),
        ("Backslash", 0xDC), ("Left bracket", 0xDB), ("Right bracket", 0xDD), ("Quote", 0xDE), ("Backtick", 0xC0),
        ("Beside left Shift", 0xE2), ("Num star", 0x6A), ("Num plus", 0x6B), ("Num minus", 0x6D), ("Num period", 0x6E),
        ("Num slash", 0x6F), ("Pause", 0x13), ("Menu", 0x5D), ("Stop", 0xB2),
    ];
    let letters = ('A'..='Z').chain('0'..='9').map(|c| (c.to_string(), c as u16));
    let numbered = (1..=24).map(|n| (format!("F{n}"), 0x6F + n));
    let pad = (0..10).map(|n| (format!("Num {}", n), 0x60 + n));
    letters.chain(numbered).chain(pad).chain(named.map(|(name, code)| (name.into(), code))).collect()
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
                all.push(Button::new(&name, Does::Open(format!(r"shell:AppsFolder\{id}"))));
            }
        }
    }
    all.sort_by_key(|b| b.name.to_lowercase());
    Ok(all)
}

/// A few pages to draw in tests.
#[cfg(test)]
pub fn examples(tabs: bool) -> Pages {
    let open = |name: &str, what: &str| Button::new(name, Does::Open(what.into()));
    let keys = |name: &str, keys: &str| Button::new(name, Does::Keys(keys.into()));
    let switch = |name: &str, switch| Button::new(name, Does::Switch(switch));
    let games = vec![
        open("Paint", r"C:\Windows\System32\mspaint.exe"),
        open("Files", r"C:\Windows\explorer.exe"),
        Button { color: 4, ..open("A website", "https://example.com") },
        Button { icon: Icon::Symbol('\u{E8C8}'), color: 3, ..keys("Copy", "Ctrl+C") },
        keys("A longer name than fits", "Ctrl+Shift+M"),
    ];
    let mut many = vec![switch("Sound here", Switch::Sound), switch("Away", Switch::Place), switch("Hotspot", Switch::Hotspot)];
    many.extend([switch("Microphone", Switch::Microphone), Button::new("Tea", Does::Timer(4))]);
    many.extend([Obs::Record, Obs::Scene("Game".into())].map(|o| Button::new(&o.about(), Does::Obs(o))));
    many.extend((7..40).map(|i| Button { color: i % 8, ..keys(&format!("Key {}", i), "F13") }));
    let page = |name: &str, grid, buttons| Page { name: name.into(), grid, buttons, programs: vec![] };
    Pages {
        tabs,
        swipe: true,
        own: false,
        status: false,
        lists: [(String::new(), vec![page("Games", [3, 2], games), page("Work", GRID, many)])].into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_come_back_as_saved() {
        let mut pages = examples(false);
        let page = &mut pages.edit("")[0];
        page.programs = vec!["game.exe".into()];
        page.buttons[0].steps.extend([Does::Timer(25), Does::Wait(2), Does::Keys("Ctrl+M".into()), Does::Switch(Switch::Sound)]);
        page.buttons[0].icon = Icon::Picture("a.png".into());
        assert_eq!(Pages::parse(&pages.text()), pages);
        let new = Pages::parse("");
        assert!(new.tabs && new.swipe && !new.own && new.of("any").is_empty());
        // What 0.3.0 saved.
        let old = Pages::parse(r#"{"lists": {"": [{"name": "a", "grid": [2, 2], "buttons": [
            {"name": "Copy", "keys": "Ctrl+C"}, {"name": "Site", "open": "https://example.com"}]}]}}"#);
        assert_eq!(old.of("")[0].buttons, [
            Button::new("Copy", Does::Keys("Ctrl+C".into())),
            Button::new("Site", Does::Open("https://example.com".into())),
        ]);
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
    fn every_key_has_its_own_name() {
        let keys = keys();
        for (i, (name, code)) in keys.iter().enumerate() {
            assert!(!name.contains('+') && !HELD.iter().any(|(held, _)| held == name));
            assert!(keys[..i].iter().all(|(n, c)| n != name && c != code), "{name}");
        }
    }

    #[test]
    fn only_what_can_disconnect_a_device_asks_first() {
        let button = |steps: &[Does]| Button { steps: steps.into(), ..Default::default() };
        let hotspot = Does::Switch(Switch::Hotspot);
        assert!(button(&[Does::Wait(1), hotspot.clone()]).asks() && button(&[hotspot.clone()]).switch().is_some());
        assert!(!button(&[Does::Switch(Switch::Sound)]).asks() && button(&[hotspot, Does::Wait(1)]).switch().is_none());
        assert!(button(&[Does::Wait(1)]).main().is_none());
    }

    #[test]
    fn this_pc_has_apps() {
        let apps = apps().unwrap();
        println!("{} apps, such as {:?}", apps.len(), apps.first());
        assert!(!apps.is_empty());
    }
}
