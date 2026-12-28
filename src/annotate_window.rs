//! Puts the marks of `annotate` on the screen: Direct2D and DirectWrite paint into a picture that a layered window shows.
//! The window lets clicks through and never takes the focus, but unlike the second pointer it is captured,
//! so the model sees what it drew.
use crate::annotate::{Draw, Layer, Measure, P, Painter, Rf, Rgb, brightness};
use crate::overlay::{Bar, BarKind};
use anyhow::Result;
use std::time::Instant;
use std::cell::RefCell;
use std::collections::HashMap;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, w};
use windows_numerics::Vector2;

const FONT: &str = "Microsoft YaHei UI";

fn v(p: P) -> Vector2 {
    Vector2 { x: p.0, y: p.1 }
}

fn rgba(c: Rgb, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.0 as f32 / 255.0, g: c.1 as f32 / 255.0, b: c.2 as f32 / 255.0, a }
}

/// A 32-bit top-down picture with a device context, which Direct2D draws into and the window shows.
struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl Dib {
    fn new(w: i32, h: i32) -> Result<Self> {
        let head = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() };
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &BITMAPINFO { bmiHeader: head, ..Default::default() }, DIB_RGB_COLORS, &mut bits, None, 0)?;
            SelectObject(dc, bitmap.into());
            Ok(Self { dc, bitmap, bits: bits.cast(), w, h })
        }
    }

    /// Premultiplied BGRA rows of the top left `w` x `h`.
    fn pixels(&self, w: i32, h: i32) -> Vec<u8> {
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h.min(self.h) {
            let row = unsafe { std::slice::from_raw_parts(self.bits.add((y * self.w * 4) as usize), (w.min(self.w) * 4) as usize) };
            out.extend_from_slice(row);
        }
        out
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

/// Direct2D and DirectWrite, drawing into a picture.
pub struct D2 {
    factory: ID2D1Factory,
    dw: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    stroke: ID2D1StrokeStyle,
    formats: RefCell<HashMap<u32, IDWriteTextFormat>>,
    layouts: RefCell<HashMap<(String, u32, u32, bool), IDWriteTextLayout>>,
    dib: Option<Dib>,
}

impl D2 {
    pub fn new() -> Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                // one unit is one pixel; marks bring their own display scaling
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            };
            let target = factory.CreateDCRenderTarget(&props)?;
            let round = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 10.0,
                dashStyle: D2D1_DASH_STYLE_SOLID,
                dashOffset: 0.0,
            };
            let stroke = factory.CreateStrokeStyle(&round, None)?;
            Ok(Self { factory, dw, target, stroke, formats: RefCell::new(HashMap::new()), layouts: RefCell::new(HashMap::new()), dib: None })
        }
    }

    fn format(&self, font: f32) -> Result<IDWriteTextFormat> {
        let key = (font * 10.0).round() as u32;
        if let Some(f) = self.formats.borrow().get(&key) {
            return Ok(f.clone());
        }
        let f = unsafe {
            self.dw.CreateTextFormat(&HSTRING::from(FONT), None, DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, font, w!("zh-cn"))?
        };
        self.formats.borrow_mut().insert(key, f.clone());
        Ok(f)
    }

    fn layout(&self, text: &str, font: f32, max_w: f32, center: bool) -> Result<IDWriteTextLayout> {
        let key = (text.to_string(), (font * 10.0).round() as u32, (max_w * 4.0).round() as u32, center);
        if let Some(layout) = self.layouts.borrow().get(&key) {
            return Ok(layout.clone());
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let layout = unsafe { self.dw.CreateTextLayout(&wide, &self.format(font)?, max_w.max(1.0), 1e5)? };
        if center {
            unsafe { layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)? };
        }
        let mut cache = self.layouts.borrow_mut();
        if cache.len() >= 512 {
            cache.clear();
        }
        cache.insert(key, layout.clone());
        Ok(layout)
    }

    /// Paint `draws` over `area` (whole desktop pixels) into the picture; returns its size in pixels.
    fn render(&mut self, draws: &[Draw], area: Rf) -> Result<(i32, i32)> {
        let (w, h) = (((area[2] - area[0]) as i32).max(1), ((area[3] - area[1]) as i32).max(1));
        if self.dib.as_ref().is_none_or(|d| d.w < w || d.h < h) {
            // room to grow, so a mark that is being drawn does not need a new picture every frame
            let round = |n: i32| (n + 255) / 256 * 256;
            let (cw, ch) = self.dib.as_ref().map_or((0, 0), |d| (d.w, d.h));
            self.dib = Some(Dib::new(round(w).max(cw), round(h).max(ch))?);
        }
        let dib = self.dib.as_ref().expect("made above");
        let t = &self.target;
        unsafe {
            t.BindDC(dib.dc, &RECT { left: 0, top: 0, right: dib.w, bottom: dib.h })?;
            t.BeginDraw();
            t.Clear(Some(&D2D1_COLOR_F::default()));
            t.SetTransform(&windows_numerics::Matrix3x2::translation(-area[0], -area[1]));
            t.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = t.CreateSolidColorBrush(&rgba(Rgb(0, 0, 0), 1.0), None)?;
            for d in draws {
                match d {
                    Draw::Stroke { points, width, color, alpha } if points.len() > 1 => {
                        let path = self.factory.CreatePathGeometry()?;
                        let sink = path.Open()?;
                        sink.BeginFigure(v(points[0]), D2D1_FIGURE_BEGIN_HOLLOW);
                        let rest: Vec<Vector2> = points[1..].iter().map(|&p| v(p)).collect();
                        sink.AddLines(&rest);
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                        sink.Close()?;
                        // a soft dark edge keeps the line visible on any background
                        brush.SetColor(&rgba(Rgb(0, 0, 0), 0.22 * alpha));
                        t.DrawGeometry(&path, &brush, width + 2.5, &self.stroke);
                        brush.SetColor(&rgba(*color, *alpha));
                        t.DrawGeometry(&path, &brush, *width, &self.stroke);
                    }
                    Draw::Fill { rect: [x0, y0, x1, y1], ellipse, color, alpha } => {
                        brush.SetColor(&rgba(*color, 0.94 * alpha));
                        if *ellipse {
                            let (rx, ry) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
                            t.FillEllipse(&D2D1_ELLIPSE { point: v((x0 + rx, y0 + ry)), radiusX: rx, radiusY: ry }, &brush);
                        } else {
                            t.FillRectangle(&D2D_RECT_F { left: *x0, top: *y0, right: *x1, bottom: *y1 }, &brush);
                        }
                    }
                    Draw::Rounded { rect: [x0, y0, x1, y1], radius, color, alpha } => {
                        let radius = radius.clamp(0.0, ((x1 - x0).abs().min((y1 - y0).abs())) / 2.0);
                        brush.SetColor(&rgba(*color, *alpha));
                        let rect = D2D_RECT_F { left: *x0, top: *y0, right: *x1, bottom: *y1 };
                        t.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, &brush);
                    }
                    Draw::Outline { rect: [x0, y0, x1, y1], radius, ellipse, width, color, alpha } => {
                        brush.SetColor(&rgba(*color, *alpha));
                        if *ellipse {
                            let (rx, ry) = ((x1 - x0) / 2.0, (y1 - y0) / 2.0);
                            t.DrawEllipse(&D2D1_ELLIPSE { point: v((x0 + rx, y0 + ry)), radiusX: rx, radiusY: ry }, &brush, *width, &self.stroke);
                        } else {
                            let radius = radius.clamp(0.0, ((x1 - x0).abs().min((y1 - y0).abs())) / 2.0);
                            let rect = D2D_RECT_F { left: *x0, top: *y0, right: *x1, bottom: *y1 };
                            t.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, &brush, *width, &self.stroke);
                        }
                    }
                    Draw::Text { area: [x0, y0, x1, y1], text, font, pad, center, color, plate, alpha } => {
                        if let Some(p) = plate {
                            let radius = (pad.1 * 1.25).min((y1 - y0) / 2.0);
                            brush.SetColor(&rgba(*p, 0.92 * alpha));
                            let rect = D2D_RECT_F { left: *x0, top: *y0, right: *x1, bottom: *y1 };
                            t.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius }, &brush);
                        }
                        if text.is_empty() {
                            continue;
                        }
                        // the same width it was measured with, so lines break where they will in the end
                        let layout = self.layout(text, *font, x1 - x0 - 2.0 * pad.0 + 1.0, *center)?;
                        let at = (x0 + pad.0, y0 + pad.1);
                        if plate.is_none() && !center {
                            // letters right on the screen get an edge, so that they can be read on anything
                            let edge = if brightness(*color) > 110.0 { Rgb(0, 0, 0) } else { Rgb(255, 255, 255) };
                            brush.SetColor(&rgba(edge, 0.5 * alpha));
                            let d = (font / 14.0).max(1.0);
                            for (dx, dy) in [(-d, 0.0), (d, 0.0), (0.0, -d), (0.0, d), (-d, -d), (d, d), (-d, d), (d, -d)] {
                                t.DrawTextLayout(v((at.0 + dx, at.1 + dy)), &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                            }
                        }
                        brush.SetColor(&rgba(*color, *alpha));
                        t.DrawTextLayout(v(at), &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
                    }
                    Draw::Stroke { .. } => {}
                }
            }
            t.EndDraw(None, None)?;
        }
        Ok((w, h))
    }

    /// The marks as a picture of their own, for pretend desktops and for looking at them without a screen.
    pub fn layer(&mut self, draws: &[Draw], area: Rf) -> Result<Layer> {
        let area = whole(area);
        let (w, h) = self.render(draws, area)?;
        Ok(Layer { x: area[0] as i32, y: area[1] as i32, w, h, px: self.dib.as_ref().expect("rendered").pixels(w, h) })
    }
}

fn whole(a: Rf) -> Rf {
    [a[0].floor(), a[1].floor(), a[2].ceil(), a[3].ceil()]
}

impl Measure for D2 {
    fn text(&self, text: &str, font: f32, max_w: f32) -> (f32, f32) {
        let mut m = DWRITE_TEXT_METRICS::default();
        match self.layout(text, font, max_w, false).and_then(|l| unsafe { l.GetMetrics(&mut m) }.map_err(Into::into)) {
            Ok(()) => (m.widthIncludingTrailingWhitespace.min(max_w).ceil(), m.height.ceil()),
            Err(_) => (text.chars().count() as f32 * font, font * 1.4),
        }
    }
}

extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

/// A layered window, as large as what it shows.
struct Sheet {
    hwnd: HWND,
    shown: bool,
}

impl Sheet {
    fn new() -> Result<Self> {
        unsafe {
            let module = GetModuleHandleW(None)?;
            let class = w!("auralis ink");
            // registering twice is harmless
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: module.into(), lpszClassName: class, ..Default::default() });
            let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            let hwnd = CreateWindowExW(ex, class, w!("auralis ink"), WS_POPUP, 0, 0, 0, 0, None, None, Some(module.into()), None)?;
            Ok(Self { hwnd, shown: false })
        }
    }

    fn hide(&mut self) {
        if std::mem::take(&mut self.shown) {
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }

    fn show(&mut self, d2: &mut D2, draws: &[Draw], area: Option<Rf>) -> Result<()> {
        let Some(area) = area.filter(|_| !draws.is_empty()).map(whole) else {
            self.hide();
            return Ok(());
        };
        let (w, h) = d2.render(draws, area)?;
        let dib = d2.dib.as_ref().expect("rendered");
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        let at = POINT { x: area[0] as i32, y: area[1] as i32 };
        unsafe {
            UpdateLayeredWindow(self.hwnd, None, Some(&at), Some(&SIZE { cx: w, cy: h }), Some(dib.dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA)?;
            if !self.shown {
                // just under the second pointer, which stays on top
                let pointer = FindWindowW(w!("auralis pointer"), None).ok().filter(|h| !h.is_invalid());
                let after = pointer.unwrap_or(HWND_TOPMOST);
                let _ = SetWindowPos(self.hwnd, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                self.shown = true;
            }
        }
        Ok(())
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// The marks, and in a window of its own the button that closes a text. The button also lets clicks through as far as Windows
/// is concerned: the mouse hook takes the click before it gets anywhere. It is left out of captures, since the model has no use for it.
pub struct Canvas {
    d2: D2,
    marks: Sheet,
    button: Sheet,
}

impl Canvas {
    pub fn new() -> Result<Self> {
        let (marks, button) = (Sheet::new()?, Sheet::new()?);
        // if this is refused, the model sees a small cross now and then
        let _ = unsafe { SetWindowDisplayAffinity(button.hwnd, WDA_EXCLUDEFROMCAPTURE) };
        Ok(Self { d2: D2::new()?, marks, button })
    }
}

impl Measure for Canvas {
    fn text(&self, text: &str, font: f32, max_w: f32) -> (f32, f32) {
        self.d2.text(text, font, max_w)
    }
}

impl Painter for Canvas {
    fn show(&mut self, draws: &[Draw], area: Option<Rf>) -> Result<()> {
        self.marks.show(&mut self.d2, draws, area)
    }

    fn button(&mut self, draws: &[Draw], area: Option<Rf>) {
        let _ = self.button.show(&mut self.d2, draws, area);
    }

    fn pump(&mut self) {
        let mut m = MSG::default();
        while unsafe { PeekMessageW(&mut m, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe { DispatchMessageW(&m) };
        }
    }
}

// Aurora Obsidian palette, taken from assets/logo-mark.svg and assets/banner.svg.
const NIGHT: Rgb = Rgb(7, 17, 31);
const MIDNIGHT: Rgb = Rgb(11, 28, 51);
const AURORA_CYAN: Rgb = Rgb(56, 217, 255);
const ICE_BLUE: Rgb = Rgb(125, 155, 255);
const AURORA_VIOLET: Rgb = Rgb(139, 124, 255);
const CHAMPAGNE: Rgb = Rgb(233, 200, 138);
const STARLIGHT: Rgb = Rgb(245, 247, 251);
const CORAL: Rgb = Rgb(255, 132, 146);

fn accent(kind: BarKind) -> Rgb {
    match kind {
        BarKind::Listening => AURORA_CYAN,
        BarKind::Transcribing => ICE_BLUE,
        BarKind::Working => CHAMPAGNE,
        BarKind::Waiting => AURORA_VIOLET,
    }
}

fn state_label(kind: BarKind) -> &'static str {
    match kind {
        BarKind::Listening => "正在听你说",
        BarKind::Transcribing => "正在理解语音",
        BarKind::Working => "正在为你操作",
        BarKind::Waiting => "等待下一步",
    }
}

fn grow([x0, y0, x1, y1]: Rf, by: f32) -> Rf {
    [x0 - by, y0 - by, x1 + by, y1 + by]
}

fn fade(draw: Draw, reveal: f32) -> Draw {
    let reveal = reveal.clamp(0.0, 1.0);
    match draw {
        Draw::Fill { rect, ellipse, color, alpha } => Draw::Fill { rect, ellipse, color, alpha: alpha * reveal },
        Draw::Rounded { rect, radius, color, alpha } => Draw::Rounded { rect, radius, color, alpha: alpha * reveal },
        Draw::Outline { rect, radius, ellipse, width, color, alpha } => Draw::Outline { rect, radius, ellipse, width, color, alpha: alpha * reveal },
        Draw::Stroke { points, width, color, alpha } => Draw::Stroke { points, width, color, alpha: alpha * reveal },
        Draw::Text { area, text, font, pad, center, color, plate, alpha } => Draw::Text { area, text, font, pad, center, color, plate, alpha: alpha * reveal },
    }
}

fn fit(m: &impl Measure, text: &str, font: f32, max_w: f32) -> (String, f32, f32) {
    // Task names come from the model; keep them on one line even if they contain line breaks.
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let measure = |s: &str| {
        let (w, h) = m.text(s, font, max_w + 1.0);
        (w, h)
    };
    let (_, line_h) = measure("…");
    let one_line = |w: f32, h: f32| w <= max_w && h <= line_h * 1.55;
    let (w, h) = measure(&text);
    if one_line(w, h) {
        return (text.to_string(), w, h);
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    let (mut best, mut best_w, mut best_h) = ("…".to_string(), max_w, 0.0);
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        let (w, h) = measure(&candidate);
        if one_line(w, h) {
            lo = mid;
            (best, best_w, best_h) = (candidate, w, h);
        } else {
            hi = mid - 1;
        }
    }
    if best_h == 0.0 {
        best_h = line_h;
    }
    (best, best_w, best_h)
}

fn wave_heights(kind: BarKind, phase: f32) -> [f32; 3] {
    let t = phase * std::f32::consts::TAU;
    let [a, b, c] = match kind {
        BarKind::Listening => [
            0.46 + 0.24 * (t * 1.8).sin(),
            0.78 + 0.22 * (t * 2.3 + 0.9).sin(),
            0.56 + 0.26 * (t * 2.0 + 2.0).sin(),
        ],
        BarKind::Transcribing => [
            0.58 + 0.22 * (t * 2.8).sin(),
            0.74 + 0.24 * (t * 3.2 + 1.1).sin(),
            0.48 + 0.20 * (t * 2.5 + 2.2).sin(),
        ],
        BarKind::Working => [
            0.38 + 0.16 * (t * 1.5).sin(),
            0.72 + 0.24 * (t * 1.9 + 0.7).sin(),
            0.44 + 0.16 * (t * 1.7 + 1.8).sin(),
        ],
        BarKind::Waiting => [0.34, 0.52 + 0.08 * (t * 1.1).sin(), 0.34],
    };
    [a.clamp(0.24, 1.0), b.clamp(0.24, 1.0), c.clamp(0.24, 1.0)]
}

/// How the bar looks with its top left corner at 0, 0: the pieces, its size, and which part of it is the stop button.
/// The size includes an eight-pixel shadow margin around the 46-pixel capsule.
fn pill(bar: &Bar, phase: f32, reveal: f32, m: &impl Measure) -> (Vec<Draw>, P, Option<Rf>) {
    const STOP: &str = "停止";
    let k = bar.scale;
    let margin = 8.0 * k;
    let ch = 46.0 * k;
    let state = accent(bar.kind);
    let stop_font = 12.0 * k;
    let (sw, sh) = if bar.stop { m.text(STOP, stop_font, 80.0 * k) } else { (0.0, 0.0) };
    let button_w = (33.0 * k + sw).ceil();
    let title_font = 13.2 * k;
    let caption_font = 9.5 * k;
    let title_max = if bar.stop { 238.0 * k } else { 258.0 * k };
    let (title, tw, th) = fit(m, &bar.text, title_font, title_max);
    let titled = matches!(bar.kind, BarKind::Working | BarKind::Waiting) && !matches!(bar.text.as_str(), "执行中" | "等待用户操作");
    let (caption, cw, cap_h) = if titled {
        let (cw, ch_) = m.text(state_label(bar.kind), caption_font, 180.0 * k);
        (Some(state_label(bar.kind).to_string()), cw, ch_)
    } else {
        (None, 0.0, 0.0)
    };
    let text_w = tw.max(cw);
    let orb = 30.0 * k;
    let left = 13.0 * k;
    let orb_gap = 10.0 * k;
    let right = 13.0 * k;
    let stop_gap = 11.0 * k + k + 9.0 * k + button_w + 8.0 * k;
    let cw_total = (left + orb + orb_gap + text_w + if bar.stop { stop_gap } else { right }).ceil();
    let (w, h) = ((cw_total + 2.0 * margin).ceil(), (ch + 2.0 * margin).ceil());
    let body = [margin, margin, margin + cw_total, margin + ch];
    let radius = 23.0 * k;
    let cx = body[0] + left + orb / 2.0;
    let cy = body[1] + ch / 2.0;

    let mut out = vec![
        // Soft navy shadow and a faint state-coloured halo keep the capsule legible over both light and dark windows.
        Draw::Rounded { rect: grow(body, 7.0 * k), radius: radius + 7.0 * k, color: NIGHT, alpha: 0.05 },
        Draw::Rounded { rect: grow(body, 5.0 * k), radius: radius + 5.0 * k, color: NIGHT, alpha: 0.10 },
        Draw::Rounded { rect: grow(body, 3.0 * k), radius: radius + 3.0 * k, color: NIGHT, alpha: 0.18 },
        Draw::Rounded { rect: grow(body, 1.0 * k), radius: radius + k, color: state, alpha: 0.16 },
        Draw::Rounded { rect: body, radius, color: MIDNIGHT, alpha: 0.985 },
        Draw::Rounded { rect: grow(body, -1.5 * k), radius: radius - 1.5 * k, color: Rgb(20, 49, 79), alpha: 0.36 },
        Draw::Rounded { rect: [body[0] + 15.0 * k, body[1] + 1.2 * k, body[2] - 15.0 * k, body[1] + 2.0 * k], radius: 0.4 * k, color: STARLIGHT, alpha: 0.14 },
        Draw::Outline { rect: body, radius, ellipse: false, width: 1.15 * k, color: Rgb(217, 231, 250), alpha: 0.18 },
        Draw::Outline { rect: grow(body, -1.25 * k), radius: radius - 1.25 * k, ellipse: false, width: 0.8 * k, color: state, alpha: 0.20 },
    ];

    // The emblem is an aurora voice orb; its three bars respond to what the assistant is doing.
    out.push(Draw::Outline { rect: [cx - 17.5 * k, cy - 17.5 * k, cx + 17.5 * k, cy + 17.5 * k], radius: 17.5 * k, ellipse: true, width: 2.0 * k, color: state, alpha: 0.17 });
    out.push(Draw::Fill { rect: [cx - orb / 2.0, cy - orb / 2.0, cx + orb / 2.0, cy + orb / 2.0], ellipse: true, color: NIGHT, alpha: 0.86 });
    out.push(Draw::Outline { rect: [cx - orb / 2.0, cy - orb / 2.0, cx + orb / 2.0, cy + orb / 2.0], radius: orb / 2.0, ellipse: true, width: 1.2 * k, color: state, alpha: 0.72 });
    let bars = wave_heights(bar.kind, phase);
    let bar_w = 2.5 * k;
    for (i, height) in bars.into_iter().enumerate() {
        let bx = cx + (i as f32 - 1.0) * 5.2 * k;
        let bh = 14.0 * k * height;
        out.push(Draw::Rounded {
            rect: [bx - bar_w / 2.0, cy - bh / 2.0, bx + bar_w / 2.0, cy + bh / 2.0],
            radius: bar_w / 2.0,
            color: if i == 1 { STARLIGHT } else { state },
            alpha: 0.96,
        });
    }

    let text_x = body[0] + left + orb + orb_gap;
    if let Some(caption) = caption {
        let both = cap_h + 1.5 * k + th;
        let top = cy - both / 2.0;
        out.push(Draw::Text {
            area: [text_x, top, text_x + cw, top + cap_h],
            text: caption,
            font: caption_font,
            pad: (0.0, 0.0),
            center: false,
            color: state,
            plate: None,
            alpha: 0.94,
        });
        out.push(Draw::Text {
            area: [text_x, top + cap_h + 1.5 * k, text_x + tw, top + both],
            text: title,
            font: title_font,
            pad: (0.0, 0.0),
            center: false,
            color: STARLIGHT,
            plate: None,
            alpha: 1.0,
        });
    } else {
        out.push(Draw::Text {
            area: [text_x, cy - th / 2.0, text_x + tw, cy + th / 2.0],
            text: title,
            font: title_font,
            pad: (0.0, 0.0),
            center: false,
            color: STARLIGHT,
            plate: None,
            alpha: 1.0,
        });
    }

    // A moving sliver is a quiet progress cue for the two states that wait on something.
    if matches!(bar.kind, BarKind::Transcribing | BarKind::Working) {
        let track_x1 = if bar.stop { body[2] - stop_gap + 4.0 * k } else { body[2] - 14.0 * k };
        let (x0, x1, y) = (body[0] + 16.0 * k, track_x1, body[3] - 5.0 * k);
        let track = (x1 - x0).max(20.0 * k);
        out.push(Draw::Rounded { rect: [x0, y, x0 + track, y + 2.0 * k], radius: k, color: STARLIGHT, alpha: 0.10 });
        let seg = (track * 0.27).max(22.0 * k);
        let cycle = if matches!(bar.kind, BarKind::Transcribing) { 1.7 } else { 2.3 };
        let u = (phase / cycle).fract();
        let glide = 0.5 - 0.5 * (u * std::f32::consts::TAU).cos();
        let sx = x0 + (track - seg) * glide;
        out.push(Draw::Rounded { rect: [sx, y, sx + seg, y + 2.0 * k], radius: k, color: state, alpha: 0.95 });
    }

    let button = if bar.stop {
        let by0 = cy - 16.0 * k;
        let by1 = cy + 16.0 * k;
        let bx1 = body[2] - 8.0 * k;
        let bx0 = bx1 - button_w;
        let divider_x = bx0 - 10.0 * k;
        out.push(Draw::Rounded { rect: [divider_x, body[1] + 13.0 * k, divider_x + k, body[3] - 13.0 * k], radius: 0.5 * k, color: STARLIGHT, alpha: 0.10 });
        out.push(Draw::Rounded { rect: [bx0, by0, bx1, by1], radius: 12.0 * k, color: STARLIGHT, alpha: 0.075 });
        out.push(Draw::Outline { rect: [bx0, by0, bx1, by1], radius: 12.0 * k, ellipse: false, width: k, color: STARLIGHT, alpha: 0.15 });
        let stop_x = bx0 + 11.0 * k;
        out.push(Draw::Rounded { rect: [stop_x - 3.5 * k, cy - 3.5 * k, stop_x + 3.5 * k, cy + 3.5 * k], radius: 1.5 * k, color: CORAL, alpha: 0.96 });
        out.push(Draw::Text {
            area: [stop_x + 10.0 * k, cy - sh / 2.0, stop_x + 10.0 * k + sw, cy + sh / 2.0],
            text: STOP.into(),
            font: stop_font,
            pad: (0.0, 0.0),
            center: false,
            color: Rgb(255, 245, 247),
            plate: None,
            alpha: 1.0,
        });
        Some([bx0, body[1], bx1, body[3]])
    } else {
        None
    };
    (out.into_iter().map(|d| fade(d, reveal)).collect(), (w, h), button)
}

fn motion_allowed() -> bool {
    let mut enabled = BOOL(1);
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut enabled as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && enabled.as_bool()
    }
}

struct ActivePill {
    bar: Bar,
    since: Instant,
    /// Only the first appearance fades in; state changes update the live capsule in place.
    reveal_since: Option<Instant>,
    motion: bool,
    last_frame: Instant,
}

/// The window with the bar at the top of the screen. It is only for the user, so without being left out of captures there is none.
pub struct Pill {
    d2: D2,
    sheet: Sheet,
    active: Option<ActivePill>,
}

impl Pill {
    const REVEAL: std::time::Duration = std::time::Duration::from_millis(180);

    pub fn new() -> Result<Self> {
        let sheet = Sheet::new()?;
        unsafe { SetWindowDisplayAffinity(sheet.hwnd, WDA_EXCLUDEFROMCAPTURE)? };
        Ok(Self { d2: D2::new()?, sheet, active: None })
    }

    fn reveal(&self) -> f32 {
        let Some(active) = self.active.as_ref() else {
            return 1.0;
        };
        if !active.motion {
            return 1.0;
        }
        let Some(since) = active.reveal_since else {
            return 1.0;
        };
        let t = since.elapsed().as_secs_f32() / Self::REVEAL.as_secs_f32();
        let t = t.clamp(0.0, 1.0);
        1.0 - (1.0 - t).powi(3)
    }

    fn paint(&mut self) -> Option<[i32; 4]> {
        let active = self.active.as_ref()?;
        let bar = active.bar.clone();
        let phase = if active.motion { active.since.elapsed().as_secs_f32() } else { 0.0 };
        let reveal = self.reveal();
        let (draws, (w, h), stop) = pill(&bar, phase, reveal, &self.d2);
        let [sx, sy, sw, _] = bar.screen;
        let (x, y) = (sx as f32 + ((sw as f32 - w) / 2.0).round(), sy as f32);
        let shift = |r: Rf| [r[0] + x, r[1] + y, r[2] + x, r[3] + y];
        let draws: Vec<Draw> = draws.into_iter().map(|d| match d {
            Draw::Fill { rect, ellipse, color, alpha } => Draw::Fill { rect: shift(rect), ellipse, color, alpha },
            Draw::Rounded { rect, radius, color, alpha } => Draw::Rounded { rect: shift(rect), radius, color, alpha },
            Draw::Outline { rect, radius, ellipse, width, color, alpha } => Draw::Outline { rect: shift(rect), radius, ellipse, width, color, alpha },
            Draw::Stroke { points, width, color, alpha } => Draw::Stroke { points: points.into_iter().map(|p| (p.0 + x, p.1 + y)).collect(), width, color, alpha },
            Draw::Text { area, text, font, pad, center, color, plate, alpha } => Draw::Text { area: shift(area), text, font, pad, center, color, plate, alpha },
        }).collect();
        if self.sheet.show(&mut self.d2, &draws, Some([x, y, x + w, y + h])).is_err() {
            self.active = None;
            self.sheet.hide();
            return None;
        }
        if let Some(active) = &mut self.active {
            active.last_frame = Instant::now();
        }
        stop.map(shift).map(|r| [r[0] as i32, r[1] as i32, r[2].ceil() as i32, r[3].ceil() as i32])
    }

    /// Show the bar, or nothing. Returns where its stop button is.
    pub fn put(&mut self, bar: Option<&Bar>) -> Option<[i32; 4]> {
        let Some(bar) = bar else {
            self.active = None;
            self.sheet.hide();
            return None;
        };
        if self.active.as_ref().is_none_or(|a| a.bar != *bar) {
            let now = Instant::now();
            let first = self.active.is_none();
            self.active = Some(ActivePill {
                bar: bar.clone(),
                since: now,
                reveal_since: first.then_some(now),
                motion: motion_allowed(),
                last_frame: now,
            });
        }
        self.paint()
    }

    /// Time until the next animation frame; None when the capsule can remain still.
    pub fn frame_wait(&self) -> Option<std::time::Duration> {
        let active = self.active.as_ref()?;
        active.motion.then_some(match active.bar.kind {
            // Waiting has no progress to show; a slow breath is enough.
            BarKind::Waiting => std::time::Duration::from_millis(100),
            BarKind::Listening | BarKind::Transcribing | BarKind::Working => std::time::Duration::from_millis(33),
        })
    }

    pub fn tick(&mut self) {
        let Some(interval) = self.frame_wait() else { return };
        if self.active.as_ref().is_some_and(|a| a.last_frame.elapsed() >= interval) {
            let _ = self.paint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::annotate::{Look, Mark, Scene, Shape, cross, tests::SCREEN, union};
    use std::time::{Duration, Instant};
    use windows::Win32::System::StationsAndDesktops::*;

    #[test]
    fn text_is_measured_and_wraps() {
        let d = D2::new().unwrap();
        let (w1, h1) = d.text("点这里", 18.0, 500.0);
        assert!((40.0..70.0).contains(&w1) && (18.0..34.0).contains(&h1), "{w1} {h1}");
        let (w2, h2) = d.text(&"很长的一句话".repeat(20), 18.0, 300.0);
        assert!(w2 <= 300.0 && h2 > 4.0 * h1, "{w2} {h2}");
    }

    #[test]
    fn marks_are_painted_where_they_are() {
        let now = Instant::now();
        let mut d = D2::new().unwrap();
        let mut sc = Scene::default();
        let t = now + Duration::from_secs(3);
        let put = |sc: &mut Scene, id: &str, s: Shape, text: &str, plate: &str| {
            sc.put(Mark::new(id, s, text, Look::named("auto", plate, "auto"), SCREEN, now), now)
        };
        put(&mut sc, "ring", Shape::Circle([100.0, 100.0, 200.0, 140.0]), "", "auto");
        put(&mut sc, "tip", Shape::Text((40.0, 220.0)), "这里", "auto");
        put(&mut sc, "bare", Shape::Text((240.0, 220.0)), "这里", "none");
        put(&mut sc, "box", Shape::Box([260.0, 20.0, 380.0, 80.0]), "模型", "blue");
        let draws = sc.draws(t, &d);
        let mut under = vec![255u8; 400 * 300 * 4];
        d.layer(&draws, union(&sc.areas(t, &d)).unwrap()).unwrap().onto(&mut under, 400, (0, 0));
        let px = |x: usize, y: usize| &under[(y * 400 + x) * 4..][..4];
        assert_eq!(px(150, 120), &[255, 255, 255, 255], "the inside of the circle is left alone");
        assert_eq!(px(5, 5), &[255, 255, 255, 255]);
        // somewhere left of the box the circle passes in violet
        let row: Vec<&[u8]> = (40..100).map(|x| px(x, 120)).collect();
        assert!(row.iter().any(|p| p[0] > 200 && p[1] < 150), "violet line crosses y=120");
        let p = px(43, 232);
        assert!(p[0] < 90 && p[1] < 90, "dark plate {p:?}");
        assert_eq!(px(243, 232), &[255; 4], "no plate");
        let row: Vec<u8> = (250..290).map(|x| px(x, 240)[0]).collect();
        assert!(row.iter().any(|&v| v < 150) && row.contains(&255), "white letters with a dark edge can be read on white: {row:?}");
        let p = px(265, 70);
        assert!(p[0] > 220 && p[2] < 50, "a blue box: {p:?}");
        // the same spot on a desktop whose corner is elsewhere
        let mut under = vec![255u8; 100 * 50 * 4];
        d.layer(&draws, [0.0, 0.0, 400.0, 300.0]).unwrap().onto(&mut under, 100, (30, 210));
        assert!(under[(22 * 100 + 13) * 4] < 90);
    }

    #[test]
    fn the_closing_button_is_a_cross() {
        let mut d = D2::new().unwrap();
        let r = [10.0, 10.0, 32.0, 32.0];
        for (hot, red) in [(false, false), (true, true)] {
            let mut under = vec![0u8; 42 * 42 * 4];
            d.layer(&cross(r, hot), r).unwrap().onto(&mut under, 42, (0, 0));
            let px = |x: usize, y: usize| &under[(y * 42 + x) * 4..][..4];
            assert!(px(21, 21)[..3].iter().all(|&v| v > 200), "{:?}", px(21, 21));
            assert_eq!(px(21, 15)[2] > 200, red, "red while the mouse is on it: {:?}", px(21, 15));
            assert_eq!(&px(11, 11)[..3], [0; 3], "round");
        }
    }

    fn bar(text: &str, kind: BarKind, stop: bool, scale: f32) -> Bar {
        Bar { text: text.into(), kind, stop, screen: [0, 0, 1920, 1080], scale }
    }

    #[test]
    fn the_bar_has_distinct_states_and_a_clear_stop_target() {
        let mut d = D2::new().unwrap();
        let states = [
            (BarKind::Listening, "聆听中", false),
            (BarKind::Transcribing, "正在转写", false),
            (BarKind::Working, "比较三款显卡的价格", true),
            (BarKind::Waiting, "等待用户操作", true),
        ];
        for (kind, text, stop) in states {
            let b = bar(text, kind, stop, 1.0);
            let (draws, size, button) = pill(&b, 0.0, 1.0, &d);
            assert!(draws.len() > 12, "the capsule is composed from layers, shadow, orb, signal, text and controls");
            assert!((58.0..=64.0).contains(&size.1) && size.0 < 450.0, "{size:?}");
            assert_eq!(button.is_some(), stop);
            assert!(button.is_none_or(|b| b[2] <= size.0 && b[3] <= size.1 && b[2] - b[0] > 50.0 && b[3] - b[1] > 40.0), "{size:?} {button:?}");
            let colors: Vec<Rgb> = draws.iter().filter_map(|d| match d {
                Draw::Rounded { color, .. } | Draw::Outline { color, .. } => Some(*color),
                _ => None,
            }).collect();
            assert!(colors.contains(&accent(kind)), "{kind:?} carries its state accent");
            if let Ok(dir) = std::env::var("AURALIS_PICTURES") {
                std::fs::create_dir_all(&dir).unwrap();
                let (draws, size, _) = pill(&bar(text, kind, stop, 2.0), 0.3, 1.0, &d);
                let layer = d.layer(&draws, [0.0, 0.0, size.0, size.1]).unwrap();
                let rgba: Vec<u8> = layer.px.chunks(4).flat_map(|p| {
                    let a = p[3] as u32;
                    let straight = |v: u8| (v as u32 * 255 / a.max(1)).min(255) as u8;
                    [straight(p[2]), straight(p[1]), straight(p[0]), p[3]]
                }).collect();
                let (w, h) = (layer.w as usize + 64, layer.h as usize + 64);
                let mut page = vec![0u8; w * h * 4];
                for y in 0..layer.h as usize {
                    let src = &rgba[y * layer.w as usize * 4..][..layer.w as usize * 4];
                    let start = ((y + 32) * w + 32) * 4;
                    page[start..start + src.len()].copy_from_slice(src);
                }
                image::save_buffer(format!("{dir}/bar-{kind:?}.png"), &page, w as u32, h as u32, image::ColorType::Rgba8).unwrap();
            }
        }
        let (_, long, _) = pill(&bar(&"比较三款显卡的价格".repeat(10), BarKind::Working, true, 1.0), 0.0, 1.0, &d);
        let (_, longer, _) = pill(&bar(&"比较三款显卡的价格".repeat(20), BarKind::Working, true, 1.0), 0.0, 1.0, &d);
        assert_eq!(long.0, longer.0, "long task names are truncated to a stable capsule width");
        assert!(long.0 < 450.0);
        let (draws, size, _) = pill(&bar(&format!("第一行\n{}", "第二行".repeat(80)), BarKind::Working, true, 1.0), 0.0, 1.0, &d);
        let mut saw_ellipsis = false;
        for draw in &draws {
            if let Draw::Text { area, text, .. } = draw {
                saw_ellipsis |= text.ends_with('…');
                assert!(!text.contains('\n'), "the capsule text is kept on one line: {text:?}");
                assert!(area[0] >= 4.0 && area[1] >= 4.0 && area[2] <= size.0 - 4.0 && area[3] <= size.1 - 4.0, "{area:?} in {size:?}");
            }
        }
        assert!(saw_ellipsis, "an overlong task name is visibly shortened");
    }

    /// Runs on a desktop of its own, which is never shown, so nothing appears on the user's screen.
    #[test]
    fn the_bar_stands_at_the_top_lets_clicks_through_and_is_left_out_of_captures() {
        std::thread::spawn(|| unsafe {
            let desk = CreateDesktopW(w!("auralis-bar-test"), None, None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None).unwrap();
            SetThreadDesktop(desk).unwrap();
            let mut p = Pill::new().unwrap();
            assert_eq!(p.put(Some(&bar("聆听中", BarKind::Listening, false, 1.0))), None);
            assert!(p.active.as_ref().unwrap().reveal_since.is_some(), "the first appearance fades in");
            assert!(IsWindowVisible(p.sheet.hwnd).as_bool());
            let ex = GetWindowLongW(p.sheet.hwnd, GWL_EXSTYLE) as u32;
            assert!(ex & WS_EX_TRANSPARENT.0 != 0 && ex & WS_EX_NOACTIVATE.0 != 0);
            let mut a = 0;
            GetWindowDisplayAffinity(p.sheet.hwnd, &mut a).unwrap();
            assert_eq!(a, WDA_EXCLUDEFROMCAPTURE.0);
            let b = p.put(Some(&bar("比较三款显卡", BarKind::Working, true, 1.5))).expect("a stop button");
            assert!(p.active.as_ref().unwrap().reveal_since.is_none(), "a state change updates the visible capsule without fading the whole thing again");
            let mut r = RECT::default();
            GetWindowRect(p.sheet.hwnd, &mut r).unwrap();
            assert!((r.left + r.right - 1920).abs() <= 2 && r.top == 0 && r.bottom < 100, "in the middle of the upper edge: {r:?}");
            assert!(b[0] > r.left && b[2] <= r.right && b[1] >= r.top && b[3] <= r.bottom, "{r:?} {b:?}");
            // on another screen
            let second = p.put(Some(&Bar { screen: [-1280, 100, 1280, 720], ..bar("执行中", BarKind::Working, true, 1.0) })).unwrap();
            assert!(second[2] < -500 && second[0] > -700 && second[1] == 108, "{second:?}");
            assert_eq!(p.put(None), None);
            assert!(!IsWindowVisible(p.sheet.hwnd).as_bool());
        })
        .join()
        .unwrap();
    }

    /// Runs on a desktop of its own, which is never shown, so nothing appears on the user's screen.
    #[test]
    fn the_window_lets_clicks_through_and_is_captured() {
        std::thread::spawn(|| unsafe {
            let desk = CreateDesktopW(w!("auralis-ink-test"), None, None, DESKTOP_CONTROL_FLAGS(0), GENERIC_ALL.0, None).unwrap();
            SetThreadDesktop(desk).unwrap();
            let mut c = Canvas::new().unwrap();
            let now = Instant::now();
            let mut sc = Scene::default();
            sc.put(Mark::new("box", Shape::Box([300.0, 200.0, 500.0, 260.0]), "", Look::default(), SCREEN, now), now);
            let t = now + Duration::from_secs(2);
            let draws = sc.draws(t, &c);
            c.show(&draws, union(&sc.areas(t, &c))).unwrap();
            c.button(&cross([490.0, 190.0, 512.0, 212.0], false), Some([490.0, 190.0, 512.0, 212.0]));
            let affinity = |h: HWND| {
                let mut a = 99;
                GetWindowDisplayAffinity(h, &mut a).unwrap();
                a
            };
            for h in [c.marks.hwnd, c.button.hwnd] {
                let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
                for s in [WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_EX_TOPMOST, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW] {
                    assert_ne!(ex & s.0, 0, "{s:?}");
                }
                assert!(IsWindowVisible(h).as_bool());
            }
            assert_eq!(affinity(c.marks.hwnd), WDA_NONE.0, "the model sees what it drew");
            assert_eq!(affinity(c.button.hwnd), WDA_EXCLUDEFROMCAPTURE.0, "but not the button, which is for the user");
            let mut r = RECT::default();
            GetWindowRect(c.marks.hwnd, &mut r).unwrap();
            assert!(r.left < 300 && r.left > 270 && r.right > 500 && r.right < 530, "{r:?}");
            assert_ne!(WindowFromPoint(POINT { x: 296, y: 230 }), c.marks.hwnd, "clicks go through");
            c.show(&[], None).unwrap();
            assert!(!IsWindowVisible(c.marks.hwnd).as_bool() && IsWindowVisible(c.button.hwnd).as_bool());
            c.button(&[], None);
            assert!(!IsWindowVisible(c.button.hwnd).as_bool());
        })
        .join()
        .unwrap();
    }
}
