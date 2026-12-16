//! What plays on this PC: the current track, and one volume per program.
use std::{collections::BTreeMap, path::Path};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
    },
    Storage::Streams::DataReader,
    Win32::{
        Foundation::{CloseHandle, S_OK},
        Media::Audio::{
            AudioSessionStateExpired, Endpoints::IAudioEndpointVolume, IAudioSessionControl2,
            IAudioSessionManager2, ISimpleAudioVolume, eConsole, eRender,
        },
        System::{
            Com::CLSCTX_ALL,
            Threading::{OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
        },
    },
    core::{Interface, PWSTR, Result},
};

/// The slider for the whole PC, always the last one.
pub const PC: &str = "PC";

#[derive(Clone, Default, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub playing: bool,
}

/// One slider: every sound session of one program, or the whole PC.
#[derive(Clone)]
pub struct Volume {
    /// The program's path, or [`PC`].
    pub key: String,
    pub level: f32,
    sessions: Vec<ISimpleAudioVolume>,
}

impl PartialEq for Volume {
    fn eq(&self, other: &Self) -> bool {
        (&self.key, percent(self.level)) == (&other.key, percent(other.level))
    }
}

pub fn percent(level: f32) -> u32 {
    (level * 100.0).round() as u32
}

impl Volume {
    pub fn set(&mut self, level: f32) -> Result<()> {
        self.level = level;
        unsafe {
            if self.key == PC {
                let pc = endpoint()?;
                pc.SetMasterVolumeLevelScalar(level, std::ptr::null())?;
                return pc.SetMute(false, std::ptr::null());
            }
            for session in &self.sessions {
                session.SetMasterVolume(level, std::ptr::null())?;
                session.SetMute(false, std::ptr::null())?;
            }
        }
        Ok(())
    }
}

fn endpoint() -> Result<IAudioEndpointVolume> {
    unsafe { crate::audio::enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None) }
}

fn program(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut path, mut size) = ([0u16; 1024], 1024);
        let found = QueryFullProcessImageNameW(process, PROCESS_NAME_FORMAT(0), PWSTR(path.as_mut_ptr()), &mut size);
        let _ = CloseHandle(process);
        found.ok().map(|()| String::from_utf16_lossy(&path[..size as usize]))
    }
}

/// Music first, then games, Discord and the rest.
fn rank(path: &str) -> u8 {
    const MUSIC: [&str; 9] =
        ["spotify", "applemusic", "itunes", "tidal", "deezer", "foobar2000", "musicbee", "vlc", "media.player"];
    const GAMES: [&str; 6] =
        [r"\steamapps\", r"\games\", r"\epic games\", r"\riot games\", r"\xboxgames\", r"\gog galaxy\games\"];
    let path = path.to_lowercase();
    let name = Path::new(&path).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if MUSIC.iter().any(|m| name.contains(m)) {
        0
    } else if name.starts_with("discord") {
        2
    } else if GAMES.iter().any(|g| path.contains(g)) {
        1
    } else {
        3
    }
}

/// Every program Windows' own volume mixer would show, then the PC.
pub fn volumes() -> Result<Vec<Volume>> {
    let mut programs: BTreeMap<(u8, String), Volume> = BTreeMap::new();
    let enumerator = crate::audio::enumerator()?;
    for output in crate::audio::outputs()? {
        unsafe {
            let device = enumerator.GetDevice(&windows::core::HSTRING::from(output.id))?;
            let list = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?.GetSessionEnumerator()?;
            for i in 0..list.GetCount()? {
                let Ok(session) = list.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
                if session.IsSystemSoundsSession() == S_OK || session.GetState() == Ok(AudioSessionStateExpired) {
                    continue;
                }
                let Some(path) = session.GetProcessId().ok().and_then(program) else { continue };
                // Not worth a slider: Linux's silent sound player, the engine, and this app's own test sound.
                if path.ends_with(r"\WSL\msrdc.exe")
                    || path.ends_with(r"\butterpollo.exe")
                    || std::env::current_exe().is_ok_and(|own| own.as_os_str() == path.as_str())
                {
                    continue;
                }
                let volume = session.cast::<ISimpleAudioVolume>()?;
                let muted = volume.GetMute()?.as_bool();
                let level = if muted { 0.0 } else { volume.GetMasterVolume()? };
                let entry = programs.entry((rank(&path), path.to_lowercase())).or_insert(Volume {
                    key: path,
                    level: 0.0,
                    sessions: vec![],
                });
                entry.level = entry.level.max(level);
                entry.sessions.push(volume);
            }
        }
    }
    let mut all: Vec<_> = programs.into_values().collect();
    let level = unsafe {
        let pc = endpoint()?;
        if pc.GetMute()?.as_bool() { 0.0 } else { pc.GetMasterVolumeLevelScalar()? }
    };
    all.push(Volume { key: PC.into(), level, sessions: vec![] });
    Ok(all)
}

fn session() -> Result<Session> {
    Manager::RequestAsync()?.join()?.GetCurrentSession()
}

pub fn track() -> Result<Track> {
    let session = session()?;
    let about = session.TryGetMediaPropertiesAsync()?.join()?;
    Ok(Track {
        title: about.Title()?.to_string_lossy(),
        artist: about.Artist()?.to_string_lossy(),
        playing: session.GetPlaybackInfo()?.PlaybackStatus()? == Playback::Playing,
    })
}

/// The cover as the program gave it, a PNG or JPEG.
pub fn cover() -> Result<Vec<u8>> {
    let picture = session()?.TryGetMediaPropertiesAsync()?.join()?.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = picture.Size()?.min(8 << 20) as u32;
    let reader = DataReader::CreateDataReader(&picture)?;
    let size = reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Previous,
    Play,
    Next,
}

pub fn press(button: Button) -> Result<()> {
    let session = session()?;
    match button {
        Button::Previous => session.TrySkipPreviousAsync(),
        Button::Play => session.TryTogglePlayPauseAsync(),
        Button::Next => session.TrySkipNextAsync(),
    }?
    .join()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn music_comes_first_and_discord_after_games() {
        let mut paths = [
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Users\me\AppData\Local\Discord\app-1\Discord.exe",
            r"D:\SteamLibrary\steamapps\common\Game\game.exe",
            r"C:\Program Files\WindowsApps\Spotify_1\Spotify.exe",
        ];
        paths.sort_by_key(|p| rank(p));
        assert_eq!(paths.map(rank), [0, 1, 2, 3]);
        assert!(paths[0].contains("Spotify") && paths[2].contains("Discord"));
    }

    /// Reads only.
    #[test]
    #[ignore]
    fn this_pc_tells_what_plays() {
        for v in volumes().unwrap() {
            println!("{:>3}  {}", percent(v.level), v.key);
        }
        if let Ok(t) = track() {
            println!("{} / {} / playing {} / cover {} bytes", t.title, t.artist, t.playing, cover().map_or(0, |c| c.len()));
        }
    }
}
