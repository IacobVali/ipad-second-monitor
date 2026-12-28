//! Whether the user is muted or deafened in Discord, from Discord itself.
//!
//! Discord tells this only to an application the user has allowed. An unapproved one works just for
//! its owner, so everyone who wants this makes their own.
use crate::words::t;
use crate::say;
use crate::{engine::Result, install, system};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Where the user makes the application, and what it must list as a redirect.
pub const SITE: &str = "https://discord.com/developers/applications";
pub const REDIRECT: &str = "http://localhost";
const TOKEN: &str = "https://discord.com/api/oauth2/token";
const SCOPES: [&str; 3] = ["identify", "rpc", "rpc.voice.read"];

const ID: &str = "discord-id";
const SECRET: &str = "discord-secret";
const ACCESS: &str = "discord-access";
const REFRESH: &str = "discord-refresh";

/// Discord allows few connections per minute.
const AGAIN: Duration = Duration::from_secs(40);

/// Microphone and sound, once Discord told; and when the last watcher began, while there is one or
/// it is too soon for the next.
static MUTED: Mutex<Option<[bool; 2]>> = Mutex::new(None);
static WATCH: Mutex<(bool, Option<Instant>)> = Mutex::new((false, None));

fn lock<T>(of: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn connected() -> bool {
    !system::setting(REFRESH).is_empty()
}

pub fn disconnect() {
    for name in [ID, SECRET, ACCESS, REFRESH] {
        system::set_setting(name, "");
    }
}

/// Whether the microphone and the sound are off now, if Discord tells. Call while Discord runs.
pub fn muted() -> Option<[bool; 2]> {
    if !connected() {
        return None;
    }
    let mut watch = lock(&WATCH);
    if !watch.0 && watch.1.is_none_or(|at| at.elapsed() > AGAIN) {
        *watch = (true, Some(Instant::now()));
        // Waits for Discord's news without a limit, so not on the thread that answers taps.
        std::thread::spawn(|| {
            let _ = follow();
            *lock(&MUTED) = None;
            lock(&WATCH).0 = false;
        });
    }
    *lock(&MUTED)
}

/// Asks the user in Discord, and saves the permission once it has proved to work.
pub fn connect(id: &str, secret: &str) -> Result<()> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        return Err(t("The Client ID is a long number. Copy it from the OAuth2 page.").into());
    }
    let mut pipe = Pipe::open(id)?;
    let code = pipe.ask("AUTHORIZE", json!({"client_id": id, "scopes": SCOPES}), None)?;
    let code = code["code"].as_str().ok_or(t("Discord gave no permission"))?;
    let tokens = tokens(id, secret, &[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", REDIRECT)])?;
    pipe.ask("AUTHENTICATE", json!({"access_token": tokens.0}), None)?;
    read(&pipe.ask("GET_VOICE_SETTINGS", json!({}), None)?).ok_or(t("Discord didn't say whether you're muted"))?;
    system::set_setting(ID, id);
    system::set_setting(SECRET, secret);
    save(&tokens);
    Ok(())
}

fn save((access, refresh): &(String, String)) {
    system::set_setting(ACCESS, access);
    system::set_setting(REFRESH, refresh);
}

/// Keeps `MUTED` up to date until Discord closes.
fn follow() -> Result<()> {
    let id = system::setting(ID);
    let mut pipe = Pipe::open(&id)?;
    if pipe.ask("AUTHENTICATE", json!({"access_token": system::setting(ACCESS)}), None).is_err() {
        // It lasts a week.
        let old = system::setting(REFRESH);
        let new = tokens(&id, &system::setting(SECRET), &[("grant_type", "refresh_token"), ("refresh_token", &old)])?;
        save(&new);
        pipe.ask("AUTHENTICATE", json!({"access_token": new.0}), None)?;
    }
    pipe.ask("SUBSCRIBE", json!({}), Some("VOICE_SETTINGS_UPDATE"))?;
    let mut now = pipe.ask("GET_VOICE_SETTINGS", json!({}), None)?;
    loop {
        if let Some(muted) = read(&now) {
            *lock(&MUTED) = Some(muted);
        }
        now = loop {
            let mut news = pipe.next()?;
            if news["evt"] == "VOICE_SETTINGS_UPDATE" {
                break news["data"].take();
            }
        };
    }
}

/// Being deafened also silences the microphone.
fn read(settings: &Value) -> Option<[bool; 2]> {
    let (mute, deaf) = (settings["mute"].as_bool()?, settings["deaf"].as_bool()?);
    Some([mute || deaf, deaf])
}

fn tokens(id: &str, secret: &str, request: &[(&str, &str)]) -> Result<(String, String)> {
    let form = request.iter().copied().chain([("client_id", id), ("client_secret", secret)]);
    let answer: Value = install::agent(20)
        .post(TOKEN)
        .config()
        // The reason for a refusal is in the answer.
        .http_status_as_error(false)
        .build()
        .send_form(form)
        .and_then(|mut r| r.body_mut().read_json())
        .map_err(|e| say!("Discord's website: {}", e))?;
    if let Some(error) = answer["error"].as_str() {
        return Err(refusal(error, answer["error_description"].as_str().unwrap_or_default(), secret.chars().count()));
    }
    let text = |key: &str| answer[key].as_str().map(str::to_owned).ok_or(t("Discord gave no permission"));
    Ok((text("access_token")?, text("refresh_token")?))
}

/// `length` is the secret's, which must never be shown itself.
fn refusal(error: &str, about: &str, length: usize) -> String {
    match error {
        "invalid_client" if length != 32 => format!(
            "Discord doesn't accept this Client Secret. It has {length} characters, but they usually have 32. \
             Click Reset Secret on the OAuth2 page and copy the new one."
        ),
        "invalid_client" => t("This Client Secret doesn't belong to this Client ID. Copy both from the same OAuth2 page.").into(),
        _ => say!("Discord refused: {}. {} The redirect must be exactly {}, and saved.", error, about, REDIRECT),
    }
}

/// The connection every running Discord offers to programs on the same PC.
struct Pipe<T = File>(T);

impl Pipe {
    fn open(id: &str) -> Result<Self> {
        let file = (0..10)
            .find_map(|n| OpenOptions::new().read(true).write(true).open(format!(r"\\.\pipe\discord-ipc-{n}")).ok())
            .ok_or(t("Open Discord first, then try again."))?;
        let mut pipe = Self(file);
        pipe.send(0, &json!({"v": 1, "client_id": id}))?;
        while pipe.next()?["evt"] != "READY" {}
        Ok(pipe)
    }
}

impl<T: Read + Write> Pipe<T> {
    fn send(&mut self, kind: u32, message: &Value) -> Result<()> {
        let text = message.to_string();
        let mut frame = [kind.to_le_bytes(), (text.len() as u32).to_le_bytes()].concat();
        frame.extend(text.as_bytes());
        self.0.write_all(&frame).map_err(|e| e.to_string())
    }

    fn next(&mut self) -> Result<Value> {
        loop {
            let mut head = [0; 8];
            self.0.read_exact(&mut head).map_err(|e| e.to_string())?;
            let [kind, length] = [0, 4].map(|at| u32::from_le_bytes(head[at..at + 4].try_into().unwrap()));
            if length > 1 << 20 {
                return Err(t("Discord sent something unknown").into());
            }
            let mut text = vec![0; length as usize];
            self.0.read_exact(&mut text).map_err(|e| e.to_string())?;
            let message: Value = serde_json::from_slice(&text).map_err(|e| e.to_string())?;
            match kind {
                1 => return Ok(message),
                2 => return Err(format!("Discord: {}", message["message"].as_str().unwrap_or(t("closed the connection")))),
                3 => self.send(4, &message)?,
                _ => {}
            }
        }
    }

    fn ask(&mut self, command: &str, args: Value, event: Option<&str>) -> Result<Value> {
        let mut message = json!({"cmd": command, "args": args, "nonce": command});
        if let Some(event) = event {
            message["evt"] = event.into();
        }
        self.send(1, &message)?;
        loop {
            let mut answer = self.next()?;
            if answer["nonce"] == command {
                if answer["evt"] == "ERROR" {
                    return Err(format!("Discord: {}", answer["data"]["message"].as_str().unwrap_or("refused")));
                }
                return Ok(answer["data"].take());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reads what Discord would send, and keeps what it gets.
    struct Fake(std::io::Cursor<Vec<u8>>, Vec<u8>);
    impl Read for Fake {
        fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
            self.0.read(to)
        }
    }
    impl Write for Fake {
        fn write(&mut self, from: &[u8]) -> std::io::Result<usize> {
            self.1.write(from)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn answers_are_told_from_news_and_refusals() {
        let mut discord = Pipe(Fake(Default::default(), vec![]));
        for (kind, message) in [
            (3, json!({"ping": 1})),
            (1, json!({"cmd": "DISPATCH", "evt": "VOICE_SETTINGS_UPDATE", "data": {}})),
            (1, json!({"cmd": "GET", "nonce": "GET", "data": {"mute": false, "deaf": true}})),
            (1, json!({"cmd": "GET", "nonce": "GET", "evt": "ERROR", "data": {"code": 4006, "message": "Not authenticated"}})),
            (2, json!({"code": 4000, "message": "Invalid Client ID"})),
        ] {
            discord.send(kind, &message).unwrap();
        }
        let mut pipe = Pipe(Fake(std::io::Cursor::new(discord.0.1), vec![]));
        assert_eq!(read(&pipe.ask("GET", json!({}), None).unwrap()), Some([true, true]));
        // The ping was answered with the same words.
        assert!(String::from_utf8_lossy(&pipe.0.1).ends_with(r#"{"ping":1}"#));
        assert_eq!(pipe.ask("GET", json!({}), None).unwrap_err(), "Discord: Not authenticated");
        assert_eq!(pipe.next().unwrap_err(), "Discord: Invalid Client ID");
        assert_eq!(read(&json!({"mute": true, "deaf": false})), Some([true, false]));
        assert_eq!(read(&json!({"input": {}})), None);
        assert!(refusal("invalid_client", "", 16).contains("16 characters"));
        assert!(refusal("invalid_grant", "Invalid \"code\"", 32).contains("invalid_grant. Invalid"));
    }
}
