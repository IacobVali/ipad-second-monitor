//! The streaming engine (Rubylight): its service, its local API and who gets the sound.
use crate::{audio, system};
use serde_json::{Value, json};
use std::{fs, path::PathBuf, sync::Arc, time::Duration};

pub type Result<T> = std::result::Result<T, String>;

pub const SERVICE: &str = "RubylightService";
pub const PORT: u16 = 48589;
/// Where the sound goes when it stays on this PC.
pub const LAPTOP: &str = "";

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
    muted: bool,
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
        let password = fs::read_to_string(password_file()).map_err(|_| "Not installed yet")?;
        let pem = fs::read(certificate()).map_err(|_| "Not installed yet")?;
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
            return Err(answer["error"].as_str().unwrap_or("The engine refused").into());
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

    /// What to type into Moonlight, one entry per network this PC is on.
    pub fn addresses(&self) -> Result<Vec<String>> {
        let list = &self.get("metadata")?["pc_addresses"];
        Ok(list.as_array().into_iter().flatten().filter_map(|a| a.as_str().map(Into::into)).collect())
    }

    pub fn pair(&self, request: &str, pin: &str, name: &str) -> Result<()> {
        let body = json!({"uniqueid": request, "pin": pin, "name": name, "access": "play"});
        self.send("POST", "pin", body)
    }

    pub fn disconnect(&self, id: &str) -> Result<()> {
        self.send("POST", "clients/disconnect", json!({"uuid": id}))
    }

    pub fn forget(&self, id: &str) -> Result<()> {
        self.send("POST", "clients/unpair", json!({"uuid": id}))
    }

    /// Gives the sound to the chosen device, or to this PC while that device is away.
    pub fn route_sound(&self, devices: &[Device]) -> Result<()> {
        let target = system::setting("sound");
        for device in devices {
            let muted = device.id != target;
            if device.muted != muted {
                self.send("POST", "clients/update", json!({"uuid": device.id, "audio_muted": muted}))?;
            }
        }
        audio::use_cable(devices.iter().any(|d| d.connected && d.id == target))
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
            {"uuid": "1", "name": "Tablet", "connected": true, "audio_muted": true},
            {"uuid": "2", "name": "Tablet", "connected": false},
        ]});
        let sessions = json!({"sessions": [
            {"uuid": "1", "width": 2360, "height": 1640, "fps": 60, "encoder_bitrate_kbps": 7404, "bytes_sent": 5},
        ]});
        let devices = parse_devices(&clients, &sessions);
        assert_eq!(devices[0].stream, "2360 × 1640 at 60 Hz");
        assert_eq!((devices[0].limit, devices[0].sent), (10, 5));
        assert_eq!([9004, 10988].map(whole_bitrate), [12, 15]);
        assert!(devices[0].connected && devices[0].muted);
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
