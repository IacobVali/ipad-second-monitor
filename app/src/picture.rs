//! The user's own pictures for buttons: choosing a file and keeping a small copy.
use crate::words::t;
use crate::say;
use std::path::PathBuf;
use windows::{
    Win32::{
        Foundation::{E_FAIL, GENERIC_READ, GENERIC_WRITE},
        Graphics::Imaging::*,
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree},
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FileOpenDialog, FileSaveDialog, IFileDialog, SIGDN_FILESYSPATH,
        },
    },
    core::{HSTRING, PCWSTR, Result, w},
};

/// Larger than any button's icon.
const SIDE: u32 = 512;
/// Reading a larger one would take long.
const LARGEST: u32 = 20_000;

fn folder() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Second Screen").join("icons")
}

pub fn path(name: &str) -> String {
    folder().join(name).to_string_lossy().into_owned()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Files {
    Program,
    Picture,
    Setup,
}

/// Windows' own window for choosing a file; none when the user cancels. Call from its own thread.
pub fn choose(kind: Files) -> Option<String> {
    ask(kind, None)
}

/// The same for a new file of this name, with a setup or a page.
pub fn save_as(name: &str) -> Option<String> {
    ask(Files::Setup, Some(name))
}

fn ask(kind: Files, new: Option<&str>) -> Option<String> {
    let (name, files) = match kind {
        Files::Program => (t("Programs"), w!("*.exe")),
        Files::Picture => (t("Pictures"), w!("*.png;*.jpg;*.jpeg;*.bmp")),
        Files::Setup => (t("Second Screen setup"), w!("*.json")),
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let class = if new.is_some() { &FileSaveDialog } else { &FileOpenDialog };
        let dialog: IFileDialog = CoCreateInstance(class, None, CLSCTX_INPROC_SERVER).ok()?;
        let name = HSTRING::from(name);
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: PCWSTR(name.as_ptr()), pszSpec: files }]).ok()?;
        let mut options = dialog.GetOptions().ok()? | FOS_FORCEFILESYSTEM;
        if let Some(new) = new {
            // A page's name can have letters that files can't.
            let new = new.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], " ");
            dialog.SetFileName(&HSTRING::from(new)).ok()?;
            dialog.SetDefaultExtension(w!("json")).ok()?;
        } else {
            options |= FOS_FILEMUSTEXIST;
        }
        dialog.SetOptions(options).ok()?;
        dialog.Show(None).ok()?;
        let path = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let copy = path.to_string().ok();
        CoTaskMemFree(Some(path.0.cast()));
        copy
    }
}

/// [`keep`] for a picture from a setup file.
pub fn keep_bytes(bytes: &[u8]) -> std::result::Result<String, String> {
    let from = std::env::temp_dir().join(format!("second-screen-{}.png", std::process::id()));
    std::fs::write(&from, bytes).map_err(|e| e.to_string())?;
    let kept = keep(&from.to_string_lossy());
    let _ = std::fs::remove_file(from);
    kept
}

/// Keeps the middle square of a picture, small; gives its name.
pub fn keep(from: &str) -> std::result::Result<String, String> {
    let text = |e: &dyn std::fmt::Display| say!("That picture can't be used: {}", e);
    std::fs::create_dir_all(folder()).map_err(|e| text(&e))?;
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).map_err(|e| text(&e))?;
    let name = format!("{:016x}.png", u64::from_le_bytes(random));
    shrink(from, &path(&name)).map_err(|e| {
        let _ = std::fs::remove_file(path(&name));
        text(&e.message())
    })?;
    Ok(name)
}

fn shrink(from: &str, to: &str) -> Result<()> {
    let (from, to) = (HSTRING::from(from), HSTRING::from(to));
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let picture = wic
            .CreateDecoderFromFilename(PCWSTR(from.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?
            .GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        picture.GetSize(&mut w, &mut h)?;
        let square = w.min(h);
        if square == 0 || w.max(h) > LARGEST {
            return Err(E_FAIL.into());
        }
        let middle = wic.CreateBitmapClipper()?;
        let part = WICRect { X: ((w - square) / 2) as i32, Y: ((h - square) / 2) as i32, Width: square as i32, Height: square as i32 };
        middle.Initialize(&picture, &part)?;
        let side = square.min(SIDE);
        let small = wic.CreateBitmapScaler()?;
        small.Initialize(&middle, side, side, WICBitmapInterpolationModeFant)?;
        let plain = wic.CreateFormatConverter()?;
        plain.Initialize(&small, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;

        let file = wic.CreateStream()?;
        file.InitializeFromFilename(PCWSTR(to.as_ptr()), GENERIC_WRITE.0)?;
        let png = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        png.Initialize(&file, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        png.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.ok_or(E_FAIL)?;
        frame.Initialize(None)?;
        frame.WriteSource(&plain, std::ptr::null())?;
        frame.Commit()?;
        png.Commit()
    }
}

/// Deletes the copies that no button uses any more.
pub fn clean(used: &[String]) {
    for file in std::fs::read_dir(folder()).into_iter().flatten().flatten() {
        if !used.iter().any(|name| file.file_name() == name.as_str()) {
            let _ = std::fs::remove_file(file.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::paint::{Painter, Rect};

    #[test]
    fn a_wide_picture_becomes_a_small_square() {
        // 1200 x 600, all blue: the smallest file Windows reads.
        let (w, h) = (1200u32, 600u32);
        let size = w * h * 3;
        let mut bmp = b"BM".to_vec();
        for n in [size + 54, 0, 54, 40, w, h, 1 | 24 << 16, 0, size, 0, 0, 0, 0] {
            bmp.extend(n.to_le_bytes());
        }
        bmp.extend([255, 0, 0].repeat((w * h) as usize));
        let at = |name: &str| std::env::temp_dir().join(name).to_string_lossy().into_owned();
        let (from, to) = (at("second-screen-test.bmp"), at("second-screen-test.png"));
        std::fs::write(&from, bmp).unwrap();
        super::shrink(&from, &to).unwrap();
        let png = std::fs::read(&to).unwrap();
        let side = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
        assert_eq!((side(16), side(20)), (512, 512));
        // The controls can draw it.
        let mut painter = Painter::new().unwrap();
        painter.begin(64, 64).unwrap();
        assert!(painter.picture_file(&to, Rect::new(0.0, 0.0, 32.0, 32.0)).unwrap());
        assert_eq!(painter.finish().unwrap()[(16 * 64 + 16) * 4..][..4], [0, 0, 255, 255]);
        assert!(super::shrink(&at("second-screen-none.png"), &to).is_err());
        let _ = (std::fs::remove_file(from), std::fs::remove_file(to));
    }
}
