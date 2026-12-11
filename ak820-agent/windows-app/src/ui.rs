//! The window (plans/WINDOWS-INSTALLER-PLAN.md, "The window"): plain Win32,
//! one fixed-width window, drawn with Direct2D and DirectWrite as the Mac
//! app's SwiftUI draws: a header with the bunny, the name, the agent's state
//! and its switch; two rounded groups of menu-like rows, each an icon on a
//! small coloured tile, a label and a value; the log and help links under
//! them. Icons come from Windows' own icon font (Segoe Fluent Icons, or
//! Segoe MDL2 Assets on Windows 10), as the Mac's come from SF Symbols:
//! nothing to ship, and they follow the system's look. Light and dark follow
//! the system's app theme.

use std::cell::RefCell;

use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Brush, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1StrokeStyle,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_EXTEND_MODE_CLAMP, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_GAMMA_2_2,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TEXT_METRICS, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::Vector2;

/// What can be clicked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hit {
    Toggle,
    Repair,
    Check,
    Install,
    /// The Firmware row's button: the firmware update's window.
    Firmware,
    /// The Keyboard row's button: the keyboard's settings window.
    Settings,
    Editor,
    GifEditor,
    SyncClock,
    OpenLog,
    Help,
}

/// What the window draws, built by the app from its last observation.
#[derive(Clone, Debug, Default)]
pub struct View {
    pub status: String,
    pub on: bool,
    pub toggle_enabled: bool,
    /// Banners above the rows, in order (the preflight's findings, a failure).
    pub warnings: Vec<String>,
    pub repair: bool,
    pub keyboard: String,
    /// The Keyboard row's Settings button (the agent switched on).
    pub settings_button: bool,
    pub now_playing: Option<(bool, String, String)>,
    pub clock: String,
    pub lighting: String,
    pub firmware: String,
    /// The Firmware row's button ("Update to v0.6.1…", "Updating…",
    /// "Finish…"), opening the firmware window.
    pub firmware_button: Option<String>,
    pub healthy: Option<bool>,
    pub bluetooth: String,
    pub updates: String,
    pub update_button: Option<(&'static str, Hit)>,
    /// Why the last check or install failed, whole: wrapped under the row.
    pub update_detail: Option<String>,
}

pub const CLASS: PCWSTR = w!("AK820AgentWindow");
pub const WM_APP_REFRESH: u32 = WM_APP + 1;
pub const TITLE: PCWSTR = w!("AK820 Agent");

// Layout, in device-independent pixels.
const WIDTH: f32 = 380.0;
const PAD: f32 = 16.0;
const ROW_H: f32 = 38.0;
const TILE: f32 = 24.0;
const ICON: f32 = 44.0;

#[derive(Clone, Copy)]
pub(crate) struct Color(pub f32, pub f32, pub f32, pub f32);

impl Color {
    pub(crate) const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
    }
    pub(crate) const fn a(self, a: f32) -> Color {
        Color(self.0, self.1, self.2, a)
    }
    pub(crate) fn d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.0, g: self.1, b: self.2, a: self.3 }
    }
    pub(crate) fn lighter(self, k: f32) -> Color {
        Color(self.0 + (1.0 - self.0) * k, self.1 + (1.0 - self.1) * k, self.2 + (1.0 - self.2) * k, self.3)
    }
}

// The Mac's system tints, so both apps' rows read alike.
pub(crate) const BLUE: Color = Color::rgb(0x0A, 0x84, 0xFF);
pub(crate) const PINK: Color = Color::rgb(0xFF, 0x37, 0x5F);
pub(crate) const ORANGE: Color = Color::rgb(0xFF, 0x9F, 0x0A);
pub(crate) const GREEN: Color = Color::rgb(0x30, 0xD1, 0x58);
pub(crate) const RED: Color = Color::rgb(0xFF, 0x45, 0x3A);
pub(crate) const INDIGO: Color = Color::rgb(0x5E, 0x5C, 0xE6);
pub(crate) const GRAY: Color = Color::rgb(0x8E, 0x8E, 0x93);

pub(crate) struct Palette {
    pub(crate) bg: Color,
    pub(crate) group: Color,
    pub(crate) border: Color,
    pub(crate) text: Color,
    pub(crate) secondary: Color,
    pub(crate) hairline: Color,
    pub(crate) warning: Color,
    pub(crate) accent: Color,
    pub(crate) button: Color,
    pub(crate) button_hover: Color,
}

pub(crate) fn palette(dark: bool, accent: Color) -> Palette {
    if dark {
        Palette {
            bg: Color::rgb(0x20, 0x20, 0x20),
            group: Color::rgb(0x2B, 0x2B, 0x2B),
            border: Color(1.0, 1.0, 1.0, 0.07),
            text: Color::rgb(0xFF, 0xFF, 0xFF),
            secondary: Color::rgb(0xA8, 0xA8, 0xA8),
            hairline: Color(1.0, 1.0, 1.0, 0.07),
            warning: ORANGE,
            accent,
            button: Color(1.0, 1.0, 1.0, 0.07),
            button_hover: Color(1.0, 1.0, 1.0, 0.12),
        }
    } else {
        Palette {
            bg: Color::rgb(0xF3, 0xF3, 0xF3),
            group: Color::rgb(0xFF, 0xFF, 0xFF),
            border: Color(0.0, 0.0, 0.0, 0.08),
            text: Color::rgb(0x1A, 0x1A, 0x1A),
            secondary: Color::rgb(0x60, 0x60, 0x60),
            hairline: Color(0.0, 0.0, 0.0, 0.07),
            warning: Color::rgb(0xB5, 0x52, 0x00),
            accent,
            button: Color(0.0, 0.0, 0.0, 0.04),
            button_hover: Color(0.0, 0.0, 0.0, 0.08),
        }
    }
}

/// The system's app theme: `AppsUseLightTheme` 0 is dark.
pub fn system_dark() -> bool {
    read_dword("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", "AppsUseLightTheme") == Some(0)
}

/// The accent as Windows draws its own controls: the system accent
/// palette's Light 2 on dark, Dark 1 on light (`Explorer\Accent\
/// AccentPalette`, eight RGBA shades from Light 3 to Dark 3). The raw
/// `AccentColor` can be far too dark to read on a dark window (JD's purple,
/// 12-07). Windows 11's default blues when the palette can't be read.
pub(crate) fn accent(dark: bool) -> Color {
    let i = if dark { 1 } else { 4 };
    match read_binary("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent", "AccentPalette") {
        Some(p) if p.len() >= 32 => Color::rgb(p[i * 4], p[i * 4 + 1], p[i * 4 + 2]),
        _ if dark => Color::rgb(0x99, 0xEB, 0xFF),
        _ => Color::rgb(0x00, 0x5F, 0xB8),
    }
}

fn read_binary(key: &str, value: &str) -> Option<Vec<u8>> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY};
    let k: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
    let v: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
    let mut data = vec![0u8; 64];
    let mut size = data.len() as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(v.as_ptr()),
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr() as *mut _),
            Some(&mut size),
        )
    };
    r.is_ok().then(|| {
        data.truncate(size as usize);
        data
    })
}

pub fn read_dword(key: &str, value: &str) -> Option<u32> {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let k: Vec<u16> = key.encode_utf16().chain(Some(0)).collect();
    let v: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
    let mut data = 0u32;
    let mut size = 4u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(k.as_ptr()),
            PCWSTR(v.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut _),
            Some(&mut size),
        )
    };
    r.is_ok().then_some(data)
}

struct Formats {
    title: IDWriteTextFormat,
    body: IDWriteTextFormat,
    value: IDWriteTextFormat,
    small: IDWriteTextFormat,
    small_wrap: IDWriteTextFormat,
    glyph: IDWriteTextFormat,
    glyph_small: IDWriteTextFormat,
    button: IDWriteTextFormat,
    link: IDWriteTextFormat,
    link_right: IDWriteTextFormat,
}

struct Window {
    hwnd: HWND,
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    rt: Option<ID2D1HwndRenderTarget>,
    icon: Option<ID2D1Bitmap>,
    fmt: Option<Formats>,
    view: View,
    hits: Vec<(D2D_RECT_F, Hit)>,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    height: f32,
    dark: bool,
    on_event: Option<Box<dyn Fn(Event)>>,
    /// Events that arrived while the handler was running (a dialog's
    /// nested loop), replayed after it.
    deferred: Vec<Event>,
}

/// What the window tells the app.
#[derive(Clone, Copy, Debug)]
pub enum Event {
    Hit(Hit),
    /// A worker posted `WM_APP_REFRESH`: rebuild the view.
    Refresh,
    /// The window was asked to close: the app decides when (never in the
    /// middle of a switch; codex, the code's review, 6).
    Close,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

pub(crate) fn family_exists(dw: &IDWriteFactory, name: &str) -> bool {
    let mut coll = None;
    if unsafe { dw.GetSystemFontCollection(&mut coll, false) }.is_err() {
        return false;
    }
    let Some(coll) = coll else { return false };
    let n: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    let mut index = 0u32;
    let mut exists = false.into();
    unsafe { coll.FindFamilyName(PCWSTR(n.as_ptr()), &mut index, &mut exists) }.is_ok() && exists.as_bool()
}

fn make_formats(dw: &IDWriteFactory) -> windows::core::Result<Formats> {
    let text_family = if family_exists(dw, "Segoe UI Variable Text") { "Segoe UI Variable Text" } else { "Segoe UI" };
    let icon_family = if family_exists(dw, "Segoe Fluent Icons") { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" };
    let tf: Vec<u16> = text_family.encode_utf16().chain(Some(0)).collect();
    let icf: Vec<u16> = icon_family.encode_utf16().chain(Some(0)).collect();
    let make = |family: &[u16], weight: DWRITE_FONT_WEIGHT, size: f32| -> windows::core::Result<IDWriteTextFormat> {
        unsafe {
            dw.CreateTextFormat(
                PCWSTR(family.as_ptr()),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )
        }
    };
    let one_line = |f: &IDWriteTextFormat, align| -> windows::core::Result<()> {
        unsafe {
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetTextAlignment(align)?;
            let sign = dw.CreateEllipsisTrimmingSign(f)?;
            let trim = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            f.SetTrimming(&trim, &sign)?;
        }
        Ok(())
    };
    let title = make(&tf, DWRITE_FONT_WEIGHT_SEMI_BOLD, 16.0)?;
    one_line(&title, DWRITE_TEXT_ALIGNMENT_LEADING)?;
    let body = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 14.0)?;
    one_line(&body, DWRITE_TEXT_ALIGNMENT_LEADING)?;
    let value = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 14.0)?;
    one_line(&value, DWRITE_TEXT_ALIGNMENT_TRAILING)?;
    let small = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 12.5)?;
    one_line(&small, DWRITE_TEXT_ALIGNMENT_LEADING)?;
    let small_wrap = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 12.5)?;
    unsafe { small_wrap.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)? };
    let glyph = make(&icf, DWRITE_FONT_WEIGHT_NORMAL, 13.0)?;
    one_line(&glyph, DWRITE_TEXT_ALIGNMENT_CENTER)?;
    let glyph_small = make(&icf, DWRITE_FONT_WEIGHT_NORMAL, 10.0)?;
    one_line(&glyph_small, DWRITE_TEXT_ALIGNMENT_CENTER)?;
    let button = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 12.5)?;
    one_line(&button, DWRITE_TEXT_ALIGNMENT_CENTER)?;
    let link = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 13.0)?;
    one_line(&link, DWRITE_TEXT_ALIGNMENT_LEADING)?;
    let link_right = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 13.0)?;
    one_line(&link_right, DWRITE_TEXT_ALIGNMENT_TRAILING)?;
    Ok(Formats { title, body, value, small, small_wrap, glyph, glyph_small, button, link, link_right })
}

pub(crate) fn rect(l: f32, t: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: l, top: t, right: l + w, bottom: t + h }
}

pub(crate) fn inside(r: &D2D_RECT_F, x: f32, y: f32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// The text's width and height in a format, laid out within `max_w`.
pub(crate) fn measure(dw: &IDWriteFactory, f: &IDWriteTextFormat, s: &str, max_w: f32) -> (f32, f32) {
    let t = wide(s);
    let Ok(layout) = (unsafe { dw.CreateTextLayout(&t, f, max_w, 10_000.0) }) else { return (0.0, 0.0) };
    let mut m = DWRITE_TEXT_METRICS::default();
    if unsafe { layout.GetMetrics(&mut m) }.is_err() {
        return (0.0, 0.0);
    }
    (m.widthIncludingTrailingWhitespace, m.height)
}

/// Draw, recording the hit regions; returns the height the content needs.
fn paint(win: &mut Window) -> windows::core::Result<f32> {
    let Some(rt) = win.rt.clone() else { return Ok(win.height) };
    let Some(fmt) = win.fmt.as_ref() else { return Ok(win.height) };
    let pal = palette(win.dark, accent(win.dark));
    let view = &win.view;
    let dw = &win.dw;
    let mut hits = Vec::new();
    let brush = |c: Color| unsafe { rt.CreateSolidColorBrush(&c.d2d(), None) };
    let text = |s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, c: Color| -> windows::core::Result<()> {
        let b = brush(c)?;
        let t = wide(s);
        unsafe { rt.DrawText(&t, f, &r, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL) };
        Ok(())
    };
    let round = |r: D2D_RECT_F, radius: f32, c: Color| -> windows::core::Result<()> {
        let b = brush(c)?;
        unsafe { rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &b) };
        Ok(())
    };
    let outline = |r: D2D_RECT_F, radius: f32, c: Color| -> windows::core::Result<()> {
        let b = brush(c)?;
        let inset = D2D_RECT_F { left: r.left + 0.5, top: r.top + 0.5, right: r.right - 0.5, bottom: r.bottom - 0.5 };
        unsafe {
            rt.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: inset, radiusX: radius, radiusY: radius },
                &b,
                1.0,
                None::<&ID2D1StrokeStyle>,
            )
        };
        Ok(())
    };
    // A tile with a top-lit gradient, as the Mac's `tint.gradient`.
    let tile = |r: D2D_RECT_F, c: Color| -> windows::core::Result<()> {
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: c.lighter(0.18).d2d() },
            D2D1_GRADIENT_STOP { position: 1.0, color: c.d2d() },
        ];
        let coll = unsafe { rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)? };
        let g = unsafe {
            rt.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { X: r.left, Y: r.top },
                    endPoint: Vector2 { X: r.left, Y: r.bottom },
                },
                None,
                &coll,
            )?
        };
        let b: ID2D1Brush = g.cast()?;
        unsafe { rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: 6.0, radiusY: 6.0 }, &b) };
        Ok(())
    };
    let button = |label: &str, x_right: f32, cy: f32, hit: Hit, hits: &mut Vec<(D2D_RECT_F, Hit)>| -> windows::core::Result<f32> {
        let (w, _) = measure(dw, &fmt.button, label, 200.0);
        let bw = (w + 22.0).ceil();
        let r = rect(x_right - bw, cy - 13.0, bw, 26.0);
        let hot = win.hover == Some(hit);
        round(r, 4.0, if hot { pal.button_hover } else { pal.button })?;
        outline(r, 4.0, pal.border)?;
        text(label, &fmt.button, r, pal.text)?;
        hits.push((r, hit));
        Ok(bw)
    };

    unsafe {
        rt.BeginDraw();
        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        rt.Clear(Some(&pal.bg.d2d()));
    }
    let x0 = PAD;
    let inner = WIDTH - 2.0 * PAD;
    let mut y = PAD;

    // The header: the icon, the name and state, the switch.
    let icon_r = rect(x0, y, ICON, ICON);
    match &win.icon {
        Some(bmp) => unsafe {
            rt.DrawBitmap(bmp, Some(&icon_r), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
        },
        None => tile(icon_r, Color::rgb(0x2F, 0x33, 0x39))?,
    }
    let tx = x0 + ICON + 12.0;
    let toggle_w = 40.0;
    text("AK820 Agent", &fmt.title, rect(tx, y + 2.0, inner - ICON - 12.0 - toggle_w - 8.0, 22.0), pal.text)?;
    text(&view.status, &fmt.small, rect(tx, y + 23.0, inner - ICON - 12.0 - toggle_w - 8.0, 18.0), pal.secondary)?;
    let tr = rect(x0 + inner - toggle_w, y + ICON / 2.0 - 10.0, toggle_w, 20.0);
    let enabled = view.toggle_enabled;
    let alpha = if enabled { 1.0 } else { 0.45 };
    if view.on {
        round(tr, 10.0, pal.accent.a(alpha))?;
        // Windows 11: a dark knob on the light accent in dark mode, white on light
        let knob = if win.dark { Color(0.0, 0.0, 0.0, alpha) } else { Color(1.0, 1.0, 1.0, alpha) };
        round(rect(tr.right - 18.0, tr.top + 2.0, 16.0, 16.0), 8.0, knob)?;
    } else {
        round(tr, 10.0, pal.group.a(alpha))?;
        outline(tr, 10.0, pal.secondary.a(alpha))?;
        round(rect(tr.left + 4.0, tr.top + 4.0, 12.0, 12.0), 6.0, pal.secondary.a(alpha))?;
    }
    if enabled {
        hits.push((D2D_RECT_F { left: tr.left - 6.0, top: tr.top - 8.0, right: tr.right + 6.0, bottom: tr.bottom + 8.0 }, Hit::Toggle));
    }
    y += ICON + 14.0;

    // Warnings, and Repair.
    for wtext in &view.warnings {
        let (_, h) = measure(dw, &fmt.small_wrap, wtext, inner - 22.0);
        text("\u{E7BA}", &fmt.glyph_small, rect(x0, y, 16.0, 18.0), pal.warning)?;
        let b = brush(pal.warning)?;
        let t = wide(wtext);
        unsafe {
            rt.DrawText(&t, &fmt.small_wrap, &rect(x0 + 22.0, y, inner - 22.0, h + 2.0), &b, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL)
        };
        y += h.max(18.0) + 8.0;
    }
    if view.repair {
        button("Repair", x0 + 64.0, y + 13.0, Hit::Repair, &mut hits)?;
        y += 26.0 + 10.0;
    }
    if !view.warnings.is_empty() || view.repair {
        y += 4.0;
    }

    // A group of rows.
    let row = |y: f32, glyph: char, tint: Color, label: &str, value: &str, value_right: f32| -> windows::core::Result<()> {
        let t = rect(x0 + 12.0, y + (ROW_H - TILE) / 2.0, TILE, TILE);
        tile(t, tint)?;
        text(&glyph.to_string(), &fmt.glyph, t, Color(1.0, 1.0, 1.0, 1.0))?;
        let lx = x0 + 12.0 + TILE + 10.0;
        let (lw, _) = measure(dw, &fmt.body, label, 200.0);
        text(label, &fmt.body, rect(lx, y, lw + 2.0, ROW_H), pal.text)?;
        let vx = lx + lw + 12.0;
        text(value, &fmt.value, rect(vx, y, (value_right - vx).max(0.0), ROW_H), pal.secondary)?;
        Ok(())
    };
    let hairline = |y: f32| -> windows::core::Result<()> {
        let b = brush(pal.hairline)?;
        unsafe { rt.FillRectangle(&rect(x0 + 12.0 + TILE + 10.0, y - 0.5, inner - (12.0 + TILE + 10.0), 1.0), &b) };
        Ok(())
    };
    let np_h = match &view.now_playing {
        Some((_, _, artist)) if !artist.is_empty() => 50.0,
        _ => ROW_H,
    };
    let g1 = rect(x0, y, inner, ROW_H * 5.0 + np_h);
    round(g1, 8.0, pal.group)?;
    outline(g1, 8.0, pal.border)?;
    let right = x0 + inner - 12.0;
    let mut kb_right = right;
    if view.settings_button {
        let bw = button("Settings…", right, y + ROW_H / 2.0, Hit::Settings, &mut hits)?;
        kb_right = right - bw - 8.0;
    }
    row(y, '\u{E765}', BLUE, "Keyboard", &view.keyboard, kb_right)?;
    y += ROW_H;
    hairline(y)?;
    // Now playing gets the row's whole width: the title, the artist under it.
    {
        let t = rect(x0 + 12.0, y + (np_h - TILE) / 2.0, TILE, TILE);
        tile(t, PINK)?;
        text("\u{E8D6}", &fmt.glyph, t, Color(1.0, 1.0, 1.0, 1.0))?;
        let lx = x0 + 12.0 + TILE + 10.0;
        match &view.now_playing {
            Some((playing, title, artist)) => {
                let w = right - lx - 22.0;
                if artist.is_empty() {
                    text(title, &fmt.body, rect(lx, y, w, np_h), pal.text)?;
                } else {
                    text(title, &fmt.body, rect(lx, y + 6.0, w, 20.0), pal.text)?;
                    text(artist, &fmt.small, rect(lx, y + 25.0, w, 18.0), pal.secondary)?;
                }
                let g = if *playing { "\u{E768}" } else { "\u{E769}" };
                text(g, &fmt.glyph_small, rect(right - 14.0, y, 14.0, np_h), pal.secondary)?;
            }
            None => text("Nothing playing", &fmt.body, rect(lx, y, right - lx, np_h), pal.secondary)?,
        }
    }
    y += np_h;
    hairline(y)?;
    let clock_right=if view.on { right-button("Sync now",right,y+ROW_H/2.0,Hit::SyncClock,&mut hits)?-8.0 }else{right};
    row(y, '\u{E121}', ORANGE, "Clock", &view.clock, clock_right)?;
    y += ROW_H;
    hairline(y)?;
    let customize_width = button("Customize", right, y + ROW_H / 2.0, Hit::Editor, &mut hits)?;
    row(y, '\u{E146}', INDIGO, "Lighting", &view.lighting, right-customize_width-8.0)?;
    y += ROW_H;
    hairline(y)?;
    let gif_width = button("Edit…", right, y + ROW_H / 2.0, Hit::GifEditor, &mut hits)?;
    row(y, '\u{EB9F}', PINK, "GIF", "Keyboard screen", right-gif_width-8.0)?;
    y += ROW_H;
    hairline(y)?;
    let mut fw_right = right;
    if let Some(label) = &view.firmware_button {
        let bw = button(label, right, y + ROW_H / 2.0, Hit::Firmware, &mut hits)?;
        fw_right = right - bw - 8.0;
    }
    row(y, '\u{E930}', match view.healthy { Some(true) => GREEN, Some(false) => RED, None => GRAY }, "Firmware", &view.firmware, fw_right)?;
    y += ROW_H + 14.0;

    // Why an update check or install failed, whole, wrapped under its row.
    let detail_x = x0 + 12.0 + TILE + 10.0;
    let detail_h = match &view.update_detail {
        Some(d) => measure(dw, &fmt.small_wrap, d, right - detail_x).1.ceil() + 10.0,
        None => 0.0,
    };
    let g2 = rect(x0, y, inner, ROW_H * 2.0 + detail_h);
    round(g2, 8.0, pal.group)?;
    outline(g2, 8.0, pal.border)?;
    row(y, '\u{E702}', INDIGO, "Bluetooth", &view.bluetooth, right)?;
    y += ROW_H;
    hairline(y)?;
    let mut value_right = right;
    if let Some((label, hit)) = view.update_button {
        let bw = button(label, right, y + ROW_H / 2.0, hit, &mut hits)?;
        value_right = right - bw - 8.0;
    }
    row(y, '\u{E896}', GRAY, "Updates", &view.updates, value_right)?;
    y += ROW_H;
    if let Some(d) = &view.update_detail {
        let b = brush(pal.warning)?;
        let t = wide(d);
        unsafe {
            rt.DrawText(&t, &fmt.small_wrap, &rect(detail_x, y - 6.0, right - detail_x, detail_h), &b, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL)
        };
        y += detail_h;
    }
    y += 12.0;

    // The links: the accent, lightened on dark as Windows draws its links.
    let link_c = pal.accent;
    let (lw, _) = measure(dw, &fmt.link, "Open log", 200.0);
    let lr = rect(x0 + 2.0, y, lw + 2.0, 20.0);
    text("Open log", &fmt.link, lr, if win.hover == Some(Hit::OpenLog) { link_c.lighter(0.25) } else { link_c })?;
    hits.push((lr, Hit::OpenLog));
    let (hw, _) = measure(dw, &fmt.link_right, "Help", 200.0);
    let hr = rect(x0 + inner - hw - 2.0, y, hw + 2.0, 20.0);
    text("Help", &fmt.link_right, hr, if win.hover == Some(Hit::Help) { link_c.lighter(0.25) } else { link_c })?;
    hits.push((hr, Hit::Help));
    y += 20.0 + PAD;

    let r = unsafe { rt.EndDraw(None, None) };
    win.hits = hits;
    if let Err(e) = r {
        // D2DERR_RECREATE_TARGET: the device went away; draw again on a new one
        if e.code().0 == 0x8899000Cu32 as i32 {
            win.rt = None;
            win.icon = None;
        }
    }
    Ok(y)
}

fn create_target(win: &mut Window) -> windows::core::Result<()> {
    if win.rt.is_some() {
        return Ok(());
    }
    let mut rc = RECT::default();
    unsafe { GetClientRect(win.hwnd, &mut rc)? };
    let dpi = unsafe { GetDpiForWindow(win.hwnd) } as f32;
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: dpi,
        dpiY: dpi,
        ..Default::default()
    };
    let hprops = D2D1_HWND_RENDER_TARGET_PROPERTIES {
        hwnd: win.hwnd,
        pixelSize: D2D_SIZE_U { width: (rc.right - rc.left).max(1) as u32, height: (rc.bottom - rc.top).max(1) as u32 },
        presentOptions: D2D1_PRESENT_OPTIONS_NONE,
    };
    let rt = unsafe { win.d2d.CreateHwndRenderTarget(&props, &hprops)? };
    win.icon = icon_bitmap(&rt, dpi).ok();
    win.rt = Some(rt);
    Ok(())
}

/// The app's own icon (resource 1) at the header's size, through WIC.
fn icon_bitmap(rt: &ID2D1HwndRenderTarget, dpi: f32) -> windows::core::Result<ID2D1Bitmap> {
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapDitherTypeNone,
        WICBitmapPaletteTypeMedianCut,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    let px = (ICON * dpi / 96.0).round() as i32;
    let module = unsafe { GetModuleHandleW(None)? };
    let h = unsafe { LoadImageW(Some(HINSTANCE(module.0)), PCWSTR(1 as *const u16), IMAGE_ICON, px, px, LR_DEFAULTCOLOR)? };
    let hicon = HICON(h.0);
    let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    let bmp = unsafe { wic.CreateBitmapFromHICON(hicon)? };
    unsafe { DestroyIcon(hicon).ok() };
    let conv = unsafe { wic.CreateFormatConverter()? };
    unsafe { conv.Initialize(&bmp, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeMedianCut)? };
    unsafe { rt.CreateBitmapFromWicBitmap(&conv, None) }
}

/// Size the window to its content at its DPI.
fn fit(hwnd: HWND, height: f32) {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let s = dpi as f32 / 96.0;
    let mut r = RECT { left: 0, top: 0, right: (WIDTH * s).round() as i32, bottom: (height * s).round() as i32 };
    let style = WINDOW_STYLE(unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32);
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut r, style, false, WINDOW_EX_STYLE(0), dpi);
        let _ = SetWindowPos(hwnd, None, 0, 0, r.right - r.left, r.bottom - r.top, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

pub(crate) fn set_dark_title(hwnd: HWND, dark: bool) {
    let v: i32 = dark as i32;
    unsafe {
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, &v as *const i32 as *const _, 4);
    }
}

fn with<R>(f: impl FnOnce(&mut Window) -> R) -> Option<R> {
    WINDOW.with(|w| w.borrow_mut().as_mut().map(f))
}

pub(crate) fn to_dip(hwnd: HWND, lparam: LPARAM) -> (f32, f32) {
    let s = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    let x = (lparam.0 & 0xFFFF) as i16 as f32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
    (x / s, y / s)
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe { BeginPaint(hwnd, &mut ps) };
            let want = with(|win| {
                let _ = create_target(win);
                let h = paint(win).unwrap_or(win.height);
                let changed = (h - win.height).abs() > 0.5;
                win.height = h;
                changed
            });
            unsafe { let _ = EndPaint(hwnd, &ps); }
            if want == Some(true) {
                let h = with(|w| w.height).unwrap_or(400.0);
                fit(hwnd, h);
                unsafe { let _ = InvalidateRect(Some(hwnd), None, false); }
            }
            LRESULT(0)
        }
        WM_SIZE => {
            with(|win| {
                if let Some(rt) = &win.rt {
                    let w = (lparam.0 & 0xFFFF) as u32;
                    let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                    let _ = unsafe { rt.Resize(&D2D_SIZE_U { width: w.max(1), height: h.max(1) }) };
                }
            });
            unsafe { let _ = InvalidateRect(Some(hwnd), None, false); }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            with(|win| {
                win.rt = None;
                win.icon = None;
            });
            let r = unsafe { &*(lparam.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = to_dip(hwnd, lparam);
            let changed = with(|win| {
                let h = win.hits.iter().find(|(r, _)| inside(r, x, y)).map(|(_, h)| *h);
                let changed = h != win.hover;
                win.hover = h;
                changed
            });
            if changed == Some(true) {
                unsafe { let _ = InvalidateRect(Some(hwnd), None, false); }
            }
            let mut tme = windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT>() as u32,
                dwFlags: windows::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe { let _ = windows::Win32::UI::Input::KeyboardAndMouse::TrackMouseEvent(&mut tme); }
            LRESULT(0)
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            with(|win| win.hover = None);
            unsafe { let _ = InvalidateRect(Some(hwnd), None, false); }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let hot = with(|win| win.hover.is_some()).unwrap_or(false);
            if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                let c = unsafe { LoadCursorW(None, if hot { IDC_HAND } else { IDC_ARROW }) };
                if let Ok(c) = c {
                    unsafe { SetCursor(Some(c)) };
                }
                return LRESULT(1);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_LBUTTONDOWN => {
            let (x, y) = to_dip(hwnd, lparam);
            with(|win| win.pressed = win.hits.iter().find(|(r, _)| inside(r, x, y)).map(|(_, h)| *h));
            unsafe { SetCapture(hwnd) };
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            unsafe { let _ = ReleaseCapture(); }
            let (x, y) = to_dip(hwnd, lparam);
            let fire = with(|win| {
                let at = win.hits.iter().find(|(r, _)| inside(r, x, y)).map(|(_, h)| *h);
                let p = win.pressed.take();
                if p.is_some() && p == at { p } else { None }
            })
            .flatten();
            if let Some(h) = fire {
                // the handler may block on a dialog: run it outside the borrow
                fire_event(Event::Hit(h));
            }
            LRESULT(0)
        }
        WM_APP_REFRESH => {
            fire_event(Event::Refresh);
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            let dark = system_dark();
            with(|win| win.dark = dark);
            set_dark_title(hwnd, dark);
            unsafe { let _ = InvalidateRect(Some(hwnd), None, false); }
            LRESULT(0)
        }
        WM_CLOSE => {
            fire_event(Event::Close);
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Make the window (hidden until `show`), with the app's handler for clicks.
pub fn create(on_event: Box<dyn Fn(Event)>) -> windows::core::Result<HWND> {
    let module = unsafe { GetModuleHandleW(None)? };
    let hinst = HINSTANCE(module.0);
    let big = unsafe { LoadImageW(Some(hinst), PCWSTR(1 as *const u16), IMAGE_ICON, 0, 0, LR_DEFAULTSIZE) }.ok();
    let small = unsafe { LoadImageW(Some(hinst), PCWSTR(1 as *const u16), IMAGE_ICON, 16, 16, LR_DEFAULTCOLOR) }.ok();
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(wndproc),
        hInstance: hinst,
        hIcon: big.map(|h| HICON(h.0)).unwrap_or_default(),
        hIconSm: small.map(|h| HICON(h.0)).unwrap_or_default(),
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        lpszClassName: CLASS,
        ..Default::default()
    };
    unsafe { RegisterClassExW(&wc) };
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            TITLE,
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            400,
            560,
            None,
            None,
            Some(hinst),
            None,
        )?
    };
    let d2d: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
    let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let fmt = make_formats(&dw).ok();
    let dark = system_dark();
    set_dark_title(hwnd, dark);
    WINDOW.with(|w| {
        *w.borrow_mut() = Some(Window {
            hwnd,
            d2d,
            dw,
            rt: None,
            icon: None,
            fmt,
            view: View::default(),
            hits: Vec::new(),
            hover: None,
            pressed: None,
            height: 520.0,
            dark,
            on_event: Some(on_event),
            deferred: Vec::new(),
        })
    });
    fit(hwnd, 520.0);
    Ok(hwnd)
}

/// Replace what the window shows, and redraw.
pub fn set_view(hwnd: HWND, view: View) {
    with(|win| win.view = view);
    unsafe { let _ = InvalidateRect(Some(hwnd), None, false); }
}

pub fn show(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
    }
}

/// Bring an already-running instance's window forward (a second launch).
pub fn activate_existing() -> bool {
    let Ok(h) = (unsafe { FindWindowW(CLASS, None) }) else { return false };
    if h.is_invalid() {
        return false;
    }
    unsafe {
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
    }
    true
}

/// The message loop, until the window closes.
pub fn run() {
    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Run the app's handler outside the window's borrow: it may open a dialog,
/// whose modal loop sends this window more messages.
fn fire_event(e: Event) {
    let cb = with(|win| {
        let cb = win.on_event.take();
        if cb.is_none() {
            // the handler is running (a dialog's loop): replay this after it
            if !matches!(e, Event::Refresh) || !win.deferred.iter().any(|d| matches!(d, Event::Refresh)) {
                win.deferred.push(e);
            }
        }
        cb
    })
    .flatten();
    let Some(cb) = cb else { return };
    cb(e);
    let deferred = with(|win| {
        win.on_event = Some(cb);
        std::mem::take(&mut win.deferred)
    })
    .unwrap_or_default();
    for d in deferred {
        fire_event(d);
    }
}

/// Close the window for real (the app's answer to `Event::Close`).
pub fn destroy(hwnd: HWND) {
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}
