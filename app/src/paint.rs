//! Draws the controls into a picture in memory, without using the graphics card.
use crate::media::{self, Button, Track};
use std::collections::HashMap;
use windows::{
    Win32::{
        Foundation::{GENERIC_READ, SIZE},
        Graphics::{
            Gdi::DeleteObject,
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Imaging::*,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::{
            Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SHDefExtractIconW, SIIGBF_ICONONLY},
            WindowsAndMessaging::{DestroyIcon, HICON},
        },
    },
    core::{HSTRING, Interface, PCWSTR, Result, w},
};
use windows::Foundation::Numerics::Vector2;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.right(), bottom: self.bottom() }
    }
}

pub const fn color(rgb: u32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 255) as f32 / 255.0,
        g: ((rgb >> 8) & 255) as f32 / 255.0,
        b: (rgb & 255) as f32 / 255.0,
        a: 1.0,
    }
}
pub const BACK: D2D1_COLOR_F = color(0x14171F);
pub const WHITE: D2D1_COLOR_F = color(0xEEF1F7);
pub const GREY: D2D1_COLOR_F = color(0xA3ABBC);
pub const DIM: D2D1_COLOR_F = color(0x3A4152);
pub const BLUE: D2D1_COLOR_F = color(0x569CFF);
const RED: D2D1_COLOR_F = color(0xFF4D4D);

pub struct Painter {
    d2d: ID2D1Factory,
    write: IDWriteFactory,
    wic: IWICImagingFactory,
    canvas: Option<(IWICBitmap, ID2D1RenderTarget, u32, u32)>,
    /// Program icons, read once: grey for muted, then the real one.
    icons: HashMap<String, Option<(IWICBitmapSource, IWICBitmapSource)>>,
    /// The cover and the track it belongs to.
    cover: Option<(String, Option<IWICBitmapSource>)>,
}

impl Painter {
    pub fn new() -> Result<Self> {
        crate::audio::enumerator()?; // Starts COM on this thread.
        unsafe {
            Ok(Self {
                d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
                canvas: None,
                icons: HashMap::new(),
                cover: None,
            })
        }
    }

    fn target(&self) -> &ID2D1RenderTarget {
        &self.canvas.as_ref().expect("begin() comes first").1
    }

    pub fn begin(&mut self, width: u32, height: u32) -> Result<()> {
        unsafe {
            if self.canvas.as_ref().is_none_or(|c| (c.2, c.3) != (width, height)) {
                let bitmap = self.wic.CreateBitmap(width, height, &GUID_WICPixelFormat32bppPRGBA, WICBitmapCacheOnLoad)?;
                let target = self.d2d.CreateWicBitmapRenderTarget(&bitmap, &D2D1_RENDER_TARGET_PROPERTIES::default())?;
                self.canvas = Some((bitmap, target, width, height));
            }
            let target = self.target();
            target.BeginDraw();
            target.Clear(Some(&BACK));
            Ok(())
        }
    }

    /// The finished picture, as RGBA.
    pub fn finish(&mut self) -> Result<Vec<u8>> {
        let (bitmap, target, width, height) = self.canvas.as_ref().expect("begin() comes first");
        let mut pixels = vec![0; *width as usize * *height as usize * 4];
        unsafe {
            target.EndDraw(None, None)?;
            bitmap.CopyPixels(std::ptr::null(), width * 4, &mut pixels)?;
        }
        Ok(pixels)
    }

    pub fn clip(&self, rect: Rect) {
        unsafe { self.target().PushAxisAlignedClip(&rect.d2d(), D2D1_ANTIALIAS_MODE_ALIASED) }
    }
    pub fn unclip(&self) {
        unsafe { self.target().PopAxisAlignedClip() }
    }

    pub fn fill(&self, rect: Rect, round: f32, color: D2D1_COLOR_F) -> Result<()> {
        unsafe {
            let brush = self.target().CreateSolidColorBrush(&color, None)?;
            let shape = D2D1_ROUNDED_RECT { rect: rect.d2d(), radiusX: round, radiusY: round };
            self.target().FillRoundedRectangle(&shape, &brush);
        }
        Ok(())
    }

    pub fn dot(&self, x: f32, y: f32, radius: f32, color: D2D1_COLOR_F) -> Result<()> {
        self.fill(Rect::new(x - radius, y - radius, radius * 2.0, radius * 2.0), radius, color)
    }

    /// One line, cut with "…" when too long.
    pub fn text(&self, text: &str, rect: Rect, size: f32, color: D2D1_COLOR_F, centred: bool) -> Result<()> {
        self.write_in(w!("Segoe UI"), text, rect, size, color, centred)
    }

    /// One of Windows' own symbols.
    pub fn symbol(&self, symbol: &str, rect: Rect, color: D2D1_COLOR_F) -> Result<()> {
        self.write_in(w!("Segoe MDL2 Assets"), symbol, rect, rect.h * 0.9, color, true)
    }

    fn write_in(&self, font: PCWSTR, text: &str, rect: Rect, size: f32, color: D2D1_COLOR_F, centred: bool) -> Result<()> {
        unsafe {
            let format = self.write.CreateTextFormat(
                font, None, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL, size, w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            if centred {
                format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            }
            let dots = self.write.CreateEllipsisTrimmingSign(&format)?;
            let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
            format.SetTrimming(&trim, &dots)?;
            let brush = self.target().CreateSolidColorBrush(&color, None)?;
            let text: Vec<u16> = text.encode_utf16().collect();
            self.target().DrawText(&text, &format, &rect.d2d(), &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL);
        }
        Ok(())
    }

    fn shape(&self, points: &[(f32, f32)], color: D2D1_COLOR_F) -> Result<()> {
        unsafe {
            let path = self.d2d.CreatePathGeometry()?;
            let sink = path.Open()?;
            let at = |&(x, y): &(f32, f32)| Vector2 { x, y };
            sink.BeginFigure(at(&points[0]), D2D1_FIGURE_BEGIN_FILLED);
            for point in &points[1..] {
                sink.AddLine(at(point));
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            let brush = self.target().CreateSolidColorBrush(&color, None)?;
            self.target().FillGeometry(&path, &brush, None);
        }
        Ok(())
    }

    pub fn button(&self, rect: Rect, button: Button, playing: bool) -> Result<()> {
        let (x, y, r) = (rect.x + rect.w / 2.0, rect.y + rect.h / 2.0, rect.w * 0.24);
        match button {
            Button::Play => {
                self.dot(x, y, rect.w * 0.46, BLUE)?;
                if playing {
                    for side in [-0.75, 0.2] {
                        self.fill(Rect::new(x + side * r, y - r * 0.85, r * 0.55, r * 1.7), 2.0, BACK)?;
                    }
                    Ok(())
                } else {
                    self.shape(&[(x - r * 0.6, y - r), (x - r * 0.6, y + r), (x + r * 1.1, y)], BACK)
                }
            }
            Button::Previous | Button::Next => {
                let way = if button == Button::Next { 1.0 } else { -1.0 };
                self.shape(&[(x - way * r * 0.8, y - r), (x - way * r * 0.8, y + r), (x + way * r * 0.7, y)], WHITE)?;
                let bar = x + way * r * 0.85 - r * 0.15;
                self.fill(Rect::new(bar, y - r, r * 0.3, r * 2.0), 1.0, WHITE)
            }
        }
    }

    fn picture(&self, picture: &IWICBitmapSource, rect: Rect) -> Result<()> {
        unsafe {
            let bitmap = self.target().CreateBitmapFromWicBitmap(picture, None)?;
            self.target().DrawBitmap(&bitmap, Some(&rect.d2d()), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
        }
        Ok(())
    }

    /// Pictures in the format Direct2D draws, shrunk once so drawing them is cheap.
    fn fit(&self, source: &IWICBitmapSource, side: f32) -> Result<IWICBitmapSource> {
        unsafe {
            let (mut w, mut h) = (0, 0);
            source.GetSize(&mut w, &mut h)?;
            let small = self.wic.CreateBitmapScaler()?;
            let side = side.round().max(1.0) as u32;
            small.Initialize(source, side.min(w.max(1)), side.min(h.max(1)), WICBitmapInterpolationModeFant)?;
            let format = self.wic.CreateFormatConverter()?;
            format.Initialize(&small, &GUID_WICPixelFormat32bppPRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            self.wic.CreateBitmapFromSource(&format, WICBitmapCacheOnLoad)?.cast()
        }
    }

    /// The album's cover. A video's preview is wide, not square: that gets the placeholder.
    fn read_cover(&self, side: f32) -> Result<Option<IWICBitmapSource>> {
        let bytes = media::cover()?;
        unsafe {
            let stream = self.wic.CreateStream()?;
            stream.InitializeFromMemory(&bytes)?;
            let picture = self.wic
                .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?
                .GetFrame(0)?;
            let (mut w, mut h) = (0, 0);
            picture.GetSize(&mut w, &mut h)?;
            let square = w > 0 && h > 0 && w.abs_diff(h) * 10 <= w.max(h);
            Ok(if square { Some(self.fit(&picture.cast()?, side)?) } else { None })
        }
    }

    pub fn cover(&mut self, rect: Rect, track: &Track) -> Result<()> {
        let key = format!("{}\n{}\n{}", track.title, track.artist, rect.w);
        // Programs often publish the cover a moment after the title: look again until there is one.
        if self.cover.as_ref().is_none_or(|(k, c)| *k != key || c.is_none()) {
            let cover = self.read_cover(rect.w).ok().flatten();
            self.cover = Some((key, cover));
        }
        if let Some((_, Some(cover))) = &self.cover {
            return self.picture(cover, rect);
        }
        self.fill(rect, rect.w * 0.06, DIM)?;
        // A note.
        let (x, y, u) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5, rect.w * 0.1);
        self.dot(x - u * 1.2, y + u * 1.6, u * 0.8, GREY)?;
        self.dot(x + u * 1.2, y + u * 1.1, u * 0.8, GREY)?;
        self.fill(Rect::new(x - u * 0.7, y - u * 1.9, u * 0.3, u * 3.5), 0.0, GREY)?;
        self.fill(Rect::new(x + u * 1.7, y - u * 2.4, u * 0.3, u * 3.5), 0.0, GREY)?;
        self.shape(&[(x - u * 0.7, y - u * 1.9), (x + u * 2.0, y - u * 2.4), (x + u * 2.0, y - u * 1.5), (x - u * 0.7, y - u)], GREY)
    }

    pub fn icon(&mut self, program: &str, rect: Rect, grey: bool) -> Result<()> {
        // The same program's icon comes in two sizes.
        let key = format!("{program}\n{}", rect.w);
        if !self.icons.contains_key(&key) {
            // Without its own: Windows' icon for programs.
            let icon = self.read_icon(program, 0, rect.w).or_else(|_| self.read_icon("shell32.dll", 2, rect.w));
            let pair = icon.and_then(|icon| Ok((self.grey(&icon)?, icon))).ok();
            self.icons.insert(key.clone(), pair);
        }
        match self.icons.get(&key) {
            Some(Some((faded, icon))) => self.picture(if grey { faded } else { icon }, rect),
            _ => self.fill(rect, rect.w * 0.2, DIM),
        }
    }

    /// The icon of anything Windows can open: an app of any kind, a file or a folder. False without one.
    pub fn picture_of(&mut self, what: &str, rect: Rect) -> Result<bool> {
        self.kept(what, rect, Self::read_picture_of)
    }

    /// A picture file. False when it is gone.
    pub fn picture_file(&mut self, path: &str, rect: Rect) -> Result<bool> {
        self.kept(path, rect, |p, path, side| unsafe {
            let path = HSTRING::from(path);
            let file = p.wic.CreateDecoderFromFilename(PCWSTR(path.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)?;
            p.fit(&file.GetFrame(0)?.cast()?, side)
        })
    }

    fn kept(&mut self, what: &str, rect: Rect, read: fn(&Self, &str, f32) -> Result<IWICBitmapSource>) -> Result<bool> {
        let key = format!("{what}\n{}", rect.w);
        if !self.icons.contains_key(&key) {
            let icon = read(self, what, rect.w).ok().map(|icon| (icon.clone(), icon));
            self.icons.insert(key.clone(), icon);
        }
        match self.icons.get(&key) {
            Some(Some((_, icon))) => self.picture(icon, rect).map(|()| true),
            _ => Ok(false),
        }
    }

    fn read_picture_of(&self, what: &str, side: f32) -> Result<IWICBitmapSource> {
        unsafe {
            let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(what), None)?;
            let size = side.round().max(1.0) as i32;
            let icon = item.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY)?;
            let picture = self.wic
                .CreateBitmapFromHBITMAP(icon, Default::default(), WICBitmapUsePremultipliedAlpha)
                .and_then(|p| self.fit(&p.cast()?, side));
            let _ = DeleteObject(icon.into());
            picture
        }
    }

    fn read_icon(&self, file: &str, index: i32, side: f32) -> Result<IWICBitmapSource> {
        unsafe {
            let mut icon = HICON::default();
            SHDefExtractIconW(&HSTRING::from(file), index, 0, Some(&mut icon), None, 256).ok()?;
            let picture = self.wic.CreateBitmapFromHICON(icon).and_then(|p| self.fit(&p.cast()?, side));
            let _ = DestroyIcon(icon);
            picture
        }
    }

    /// The same picture without colour and half as bright.
    fn grey(&self, source: &IWICBitmapSource) -> Result<IWICBitmapSource> {
        unsafe {
            let (mut w, mut h) = (0, 0);
            source.GetSize(&mut w, &mut h)?;
            let mut pixels = vec![0u8; (w * h * 4) as usize];
            source.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
            for p in pixels.chunks_exact_mut(4) {
                let light = ((p[0] as u32 * 3 + p[1] as u32 * 6 + p[2] as u32) / 20) as u8;
                (p[0], p[1], p[2], p[3]) = (light, light, light, p[3] / 2 + p[3] % 2);
            }
            self.wic.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppPRGBA, w * 4, &pixels)?.cast()
        }
    }

    pub fn speaker(&self, rect: Rect, color: D2D1_COLOR_F) -> Result<()> {
        let (x, y, u) = (rect.x, rect.y + rect.h / 2.0, rect.w / 10.0);
        self.fill(Rect::new(x + u * 0.8, y - u * 1.7, u * 2.4, u * 3.4), u * 0.4, color)?;
        self.shape(&[(x + u * 2.2, y - u * 1.7), (x + u * 5.2, y - u * 4.0), (x + u * 5.2, y + u * 4.0), (x + u * 2.2, y + u * 1.7)], color)?;
        self.fill(Rect::new(x + u * 6.3, y - u * 1.5, u * 0.9, u * 3.0), u * 0.45, color)?;
        self.fill(Rect::new(x + u * 8.2, y - u * 2.9, u * 0.9, u * 5.8), u * 0.45, color)
    }

    /// The red line of something muted, with a dark edge so it shows on any icon.
    pub fn strike(&self, rect: Rect) -> Result<()> {
        self.strike_in(rect, BACK, RED)
    }

    pub fn strike_in(&self, rect: Rect, edge: D2D1_COLOR_F, line: D2D1_COLOR_F) -> Result<()> {
        for (half, color) in [(rect.w * 0.09, edge), (rect.w * 0.05, line)] {
            let (l, t, r, b) = (rect.x, rect.y, rect.right(), rect.bottom());
            self.shape(&[(l - half, t + half), (l + half, t - half), (r + half, b - half), (r - half, b + half)], color)?;
        }
        Ok(())
    }
}
