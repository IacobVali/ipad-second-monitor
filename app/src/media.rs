//! What plays on this PC: the current track, and one volume per program.
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, LazyLock, Mutex, OnceLock, mpsc::{Receiver, Sender, channel}},
    time::{Duration, Instant},
};
use windows::{
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Playback,
    },
    Storage::Streams::{DataReader, IRandomAccessStreamReference},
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
    pub cover: Arc<[u8]>,
}

/// One slider: every sound session of one program, or the whole PC.
#[derive(Clone)]
pub struct Volume {
    /// The program's path, or [`PC`].
    pub key: String,
    pub level: f32,
    pub muted: bool,
    sessions: Vec<ISimpleAudioVolume>,
}

impl PartialEq for Volume {
    fn eq(&self, other: &Self) -> bool {
        (&self.key, percent(self.level), self.muted) == (&other.key, percent(other.level), other.muted)
    }
}

pub fn percent(level: f32) -> u32 {
    (level * 100.0).round() as u32
}

impl Volume {
    /// Also brings back the sound of a muted program.
    pub fn set(&mut self, level: f32) -> Result<()> {
        (self.level, self.muted) = (level, false);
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

    /// For the PC, only the output that has the sound now.
    pub fn mute(&mut self, muted: bool) -> Result<()> {
        self.muted = muted;
        unsafe {
            if self.key == PC {
                return endpoint()?.SetMute(muted, std::ptr::null());
            }
            for session in &self.sessions {
                session.SetMute(muted, std::ptr::null())?;
            }
        }
        Ok(())
    }
}

fn endpoint() -> Result<IAudioEndpointVolume> {
    unsafe { crate::audio::enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None) }
}

pub fn program(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut path, mut size) = ([0u16; 1024], 1024);
        let found = QueryFullProcessImageNameW(process, PROCESS_NAME_FORMAT(0), PWSTR(path.as_mut_ptr()), &mut size);
        let _ = CloseHandle(process);
        found.ok().map(|()| String::from_utf16_lossy(&path[..size as usize]))
    }
}

/// The switched-off sliders: programs' file names, as [`file`] gives them.
pub const HIDDEN: &str = "hidden-sliders";

/// What a program is remembered by. Its folder often changes with a new version.
pub fn file(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or(path).to_lowercase()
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
                let (level, muted) = (volume.GetMasterVolume()?, volume.GetMute()?.as_bool());
                let entry = programs.entry((rank(&path), path.to_lowercase())).or_insert(Volume {
                    key: path,
                    level: 0.0,
                    muted: true,
                    sessions: vec![],
                });
                entry.level = entry.level.max(level);
                entry.muted &= muted;
                entry.sessions.push(volume);
            }
        }
    }
    let mut all: Vec<_> = programs.into_values().collect();
    let (level, muted) = unsafe {
        let pc = endpoint()?;
        (pc.GetMasterVolumeLevelScalar()?, pc.GetMute()?.as_bool())
    };
    all.push(Volume { key: PC.into(), level, muted, sessions: vec![] });
    Ok(all)
}

/// What plays, as last heard. Asking has its own thread: when Windows' song service hangs, each answer takes
/// 10 seconds, and the controls must not wait for that.
static PLAYING: LazyLock<Mutex<(Track, Option<Instant>)>> = LazyLock::new(Mutex::default);
static ASKING: OnceLock<Sender<Button>> = OnceLock::new();

/// Gives the last answer at once, and keeps asking for new ones as long as this is called.
pub fn track() -> Track {
    asking();
    let mut playing = PLAYING.lock().unwrap();
    playing.1 = Some(Instant::now());
    playing.0.clone()
}

pub fn press(button: Button) {
    let _ = asking().send(button);
}

fn asking() -> &'static Sender<Button> {
    ASKING.get_or_init(|| {
        let (send, presses) = channel();
        std::thread::spawn(move || ask(presses));
        send
    })
}

fn ask(presses: Receiver<Button>) {
    // One connection for all questions: a new one each second fills Windows' service.
    let mut manager = None;
    loop {
        let pressed = presses.recv_timeout(Duration::from_secs(1)).ok();
        let wanted = PLAYING.lock().unwrap().1.is_some_and(|at| at.elapsed() < Duration::from_secs(5));
        if !wanted && pressed.is_none() {
            manager = None;
            continue;
        }
        let old = PLAYING.lock().unwrap().0.clone();
        let track = connect(&mut manager).and_then(|manager| match manager.GetCurrentSession() {
            Ok(session) => {
                if let Some(button) = pressed {
                    let _ = tell(&session, button);
                }
                Ok(read(&session, &old).unwrap_or_default())
            }
            // Nothing plays.
            Err(e) if e.code() == S_OK => Ok(Track::default()),
            Err(e) => Err(e),
        });
        let failed = track.is_err();
        PLAYING.lock().unwrap().0 = track.unwrap_or_default();
        if failed {
            manager = None;
            std::thread::sleep(Duration::from_secs(30));
            // Old taps must not start music later.
            while presses.try_recv().is_ok() {}
        }
    }
}

fn connect(manager: &mut Option<Manager>) -> Result<&Manager> {
    if manager.is_none() {
        *manager = Some(Manager::RequestAsync()?.join()?);
    }
    Ok(manager.as_ref().unwrap())
}

fn read(session: &Session, old: &Track) -> Result<Track> {
    let about = session.TryGetMediaPropertiesAsync()?.join()?;
    let (title, artist) = (about.Title()?.to_string_lossy(), about.Artist()?.to_string_lossy());
    // Programs often publish the cover a moment after the title: look again until there is one.
    let cover = if (&title, &artist) == (&old.title, &old.artist) && !old.cover.is_empty() {
        old.cover.clone()
    } else {
        about.Thumbnail().and_then(|picture| cover(&picture)).unwrap_or_default().into()
    };
    Ok(Track { title, artist, playing: session.GetPlaybackInfo()?.PlaybackStatus()? == Playback::Playing, cover })
}

/// The cover as the program gave it, a PNG or JPEG.
fn cover(picture: &IRandomAccessStreamReference) -> Result<Vec<u8>> {
    let picture = picture.OpenReadAsync()?.join()?;
    let size = picture.Size()?.min(8 << 20) as u32;
    let reader = DataReader::CreateDataReader(&picture)?;
    let size = reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

fn tell(session: &Session, button: Button) -> Result<()> {
    match button {
        Button::Previous => session.TrySkipPreviousAsync(),
        Button::Play => session.TryTogglePlayPauseAsync(),
        Button::Next => session.TrySkipNextAsync(),
    }?
    .join()?;
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Previous,
    Play,
    Next,
}

/// Sliders to test with: usual, muted, a program without an icon, and the PC muted. They change nothing real.
#[cfg(test)]
pub fn examples() -> Vec<Volume> {
    [(r"C:\Windows\explorer.exe", false), (r"C:\Windows\System32\mspaint.exe", true), (r"C:\Windows\System32\where.exe", false), (PC, true)]
        .map(|(key, muted)| Volume { key: key.into(), level: 0.7, muted, sessions: vec![] })
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_known_by_its_file() {
        assert_eq!(file(r"C:\Apps\Discord\app-1.0.9\Discord.exe"), "discord.exe");
    }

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

    /// Taps wait for these, so they may not wait for Windows.
    #[test]
    fn asking_what_plays_takes_no_time() {
        let start = Instant::now();
        for _ in 0..100 {
            track();
        }
        assert!(start.elapsed() < Duration::from_millis(500));
    }

    /// Silent for a moment: the output that has the sound goes mute and back, at the same volume.
    #[test]
    #[ignore]
    fn muting_keeps_the_volume() {
        let pc = || volumes().unwrap().pop().unwrap();
        let (mut before, level) = (pc(), percent(pc().level));
        let was = before.muted;
        before.mute(!was).unwrap();
        let now = pc();
        before.mute(was).unwrap();
        assert_eq!((now.muted, percent(now.level)), (!was, level));
        assert_eq!((pc().muted, percent(pc().level)), (was, level));
    }

    /// Reads only.
    #[test]
    #[ignore]
    fn this_pc_tells_what_plays() {
        for v in volumes().unwrap() {
            println!("{:>3}  {}", percent(v.level), v.key);
        }
        track();
        std::thread::sleep(Duration::from_secs(3));
        let t = track();
        println!("{} / {} / playing {} / cover {} bytes", t.title, t.artist, t.playing, t.cover.len());
    }
}
