//! Replaces the app with a newer release from GitHub.
use crate::say;
use crate::{engine::Result, install};
use serde_json::Value;
use std::{fs, path::Path};

const LATEST: &str = "https://api.github.com/repos/IacobVali/ipad-second-monitor/releases/latest";
const FILES: &str = "https://github.com/IacobVali/ipad-second-monitor/releases/download/";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    url: String,
    sha256: String,
}

/// The newest release, if it is newer than this app.
pub fn check() -> Result<Option<Update>> {
    let text = install::get(LATEST, 20)?;
    Ok(newer(&serde_json::from_slice(&text).map_err(|e| e.to_string())?, VERSION))
}

fn newer(release: &Value, than: &str) -> Option<Update> {
    let number = |v: &str| v.split('.').map(|n| n.parse().ok()).collect::<Option<Vec<u32>>>();
    let version = release["tag_name"].as_str()?.strip_prefix('v')?;
    if number(version)? <= number(than)? {
        return None;
    }
    let file = release["assets"].as_array()?.iter().find(|a| a["name"] == "SecondScreen.exe")?;
    let url = file["browser_download_url"].as_str().filter(|url| url.starts_with(FILES))?;
    let sha256 = file["digest"].as_str()?.strip_prefix("sha256:")?;
    Some(Update { version: version.into(), url: url.into(), sha256: sha256.into() })
}

/// Downloads the new app and puts it in this one's place. It runs from the next start.
pub fn install(update: &Update) -> Result<()> {
    let data = install::download(&update.url, &update.sha256)?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    replace(&exe, &data).map_err(|e| {
        say!("Could not replace {}: {}. Move the app to a folder of your own, such as Documents, and try again.", exe.display(), e)
    })
}

/// Windows lets a running program be renamed, but not overwritten.
fn replace(exe: &Path, data: &[u8]) -> std::io::Result<()> {
    let (new, old) = (exe.with_extension("new"), exe.with_extension("old"));
    fs::write(&new, data)?;
    fs::rename(exe, &old)?;
    fs::rename(&new, exe).inspect_err(|_| {
        let _ = fs::rename(&old, exe);
    })
}

/// Removes the version before this one, once it has stopped running.
pub fn clean() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = fs::remove_file(exe.with_extension("old"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_newer_release_from_this_project_is_offered() {
        let release = |tag: &str, url: &str| json!({"tag_name": tag, "assets": [
            {"name": "notes.txt"},
            {"name": "SecondScreen.exe", "browser_download_url": url, "digest": "sha256:ab"},
        ]});
        let url = format!("{FILES}v0.10.0/SecondScreen.exe");
        let update = Update { version: "0.10.0".into(), url: url.clone(), sha256: "ab".into() };
        assert_eq!(newer(&release("v0.10.0", &url), "0.9.1"), Some(update));
        assert_eq!(newer(&release("v0.10.0", &url), "0.10.0"), None);
        assert_eq!(newer(&release("v0.9.0", &url), "0.10.0"), None);
        assert_eq!(newer(&release("v0.10.0", "https://example.com/SecondScreen.exe"), "0.9.1"), None);
        assert_eq!(newer(&json!({"message": "rate limit"}), "0.9.1"), None);
    }

    #[test]
    fn a_running_program_is_replaced() {
        let folder = std::env::temp_dir().join(format!("second-screen-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let exe = folder.join("app.exe");
        fs::copy(r"C:\Windows\System32\ping.exe", &exe).unwrap();
        let mut running = std::process::Command::new(&exe).args(["-n", "30", "127.0.0.1"]).spawn().unwrap();
        // An older update's leftovers don't matter.
        fs::write(exe.with_extension("old"), "older").unwrap();
        let result = replace(&exe, b"new");
        let _ = running.kill();
        let _ = running.wait();
        result.unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
        fs::remove_dir_all(&folder).unwrap();
    }
}
