//! How the window looks: Windows' own fonts and icons, cards and switches.
use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak, Frame, Margin, Response, RichText,
    Sense, Stroke, StrokeKind, Theme, Ui, Vec2, WidgetInfo, WidgetText, accesskit::Role, vec2,
};

pub const TABLET: &str = "\u{E70A}";
pub const PHONE: &str = "\u{E8EA}";
pub const PC: &str = "\u{E7F4}";
pub const ADD: &str = "\u{E710}";
pub const MORE: &str = "\u{E712}";
pub const BACK: &str = "\u{E72B}";
pub const COPY: &str = "\u{E8C8}";
pub const POWER: &str = "\u{E7E8}";
pub const DELETE: &str = "\u{E74D}";
pub const UP: &str = "\u{E70E}";
pub const GRIP: &str = "\u{E76F}";
pub const KEYBOARD: &str = "\u{E765}";
pub const SHARE: &str = "\u{E72D}";
pub const EDIT: &str = "\u{E70F}";

pub struct Palette {
    back: Color32,
    card: Color32,
    line: Color32,
    pub button: Color32,
    hover: Color32,
    pub text: Color32,
    pub quiet: Color32,
    pub accent: Color32,
    on_accent: Color32,
    good: Color32,
    good_back: Color32,
    pub bad: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

const DARK: Palette = Palette {
    back: rgb(0x1B1B1E),
    card: rgb(0x28282C),
    line: rgb(0x38383E),
    button: rgb(0x37373D),
    hover: rgb(0x434349),
    text: rgb(0xF2F2F4),
    quiet: rgb(0xADADB7),
    accent: rgb(0x62B0FF),
    on_accent: rgb(0x08182A),
    good: rgb(0x7ADBA3),
    good_back: rgb(0x1E3B2B),
    bad: rgb(0xFFA198),
};
const LIGHT: Palette = Palette {
    back: rgb(0xF3F3F6),
    card: rgb(0xFFFFFF),
    line: rgb(0xE1E1E6),
    button: rgb(0xEDEDF1),
    hover: rgb(0xE1E1E7),
    text: rgb(0x1B1B1F),
    quiet: rgb(0x5D5D67),
    accent: rgb(0x0A63C6),
    on_accent: rgb(0xFFFFFF),
    good: rgb(0x0E6539),
    good_back: rgb(0xD8F1E2),
    bad: rgb(0xB3261E),
};

pub fn palette(ui: &Ui) -> &'static Palette {
    if ui.visuals().dark_mode { &DARK } else { &LIGHT }
}

/// The heavier letters, for names and headings.
fn strong() -> FontFamily {
    FontFamily::Name("strong".into())
}

pub fn set_up(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut families = [(FontFamily::Proportional, "segoeui.ttf"), (strong(), "seguisb.ttf")];
    let usual = fonts.families[&FontFamily::Proportional].clone();
    // Windows 11's icons, else Windows 10's.
    let icons = ["SegoeIcons.ttf", "segmdl2.ttf"].into_iter().find(|name| load(&mut fonts, name));
    for (family, file) in &mut families {
        let mut names = usual.clone();
        if let Some(icons) = icons {
            names.insert(0, icons.to_string());
        }
        if load(&mut fonts, file) {
            names.insert(0, file.to_string());
        }
        fonts.families.insert(family.clone(), names);
    }
    ctx.set_fonts(fonts);
    for (theme, p) in [(Theme::Dark, &DARK), (Theme::Light, &LIGHT)] {
        ctx.style_mut_of(theme, |style| {
            for (kind, size) in [
                (egui::TextStyle::Body, 14.0),
                (egui::TextStyle::Button, 14.0),
                (egui::TextStyle::Small, 12.0),
                (egui::TextStyle::Monospace, 14.0),
            ] {
                style.text_styles.get_mut(&kind).unwrap().size = size;
            }
            style.spacing.item_spacing = vec2(8.0, 8.0);
            style.spacing.button_padding = vec2(12.0, 6.0);
            style.spacing.interact_size.y = 30.0;
            let v = &mut style.visuals;
            (v.panel_fill, v.extreme_bg_color) = (p.back, p.back);
            (v.selection.bg_fill, v.selection.stroke.color) = (p.accent, p.on_accent);
            v.slider_trailing_fill = true;
            v.weak_text_color = Some(p.quiet);
            v.widgets.noninteractive.bg_stroke.color = p.line;
            v.widgets.noninteractive.fg_stroke.color = p.text;
            for (widget, fill) in [
                (&mut v.widgets.inactive, p.button),
                (&mut v.widgets.hovered, p.hover),
                (&mut v.widgets.active, p.hover),
            ] {
                (widget.bg_fill, widget.weak_bg_fill, widget.expansion) = (fill, fill, 0.0);
                (widget.fg_stroke.color, widget.corner_radius) = (p.text, CornerRadius::same(8));
                widget.bg_stroke = Stroke::NONE;
            }
        });
    }
}

fn load(fonts: &mut FontDefinitions, file: &str) -> bool {
    let folder = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let data = std::fs::read(std::path::Path::new(&folder).join("Fonts").join(file));
    // Windows' icons sit higher than its letters.
    let y_offset_factor = if file.starts_with("segoeui") || file.starts_with("seguisb") { 0.0 } else { 0.14 };
    let tweak = FontTweak { y_offset_factor, ..Default::default() };
    data.map(|data| fonts.font_data.insert(file.into(), FontData::from_owned(data).tweak(tweak).into())).is_ok()
}

/// A code for the camera, one number per row of dots.
pub fn code(ui: &mut Ui, rows: &[u64], about: &str) {
    const DOT: f32 = 5.0;
    let count = rows.len();
    // Cameras need four empty dots around it.
    let (rect, response) = ui.allocate_exact_size(Vec2::splat((count + 8) as f32 * DOT), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, about));
    ui.painter().rect_filled(rect, 8.0, Color32::WHITE);
    for (y, row) in rows.iter().enumerate() {
        for x in (0..count).filter(|x| row >> (count - 1 - x) & 1 == 1) {
            let at = rect.min + vec2((x + 4) as f32, (y + 4) as f32) * DOT;
            ui.painter().rect_filled(egui::Rect::from_min_size(at, Vec2::splat(DOT)), 0.0, Color32::BLACK);
        }
    }
}

/// One of many small choices: a color, or a symbol. True when clicked.
pub fn pick(ui: &mut Ui, color: Option<u32>, symbol: &str, on: bool, name: &str) -> bool {
    let p = palette(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, name));
    let fill = color.map_or(if response.hovered() { p.hover } else { p.button }, rgb);
    ui.painter().rect_filled(rect, 8.0, fill);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, symbol, FontId::proportional(17.0), p.text);
    if on {
        ui.painter().rect_stroke(rect.expand(1.0), 9.0, Stroke::new(2.0, p.accent), StrokeKind::Outside);
    }
    focus(ui, &response, rect.expand(2.0), 11.0);
    response.on_hover_text(name).clicked()
}

pub fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).family(strong()).size(22.0));
}

pub fn name(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).family(strong()).size(16.0)).truncate());
}

/// A small heading above a card.
pub fn section(ui: &mut Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(text).family(strong()).size(13.0).color(palette(ui).quiet));
}

/// Explanations under what they explain.
pub fn note(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).size(12.0).color(palette(ui).quiet));
}

pub fn card<R>(ui: &mut Ui, marked: bool, content: impl FnOnce(&mut Ui) -> R) -> R {
    let p = palette(ui);
    Frame::new()
        .fill(p.card)
        .stroke(Stroke::new(1.0, if marked { p.accent } else { p.line }))
        .corner_radius(14)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui)
        })
        .inner
}

/// Something on the left and something at the right edge.
pub fn row<R>(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui) -> R) -> R {
    let size = vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let result = right(ui);
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), left);
        result
    })
    .inner
}

pub fn pill(ui: &mut Ui, text: &str, good: bool) {
    let p = palette(ui);
    let (color, back) = if good { (p.good, p.good_back) } else { (p.quiet, p.button) };
    Frame::new().fill(back).corner_radius(12).inner_margin(Margin::symmetric(10, 3)).show(ui, |ui| {
        ui.label(RichText::new(text).size(12.0).color(color));
    });
}

/// The one button a card is about.
pub fn main_button(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui);
    ui.add(egui::Button::new(RichText::new(text).color(p.on_accent)).fill(p.accent))
}

fn focus(ui: &Ui, response: &Response, rect: egui::Rect, round: f32) {
    if response.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), round, Stroke::new(2.0, palette(ui).text), StrokeKind::Outside);
    }
}

/// A line with a switch at its end; all of it can be clicked. True when it was.
pub fn switch(ui: &mut Ui, on: &mut bool, text: &str, about: &str) -> bool {
    const SIZE: Vec2 = vec2(40.0, 20.0);
    let p = palette(ui);
    let wrap = ui.available_width() - SIZE.x - 12.0;
    let lay = |ui: &Ui, text: &str, size, color| {
        let text = WidgetText::from(RichText::new(text).size(size).color(color));
        text.into_galley(ui, Some(egui::TextWrapMode::Wrap), wrap, FontId::proportional(size))
    };
    let (head, body) = (lay(ui, text, 14.0, p.text), lay(ui, about, 12.0, p.quiet));
    let below = if about.is_empty() { 0.0 } else { body.size().y + 1.0 };
    let size = vec2(ui.available_width(), (head.size().y + below).max(24.0));
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let state = *on;
    response.widget_info(|| WidgetInfo::selected(Role::Switch, ui.is_enabled(), state, text));
    let mut at = rect.left_top();
    at.y += (rect.height() - head.size().y - below) / 2.0;
    let height = head.size().y;
    ui.painter().galley(at, head, p.text);
    if below > 0.0 {
        ui.painter().galley(at + vec2(0.0, height + 1.0), body, p.quiet);
    }
    let track = egui::Rect::from_center_size(egui::pos2(rect.right() - SIZE.x / 2.0, rect.center().y), SIZE);
    let slid = ui.ctx().animate_bool(response.id, state);
    let round = SIZE.y / 2.0;
    if state {
        ui.painter().rect_filled(track, round, p.accent);
    } else {
        let color = if response.hovered() { p.text } else { p.quiet };
        ui.painter().rect_stroke(track, round, Stroke::new(1.0, color), StrokeKind::Inside);
    }
    let x = egui::lerp(track.left() + round..=track.right() - round, slid);
    let knob = if state { p.on_accent } else { p.quiet };
    ui.painter().circle_filled(egui::pos2(x, track.center().y), if response.hovered() { 7.0 } else { 6.0 }, knob);
    focus(ui, &response, track, round + 2.0);
    response.clicked()
}

/// Choices side by side, `beside` in a line, one of them on. The clicked one.
pub fn choices(ui: &mut Ui, names: &[String], beside: usize, on: Option<usize>) -> Option<usize> {
    let p = palette(ui);
    let mut clicked = None;
    for (line, names) in names.chunks(beside).enumerate() {
        ui.columns(names.len(), |columns| {
            for (i, (ui, name)) in columns.iter_mut().zip(names).enumerate() {
                let i = line * beside + i;
                let on = on == Some(i);
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
                response.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, name));
                let (fill, color) = match (on, response.hovered()) {
                    (true, _) => (p.accent, p.on_accent),
                    (false, true) => (p.hover, p.text),
                    (false, false) => (p.button, p.text),
                };
                ui.painter().rect_filled(rect, 8.0, fill);
                let text = WidgetText::from(RichText::new(name).color(color));
                let wrap = egui::TextWrapMode::Truncate;
                let text = text.into_galley(ui, Some(wrap), rect.width() - 16.0, FontId::proportional(14.0));
                ui.painter().galley(rect.center() - text.size() / 2.0, text, color);
                focus(ui, &response, rect, 10.0);
                if response.clicked() {
                    clicked = Some(i);
                }
            }
        });
    }
    clicked
}
