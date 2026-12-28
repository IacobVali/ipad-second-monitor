//! Records, streams and changes scenes in OBS, over the connection it offers to programs on the same PC.
use crate::words::{said, t};
use crate::say;
use crate::{engine::Result, system};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    io::{ErrorKind, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Whether the user connected OBS here.
const ON: &str = "obs";
const AGAIN: Duration = Duration::from_secs(5);
/// Nobody looks at the buttons any more after this long.
const UNSEEN: Duration = Duration::from_secs(10);
/// The news to get: scenes, and recording and streaming.
const NEWS: u32 = 1 << 2 | 1 << 6;

#[derive(Clone, Debug, PartialEq)]
pub enum Obs {
    Record,
    Stream,
    Pause,
    Scene(String),
}

/// Each with the word it is saved as and its name; scenes have their own.
pub const ALL: [(Obs, &str, &str); 3] =
    [(Obs::Record, "record", said("Record")), (Obs::Stream, "stream", said("Stream")), (Obs::Pause, "pause", said("Pause recording"))];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    record: bool,
    paused: bool,
    stream: bool,
    scene: String,
    pub scenes: Vec<String>,
}

impl Obs {
    pub fn about(&self) -> String {
        match self {
            Self::Scene(name) => say!("OBS scene {}", name),
            _ => ALL.iter().find(|(o, ..)| o == self).map_or(String::new(), |(.., name)| format!("OBS: {}", t(name))),
        }
    }

    /// Whether it is on, and why it can't be used.
    pub fn of(&self, state: Option<&State>) -> (bool, Option<&'static str>) {
        let Some(state) = state else { return (false, Some(said("No OBS"))) };
        match self {
            Self::Record => (state.record, None),
            Self::Stream => (state.stream, None),
            Self::Pause => (state.paused, if state.record { None } else { Some(said("Not recording")) }),
            Self::Scene(name) if !state.scenes.contains(name) => (false, Some(said("No such scene"))),
            Self::Scene(name) => (state.scene == *name, None),
        }
    }
}

struct Watch {
    running: bool,
    began: Option<Instant>,
    asked: Option<Instant>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static WATCH: Mutex<Watch> = Mutex::new(Watch { running: false, began: None, asked: None });

fn lock<T>(of: &'static Mutex<T>) -> MutexGuard<'static, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn connected() -> bool {
    system::setting(ON) == "on"
}

pub fn disconnect() {
    system::set_setting(ON, "");
}

/// Proves that OBS lets this app in, and remembers only that. Its password stays in its own settings.
pub fn connect() -> Result<()> {
    Socket::open(0)?.state()?;
    system::set_setting(ON, "on");
    Ok(())
}

/// How OBS is now, while it runs. Keeps itself up to date as long as someone asks.
pub fn now() -> Option<State> {
    if !connected() {
        return None;
    }
    let mut watch = lock(&WATCH);
    watch.asked = Some(Instant::now());
    if !watch.running && watch.began.is_none_or(|at| at.elapsed() > AGAIN) {
        (watch.running, watch.began) = (true, Some(Instant::now()));
        std::thread::spawn(|| {
            let _ = follow();
            *lock(&STATE) = None;
            lock(&WATCH).running = false;
        });
    }
    lock(&STATE).clone()
}

fn follow() -> Result<()> {
    let mut socket = Socket::open(NEWS)?;
    loop {
        socket.news = false;
        let state = socket.state()?;
        *lock(&STATE) = Some(state);
        while !socket.news {
            if !connected() || lock(&WATCH).asked.is_none_or(|at| at.elapsed() > UNSEEN) {
                return Ok(());
            }
            if socket.waits()? {
                socket.next()?;
            }
        }
    }
}

/// Does what a button is for.
pub fn press(what: &Obs) -> Result<()> {
    if !connected() {
        return Err(t("OBS isn't connected").into());
    }
    let (request, data) = match what {
        Obs::Record => ("ToggleRecord", json!({})),
        Obs::Stream => ("ToggleStream", json!({})),
        Obs::Pause => ("ToggleRecordPause", json!({})),
        Obs::Scene(name) => ("SetCurrentProgramScene", json!({"sceneName": name})),
    };
    Socket::open(0)?.ask(request, data).map(|_| ())
}

/// The port and the password, from OBS's own settings.
/// shortcut: only where OBS 30 and later keep them, not in a portable OBS, until someone needs that.
fn access() -> Result<(u16, String)> {
    let folder = std::env::var("APPDATA").map_err(|e| e.to_string())?;
    let text = std::fs::read_to_string(format!(r"{folder}\obs-studio\plugin_config\obs-websocket\config.json"))
        .map_err(|_| t("OBS's settings weren't found. Install or update OBS, open it once and try again."))?;
    read(&text)
}

fn read(text: &str) -> Result<(u16, String)> {
    let all: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|_| t("OBS's settings can't be read"))?;
    if all["server_enabled"] != true {
        return Err(t("OBS doesn't let programs in yet. In OBS, open Tools, WebSocket Server Settings, turn on Enable WebSocket server and click OK.").into());
    }
    let port = all["server_port"].as_u64().and_then(|p| p.try_into().ok()).unwrap_or(4455);
    Ok((port, all["server_password"].as_str().unwrap_or_default().into()))
}

/// OBS never gets the password itself, only proof of it.
fn proof(password: &str, salt: &str, challenge: &str) -> String {
    let hash = |a: &str, b: &str| system::base64(&Sha256::digest([a, b].concat().as_bytes()));
    hash(&hash(password, salt), challenge)
}

/// A WebSocket to OBS, on this PC only.
struct Socket {
    stream: TcpStream,
    /// OBS told that something changed.
    news: bool,
}

impl Socket {
    fn open(news: u32) -> Result<Self> {
        let (port, password) = access()?;
        Self::to(port, &password, news)
    }

    fn to(port: u16, password: &str, news: u32) -> Result<Self> {
        let stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, port)), Duration::from_secs(3))
            .map_err(|_| t("OBS doesn't answer. Open it first, then try again."))?;
        let limit = Some(Duration::from_secs(5));
        stream.set_read_timeout(limit).and(stream.set_write_timeout(limit)).map_err(text)?;
        let mut new = Self { stream, news: false };
        let mut key = [0; 16];
        getrandom::fill(&mut key).map_err(|e| e.to_string())?;
        write!(
            new.stream,
            "GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\n\
             Sec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: obswebsocket.json\r\n\r\n",
            system::base64(&key)
        ).map_err(text)?;
        let mut head = vec![];
        while !head.ends_with(b"\r\n\r\n") {
            let mut byte = [0];
            new.stream.read_exact(&mut byte).map_err(text)?;
            head.push(byte[0]);
            if head.len() > 8192 {
                return Err(t("Something other than OBS answered").into());
            }
        }
        if !head.starts_with(b"HTTP/1.1 101") {
            return Err(t("Something other than OBS answered").into());
        }
        let hello = new.next()?;
        let mut me = json!({"rpcVersion": 1, "eventSubscriptions": news});
        let wanted = &hello["d"]["authentication"];
        if let (Some(salt), Some(challenge)) = (wanted["salt"].as_str(), wanted["challenge"].as_str()) {
            me["authentication"] = proof(password, salt, challenge).into();
        }
        new.say(&json!({"op": 1, "d": me}))?;
        while new.next()?["op"] != 2 {}
        Ok(new)
    }

    fn say(&mut self, message: &Value) -> Result<()> {
        self.send(1, message.to_string().as_bytes())
    }

    fn send(&mut self, kind: u8, data: &[u8]) -> Result<()> {
        let mut frame = vec![0x80 | kind];
        match data.len() {
            n @ 0..126 => frame.push(0x80 | n as u8),
            n @ 126..0x10000 => {
                frame.push(0x80 | 126);
                frame.extend((n as u16).to_be_bytes());
            }
            n => {
                frame.push(0x80 | 127);
                frame.extend((n as u64).to_be_bytes());
            }
        }
        // A program must scramble what it sends.
        let mut mask = [0; 4];
        getrandom::fill(&mut mask).map_err(|e| e.to_string())?;
        frame.extend(mask);
        frame.extend(data.iter().zip(mask.iter().cycle()).map(|(b, m)| b ^ m));
        self.stream.write_all(&frame).map_err(text)
    }

    /// Whether OBS said something, after up to a second.
    fn waits(&mut self) -> Result<bool> {
        self.stream.set_read_timeout(Some(Duration::from_secs(1))).map_err(text)?;
        let there = self.stream.peek(&mut [0]);
        self.stream.set_read_timeout(Some(Duration::from_secs(5))).map_err(text)?;
        match there {
            Ok(0) => Err(t("OBS closed").into()),
            Ok(_) => Ok(true),
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Ok(false),
            Err(e) => Err(text(e)),
        }
    }

    fn next(&mut self) -> Result<Value> {
        let mut whole = vec![];
        loop {
            let mut head = [0; 2];
            self.stream.read_exact(&mut head).map_err(text)?;
            let length = match head[1] & 0x7F {
                126 => {
                    let mut n = [0; 2];
                    self.stream.read_exact(&mut n).map_err(text)?;
                    u64::from(u16::from_be_bytes(n))
                }
                127 => {
                    let mut n = [0; 8];
                    self.stream.read_exact(&mut n).map_err(text)?;
                    u64::from_be_bytes(n)
                }
                n => n.into(),
            };
            if length + whole.len() as u64 > 4 << 20 {
                return Err(t("OBS sent too much").into());
            }
            let mut data = vec![0; length as usize];
            self.stream.read_exact(&mut data).map_err(text)?;
            match head[0] & 0x0F {
                0 | 1 => whole.extend(data),
                8 => {
                    let code = data.first_chunk().map_or(0, |c| u16::from_be_bytes(*c));
                    return Err(if code == 4009 { t("OBS didn't accept its own password. Restart OBS and try again.") } else { t("OBS closed the connection") }.into());
                }
                9 => {
                    self.send(10, &data)?;
                    continue;
                }
                _ => continue,
            }
            if head[0] & 0x80 != 0 {
                let message: Value = serde_json::from_slice(&whole).map_err(|e| e.to_string())?;
                self.news |= message["op"] == 5;
                return Ok(message);
            }
        }
    }

    fn ask(&mut self, request: &str, data: Value) -> Result<Value> {
        self.say(&json!({"op": 6, "d": {"requestType": request, "requestId": request, "requestData": data}}))?;
        loop {
            let mut answer = self.next()?;
            if answer["op"] == 7 && answer["d"]["requestId"] == request {
                if answer["d"]["requestStatus"]["result"] != true {
                    return Err(format!("OBS: {}", answer["d"]["requestStatus"]["comment"].as_str().unwrap_or("refused")));
                }
                return Ok(answer["d"]["responseData"].take());
            }
        }
    }

    fn state(&mut self) -> Result<State> {
        let record = self.ask("GetRecordStatus", json!({}))?;
        let stream = self.ask("GetStreamStatus", json!({}))?;
        let scenes = self.ask("GetSceneList", json!({}))?;
        let name = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        Ok(State {
            record: record["outputActive"] == true,
            paused: record["outputPaused"] == true,
            stream: stream["outputActive"] == true,
            scene: name(&scenes["currentProgramSceneName"]),
            // OBS counts from the bottom of its list.
            scenes: scenes["scenes"].as_array().into_iter().flatten().rev().map(|s| name(&s["sceneName"])).collect(),
        })
    }
}

fn text(e: std::io::Error) -> String {
    format!("OBS: {e}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The next message of a program, without its scrambling.
    fn heard(stream: &mut TcpStream) -> Option<Value> {
        let mut head = [0; 2];
        stream.read_exact(&mut head).ok()?;
        assert!(head[1] & 0x80 != 0);
        let mut length = usize::from(head[1] & 0x7F);
        if length == 126 {
            let mut n = [0; 2];
            stream.read_exact(&mut n).unwrap();
            length = u16::from_be_bytes(n).into();
        }
        let (mut mask, mut data) = ([0; 4], vec![0; length]);
        stream.read_exact(&mut mask).unwrap();
        stream.read_exact(&mut data).unwrap();
        data.iter_mut().zip(mask.iter().cycle()).for_each(|(b, m)| *b ^= m);
        Some(serde_json::from_slice(&data).unwrap_or(Value::Null))
    }

    /// In two parts, as a WebSocket may send it.
    fn say(stream: &mut TcpStream, message: Value) {
        let text = message.to_string();
        let (a, b) = text.as_bytes().split_at(5);
        stream.write_all(&[&[0x01, 5], a, &[0x80, 126], &(b.len() as u16).to_be_bytes(), b].concat()).unwrap();
    }

    #[test]
    fn a_pretend_obs_is_asked_and_changed() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let obs = std::thread::spawn(move || {
            let mut asked = vec![];
            for _ in 0..2 {
                let (mut s, _) = server.accept().unwrap();
                let mut head = vec![];
                while !head.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    s.read_exact(&mut byte).unwrap();
                    head.push(byte[0]);
                }
                s.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n").unwrap();
                say(&mut s, json!({"op": 0, "d": {"rpcVersion": 1, "authentication": {"salt": "salt", "challenge": "challenge"}}}));
                if heard(&mut s).unwrap()["d"]["authentication"] != proof("right", "salt", "challenge") {
                    // Closed, with the code for a wrong password.
                    s.write_all(&[0x88, 2, 0x0F, 0xA9]).unwrap();
                    continue;
                }
                say(&mut s, json!({"op": 2, "d": {"negotiatedRpcVersion": 1}}));
                s.write_all(&[0x89, 0]).unwrap();
                while let Some(m) = heard(&mut s) {
                    let Some(kind) = m["d"]["requestType"].as_str().map(str::to_owned) else { continue };
                    let data = match kind.as_str() {
                        "GetRecordStatus" => json!({"outputActive": true, "outputPaused": false}),
                        "GetStreamStatus" => json!({"outputActive": false}),
                        "GetSceneList" => json!({"currentProgramSceneName": "Game", "scenes": [{"sceneName": "Break"}, {"sceneName": "Game"}]}),
                        _ => Value::Null,
                    };
                    let fine = kind != "ToggleRecordPause";
                    asked.push(kind.clone());
                    say(&mut s, json!({"op": 5, "d": {"eventType": "Something"}}));
                    say(&mut s, json!({"op": 7, "d": {"requestId": kind, "requestStatus": {"result": fine, "comment": "no"}, "responseData": data}}));
                }
            }
            asked
        });
        assert!(Socket::to(port, "wrong", 0).err().unwrap().contains("password"));
        let mut socket = Socket::to(port, "right", NEWS).unwrap();
        let state = socket.state().unwrap();
        assert!(socket.news);
        assert_eq!(state, State { record: true, scene: "Game".into(), scenes: vec!["Game".into(), "Break".into()], ..Default::default() });
        assert_eq!(socket.ask("ToggleRecordPause", json!({})).unwrap_err(), "OBS: no");
        socket.ask("SetCurrentProgramScene", json!({"sceneName": "Break"})).unwrap();
        assert!(!socket.waits().unwrap());
        drop(socket);
        assert_eq!(obs.join().unwrap(), ["GetRecordStatus", "GetStreamStatus", "GetSceneList", "ToggleRecordPause", "SetCurrentProgramScene"]);

        let of = |o: Obs| o.of(Some(&state));
        assert_eq!([of(Obs::Record), of(Obs::Stream), of(Obs::Scene("Game".into()))], [(true, None), (false, None), (true, None)]);
        assert!(of(Obs::Scene("Gone".into())).1.is_some() && Obs::Record.of(None).1.is_some());
        assert!(Obs::Pause.of(Some(&State::default())).1.is_some());
    }

    #[test]
    fn obs_settings_are_read() {
        // The example in OBS's own guide.
        let proof = proof("supersecretpassword", "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=", "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=");
        assert_eq!(proof, "1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4=");
        assert_eq!(read("\u{feff}{\"server_enabled\":true,\"server_port\":4460,\"server_password\":\"p\"}").unwrap(), (4460, "p".into()));
        assert!(read(r#"{"server_enabled":false,"server_password":"p"}"#).unwrap_err().contains("Tools"));
        assert!(read("?").is_err());
    }
}
