//! Installs the engine and VB-CABLE. Runs as administrator (`--install`).
use crate::words::t;
use crate::say;
use crate::{
    audio,
    engine::{self, Result, SERVICE},
    system::hidden,
};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path, process::Command, time::Duration};

struct Download {
    url: &'static str,
    sha256: &'static str,
}

const SETUP: Download = Download {
    url: "https://github.com/RamazanKara/Rubylight/releases/download/v7.9.3/rubylight-setup-7.9.3.exe",
    sha256: "31d8069632a1cc2ed6af627d37c5331af93fdbc9b94d217bb70b95a94a1d1cfb",
};
/// The same engine, built by .github/workflows/engine.yml with engine/second-screen.patch.
const HOST: Download = Download {
    url: "https://github.com/IacobVali/ipad-second-monitor/releases/download/engine-7.9.3-6/butterpollo.exe",
    sha256: "fb5fe3bf27c42d591b714eb2804576b88bfbde5b5df02dced1ce4645a427b338",
};
/// VB-Audio's own download: its licence doesn't allow passing the file on.
const CABLE: Download = Download {
    url: "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack45.zip",
    sha256: "b950e39f01af1d04ea623c8f6d8eb9b6ea5c477c637295fabf20631c85116bfb",
};

fn matches(data: &[u8], sha256: &str) -> bool {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect::<String>() == sha256
}

pub fn agent(seconds: u64) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .into()
}

pub fn get(url: &str, seconds: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    agent(seconds)
        .get(url)
        .call()
        .map_err(|e| say!("Could not download {}: {}", url, e))?
        .body_mut()
        .as_reader()
        .read_to_end(&mut data)
        .map_err(|e| say!("Download stopped: {}", e))?;
    Ok(data)
}

pub fn download(url: &str, sha256: &str) -> Result<Vec<u8>> {
    let data = get(url, 900)?;
    if !matches(&data, sha256) {
        return Err(say!("{} is not the expected file; nothing was run", url));
    }
    Ok(data)
}

fn host() -> std::path::PathBuf {
    engine::folder().join("butterpollo.exe")
}

pub fn engine_ready() -> bool {
    fs::read(host()).is_ok_and(|data| matches(&data, HOST.sha256)) 
        && engine::password_file().exists()
        && engine::certificate().exists()
}

pub fn cable_ready() -> bool {
    audio::cable().is_some()
}

/// Makes the engine's password, then installs what is missing with administrator rights.
pub fn request() -> Result<()> {
    let file = engine::password_file();
    if !file.exists() {
        let mut bytes = [0u8; 24];
        getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
        let password: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&file, password).map_err(|e| e.to_string())?;
    }
    match crate::system::elevated(&format!("--install \"{}\"", file.display()))? {
        0 => Ok(()),
        _ => Err(fs::read_to_string(log()).unwrap_or_else(|_| t("The installation did not finish").into())),
    }
}

fn log() -> std::path::PathBuf {
    engine::own_folder().join("install-error.txt")
}

/// The administrator half. Only files whose checksum matched are run, from a
/// folder that other programs on this PC cannot change.
pub fn run(password: &Path) -> i32 {
    let _ = fs::create_dir_all(engine::own_folder());
    let _ = fs::remove_file(log());
    match install(password) {
        Ok(()) => 0,
        Err(e) => {
            let _ = fs::write(log(), e);
            1
        }
    }
}

fn install(password: &Path) -> Result<()> {
    let text = |e: std::io::Error| e.to_string();
    let password = fs::read_to_string(password).map_err(text)?;
    let work = engine::own_folder().join("setup");
    fs::create_dir_all(&work).map_err(text)?;
    if !host().exists() {
        let setup = work.join("engine-setup.exe");
        fs::write(&setup, download(SETUP.url, SETUP.sha256)?).map_err(text)?;
        let done = Command::new(&setup)
            .args(["--quiet", "--side-by-side", "--no-gamepad-driver", "--no-usbip-driver",
                "--no-wake-on-lan", "--no-start"])
            .status()
            .map_err(text)?;
        if !done.success() || !host().exists() {
            return Err(say!("The engine's setup failed ({})", done));
        }
    }
    if !fs::read(host()).is_ok_and(|data| matches(&data, HOST.sha256)) {
        let data = download(HOST.url, HOST.sha256)?;
        // The app's background process starts a stopped engine again, so stop it at every try.
        let mut result = Ok(());
        for _ in 0..40 {
            engine::stop();
            result = fs::write(host(), &data);
            if result.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        result.map_err(text)?;
    }
    engine::stop();
    // Only this app starts it, and starting it needs no administrator.
    hidden("sc.exe", &["config", SERVICE, "start=", "demand"]);
    allow_user_to_start()?;
    let host = host();
    if hidden(&host.to_string_lossy(), &["--creds", "app", password.trim()]) != Some(0) {
        return Err(t("Could not set the engine's password").into());
    }
    copy_certificate()?;
    if !cable_ready() {
        let zip = work.join("cable.zip");
        fs::write(&zip, download(CABLE.url, CABLE.sha256)?).map_err(text)?;
        let (zip, to) = (zip.to_string_lossy(), work.to_string_lossy());
        if hidden("tar.exe", &["-xf", &zip, "-C", &to]) != Some(0) {
            return Err(t("Could not unpack VB-CABLE").into());
        }
        Command::new(work.join("VBCABLE_Setup_x64.exe"))
            .args(["-i", "-h"])
            .current_dir(&work)
            .status()
            .map_err(text)?;
    }
    let _ = fs::remove_dir_all(&work);
    Ok(())
}

/// The engine makes its certificate when it first runs, in a folder only administrators can read.
fn copy_certificate() -> Result<()> {
    let from = std::path::PathBuf::from(std::env::var_os("ProgramData").unwrap_or_default())
        .join(r"Butterpollo\config\credentials\console-root.pem");
    engine::start();
    for _ in 0..60 {
        if fs::copy(&from, engine::certificate()).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(t("The engine did not start").into())
}

/// Lets the signed-in person start and stop this one service.
fn allow_user_to_start() -> Result<()> {
    let out = Command::new("sc.exe").args(["sdshow", SERVICE]).output().map_err(|e| e.to_string())?;
    let rights = with_user_start(String::from_utf8_lossy(&out.stdout).trim());
    match rights.filter(|r| hidden("sc.exe", &["sdset", SERVICE, r]) == Some(0)) {
        Some(_) => Ok(()),
        None => Err(t("Could not set who may start the engine").into()),
    }
}

/// `IU` is the signed-in user; `RP` and `WP` are start and stop.
fn with_user_start(sddl: &str) -> Option<String> {
    let rest = sddl.strip_prefix("D:")?;
    let (head, tail) = match rest.find(";;;IU)") {
        Some(end) => (&rest[..rest[..end].rfind('(')?], &rest[end + 6..]),
        None => rest.split_at(rest.find('(')?),
    };
    Some(format!("D:{head}(A;;CCLCSWRPWPLOCRRC;;;IU){tail}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_may_start_the_service_and_other_rights_stay() {
        let ours = "(A;;CCLCSWRPWPLOCRRC;;;IU)";
        assert_eq!(
            with_user_start("D:(A;;CCDC;;;SY)(A;;CCLC;;;IU)(A;;CCLC;;;SU)S:(AU;FA;CC;;;WD)").unwrap(),
            format!("D:(A;;CCDC;;;SY){ours}(A;;CCLC;;;SU)S:(AU;FA;CC;;;WD)")
        );
        assert_eq!(with_user_start("D:AI(A;;CCDC;;;SY)").unwrap(), format!("D:AI{ours}(A;;CCDC;;;SY)"));
        assert_eq!(with_user_start("nonsense"), None);
    }
}
