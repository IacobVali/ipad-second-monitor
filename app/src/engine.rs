//! The streaming engine (Rubylight): its service, its local API and who gets the sound.
use crate::words::t;
use crate::{audio, system};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

pub type Result<T> = std::result::Result<T, String>;

pub const SERVICE: &str = "RubylightService";
pub const PORT: u16 = 48589;
/// Where the sound goes when it stays on this PC.
pub const LAPTOP: &str = "";

/// What the engine reports as the monitor of a device that shows only the controls: it has none.
const NO_MONITOR: (u32, u32) = (800, 600);

/// How "Display + Controls" looks on a device, from the next time it opens.
#[derive(Clone, PartialEq)]
pub struct Strip {
    /// Of the screen's height, or of its width at a side.
    pub percent: u32,
    /// One of `EDGES`.
    pub edge: &'static str,
    pub hide: bool,
}

/// Where the controls can be, as the engine knows them.
pub const EDGES: [&str; 4] = ["bottom", "top", "left", "right"];

impl Default for Strip {
    fn default() -> Self {
        Self { percent: 12, edge: EDGES[0], hide: false }
    }
}

#[derive(Clone, Default)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub connected: bool,
    /// Resolution and refresh rate of the running stream.
    pub stream: String,
    /// Bytes sent since the stream began.
    pub sent: u64,
    /// The bitrate set in Moonlight, or this app's lower limit, in Mbps.
    pub limit: u32,
    /// The limit the sound test saved for this device, in Mbps.
    pub saved: Option<u32>,
    /// Wi-Fi delay there and back, in milliseconds.
    pub delay: Option<f64>,
    /// The Windows monitor's size.
    pub monitor: (u32, u32),
    pub strip: Strip,
    /// Taps on its Windows monitor do nothing.
    pub taps_off: bool,
    muted: bool,
}

impl Device {
    /// The pixels of its whole screen, and where the Windows monitor begins on it.
    pub fn glass(&self) -> ((f64, f64), (f64, f64)) {
        let monitor = (f64::from(self.monitor.0), f64::from(self.monitor.1));
        let mut sides = self.stream.split(" at ").next().unwrap_or_default().split(" × ").map(|n| n.parse::<f64>().ok());
        let (Some(Some(w)), Some(Some(h))) = (sides.next(), sides.next()) else { return (monitor, (0.0, 0.0)) };
        // The controls are beside it at one edge, so only one side is shorter.
        let glass = (w.max(monitor.0), h.max(monitor.1));
        let inset = match self.strip.edge {
            "top" => (0.0, glass.1 - monitor.1),
            "left" => (glass.0 - monitor.0, 0.0),
            _ => (0.0, 0.0),
        };
        (glass, inset)
    }

    /// Whether it is an extra screen now. One with only the controls changes nothing on the PC.
    pub fn is_screen(&self) -> bool {
        self.connected && ![(0, 0), NO_MONITOR].contains(&self.monitor)
    }
}

/// A running screen with controls on it.
#[derive(Clone)]
pub struct Screen {
    pub id: String,
    /// The size of the controls' picture.
    pub width: u32,
    pub height: u32,
    /// Controls only, without a Windows monitor.
    pub all: bool,
    /// Hides like the Windows taskbar.
    pub hide: bool,
}

/// What a finger does on the controls.
pub struct Tap {
    pub id: String,
    pub kind: String,
    /// The finger, or the mouse button Moonlight made of it.
    pub finger: u64,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone)]
pub struct Request {
    pub id: String,
    pub name: String,
    pub address: String,
}

pub fn folder() -> PathBuf {
    PathBuf::from(std::env::var_os("ProgramFiles").unwrap_or_default()).join("Rubylight")
}

pub fn password_file() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default())
        .join("Second Screen")
        .join("engine-password")
}

/// The app's folder that only administrators can change.
pub fn own_folder() -> PathBuf {
    folder().with_file_name("Second Screen")
}

/// The engine's own certificate, the only one trusted for its API.
pub fn certificate() -> PathBuf {
    own_folder().join("engine-root.pem")
}

pub fn start() {
    system::hidden("sc.exe", &["start", SERVICE]);
}

pub fn stop() {
    system::hidden("sc.exe", &["stop", SERVICE]);
}

pub struct Engine {
    agent: ureq::Agent,
    login: String,
}

impl Engine {
    pub fn new() -> Result<Self> {
        use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};
        let password = fs::read_to_string(password_file()).map_err(|_| t("Not installed yet"))?;
        let pem = fs::read(certificate()).map_err(|_| t("Not installed yet"))?;
        let root = Certificate::from_pem(&pem).map_err(|e| e.to_string())?;
        let tls = TlsConfig::builder()
            .provider(TlsProvider::NativeTls)
            .root_certs(RootCerts::Specific(Arc::new(vec![root])))
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .into();
        Ok(Self { agent, login: system::basic_auth("app", password.trim()) })
    }

    fn url(path: &str) -> String {
        format!("https://localhost:{}/api/{path}", PORT + 1)
    }

    fn get(&self, path: &str) -> Result<Value> {
        self.agent
            .get(Self::url(path))
            .header("Authorization", &self.login)
            .call()
            .and_then(|mut r| r.body_mut().read_json())
            .map_err(|e| e.to_string())
    }

    fn send(&self, method: &str, path: &str, body: Value) -> Result<()> {
        let request = if method == "PATCH" {
            self.agent.patch(Self::url(path))
        } else {
            self.agent.post(Self::url(path))
        };
        let answer: Value = request
            .header("Authorization", &self.login)
            .send_json(body)
            .and_then(|mut r| r.body_mut().read_json())
            .map_err(|e| e.to_string())?;
        if answer["status"] == false {
            return Err(answer["error"].as_str().unwrap_or(t("The engine refused")).into());
        }
        Ok(())
    }

    /// The settings this app relies on; sent each time the engine starts.
    pub fn configure(&self) -> Result<()> {
        let cable = audio::cable().map(|o| o.id).unwrap_or_default();
        self.send("PATCH", "config", json!({
            "virtual_display_mode": "per_client",
            "virtual_display_layout": "extended",
            "virtual_display_refresh": "disabled",
            "remove_remote_monitor": "disconnect",
            // Always listen to VB-CABLE; this app alone moves the Windows default.
            "audio_sink": cable,
            "audio_sink_capture_only": true,
            "virtual_sink": "",
            "install_steam_audio_drivers": false,
            // Taps arrive as injected mouse input, which cursor.rs recognises.
            "mouse_mode": "injection",
            // shortcut: fixed per-device limit that two devices fit on a laptop hotspot,
            // add a setting when someone streams over faster Wi-Fi or a cable.
            "max_bitrate": 15000,
            // An engine update would replace the build that can mute a running stream.
            "updates": "off",
            "system_tray": false,
            "origin_web_ui_allowed": "pc",
        }))
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        Ok(parse_devices(&self.get("clients/list")?, &self.get("rtsp/sessions")?))
    }

    pub fn requests(&self) -> Result<Vec<Request>> {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        Ok(self.get("clients/pending")?["requests"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| Request {
                id: text(&r["uniqueid"]),
                name: text(&r["name"]),
                address: text(&r["address"]),
            })
            .collect())
    }

    /// What to type into Moonlight, one entry per network a device can be on.
    pub fn addresses(&self) -> Result<Vec<String>> {
        let list = &self.get("metadata")?["pc_addresses"];
        let inside = system::inside_addresses();
        let reachable = |a: &&str| !inside.iter().any(|own| *own == *a || a.starts_with(&format!("{own}:")));
        Ok(list.as_array().into_iter().flatten().filter_map(Value::as_str).filter(reachable).map(Into::into).collect())
    }

    pub fn pair(&self, request: &str, pin: &str, name: &str) -> Result<()> {
        let body = json!({"uniqueid": request, "pin": pin, "name": name, "access": "play"});
        self.send("POST", "pin", body)
    }

    pub fn disconnect(&self, id: &str) -> Result<()> {
        self.send("POST", "clients/disconnect", json!({"uuid": id}))
    }

    fn strip(&self, action: &str, query: &[(&str, &str)], body: &[u8]) -> Result<Value> {
        self.agent
            .post(Self::url(&format!("strip/{action}")))
            .query_pairs(query.iter().copied())
            .header("Authorization", &self.login)
            .send(body)
            .and_then(|mut r| r.body_mut().read_json())
            .map_err(|e| e.to_string())
    }

    /// The screens with controls, and the taps on them: waits up to a second for one.
    pub fn strip_wait(&self) -> Result<(Vec<Screen>, Vec<Tap>)> {
        Ok(parse_strips(&self.strip("wait", &[], &[])?))
    }

    /// Sends rows of the controls' picture; the first time all of them.
    pub fn strip_draw(&self, id: &str, row: usize, rgba: &[u8]) -> Result<()> {
        self.strip("draw", &[("id", id), ("y", &row.to_string())], rgba).map(drop)
    }

    pub fn strip_hide(&self, id: &str) -> Result<()> {
        self.strip("hide", &[("id", id)], &[]).map(drop)
    }

    /// Changes a running stream's bitrate at once, until it ends.
    pub fn set_bitrate(&self, id: &str, mbps: u32) -> Result<()> {
        self.strip("bitrate", &[("uuid", id), ("kbps", &picture_bitrate(mbps).to_string())], &[]).map(drop)
    }

    /// Remembers a device's highest bitrate, or lets Moonlight decide again.
    pub fn save_bitrate(&self, id: &str, mbps: Option<u32>) -> Result<()> {
        let limits = mbps.map(|m| json!({"max_bitrate": picture_bitrate(m)}));
        self.send("POST", "clients/update", json!({"uuid": id, "config_overrides": limits}))
    }

    pub fn save_strip(&self, id: &str, strip: &Strip) -> Result<()> {
        self.send("POST", "clients/update", json!({
            "uuid": id, "strip_percent": strip.percent, "strip_edge": strip.edge, "strip_hide": strip.hide,
        }))
    }

    /// Works at once, also on a running screen.
    pub fn save_taps(&self, id: &str, off: bool) -> Result<()> {
        self.send("POST", "clients/update", json!({"uuid": id, "taps_off": off}))
    }

    pub fn forget(&self, id: &str) -> Result<()> {
        self.send("POST", "clients/unpair", json!({"uuid": id}))
    }

    /// Gives the sound to the chosen device, or to this PC while that device is no screen.
    pub fn route_sound(&self, devices: &[Device]) -> Result<()> {
        let target = system::setting("sound");
        for device in devices {
            let muted = device.id != target;
            if device.muted != muted {
                self.send("POST", "clients/update", json!({"uuid": device.id, "audio_muted": muted}))?;
            }
        }
        audio::use_cable(devices.iter().any(|d| d.is_screen() && d.id == target))
            .map_err(|e| e.message())
    }
}

/// The engine reports only the picture's share. The rest is 20% for repairing Wi-Fi losses,
/// 500 kbps of overhead and the sound: 96 kbps, or 512 from 15 Mbps up.
fn whole_bitrate(picture_kbps: u64) -> u32 {
    let whole = |sound| (picture_kbps + 500 + sound) as f64 / 0.8 / 1000.0;
    let low = whole(96);
    (if low < 14.4 { low } else { whole(512) }).round() as u32
}

/// The picture's share of a bitrate: [`whole_bitrate`] the other way.
fn picture_bitrate(mbps: u32) -> u32 {
    mbps * 800 - 500 - if mbps >= 15 { 512 } else { 96 }
}

fn parse_strips(answer: &Value) -> (Vec<Screen>, Vec<Tap>) {
    let list = |key: &str| answer[key].as_array().cloned().unwrap_or_default();
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    let size = |v: &Value| v.as_u64().unwrap_or(0) as u32;
    let screens = list("screens")
        .iter()
        .map(|s| Screen {
            id: text(&s["id"]),
            width: size(&s["width"]),
            height: size(&s["height"]),
            all: s["all"] == true,
            hide: s["hide"] == true,
        })
        .filter(|s| s.width > 0 && s.height > 0)
        .collect();
    let taps = list("taps")
        .iter()
        .map(|t| Tap {
            id: text(&t["id"]),
            kind: text(&t["kind"]),
            finger: t["finger"].as_u64().unwrap_or(0),
            x: t["x"].as_i64().unwrap_or(0) as i32,
            y: t["y"].as_i64().unwrap_or(0) as i32,
        })
        .collect();
    (screens, taps)
}

fn parse_devices(clients: &Value, sessions: &Value) -> Vec<Device> {
    let sessions = sessions["sessions"].as_array().map_or(&[][..], |s| s);
    let clients = clients["clients"].as_array().map_or(&[][..], |c| c);
    clients
        .iter()
        .map(|c| {
            let session = sessions.iter().find(|s| s["uuid"] == c["uuid"]);
            Device {
                id: c["uuid"].as_str().unwrap_or_default().into(),
                name: c["name"].as_str().unwrap_or_default().into(),
                connected: c["connected"] == true || session.is_some(),
                stream: session.map_or_else(String::new, |s| {
                    format!("{} × {} at {} Hz", s["width"], s["height"], s["fps"])
                }),
                sent: session.and_then(|s| s["bytes_sent"].as_u64()).unwrap_or(0),
                limit: session.and_then(|s| s["encoder_bitrate_kbps"].as_u64()).map_or(0, whole_bitrate),
                saved: c["config_overrides"]["max_bitrate"].as_u64().map(whole_bitrate),
                delay: session.and_then(|s| s["link_rate"]["rtt_ms"].as_f64()),
                monitor: session.map_or((0, 0), |s| {
                    let size = |key: &str| s[key].as_u64().unwrap_or(0) as u32;
                    (size("display_width"), size("display_height"))
                }),
                strip: Strip {
                    percent: c["strip_percent"].as_u64().map_or(Strip::default().percent, |p| p as u32),
                    // Before 0.2.3 there was only a switch for the top.
                    edge: EDGES
                        .into_iter()
                        .find(|edge| c["strip_edge"] == *edge)
                        .unwrap_or(EDGES[(c["strip_top"] == true) as usize]),
                    hide: c["strip_hide"] == true,
                },
                taps_off: c["taps_off"] == true,
                muted: c["audio_muted"] == true,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_is_shown_on_its_own_device() {
        let clients = json!({"clients": [
            {"uuid": "1", "name": "Tablet", "connected": true, "audio_muted": true, "taps_off": true},
            {"uuid": "2", "name": "Tablet", "connected": false},
            {"uuid": "3", "name": "Phone", "connected": true},
        ]});
        let sessions = json!({"sessions": [
            {"uuid": "1", "width": 2360, "height": 1640, "fps": 60, "encoder_bitrate_kbps": 7404, "bytes_sent": 5,
             "display_width": 2360, "display_height": 1440},
            {"uuid": "3", "width": 2556, "height": 1179, "fps": 60, "display_width": 800, "display_height": 600},
        ]});
        let devices = parse_devices(&clients, &sessions);
        // Its controls are 200 pixels high, at the bottom until the user moves them.
        assert_eq!(devices[0].glass(), ((2360.0, 1640.0), (0.0, 0.0)));
        let mut top = devices[0].clone();
        top.strip.edge = "top";
        assert_eq!(top.glass(), ((2360.0, 1640.0), (0.0, 200.0)));
        assert_eq!(devices[1].glass(), ((0.0, 0.0), (0.0, 0.0)));
        assert_eq!(devices[0].stream, "2360 × 1640 at 60 Hz");
        assert_eq!((devices[0].limit, devices[0].sent), (10, 5));
        assert_eq!([9004, 10988].map(whole_bitrate), [12, 15]);
        for mbps in [5, 8, 10, 12, 15] {
            assert_eq!(whole_bitrate(picture_bitrate(mbps).into()), mbps);
        }
        assert!(devices[0].connected && devices[0].muted && devices[0].taps_off && !devices[1].taps_off);
        assert_eq!([0, 1, 2].map(|i: usize| devices[i].is_screen()), [true, false, false]);
        assert!(!devices[1].connected && !devices[1].muted && devices[1].stream.is_empty());
    }

    /// Needs the installed engine running: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn the_running_engine_answers() {
        let engine = Engine::new().unwrap();
        engine.configure().unwrap();
        engine.devices().unwrap();
        engine.requests().unwrap();
        assert!(!engine.addresses().unwrap().is_empty());
    }
}
