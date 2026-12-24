//! The sound test: a melody and a busy picture on the device, at ever lower bitrates.
use std::{
    sync::{Mutex, OnceLock, atomic::{AtomicBool, Ordering::Relaxed}},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT},
        Graphics::Gdi::*,
        Media::Audio::{PlaySoundW, SND_ASYNC, SND_LOOP, SND_MEMORY},
        System::Threading::{CreateEventW, OpenEventW, SYNCHRONIZATION_SYNCHRONIZE},
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, PCWSTR, w},
};

/// The bitrates to try, in Mbps, from the device's own limit down.
pub fn steps(limit: u32) -> Vec<u32> {
    let mut steps = vec![limit];
    steps.extend([12, 10, 8, 5].into_iter().filter(|s| *s < limit));
    steps
}

/// Long clear notes: lost sound makes them rattle.
fn melody() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| {
        const RATE: u32 = 44_100;
        const NOTES: [f32; 8] = [261.63, 329.63, 392.0, 523.25, 440.0, 349.23, 293.66, 392.0];
        let length = RATE as usize * 3 / 4;
        let mut sound = Vec::with_capacity(NOTES.len() * length * 2);
        for note in NOTES {
            for i in 0..length {
                let t = i as f32 / RATE as f32;
                let wave = |f: f32| (t * f * std::f32::consts::TAU).sin();
                let soft = (i.min(length - i) as f32 / 1500.0).min(1.0);
                let level = (wave(note) + 0.4 * wave(note * 2.0) + 0.5 * wave(note / 2.0)) * soft * 7000.0;
                sound.extend((level as i16).to_le_bytes());
            }
        }
        let size = sound.len() as u32;
        let mut wav = Vec::with_capacity(sound.len() + 44);
        wav.extend(b"RIFF");
        wav.extend((size + 36).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1u16, 1].into_iter().flat_map(u16::to_le_bytes)); // PCM, mono
        wav.extend([RATE, RATE * 2].into_iter().flat_map(u32::to_le_bytes));
        wav.extend([2u16, 16].into_iter().flat_map(u16::to_le_bytes));
        wav.extend(b"data");
        wav.extend(size.to_le_bytes());
        wav.extend(sound);
        wav
    })
}

static RUNNING: AtomicBool = AtomicBool::new(false);
/// Tells the part near the clock about the test; Windows takes it away with this process.
static SIGN: Mutex<Option<usize>> = Mutex::new(None);
const NAME: PCWSTR = w!("Local\\SecondScreenSoundTest");

/// Whether a test is running, also in the other process.
pub fn busy() -> bool {
    let sign = unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, NAME) };
    sign.map(|sign| unsafe { CloseHandle(sign) }).is_ok()
}

/// Plays on the default speaker, so only after the sound went to the device.
pub fn start(screen: (u32, u32)) {
    unsafe {
        let _ = PlaySoundW(PCWSTR(melody().as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_LOOP);
    }
    let mut sign = SIGN.lock().unwrap();
    if sign.is_none() {
        *sign = unsafe { CreateEventW(None, true, false, NAME) }.ok().map(|sign| sign.0 as usize);
    }
    if !RUNNING.swap(true, Relaxed) {
        std::thread::spawn(move || picture(screen));
    }
}

pub fn stop() {
    RUNNING.store(false, Relaxed);
    if let Some(sign) = SIGN.lock().unwrap().take() {
        let _ = unsafe { CloseHandle(HANDLE(sign as *mut _)) };
    }
    unsafe {
        let _ = PlaySoundW(None, None, Default::default());
    }
}

/// The monitor with this many pixels, unless it is the main one.
fn monitor(size: (u32, u32)) -> Option<RECT> {
    unsafe extern "system" fn each(_: HMONITOR, _: HDC, rect: *mut RECT, list: LPARAM) -> BOOL {
        unsafe { (*(list.0 as *mut Vec<RECT>)).push(*rect) };
        true.into()
    }
    let mut all: Vec<RECT> = vec![];
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut all as *mut _ as isize)) };
    all.into_iter().find(|r| {
        ((r.right - r.left) as u32, (r.bottom - r.top) as u32) == size && (r.left, r.top) != (0, 0)
    })
}

/// Moving coloured squares: hard to compress, so the stream really uses its bitrate.
fn picture(size: (u32, u32)) {
    const SIDE: i32 = 96;
    let Some(at) = monitor(size) else { return };
    unsafe {
        let Ok(window) = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("STATIC"), w!("Sound test"), WS_POPUP,
            at.left, at.top, at.right - at.left, at.bottom - at.top, None, None, None, None,
        ) else { return };
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: SIDE,
                biHeight: -SIDE,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let (mut seed, mut pixels) = (1u32, vec![0u32; (SIDE * SIDE) as usize]);
        while RUNNING.load(Relaxed) {
            for pixel in &mut pixels {
                // Xorshift: any cheap noise will do.
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                *pixel = seed & 0x7F7F7F;
            }
            let dc = GetDC(Some(window));
            StretchDIBits(
                dc, 0, 0, at.right - at.left, at.bottom - at.top, 0, 0, SIDE, SIDE,
                Some(pixels.as_ptr().cast()), &info, DIB_RGB_COLORS, SRCCOPY,
            );
            ReleaseDC(Some(window), dc);
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None::<HWND>, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            std::thread::sleep(Duration::from_millis(33));
        }
        let _ = DestroyWindow(window);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_test_goes_down_from_the_devices_own_limit() {
        assert_eq!(super::steps(15), [15, 12, 10, 8, 5]);
        assert_eq!(super::steps(10), [10, 8, 5]);
        assert_eq!(super::steps(4), [4]);
        let wav = super::melody();
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize, wav.len() - 44);
    }
}
