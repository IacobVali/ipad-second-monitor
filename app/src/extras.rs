//! Extra buttons in the controls: mute and deafen for voice chat, and locking the PC.
use crate::{discord, media, system};
use std::{
    io::{BufRead, BufReader, Error, ErrorKind, Result, Write},
    net::{SocketAddr, TcpStream},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::CloseHandle,
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
        },
        Shutdown::LockWorkStation,
    },
    UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW,
        SendInput, VIRTUAL_KEY, VK_F23, VK_F24,
    },
};

/// The saved switches; all are off until the user turns them on.
pub const DISCORD: &str = "button-discord";
pub const TEAMSPEAK: &str = "button-teamspeak";
pub const LOCK: &str = "button-lock";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    DiscordMic,
    DiscordSound,
    SpeakMic,
    SpeakSound,
    Lock,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Extra {
    pub kind: Kind,
    /// Whose icon it carries.
    pub program: String,
    /// Whether it is muted now. Discord tells only when connected; TeamSpeak only while on a server.
    pub muted: Option<bool>,
}

#[derive(Default)]
pub struct Extras {
    pub shown: Vec<Extra>,
    speak: Option<Speak>,
    /// When TeamSpeak last didn't answer.
    failed: Option<Instant>,
}

impl Extras {
    /// Which buttons to show now. Call about once a second.
    pub fn look(&mut self) {
        let on = |name| system::setting(name) == "on";
        self.shown.clear();
        let mut pair = |program: Option<String>, kinds: [Kind; 2], muted: [Option<bool>; 2]| {
            let Some(program) = program else { return };
            for (kind, muted) in kinds.into_iter().zip(muted) {
                self.shown.push(Extra { kind, program: program.clone(), muted });
            }
        };
        if on(DISCORD) {
            let program = running(&["discord.exe", "discordptb.exe", "discordcanary.exe"]);
            let muted = if program.is_some() { discord::muted() } else { None };
            pair(program, [Kind::DiscordMic, Kind::DiscordSound], muted.map_or([None; 2], |m| m.map(Some)));
        }
        let speak = if on(TEAMSPEAK) { running(&["ts3client_win64.exe", "ts3client_win32.exe"]) } else { None };
        let muted = if speak.is_some() { Self::ask(&mut self.speak, &mut self.failed) } else { None };
        if speak.is_none() {
            (self.speak, self.failed) = (None, None);
        }
        pair(speak, [Kind::SpeakMic, Kind::SpeakSound], muted.map_or([None; 2], |m| m.map(Some)));
        if on(LOCK) {
            self.shown.push(Extra { kind: Kind::Lock, program: String::new(), muted: None });
        }
    }

    /// TeamSpeak's microphone and sound: whether each is muted.
    fn ask(speak: &mut Option<Speak>, failed: &mut Option<Instant>) -> Option<[bool; 2]> {
        if speak.is_none() {
            if failed.is_some_and(|at| at.elapsed() < Duration::from_secs(5)) {
                return None;
            }
            *speak = Speak::open(([127, 0, 0, 1], 25639).into(), &key()).ok();
        }
        let answer = speak.as_mut().map(Speak::muted);
        if !matches!(answer, Some(Ok(_))) {
            (*speak, *failed) = (None, Some(Instant::now()));
        }
        answer?.ok()?
    }

    pub fn press(&mut self, i: usize) {
        let Some(extra) = self.shown.get_mut(i) else { return };
        match extra.kind {
            Kind::DiscordMic => tap_key(VK_F23),
            Kind::DiscordSound => tap_key(VK_F24),
            Kind::SpeakMic | Kind::SpeakSound => {
                let (Some(speak), Some(muted)) = (&mut self.speak, extra.muted) else { return };
                if speak.mute(extra.kind == Kind::SpeakMic, !muted).is_ok() {
                    extra.muted = Some(!muted);
                }
            }
            Kind::Lock => {
                let _ = unsafe { LockWorkStation() };
            }
        }
    }
}

/// The path of the first running program with one of these names.
fn running(names: &[&str]) -> Option<String> {
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let (mut more, mut found) = (Process32FirstW(list, &mut entry), None);
        while more.is_ok() && found.is_none() {
            let end = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]).to_lowercase();
            if names.contains(&name.as_str()) {
                found = media::program(entry.th32ProcessID);
            }
            more = Process32NextW(list, &mut entry);
        }
        let _ = CloseHandle(list);
        found
    }
}

/// Discord lets only programs it approved mute it, so it gets a key that the user gave it: one
/// that keyboards don't have.
fn tap_key(key: VIRTUAL_KEY) {
    let event = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                wScan: unsafe { MapVirtualKeyW(key.0 as u32, MAPVK_VK_TO_VSC) } as u16,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    unsafe {
        SendInput(&[event(KEYBD_EVENT_FLAGS(0))], size_of::<INPUT>() as i32);
        // Long enough for programs that only look at the keyboard now and then.
        std::thread::sleep(Duration::from_millis(50));
        SendInput(&[event(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32);
    }
}

/// The password TeamSpeak made for programs on this PC.
fn key() -> String {
    let file = std::env::var("APPDATA").unwrap_or_default() + r"\TS3Client\clientquery.ini";
    let text = std::fs::read_to_string(file).unwrap_or_default();
    text.lines().find_map(|l| l.trim().strip_prefix("api_key=")).unwrap_or_default().to_owned()
}

/// TeamSpeak 3's own "ClientQuery" plugin, which is on unless the user turned it off.
/// shortcut: speaks to the server tab TeamSpeak picks, send `use` first if several tabs matter.
struct Speak(BufReader<TcpStream>);

impl Speak {
    fn open(address: SocketAddr, key: &str) -> Result<Self> {
        let stream = TcpStream::connect_timeout(&address, Duration::from_millis(100))?;
        stream.set_read_timeout(Some(Duration::from_millis(300)))?;
        let mut speak = Self(BufReader::new(stream));
        speak.ask(&format!("auth apikey={key}"))?.ok_or(ErrorKind::PermissionDenied)?;
        Ok(speak)
    }

    /// The answer, or None when TeamSpeak refuses.
    fn ask(&mut self, command: &str) -> Result<Option<String>> {
        self.0.get_mut().write_all(format!("{command}\n").as_bytes())?;
        let mut answer = String::new();
        loop {
            let mut line = String::new();
            if self.0.read_line(&mut line)? == 0 {
                return Err(Error::from(ErrorKind::UnexpectedEof));
            }
            match line.trim().strip_prefix("error id=") {
                Some(code) => return Ok(code.starts_with("0 ").then_some(answer)),
                None => answer += line.trim(),
            }
        }
    }

    /// The microphone and the sound; None while on no server.
    fn muted(&mut self) -> Result<Option<[bool; 2]>> {
        let Some(me) = self.ask("whoami")? else { return Ok(None) };
        let Some(id) = me.split(' ').find(|word| word.starts_with("clid=")) else { return Ok(None) };
        let answer = self.ask(&format!("clientvariable {id} client_input_muted client_output_muted"))?;
        Ok(answer.map(|a| ["client_input_muted=1", "client_output_muted=1"].map(|on| a.split(' ').any(|word| word == on))))
    }

    fn mute(&mut self, microphone: bool, muted: bool) -> Result<()> {
        let what = if microphone { "input" } else { "output" };
        let done = self.ask(&format!("clientupdate client_{what}_muted={}", muted as u8))?;
        done.map(drop).ok_or(ErrorKind::Other.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teamspeak_tells_and_changes_what_is_muted() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        let heard = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            stream.write_all(b"TS3 Client\n\rWelcome\n\rselected schandlerid=1\n\r").unwrap();
            let mut commands = vec![];
            for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                let line = line.unwrap();
                let answer = match line.split(' ').next().unwrap() {
                    "whoami" if commands.len() > 4 => "error id=1794 msg=not\\sconnected\n\r",
                    "whoami" => "clid=7 cid=1\n\rerror id=0 msg=ok\n\r",
                    "clientvariable" => "clid=7 client_input_muted=0 client_output_muted=1\n\rerror id=0 msg=ok\n\r",
                    _ => "error id=0 msg=ok\n\r",
                };
                commands.push(line);
                stream.write_all(answer.as_bytes()).unwrap();
            }
            commands
        });
        let mut speak = Speak::open(address, "KEY").unwrap();
        assert_eq!(speak.muted().unwrap(), Some([false, true]));
        speak.mute(true, true).unwrap();
        speak.mute(false, false).unwrap();
        // On no server.
        assert_eq!(speak.muted().unwrap(), None);
        drop(speak);
        assert_eq!(heard.join().unwrap(), [
            "auth apikey=KEY",
            "whoami",
            "clientvariable clid=7 client_input_muted client_output_muted",
            "clientupdate client_input_muted=1",
            "clientupdate client_output_muted=0",
            "whoami",
        ]);
    }
}
