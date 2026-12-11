//! The keyboard's settings window (plans/SETTINGS-WINDOW-PLAN.md), the Mac's
//! SettingsView.swift for Windows: each setting named in full and explained,
//! drawn from the agent's field table (`ak820_agent::settings`) with
//! Direct2D, as the main window is drawn (ui.rs): grouped sections of rows,
//! each a name, its explanation, and its control. A change goes to the
//! keyboard as the control moves; a slider keeps its own value while it's
//! dragged. The rules of what is sent and when are the model's
//! (ak820_agent::settings_model).
//!
//! Its own window, owned by the main one, opened from the Keyboard row's
//! Settings button. Closing it hides it: the model lives on to send the last
//! change and the closing flush, and the app's quit waits for them.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde_json::Value;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_PIXEL_FORMAT, D2D_RECT_F, D2D_SIZE_U};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Factory, ID2D1HwndRenderTarget, ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_NONE, D2D1_ELLIPSE,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, IDWriteTextLayout, DWRITE_FACTORY_TYPE_SHARED, DWRITE_OVERHANG_METRICS,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, ClientToScreen, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromWindow, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::{Matrix3x2, Vector2};

use crate::kb_settings::{Effect, Model, State};
use crate::ui::{self, inside, measure, rect, Color, Palette};

/// A string for a PCWSTR: NUL-terminated (ui::wide is not, for DrawText).
fn wz(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

const CLASS: PCWSTR = w!("AK820AgentSettings");
const TITLE: PCWSTR = w!("Keyboard Settings");
/// A worker's answer is waiting in [`ANSWER`].
const WM_SETTINGS_DONE: u32 = WM_APP + 7;
const TIMER_POLL: usize = 1;

// Layout, in device-independent pixels: the Mac's 500 by 820, resizable
// both ways (JD: taller, to see more without scrolling).
const PAD: f32 = 16.0;
const GUTTER: f32 = 8.0;
const MIN_W: f32 = 460.0;
const MIN_H: f32 = 420.0;
const START_W: f32 = 500.0;
const START_H: f32 = 820.0;
const SLIDER_W: f32 = 162.0;
const VALUE_W: f32 = 44.0;

/// The model's `busy()`, for threads other than the window's (the app's
/// update, which must not end the app under a change).
static BUSY: AtomicBool = AtomicBool::new(false);
/// The worker's answer, taken by the window at `WM_SETTINGS_DONE`.
static ANSWER: Mutex<Option<Result<Value, String>>> = Mutex::new(None);
/// A failed save's warning open: the quit waits for it too.
static WARNING: AtomicBool = AtomicBool::new(false);

/// What can be clicked.
#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Toggle(String),
    Choice(String),
    Slider { key: String, min: f32, max: f32, x0: f32, w: f32 },
    Load(u8),
    Save(u8),
    More(u8),
    SaveNew,
    Action(String),
    TryAgain,
}

struct Formats {
    header: IDWriteTextFormat,
    body: IDWriteTextFormat,
    small: IDWriteTextFormat,
    small_wrap: IDWriteTextFormat,
    value: IDWriteTextFormat,
    button: IDWriteTextFormat,
    glyph: IDWriteTextFormat,
    glyph_big: IDWriteTextFormat,
    center_wrap: IDWriteTextFormat,
}

/// A slider held: its key, its range, its track, and its value now.
struct Drag {
    key: String,
    min: f32,
    max: f32,
    x0: f32,
    w: f32,
    value: i64,
}

struct Win {
    hwnd: HWND,
    owner: HWND,
    d2d: ID2D1Factory,
    dw: IDWriteFactory,
    rt: Option<ID2D1HwndRenderTarget>,
    fmt: Option<Formats>,
    dark: bool,
    scroll: f32,
    content_h: f32,
    view_h: f32,
    /// Hit regions in the content's coordinates (the scroll added).
    hits: Vec<(D2D_RECT_F, Hit)>,
    /// The scroll bar's thumb, in the view's.
    thumb: Option<D2D_RECT_F>,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    drag: Option<Drag>,
    /// The thumb held: where the pointer and the scroll were.
    thumb_drag: Option<(f32, f32)>,
}

thread_local! {
    static WIN: RefCell<Option<Win>> = const { RefCell::new(None) };
    static MODEL: RefCell<Model> = RefCell::new(Model::default());
}

fn with<R>(f: impl FnOnce(&mut Win) -> R) -> Option<R> {
    WIN.with(|w| w.borrow_mut().as_mut().map(f))
}

fn model<R>(f: impl FnOnce(&mut Model) -> R) -> R {
    let r = MODEL.with(|m| f(&mut m.borrow_mut()));
    MODEL.with(|m| BUSY.store(m.borrow().busy(), Ordering::Relaxed));
    r
}

fn hwnd() -> Option<HWND> {
    with(|w| w.hwnd)
}

fn redraw() {
    if let Some(h) = hwnd() {
        unsafe {
            let _ = InvalidateRect(Some(h), None, false);
        }
    }
}

/// A change or the closing flush still to go: the app's quit and its update
/// wait for them.
pub fn busy() -> bool {
    BUSY.load(Ordering::Relaxed) || WARNING.load(Ordering::Relaxed)
}

/// Send the model's next request, if it has one and none is out: on a thread
/// of its own, its answer posted back to the window.
fn pump() {
    let Some(h) = hwnd() else { return };
    let Some(req) = model(|m| m.next_request()) else { return };
    let raw = h.0 as isize;
    let sent = std::thread::Builder::new().name("settings-ask".into()).spawn(move || {
        let path = ak820_agent::platform::fw::state_dir().join("settings.sock");
        let r = ak820_agent::settings::ask(&path, &req);
        *ANSWER.lock().unwrap() = Some(r);
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_SETTINGS_DONE, WPARAM(0), LPARAM(0));
        }
    });
    if sent.is_err() {
        // Answered as a worker would, so its effect and the next request
        // follow as ever.
        *ANSWER.lock().unwrap() = Some(Err("the app couldn't start a request".into()));
        unsafe {
            let _ = PostMessageW(Some(h), WM_SETTINGS_DONE, WPARAM(0), LPARAM(0));
        }
    }
}

/// Open the window (made the first time), or bring it forward.
pub fn open(owner: HWND) {
    let shown = with(|w| unsafe { IsWindowVisible(w.hwnd) }.as_bool()).unwrap_or(false);
    if !shown {
        if hwnd().is_none() {
            if let Err(e) = create(owner) {
                crate::log::line(&format!("settings window: {e}"));
                return;
            }
        }
        with(|w| {
            w.scroll = 0.0;
            w.hover = None;
            w.pressed = None;
        });
        model(Model::start);
    }
    if let Some(h) = hwnd() {
        unsafe {
            let _ = ShowWindow(h, if IsIconic(h).as_bool() { SW_RESTORE } else { SW_SHOWNORMAL });
            let _ = SetForegroundWindow(h);
            SetTimer(Some(h), TIMER_POLL, 1000, None);
        }
    }
    pump();
    redraw();
}

/// Close the window (hidden: the model sends what's left).
pub fn close() {
    let Some(h) = hwnd() else { return };
    if !unsafe { IsWindowVisible(h) }.as_bool() {
        return;
    }
    let held = with(|w| {
        w.thumb_drag = None;
        w.drag.take().is_some()
    })
    .unwrap_or(false);
    unsafe {
        let _ = ReleaseCapture();
        let _ = KillTimer(Some(h), TIMER_POLL);
        let _ = ShowWindow(h, SW_HIDE);
    }
    model(|m| {
        if held {
            m.dragging = false;
        }
        m.stop();
    });
    pump();
}

fn create(owner: HWND) -> windows::core::Result<()> {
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
    // Its size at the owner's DPI, no taller than the screen's work area.
    let dpi = unsafe { GetDpiForWindow(owner) }.max(96);
    let s = dpi as f32 / 96.0;
    let style = WS_OVERLAPPEDWINDOW;
    let mut r = RECT { left: 0, top: 0, right: (START_W * s).round() as i32, bottom: (START_H * s).round() as i32 };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut r, style, false, WINDOW_EX_STYLE(0), dpi);
    }
    let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let work_h = if unsafe { GetMonitorInfoW(MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST), &mut mi) }.as_bool() {
        mi.rcWork.bottom - mi.rcWork.top
    } else {
        i32::MAX
    };
    let height = (r.bottom - r.top).min(work_h - (40.0 * s) as i32);
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            TITLE,
            style,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            r.right - r.left,
            height,
            Some(owner),
            None,
            Some(hinst),
            None,
        )?
    };
    let d2d: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
    let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let fmt = make_formats(&dw).ok();
    let dark = ui::system_dark();
    ui::set_dark_title(hwnd, dark);
    WIN.with(|w| {
        *w.borrow_mut() = Some(Win {
            hwnd,
            owner,
            d2d,
            dw,
            rt: None,
            fmt,
            dark,
            scroll: 0.0,
            content_h: 0.0,
            view_h: 0.0,
            hits: Vec::new(),
            thumb: None,
            hover: None,
            pressed: None,
            drag: None,
            thumb_drag: None,
        })
    });
    Ok(())
}

fn make_formats(dw: &IDWriteFactory) -> windows::core::Result<Formats> {
    let text_family = if ui::family_exists(dw, "Segoe UI Variable Text") { "Segoe UI Variable Text" } else { "Segoe UI" };
    let icon_family = if ui::family_exists(dw, "Segoe Fluent Icons") { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" };
    let tf: Vec<u16> = text_family.encode_utf16().chain(Some(0)).collect();
    let icf: Vec<u16> = icon_family.encode_utf16().chain(Some(0)).collect();
    let make = |family: &[u16], weight: DWRITE_FONT_WEIGHT, size: f32| -> windows::core::Result<IDWriteTextFormat> {
        unsafe {
            dw.CreateTextFormat(PCWSTR(family.as_ptr()), None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us"))
        }
    };
    let one_line = |f: &IDWriteTextFormat, align: DWRITE_TEXT_ALIGNMENT| -> windows::core::Result<()> {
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
    let header = make(&tf, DWRITE_FONT_WEIGHT_SEMI_BOLD, 13.0)?;
    one_line(&header, DWRITE_TEXT_ALIGNMENT_LEADING)?;
    let body = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 14.0)?;
    one_line(&body, DWRITE_TEXT_ALIGNMENT_LEADING)?;
    let small = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 12.5)?;
    one_line(&small, DWRITE_TEXT_ALIGNMENT_LEADING)?;
    let small_wrap = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 12.5)?;
    unsafe { small_wrap.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)? };
    let value = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 13.0)?;
    one_line(&value, DWRITE_TEXT_ALIGNMENT_TRAILING)?;
    let button = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 12.5)?;
    one_line(&button, DWRITE_TEXT_ALIGNMENT_CENTER)?;
    let glyph = make(&icf, DWRITE_FONT_WEIGHT_NORMAL, 12.0)?;
    one_line(&glyph, DWRITE_TEXT_ALIGNMENT_CENTER)?;
    let glyph_big = make(&icf, DWRITE_FONT_WEIGHT_NORMAL, 32.0)?;
    one_line(&glyph_big, DWRITE_TEXT_ALIGNMENT_CENTER)?;
    let center_wrap = make(&tf, DWRITE_FONT_WEIGHT_NORMAL, 14.0)?;
    unsafe {
        center_wrap.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        center_wrap.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
    }
    Ok(Formats { header, body, small, small_wrap, value, button, glyph, glyph_big, center_wrap })
}

// ---------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------

/// The value as the keyboard's menu shows it (the agent's settings.rs),
/// drawn from the control's own value so it moves with a drag.
fn shown_text(kind: &str, v: i64, display: &str) -> String {
    match kind {
        "percent" => format!("{}%", (v * 100 + 127) / 255),
        "hue" => format!("{}°", v * 360 / 256),
        "hue-offset" => format!("+{}°", v * 360 / 256),
        "level" if v == 0 => "Off".into(),
        "level" => format!("{v}%"),
        _ => display.into(),
    }
}

/// A hue (0-1) as the swatch draws it: the Mac's saturation 0.85, brightness 0.95.
fn hue_color(h: f32) -> Color {
    let (s, v) = (0.85f32, 0.95f32);
    let h6 = (h.rem_euclid(1.0)) * 6.0;
    let i = h6.floor();
    let f = h6 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
    let (r, g, b) = match i as i32 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    Color(r, g, b, 1.0)
}

struct Painter<'a> {
    rt: &'a ID2D1RenderTarget,
    dw: &'a IDWriteFactory,
    fmt: &'a Formats,
    pal: Palette,
    hover: Option<&'a Hit>,
    dark: bool,
}

impl Painter<'_> {
    fn brush(&self, c: Color) -> windows::core::Result<ID2D1SolidColorBrush> {
        unsafe { self.rt.CreateSolidColorBrush(&c.d2d(), None) }
    }

    fn text(&self, s: &str, f: &IDWriteTextFormat, r: D2D_RECT_F, c: Color) -> windows::core::Result<()> {
        let b = self.brush(c)?;
        let t = ui::wide(s);
        unsafe { self.rt.DrawText(&t, f, &r, &b, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL) };
        Ok(())
    }

    fn round(&self, r: D2D_RECT_F, radius: f32, c: Color) -> windows::core::Result<()> {
        let b = self.brush(c)?;
        unsafe { self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius }, &b) };
        Ok(())
    }

    fn outline(&self, r: D2D_RECT_F, radius: f32, c: Color) -> windows::core::Result<()> {
        let b = self.brush(c)?;
        let inset = D2D_RECT_F { left: r.left + 0.5, top: r.top + 0.5, right: r.right - 0.5, bottom: r.bottom - 0.5 };
        unsafe {
            self.rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: inset, radiusX: radius, radiusY: radius }, &b, 1.0, None::<&ID2D1StrokeStyle>)
        };
        Ok(())
    }

    fn circle(&self, cx: f32, cy: f32, r: f32, c: Color) -> windows::core::Result<()> {
        let b = self.brush(c)?;
        unsafe { self.rt.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: cx, Y: cy }, radiusX: r, radiusY: r }, &b) };
        Ok(())
    }

    /// An explanation's inline Markdown (a mode's name in bold), its line
    /// breaks kept, laid out within `width`: the layout and its height.
    fn rich(&self, s: &str, width: f32) -> Option<(IDWriteTextLayout, f32)> {
        let mut text: Vec<u16> = Vec::new();
        let mut bold = Vec::new();
        for (i, part) in s.split("**").enumerate() {
            let start = text.len();
            text.extend(part.encode_utf16());
            if i % 2 == 1 {
                bold.push(DWRITE_TEXT_RANGE { startPosition: start as u32, length: (text.len() - start) as u32 });
            }
        }
        let layout = unsafe { self.dw.CreateTextLayout(&text, &self.fmt.small_wrap, width.max(1.0), 10_000.0) }.ok()?;
        for r in bold {
            unsafe {
                let _ = layout.SetFontWeight(DWRITE_FONT_WEIGHT_SEMI_BOLD, r);
            }
        }
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut m) }.ok()?;
        Some((layout, m.height))
    }

    /// A tag: `s` small in a capsule `TAG_H` high from (`x`, `top`), its
    /// letters' ink centred in it, not their line box (which keeps room for
    /// descenders "Mac" doesn't have, so it sat low); drawn only when it ends
    /// before `max_right`.
    fn tag(&self, s: &str, x: f32, top: f32, max_right: f32, c: Color) -> windows::core::Result<()> {
        const TAG_H: f32 = 17.0;
        const BOX_W: f32 = 300.0;
        let t = ui::wide(s);
        let layout = unsafe { self.dw.CreateTextLayout(&t, &self.fmt.small, BOX_W, TAG_H)? };
        let o: DWRITE_OVERHANG_METRICS = unsafe { layout.GetOverhangMetrics()? };
        // The ink's box in the layout's own coordinates.
        let (left, right, ink_top, bottom) = (-o.left, BOX_W + o.right, -o.top, TAG_H + o.bottom);
        let w = (right - left + 14.0).round();
        if right <= left || x + w >= max_right {
            return Ok(());
        }
        let r = rect(x, top, w, TAG_H);
        self.outline(r, TAG_H / 2.0, c.a(0.5))?;
        self.draw_layout(&layout, x + w / 2.0 - (left + right) / 2.0, top + TAG_H / 2.0 - (ink_top + bottom) / 2.0, c)
    }

    fn draw_layout(&self, l: &IDWriteTextLayout, x: f32, y: f32, c: Color) -> windows::core::Result<()> {
        let b = self.brush(c)?;
        unsafe { self.rt.DrawTextLayout(Vector2 { X: x, Y: y }, l, &b, D2D1_DRAW_TEXT_OPTIONS_NONE) };
        Ok(())
    }

    /// A wrapped paragraph's height within `width`.
    fn wrapped_h(&self, s: &str, f: &IDWriteTextFormat, width: f32) -> f32 {
        measure(self.dw, f, s, width).1.ceil()
    }

    fn wrapped(&self, s: &str, f: &IDWriteTextFormat, x: f32, y: f32, width: f32, c: Color) -> windows::core::Result<f32> {
        let h = self.wrapped_h(s, f, width);
        let b = self.brush(c)?;
        let t = ui::wide(s);
        unsafe { self.rt.DrawText(&t, f, &rect(x, y, width, h + 2.0), &b, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL) };
        Ok(h)
    }

    fn button_w(&self, label: &str) -> f32 {
        (measure(self.dw, &self.fmt.button, label, 300.0).0 + 22.0).ceil()
    }

    /// A button, its right edge at `x_right`, centred on `cy`: its width.
    fn button(&self, label: &str, x_right: f32, cy: f32, hit: Hit, enabled: bool, hits: &mut Vec<(D2D_RECT_F, Hit)>) -> windows::core::Result<f32> {
        let bw = self.button_w(label);
        let r = rect(x_right - bw, cy - 13.0, bw, 26.0);
        let hot = enabled && self.hover == Some(&hit);
        let alpha = if enabled { 1.0 } else { 0.45 };
        self.round(r, 4.0, if hot { self.pal.button_hover } else { self.pal.button })?;
        self.outline(r, 4.0, self.pal.border)?;
        self.text(label, &self.fmt.button, r, self.pal.text.a(alpha))?;
        if enabled {
            hits.push((r, hit));
        }
        Ok(bw)
    }

    /// The on and off switch, as the main window's header draws it.
    fn switch(&self, r: D2D_RECT_F, on: bool, enabled: bool) -> windows::core::Result<()> {
        let alpha = if enabled { 1.0 } else { 0.45 };
        if on {
            self.round(r, 10.0, self.pal.accent.a(alpha))?;
            let knob = if self.dark { Color(0.0, 0.0, 0.0, alpha) } else { Color(1.0, 1.0, 1.0, alpha) };
            self.round(rect(r.right - 18.0, r.top + 2.0, 16.0, 16.0), 8.0, knob)?;
        } else {
            self.round(r, 10.0, self.pal.group.a(alpha))?;
            self.outline(r, 10.0, self.pal.secondary.a(alpha))?;
            self.round(rect(r.left + 4.0, r.top + 4.0, 12.0, 12.0), 6.0, self.pal.secondary.a(alpha))?;
        }
        Ok(())
    }
}

fn f32_of(v: &Value) -> Option<f32> {
    v.as_f64().map(|n| n as f32)
}

/// The control's width, for the label column beside it.
fn control_w(p: &Painter, f: &Value) -> f32 {
    match f["kind"].as_str().unwrap_or("") {
        "toggle" => 40.0,
        "choice" => {
            let widest = f["choices"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| measure(p.dw, &p.fmt.body, c["label"].as_str().unwrap_or(""), 400.0).0)
                .chain(Some(measure(p.dw, &p.fmt.body, f["display"].as_str().unwrap_or(""), 400.0).0))
                .fold(0.0f32, f32::max);
            (widest + 40.0).clamp(110.0, 230.0).ceil()
        }
        "percent" | "level" => SLIDER_W + 8.0 + VALUE_W,
        "hue" | "hue-offset" => 14.0 + 8.0 + 140.0 + 8.0 + VALUE_W,
        "action" => p.button_w("Reset…"),
        _ => 120.0,
    }
}

/// A setting's row: its height, laid out in `w`.
fn setting_h(p: &Painter, f: &Value, w: f32) -> f32 {
    let lw = w - 24.0 - control_w(p, f) - 16.0;
    let explain = f["explain"].as_str().unwrap_or("");
    let eh = if explain.is_empty() { 0.0 } else { p.rich(explain, lw).map_or(0.0, |(_, h)| h.ceil()) };
    if eh == 0.0 { 44.0 } else { (32.0 + eh + 10.0).max(44.0) }
}

#[allow(clippy::too_many_arguments)]
fn draw_setting(p: &Painter, m: &Model, drag: Option<&Drag>, f: &Value, editable: bool, x: f32, y: f32, w: f32, hits: &mut Vec<(D2D_RECT_F, Hit)>) -> windows::core::Result<()> {
    let key = f["key"].as_str().unwrap_or("").to_string();
    let kind = f["kind"].as_str().unwrap_or("");
    let cw = control_w(p, f);
    let lw = w - 24.0 - cw - 16.0;
    let lx = x + 12.0;
    p.text(f["name"].as_str().unwrap_or(""), &p.fmt.body, rect(lx, y + 9.0, lw, 22.0), p.pal.text)?;
    let explain = f["explain"].as_str().unwrap_or("");
    if !explain.is_empty() {
        if let Some((l, _)) = p.rich(explain, lw) {
            p.draw_layout(&l, lx, y + 31.0, p.pal.secondary)?;
        }
    }
    let right = x + w - 12.0;
    let cy = y + 20.0;
    let alpha = if editable { 1.0 } else { 0.45 };
    // The value the user chose while it waits, else the keyboard's.
    let raw = f["raw"].as_i64().unwrap_or(0);
    let value = match drag {
        Some(d) if d.key == key => d.value,
        _ => m.shown(&key).map_or(raw, i64::from),
    };
    match kind {
        "toggle" => {
            let r = rect(right - 40.0, cy - 10.0, 40.0, 20.0);
            p.switch(r, value != 0, editable)?;
            if editable {
                hits.push((rect(r.left - 6.0, r.top - 8.0, 52.0, 36.0), Hit::Toggle(key)));
            }
        }
        "choice" => {
            let r = rect(right - cw, cy - 14.0, cw, 28.0);
            let hit = Hit::Choice(key);
            let hot = editable && p.hover == Some(&hit);
            p.round(r, 4.0, if hot { p.pal.button_hover } else { p.pal.button })?;
            p.outline(r, 4.0, p.pal.border)?;
            let label = f["choices"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|c| c["value"].as_i64() == Some(value))
                .and_then(|c| c["label"].as_str())
                .unwrap_or_else(|| f["display"].as_str().unwrap_or(""))
                .to_string();
            p.text(&label, &p.fmt.body, rect(r.left + 10.0, r.top, cw - 34.0, 28.0), p.pal.text.a(alpha))?;
            p.text("\u{E70D}", &p.fmt.glyph, rect(r.right - 26.0, r.top, 20.0, 28.0), p.pal.secondary.a(alpha))?;
            if editable {
                hits.push((r, hit));
            }
        }
        "percent" | "level" | "hue" | "hue-offset" => {
            let (min, max) = if kind == "level" {
                (f32_of(&f["min"]).unwrap_or(0.0), f32_of(&f["max"]).unwrap_or(100.0))
            } else {
                (0.0, 255.0)
            };
            let hue = kind == "hue" || kind == "hue-offset";
            let sw = if hue { 140.0 } else { SLIDER_W };
            let x0 = right - VALUE_W - 8.0 - sw;
            if hue {
                // The swatch: the slider's own hue; the second colour's is
                // the first moved by the offset, as Alphas/Mods draws it.
                let h = match (kind, f["swatch"].as_i64()) {
                    ("hue-offset", Some(base)) => (base - raw + value + 512) % 256,
                    _ => value,
                };
                p.circle(x0 - 15.0, cy, 7.0, hue_color(h as f32 / 256.0).a(alpha))?;
            }
            let t = ((value as f32 - min) / (max - min).max(1.0)).clamp(0.0, 1.0);
            let tx = x0 + t * sw;
            p.round(rect(x0, cy - 2.0, sw, 4.0), 2.0, p.pal.secondary.a(0.35 * alpha))?;
            p.round(rect(x0, cy - 2.0, (tx - x0).max(0.0), 4.0), 2.0, p.pal.accent.a(alpha))?;
            let hit = Hit::Slider { key: key.clone(), min, max, x0, w: sw };
            let hot = editable && (p.hover == Some(&hit) || drag.is_some_and(|d| d.key == key));
            let ring = if p.dark { Color::rgb(0x45, 0x45, 0x45) } else { Color::rgb(0xFF, 0xFF, 0xFF) };
            p.circle(tx, cy, 9.0, ring.a(alpha))?;
            let b = p.brush(p.pal.border)?;
            unsafe {
                p.rt.DrawEllipse(&D2D1_ELLIPSE { point: Vector2 { X: tx, Y: cy }, radiusX: 9.0, radiusY: 9.0 }, &b, 1.0, None::<&ID2D1StrokeStyle>)
            };
            p.circle(tx, cy, if hot { 6.0 } else { 5.0 }, p.pal.accent.a(alpha))?;
            let shown = shown_text(kind, value, f["display"].as_str().unwrap_or(""));
            p.text(&shown, &p.fmt.value, rect(right - VALUE_W, cy - 11.0, VALUE_W, 22.0), p.pal.text.a(alpha))?;
            if editable {
                hits.push((rect(x0 - 10.0, cy - 13.0, sw + 20.0, 26.0), hit));
            }
        }
        "action" => {
            p.button("Reset…", right, cy, Hit::Action(key), editable, hits)?;
        }
        _ => {
            p.text(f["display"].as_str().unwrap_or(""), &p.fmt.value, rect(right - cw, cy - 11.0, cw, 22.0), p.pal.secondary)?;
        }
    }
    Ok(())
}

/// A saved profile: a check on the one the Win/Mac switch's side uses,
/// "(modified)" when its settings changed since, the other side's tag, what
/// it holds; Load, or for the one in use with changes Reload and Save; and
/// its menu (Rename, Save here, Delete) where the firmware writes profiles.
fn profile_h(f: &Value) -> f32 {
    if f["explain"].as_str().unwrap_or("").is_empty() { 44.0 } else { 52.0 }
}

fn draw_profile(p: &Painter, f: &Value, writes: bool, x: f32, y: f32, w: f32, hits: &mut Vec<(D2D_RECT_F, Hit)>) -> windows::core::Result<()> {
    let slot = f["raw"].as_u64().unwrap_or(0) as u8;
    let active = f["active"] == true;
    let modified = f["modified"] == true;
    let h = profile_h(f);
    let right = x + w - 12.0;
    let cy = y + h / 2.0;
    // The buttons, right to left.
    let mut bx = right;
    if writes {
        let hit = Hit::More(slot);
        let r = rect(bx - 30.0, cy - 13.0, 30.0, 26.0);
        let hot = p.hover == Some(&hit);
        p.round(r, 4.0, if hot { p.pal.button_hover } else { p.pal.button })?;
        p.outline(r, 4.0, p.pal.border)?;
        p.text("\u{E712}", &p.fmt.glyph, r, p.pal.text)?;
        hits.push((r, hit));
        bx -= 30.0 + 8.0;
    }
    if writes && active && modified {
        bx -= p.button("Save", bx, cy, Hit::Save(slot), true, hits)? + 8.0;
    }
    if active && !modified {
        let (tw, _) = measure(p.dw, &p.fmt.small, "In use", 200.0);
        p.text("In use", &p.fmt.small, rect(bx - tw - 2.0, cy - 10.0, tw + 2.0, 20.0), p.pal.secondary)?;
        bx -= tw + 10.0;
    } else {
        bx -= p.button(if active { "Reload" } else { "Load" }, bx, cy, Hit::Load(slot), true, hits)? + 8.0;
    }
    // The check, the name and its tags.
    if active {
        p.text("\u{E73E}", &p.fmt.glyph, rect(x + 10.0, y + 9.0, 16.0, 22.0), p.pal.accent)?;
    }
    let lx = x + 34.0;
    let room = (bx - 8.0 - lx).max(20.0);
    let name = f["name"].as_str().unwrap_or("");
    let (nw, _) = measure(p.dw, &p.fmt.body, name, room);
    let ny = if h > 44.0 { y + 7.0 } else { y + 11.0 };
    p.text(name, &p.fmt.body, rect(lx, ny, nw.min(room) + 2.0, 22.0), p.pal.text)?;
    let mut tx = lx + nw.min(room) + 8.0;
    if modified && tx < bx - 60.0 {
        let (mw, _) = measure(p.dw, &p.fmt.small, "(modified)", 200.0);
        p.text("(modified)", &p.fmt.small, rect(tx, ny + 1.0, mw + 2.0, 22.0), p.pal.secondary)?;
        tx += mw + 8.0;
    }
    if let Some(other) = f["other_side"].as_str() {
        p.tag(other, tx, ny + 3.0, bx, p.pal.secondary)?;
    }
    let explain = f["explain"].as_str().unwrap_or("");
    if !explain.is_empty() {
        p.text(explain, &p.fmt.small, rect(lx, y + 27.0, room, 18.0), p.pal.secondary)?;
    }
    Ok(())
}

/// The whole description, from `y`: its height.
fn draw_loaded(p: &Painter, m: &Model, drag: Option<&Drag>, d: &Value, w: f32, hits: &mut Vec<(D2D_RECT_F, Hit)>) -> windows::core::Result<f32> {
    let x0 = PAD;
    let mut y = PAD;
    let editable = d["editable"] == true;
    let writes = d["profile_writes"] == true;
    if let Some(e) = &m.last_error {
        p.text("\u{E7BA}", &p.fmt.glyph, rect(x0, y, 16.0, 18.0), p.pal.warning)?;
        y += p.wrapped(e, &p.fmt.small_wrap, x0 + 22.0, y + 1.0, w - 22.0, p.pal.warning)?.max(18.0) + 12.0;
    }
    if !editable {
        let note = "These are the keyboard's current settings. Changing them here needs newer keyboard firmware; for now, change them in the keyboard's menu (press Fn and click the knob).";
        p.text("\u{E946}", &p.fmt.glyph, rect(x0, y, 16.0, 18.0), p.pal.secondary)?;
        y += p.wrapped(note, &p.fmt.small_wrap, x0 + 22.0, y + 1.0, w - 22.0, p.pal.secondary)?.max(18.0) + 12.0;
    }
    for s in d["sections"].as_array().into_iter().flatten() {
        let title = s["title"].as_str().unwrap_or("");
        p.text(title, &p.fmt.header, rect(x0 + 4.0, y, w - 8.0, 20.0), p.pal.secondary)?;
        y += 24.0;
        let fields: Vec<&Value> = s["fields"].as_array().into_iter().flatten().collect();
        let profiles = title.starts_with("Profiles");
        let save_new = profiles && writes;
        let heights: Vec<f32> = fields.iter().map(|f| if f["kind"] == "profile" { profile_h(f) } else { setting_h(p, f, w) }).collect();
        // The section's last row: its note, when all seven are saved, wrapped
        // beside the button.
        const FULL_NOTE: &str = "All seven profiles are saved. Delete one to save another.";
        let note_w = w - 36.0 - p.button_w("Save as New Profile…");
        let save_new_h = if s["full"] == true { (p.wrapped_h(FULL_NOTE, &p.fmt.small_wrap, note_w) + 20.0).max(44.0) } else { 44.0 };
        let total: f32 = heights.iter().sum::<f32>() + if save_new { save_new_h } else { 0.0 };
        if total > 0.0 {
            let g = rect(x0, y, w, total);
            p.round(g, 8.0, p.pal.group)?;
            p.outline(g, 8.0, p.pal.border)?;
        }
        let mut ry = y;
        for (i, (f, h)) in fields.iter().zip(&heights).enumerate() {
            if i > 0 {
                let b = p.brush(p.pal.hairline)?;
                unsafe { p.rt.FillRectangle(&rect(x0 + 12.0, ry - 0.5, w - 12.0, 1.0), &b) };
            }
            if f["kind"] == "profile" {
                draw_profile(p, f, writes, x0, ry, w, hits)?;
            } else {
                draw_setting(p, m, drag, f, editable, x0, ry, w, hits)?;
            }
            ry += h;
        }
        if save_new {
            // The section's last row: the current settings as a new
            // profile, greyed out with all seven saved.
            if !fields.is_empty() {
                let b = p.brush(p.pal.hairline)?;
                unsafe { p.rt.FillRectangle(&rect(x0 + 12.0, ry - 0.5, w - 12.0, 1.0), &b) };
            }
            let full = s["full"] == true;
            let bw = p.button("Save as New Profile…", x0 + w - 12.0, ry + save_new_h / 2.0, Hit::SaveNew, !full, hits)?;
            if full {
                let nh = p.wrapped_h(FULL_NOTE, &p.fmt.small_wrap, w - 36.0 - bw);
                p.wrapped(FULL_NOTE, &p.fmt.small_wrap, x0 + 12.0, ry + (save_new_h - nh) / 2.0, w - 36.0 - bw, p.pal.secondary)?;
            }
        }
        y += total;
        if let Some(note) = s["note"].as_str() {
            y += 6.0;
            y += p.wrapped(note, &p.fmt.small_wrap, x0 + 4.0, y, w - 8.0, p.pal.secondary)?;
        }
        y += 20.0;
    }
    Ok(y + PAD - 20.0)
}

/// The window's content for the model's state, in a view `vw` by `vh`: its
/// height.
fn draw_content(p: &Painter, drag: Option<&Drag>, vw: f32, vh: f32, hits: &mut Vec<(D2D_RECT_F, Hit)>) -> windows::core::Result<f32> {
    let w = vw - 2.0 * PAD - GUTTER;
    MODEL.with(|m| -> windows::core::Result<f32> {
        let m = m.borrow();
        match m.state() {
            State::Loading => {
                p.text("Reading the keyboard's settings…", &p.fmt.button, rect(0.0, 0.0, vw, vh), p.pal.secondary)?;
                Ok(vh)
            }
            State::Unavailable(why) => {
                let th = p.wrapped_h(why, &p.fmt.center_wrap, (vw - 60.0).max(100.0));
                let top = ((vh - (48.0 + 12.0 + th + 16.0 + 26.0)) / 2.0).max(PAD);
                p.text("\u{E765}", &p.fmt.glyph_big, rect(0.0, top, vw, 48.0), p.pal.secondary)?;
                p.wrapped(why, &p.fmt.center_wrap, 30.0, top + 60.0, (vw - 60.0).max(100.0), p.pal.text)?;
                let bw = p.button_w("Try Again");
                p.button("Try Again", (vw + bw) / 2.0, top + 60.0 + th + 16.0 + 13.0, Hit::TryAgain, true, hits)?;
                Ok(vh)
            }
            State::Loaded(d) => draw_loaded(p, &m, drag, d, w, hits),
        }
    })
}

fn paint(win: &mut Win) -> windows::core::Result<()> {
    let Some(rt) = win.rt.clone() else { return Ok(()) };
    let Some(fmt) = win.fmt.as_ref() else { return Ok(()) };
    let size = unsafe { rt.GetSize() };
    let (vw, vh) = (size.width, size.height);
    win.view_h = vh;
    let p = Painter { rt: &rt, dw: &win.dw, fmt, pal: ui::palette(win.dark, ui::accent(win.dark)), hover: win.hover.as_ref(), dark: win.dark };
    let mut hits = Vec::new();
    unsafe {
        rt.BeginDraw();
        rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        rt.Clear(Some(&p.pal.bg.d2d()));
        rt.SetTransform(&Matrix3x2::translation(0.0, -win.scroll));
    }
    let drawn = draw_content(&p, win.drag.as_ref(), vw, vh, &mut hits);
    let content_h = drawn.unwrap_or(win.content_h);
    unsafe { rt.SetTransform(&Matrix3x2::identity()) };
    // The scroll bar: a thin thumb when the content is taller than the view.
    win.thumb = None;
    if content_h > vh + 0.5 {
        let track = vh - 8.0;
        let th = (track * vh / content_h).max(30.0);
        let ty = 4.0 + (track - th) * (win.scroll / (content_h - vh)).clamp(0.0, 1.0);
        let wide_bar = win.thumb_drag.is_some();
        let bw = if wide_bar { 6.0 } else { 4.0 };
        let r = rect(vw - bw - 3.0, ty, bw, th);
        p.round(r, bw / 2.0, p.pal.secondary.a(if wide_bar { 0.7 } else { 0.45 }))?;
        win.thumb = Some(rect(vw - 14.0, ty, 14.0, th));
    }
    let r = unsafe { rt.EndDraw(None, None) };
    win.hits = hits;
    win.content_h = content_h;
    if let Err(e) = r {
        if e.code().0 == 0x8899000Cu32 as i32 {
            win.rt = None;
        }
    }
    // The content shrank under the scroll (a section gone, a resize).
    let max = (content_h - vh).max(0.0);
    if win.scroll > max {
        win.scroll = max;
        unsafe {
            let _ = InvalidateRect(Some(win.hwnd), None, false);
        }
    }
    Ok(())
}

fn create_target(win: &mut Win) -> windows::core::Result<()> {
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
    win.rt = Some(unsafe { win.d2d.CreateHwndRenderTarget(&props, &hprops)? });
    Ok(())
}

// ---------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------

/// A field of the description now, by its key.
fn field(key: &str) -> Option<Value> {
    MODEL.with(|m| match m.borrow().state() {
        State::Loaded(d) => d["sections"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|s| s["fields"].as_array().into_iter().flatten())
            .find(|f| f["key"] == key)
            .cloned(),
        _ => None,
    })
}

fn profile_field(slot: u8) -> Option<Value> {
    field(&format!("profile-{slot}"))
}

/// A content rectangle's bottom-left corner on the screen, for a menu.
fn screen_point(hwnd: HWND, r: &D2D_RECT_F, scroll: f32) -> POINT {
    let s = unsafe { GetDpiForWindow(hwnd) } as f32 / 96.0;
    let mut pt = POINT { x: (r.left * s).round() as i32, y: ((r.bottom - scroll) * s).round() as i32 };
    unsafe {
        let _ = ClientToScreen(hwnd, &mut pt);
    }
    pt
}

/// A popup menu at `pt`: the chosen item's id, 0 for none.
fn menu(hwnd: HWND, pt: POINT, items: &[(u32, &str, bool)]) -> u32 {
    let Ok(m) = (unsafe { CreatePopupMenu() }) else { return 0 };
    for &(id, label, checked) in items {
        let t = wz(label);
        let flags = if id == 0 { MF_SEPARATOR } else if checked { MF_STRING | MF_CHECKED } else { MF_STRING };
        unsafe {
            let _ = AppendMenuW(m, flags, id as usize, PCWSTR(t.as_ptr()));
        }
    }
    let r = unsafe { TrackPopupMenuEx(m, (TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN).0, pt.x, pt.y, hwnd, None) };
    unsafe {
        let _ = DestroyMenu(m);
    }
    r.0.max(0) as u32
}

/// A click, handled outside the window's borrow: menus and dialogs run
/// message loops of their own, which send this window more messages.
fn fire(hit: Hit, rect_at: D2D_RECT_F) {
    let Some((hwnd, scroll)) = with(|w| (w.hwnd, w.scroll)) else { return };
    match hit {
        Hit::Toggle(key) => {
            let Some(f) = field(&key) else { return };
            let now = model(|m| m.shown(&key)).map_or(f["raw"].as_i64().unwrap_or(0), i64::from);
            model(|m| m.set(&key, if now != 0 { 0 } else { 1 }));
        }
        Hit::Choice(key) => {
            let Some(f) = field(&key) else { return };
            let now = model(|m| m.shown(&key)).map_or(f["raw"].as_i64().unwrap_or(0), i64::from);
            let choices: Vec<(i64, String)> = f["choices"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| (c["value"].as_i64().unwrap_or(0), c["label"].as_str().unwrap_or("").to_string()))
                .collect();
            let items: Vec<(u32, &str, bool)> = choices.iter().enumerate().map(|(i, (v, l))| (i as u32 + 1, l.as_str(), *v == now)).collect();
            let picked = menu(hwnd, screen_point(hwnd, &rect_at, scroll), &items);
            if picked > 0 {
                if let Some((v, _)) = choices.get(picked as usize - 1) {
                    if *v != now {
                        model(|m| m.set(&key, *v));
                    }
                }
            }
        }
        Hit::Load(slot) => model(|m| m.load(slot)),
        Hit::Save(slot) => save_here(hwnd, slot, shown_profile(slot)),
        Hit::More(slot) => {
            // What the row showed at the click, before the menu and its
            // dialog: a poll meanwhile mustn't make it the newer one's.
            let shown = shown_profile(slot);
            let picked = menu(
                hwnd,
                screen_point(hwnd, &rect_at, scroll),
                &[(1, "Rename…", false), (2, "Save Current Settings Here…", false), (0, "", false), (3, "Delete…", false)],
            );
            match picked {
                1 => rename(hwnd, slot, shown),
                2 => save_here(hwnd, slot, shown),
                3 => {
                    let Shown { name, crc, side } = shown;
                    if crate::dialog::confirm(Some(hwnd), &format!("Delete “{name}”?"), "Its settings stay as they are; only the saved profile goes.", "Delete") {
                        model(|m| m.profile("delete", Some(slot), None, crc, side));
                    }
                }
                _ => {}
            }
        }
        Hit::SaveNew => {
            let side = model(|m| m.side());
            let name = crate::dialog::ask_name(
                Some(hwnd),
                "Save as New Profile",
                "The current settings, as a profile this side of the Win/Mac switch then uses. Up to 12 characters; empty for “Profile n”.",
                "",
                "Save",
            );
            match name {
                Some(n) if n.is_empty() => model(|m| m.profile("save", None, None, None, side)),
                Some(n) => model(|m| m.profile("save", None, Some(&n), None, side)),
                None => {}
            }
        }
        Hit::Action(key) => {
            let side = model(|m| m.side());
            let explain = field(&key).and_then(|f| f["explain"].as_str().map(String::from)).unwrap_or_default();
            if crate::dialog::confirm(Some(hwnd), "Reset every setting to its default?", &explain, "Reset Settings") {
                model(|m| m.profile(&key, None, None, None, side));
            }
        }
        Hit::TryAgain => model(Model::retry),
        Hit::Slider { .. } => {}
    }
    pump();
    redraw();
}

/// A profile's name and crc, and the switch's side, as the window shows
/// them, taken at the click, before any menu or dialog: the keyboard refuses
/// the write if the slot or the side has changed since (a poll during the
/// dialog doesn't make it the newer one's; codex, the Windows review, 1).
struct Shown {
    name: String,
    crc: Option<u64>,
    side: u64,
}

fn shown_profile(slot: u8) -> Shown {
    let f = profile_field(slot);
    let name = f.as_ref().and_then(|f| f["name"].as_str().map(String::from)).unwrap_or_default();
    Shown { name, crc: f.and_then(|f| f["crc"].as_u64()), side: model(|m| m.side()) }
}

fn save_here(hwnd: HWND, slot: u8, shown: Shown) {
    let Shown { name, crc, side } = shown;
    if crate::dialog::confirm(Some(hwnd), &format!("Replace “{name}” with the current settings?"), "", "Replace") {
        model(|m| m.profile("save", Some(slot), None, crc, side));
    }
}

fn rename(hwnd: HWND, slot: u8, shown: Shown) {
    let Shown { name, crc, side } = shown;
    // An unnamed one's "Profile n" isn't offered back as its name.
    let initial = if name.starts_with("Profile ") && name.chars().count() <= 9 { "" } else { name.as_str() };
    if let Some(n) = crate::dialog::ask_name(
        Some(hwnd),
        &format!("Rename “{name}”"),
        &format!("Up to 12 characters, as the keyboard's screen shows them. Leave it empty for “Profile {}”.", slot + 1),
        initial,
        "Rename",
    ) {
        model(|m| m.profile("rename", Some(slot), Some(&n), crc, side));
    }
}

fn slider_value(d: &Drag, x: f32) -> i64 {
    let t = ((x - d.x0) / d.w).clamp(0.0, 1.0);
    (d.min + t * (d.max - d.min)).round() as i64
}

fn scroll_by(win: &mut Win, dy: f32) {
    let max = (win.content_h - win.view_h).max(0.0);
    win.scroll = (win.scroll + dy).clamp(0.0, max);
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe { BeginPaint(hwnd, &mut ps) };
            with(|win| {
                let _ = create_target(win);
                let _ = paint(win);
            });
            unsafe {
                let _ = EndPaint(hwnd, &ps);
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
            redraw();
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
            let s = dpi as f32 / 96.0;
            let mut r = RECT { left: 0, top: 0, right: (MIN_W * s) as i32, bottom: (MIN_H * s) as i32 };
            unsafe {
                let _ = AdjustWindowRectExForDpi(&mut r, WS_OVERLAPPEDWINDOW, false, WINDOW_EX_STYLE(0), dpi);
                let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                mmi.ptMinTrackSize = POINT { x: r.right - r.left, y: r.bottom - r.top };
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            with(|win| win.rt = None);
            let r = unsafe { &*(lparam.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            redraw();
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as f32;
            with(|win| {
                if win.drag.is_none() {
                    scroll_by(win, -delta / 120.0 * 48.0);
                }
            });
            redraw();
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = ui::to_dip(hwnd, lparam);
            let send = with(|win| {
                if let Some((y0, s0)) = win.thumb_drag {
                    let track = win.view_h - 8.0;
                    let th = (track * win.view_h / win.content_h.max(1.0)).max(30.0);
                    let span = (track - th).max(1.0);
                    let max = (win.content_h - win.view_h).max(0.0);
                    win.scroll = (s0 + (y - y0) * max / span).clamp(0.0, max);
                    return None;
                }
                if let Some(d) = win.drag.as_mut() {
                    let v = slider_value(d, x);
                    if v != d.value {
                        d.value = v;
                        return Some((d.key.clone(), v));
                    }
                    return None;
                }
                let cy = y + win.scroll;
                let h = win.hits.iter().find(|(r, _)| inside(r, x, cy)).map(|(_, h)| h.clone());
                win.hover = h;
                None
            })
            .flatten();
            if let Some((key, v)) = send {
                model(|m| m.set(&key, v));
                pump();
            }
            redraw();
            let mut tme = windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT>() as u32,
                dwFlags: windows::Win32::UI::Input::KeyboardAndMouse::TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::TrackMouseEvent(&mut tme);
            }
            LRESULT(0)
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            with(|win| win.hover = None);
            redraw();
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let hot = with(|win| win.hover.is_some() || win.drag.is_some()).unwrap_or(false);
            if (lparam.0 & 0xFFFF) as u32 == HTCLIENT {
                if let Ok(c) = unsafe { LoadCursorW(None, if hot { IDC_HAND } else { IDC_ARROW }) } {
                    unsafe { SetCursor(Some(c)) };
                }
                return LRESULT(1);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_LBUTTONDOWN => {
            let (x, y) = ui::to_dip(hwnd, lparam);
            let send = with(|win| {
                if win.thumb.is_some_and(|t| inside(&t, x, y)) {
                    win.thumb_drag = Some((y, win.scroll));
                    return None;
                }
                let cy = y + win.scroll;
                let hit = win.hits.iter().find(|(r, _)| inside(r, x, cy)).map(|(_, h)| h.clone());
                #[cfg(debug_assertions)]
                crate::log::line(&format!("settings window: down at {x:.0},{cy:.0}: {hit:?} ({} regions, dpi {}, lparam {:#x})", win.hits.len(), unsafe { GetDpiForWindow(hwnd) }, lparam.0));
                if let Some(Hit::Slider { key, min, max, x0, w }) = hit {
                    let mut d = Drag { key, min, max, x0, w, value: 0 };
                    d.value = slider_value(&d, x);
                    let send = (d.key.clone(), d.value);
                    win.drag = Some(d);
                    return Some(send);
                }
                win.pressed = hit;
                None
            })
            .flatten();
            if let Some((key, v)) = send {
                model(|m| {
                    m.dragging = true;
                    m.set(&key, v);
                });
                pump();
            }
            unsafe { SetCapture(hwnd) };
            redraw();
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            unsafe {
                let _ = ReleaseCapture();
            }
            let (x, y) = ui::to_dip(hwnd, lparam);
            enum Up {
                Nothing,
                Dropped(String, i64),
                Click(Hit, D2D_RECT_F),
            }
            let up = with(|win| {
                win.thumb_drag = None;
                if let Some(d) = win.drag.take() {
                    return Up::Dropped(d.key, d.value);
                }
                let cy = y + win.scroll;
                let at = win.hits.iter().find(|(r, _)| inside(r, x, cy)).cloned();
                match (win.pressed.take(), at) {
                    (Some(p), Some((r, h))) if p == h => Up::Click(h, r),
                    _ => Up::Nothing,
                }
            })
            .unwrap_or(Up::Nothing);
            match up {
                Up::Dropped(key, v) => {
                    model(|m| {
                        m.dragging = false;
                        m.set(&key, v);
                    });
                    pump();
                }
                Up::Click(h, r) => fire(h, r),
                Up::Nothing => {}
            }
            redraw();
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            // Capture taken away mid-drag (a dialog, Alt+Tab): the drag ends
            // where it was.
            let dropped = with(|win| {
                win.thumb_drag = None;
                win.drag.take()
            })
            .flatten();
            if let Some(d) = dropped {
                model(|m| {
                    m.dragging = false;
                    m.set(&d.key, d.value);
                });
                pump();
                redraw();
            }
            LRESULT(0)
        }
        WM_KEYDOWN if wparam.0 == VK_ESCAPE.0 as usize => {
            close();
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_POLL => {
            // Only while it can be seen: minimized, the keyboard is left alone.
            if unsafe { IsWindowVisible(hwnd).as_bool() && !IsIconic(hwnd).as_bool() } {
                model(Model::poll);
                pump();
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            // Back in front: read again (only where the read is a look).
            if (wparam.0 & 0xFFFF) as u32 != WA_INACTIVE {
                model(Model::poll);
                pump();
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SETTINGS_DONE => {
            let answer = ANSWER.lock().unwrap().take();
            let effect = answer.and_then(|a| model(|m| m.done(a)));
            pump();
            redraw();
            #[cfg(debug_assertions)]
            snapshot_if_asked();
            let owner = with(|w| w.owner);
            // A failed save's warning holds the quit until it's dismissed:
            // the app's close mustn't take it down with its owner (codex, the
            // Windows review, 2).
            let failed = match effect {
                Some(Effect::SaveFailed(why)) => {
                    WARNING.store(true, Ordering::Relaxed);
                    Some(why)
                }
                None => None,
            };
            if let (Some(o), false) = (owner, busy()) {
                // The app's pending close, waiting for the last change: told
                // once the window's work is done, not at every answer of a
                // drag (the main window's view reads files).
                unsafe {
                    let _ = PostMessageW(Some(o), ui::WM_APP_REFRESH, WPARAM(0), LPARAM(0));
                }
            }
            if let Some(why) = failed {
                let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
                crate::dialog::warn(
                    if visible { Some(hwnd) } else { owner },
                    "The keyboard didn't save your last change",
                    &format!("{why} It may be undone when the keyboard next starts. Open Keyboard Settings to check it."),
                );
                WARNING.store(false, Ordering::Relaxed);
                if let (Some(o), false) = (owner, busy()) {
                    unsafe {
                        let _ = PostMessageW(Some(o), ui::WM_APP_REFRESH, WPARAM(0), LPARAM(0));
                    }
                }
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            let dark = ui::system_dark();
            with(|win| win.dark = dark);
            ui::set_dark_title(hwnd, dark);
            redraw();
            LRESULT(0)
        }
        WM_CLOSE => {
            close();
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}


// ---------------------------------------------------------------------------
// A debug build's snapshot, for review without a screen
// ---------------------------------------------------------------------------

/// `--settings-snapshot PATH [--dark|--light]`: once the window has read the
/// keyboard, its content, whole, as a PNG at 1.5x; then the app quits.
#[cfg(debug_assertions)]
static SNAPSHOT: Mutex<Option<(std::path::PathBuf, Option<bool>)>> = Mutex::new(None);

#[cfg(debug_assertions)]
pub fn snapshot_when_read(path: std::path::PathBuf, dark: Option<bool>) {
    *SNAPSHOT.lock().unwrap() = Some((path, dark));
}

#[cfg(debug_assertions)]
fn snapshot_if_asked() {
    if model(|m| matches!(m.state(), State::Loading)) {
        return;
    }
    let Some((path, dark)) = SNAPSHOT.lock().unwrap().take() else { return };
    let r = render_png(&path, dark.unwrap_or_else(ui::system_dark));
    crate::log::line(&format!("settings snapshot {}: {r:?}", path.display()));
    unsafe { PostQuitMessage(0) };
}

/// `--settings-snapshot PATH --describe FILE`: the window drawn from a saved
/// describe answer (`ak820 settings get --json`), no agent or window needed.
#[cfg(debug_assertions)]
pub fn render_from(path: &std::path::Path, dark: bool, describe: serde_json::Value) -> windows::core::Result<()> {
    model(|m| m.state = Some(State::Loaded(describe)));
    render_png(path, dark)
}

#[cfg(debug_assertions)]
fn render_png(path: &std::path::Path, dark: bool) -> windows::core::Result<()> {
    use windows::Win32::Foundation::GENERIC_WRITE;
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
        WICBitmapCacheOnLoad, WICBitmapEncoderNoCache,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    let d2d: ID2D1Factory = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
    let dw: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let fmt = make_formats(&dw)?;
    let wic: IWICImagingFactory = unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)? };
    // AK820_SNAPSHOT_SCALE: a closer look at small drawing.
    let scale = std::env::var("AK820_SNAPSHOT_SCALE").ok().and_then(|s| s.parse::<f32>().ok()).filter(|s| (1.0..=6.0).contains(s)).unwrap_or(1.5);
    let props = D2D1_RENDER_TARGET_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
        dpiX: 96.0 * scale,
        dpiY: 96.0 * scale,
        ..Default::default()
    };
    let draw = |w: u32, h: u32, vh: f32| -> windows::core::Result<(windows::Win32::Graphics::Imaging::IWICBitmap, f32)> {
        let bmp = unsafe { wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)? };
        let rt = unsafe { d2d.CreateWicBitmapRenderTarget(&bmp, &props)? };
        let p = Painter { rt: &rt, dw: &dw, fmt: &fmt, pal: ui::palette(dark, ui::accent(dark)), hover: None, dark };
        unsafe {
            rt.BeginDraw();
            rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            rt.Clear(Some(&p.pal.bg.d2d()));
        }
        let h = draw_content(&p, None, START_W, vh, &mut Vec::new())?;
        unsafe { rt.EndDraw(None, None)? };
        Ok((bmp, h))
    };
    // Measured first, then drawn whole.
    let (_, h) = draw(8, 8, START_H)?;
    let vh = h.max(MIN_H);
    let (bmp, _) = draw((START_W * scale).ceil() as u32, (vh * scale).ceil() as u32, vh)?;
    let stream = unsafe { wic.CreateStream()? };
    let wpath = wz(&path.to_string_lossy());
    unsafe { stream.InitializeFromFilename(PCWSTR(wpath.as_ptr()), GENERIC_WRITE.0)? };
    let enc = unsafe { wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())? };
    unsafe { enc.Initialize(&stream, WICBitmapEncoderNoCache)? };
    let mut frame = None;
    unsafe { enc.CreateNewFrame(&mut frame, std::ptr::null_mut())? };
    let frame = frame.ok_or_else(windows::core::Error::empty)?;
    unsafe {
        frame.Initialize(None)?;
        frame.WriteSource(&bmp, std::ptr::null())?;
        frame.Commit()?;
        enc.Commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_read_as_the_keyboards_menu_shows_them() {
        assert_eq!(shown_text("percent", 33, ""), "13%");
        assert_eq!(shown_text("hue", 177, ""), "248°");
        assert_eq!(shown_text("hue-offset", 231, ""), "+324°");
        assert_eq!(shown_text("level", 0, ""), "Off");
        assert_eq!(shown_text("level", 1, ""), "1%");
        assert_eq!(shown_text("choice", 1, "Both"), "Both");
    }

    #[test]
    fn a_drag_maps_the_track_to_the_range() {
        let d = Drag { key: "hue".into(), min: 0.0, max: 255.0, x0: 100.0, w: 140.0, value: 0 };
        assert_eq!(slider_value(&d, 50.0), 0);
        assert_eq!(slider_value(&d, 240.0), 255);
        assert_eq!(slider_value(&d, 170.0), 128);
        let l = Drag { key: "screen".into(), min: 0.0, max: 100.0, x0: 0.0, w: 162.0, value: 0 };
        assert_eq!(slider_value(&l, 81.0), 50);
    }

    #[test]
    fn the_swatch_is_a_hue() {
        let red = hue_color(0.0);
        assert!(red.0 > 0.9 && red.1 < 0.2 && red.2 < 0.2);
        let blue = hue_color(2.0 / 3.0);
        assert!(blue.2 > 0.9 && blue.0 < 0.2);
    }
}
