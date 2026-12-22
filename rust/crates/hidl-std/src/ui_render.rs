//! Pure-Rust, zero-unsafe 2D Horizon.UI software renderer and PNG encoder.
//!
//! Renders a laid-out `core.ui.*` widget tree directly into an RGBA8 client
//! framebuffer (no faux OS chrome or traffic-light dots — the native window
//! supplies the real title bar and controls), records interactive [`HitBox`]
//! rectangles, and writes standards-compliant PNG files (`HIDL_UI_SNAPSHOT`).

use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use hidl_runtime::{Heap, Value as V};
use std::{collections::BTreeMap, fs, path::Path, sync::OnceLock};

struct UiFonts {
    regular: Option<FontArc>,
    bold: Option<FontArc>,
}

fn load_font_file(path: &str) -> Option<FontArc> {
    let bytes = fs::read(path).ok()?;
    FontArc::try_from_vec(bytes).ok()
}

fn ui_fonts() -> &'static UiFonts {
    static FONTS: OnceLock<UiFonts> = OnceLock::new();
    FONTS.get_or_init(|| {
        let regular_candidates: &[&str] = &[
            #[cfg(target_os = "windows")]
            r"C:\Windows\Fonts\segoeui.ttf",
            #[cfg(target_os = "windows")]
            r"C:\Windows\Fonts\arial.ttf",
            #[cfg(target_os = "macos")]
            "/System/Library/Fonts/SFNS.ttf",
            #[cfg(target_os = "macos")]
            "/System/Library/Fonts/Helvetica.ttc",
            #[cfg(all(unix, not(target_os = "macos")))]
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            #[cfg(all(unix, not(target_os = "macos")))]
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ];
        let bold_candidates: &[&str] = &[
            #[cfg(target_os = "windows")]
            r"C:\Windows\Fonts\segoeuib.ttf",
            #[cfg(target_os = "windows")]
            r"C:\Windows\Fonts\arialbd.ttf",
            #[cfg(target_os = "macos")]
            "/System/Library/Fonts/SFNS.ttf",
            #[cfg(all(unix, not(target_os = "macos")))]
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            #[cfg(all(unix, not(target_os = "macos")))]
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
        ];
        let regular = regular_candidates.iter().find_map(|p| load_font_file(p));
        let bold = bold_candidates
            .iter()
            .find_map(|p| load_font_file(p))
            .or_else(|| regular.clone());
        UiFonts { regular, bold }
    })
}

fn pick_font(bold: bool) -> Option<&'static FontArc> {
    let fonts = ui_fonts();
    if bold {
        fonts.bold.as_ref().or(fonts.regular.as_ref())
    } else {
        fonts.regular.as_ref().or(fonts.bold.as_ref())
    }
}

fn measure_text(text: &str, px_size: f32, bold: bool) -> (i32, i32) {
    if let Some(font) = pick_font(bold) {
        let scaled = font.as_scaled(PxScale::from(px_size));
        let mut w = 0.0f32;
        let mut prev = None;
        for ch in text.chars() {
            let gid = scaled.glyph_id(ch);
            if let Some(p) = prev {
                w += scaled.kern(p, gid);
            }
            w += scaled.h_advance(gid);
            prev = Some(gid);
        }
        let h = (scaled.ascent() - scaled.descent()).ceil() as i32;
        return (w.ceil() as i32, h.max(px_size.ceil() as i32));
    }
    let scale = if px_size >= 22.0 { 3 } else { 2 };
    (text_width(text, scale), 7 * scale)
}

#[derive(Clone, Copy, Debug)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    pub fn from_value(v: Option<&V>, fallback: Rgba) -> Self {
        match v {
            Some(V::Vec4(c)) => Self(
                (c[0].clamp(0.0, 1.0) * 255.0) as u8,
                (c[1].clamp(0.0, 1.0) * 255.0) as u8,
                (c[2].clamp(0.0, 1.0) * 255.0) as u8,
                (c[3].clamp(0.0, 1.0) * 255.0) as u8,
            ),
            Some(V::Int(hex)) => {
                let raw = *hex as u64;
                if raw > 0x00ff_ffff {
                    Self(
                        ((raw >> 24) & 0xff) as u8,
                        ((raw >> 16) & 0xff) as u8,
                        ((raw >> 8) & 0xff) as u8,
                        (raw & 0xff) as u8,
                    )
                } else {
                    Self(
                        ((raw >> 16) & 0xff) as u8,
                        ((raw >> 8) & 0xff) as u8,
                        (raw & 0xff) as u8,
                        255,
                    )
                }
            }
            _ => fallback,
        }
    }

    fn luminance(self) -> u32 {
        (self.0 as u32 * 299 + self.1 as u32 * 587 + self.2 as u32 * 114) / 1000
    }

    fn blend(self, dst: Rgba) -> Rgba {
        let a = self.3 as u32;
        if a == 255 {
            return self;
        }
        if a == 0 {
            return dst;
        }
        let inv = 255 - a;
        Rgba(
            ((self.0 as u32 * a + dst.0 as u32 * inv) / 255) as u8,
            ((self.1 as u32 * a + dst.1 as u32 * inv) / 255) as u8,
            ((self.2 as u32 * a + dst.2 as u32 * inv) / 255) as u8,
            255,
        )
    }

    fn mix(self, other: Rgba, num: u32, den: u32) -> Rgba {
        let inv = den.saturating_sub(num);
        Rgba(
            ((self.0 as u32 * inv + other.0 as u32 * num) / den) as u8,
            ((self.1 as u32 * inv + other.1 as u32 * num) / den) as u8,
            ((self.2 as u32 * inv + other.2 as u32 * num) / den) as u8,
            255,
        )
    }
}

/// Interactive widget hitbox recorded during rendering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HitBox {
    pub id: String,
    pub kind: String,
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl HitBox {
    pub fn contains(&self, px: u32, py: u32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }
}

/// Result of rendering one Horizon.UI window frame.
pub struct RenderResult {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub hitboxes: Vec<HitBox>,
}

#[derive(Clone, Debug)]
pub struct ThemeColors {
    pub bg: Rgba,
    pub surface: Rgba,
    pub fg: Rgba,
    pub accent: Rgba,
    pub border: Rgba,
    pub muted: Rgba,
    pub input_bg: Rgba,
}

impl ThemeColors {
    pub fn from_heap(heap: &Heap, theme_val: Option<&V>) -> Self {
        let default_bg = Rgba(24, 26, 33, 255);
        let default_surface = Rgba(36, 39, 49, 255);
        let default_fg = Rgba(238, 240, 247, 255);
        let default_accent = Rgba(169, 155, 255, 255);
        let (bg, surface, fg, accent) = if let Some(V::Object(th)) = theme_val
            && let Ok(f) = heap.object(*th)
        {
            (
                Rgba::from_value(f.get("background"), default_bg),
                Rgba::from_value(f.get("surface"), default_surface),
                Rgba::from_value(f.get("foreground"), default_fg),
                Rgba::from_value(f.get("accent"), default_accent),
            )
        } else {
            (default_bg, default_surface, default_fg, default_accent)
        };
        let border = bg.mix(fg, 2, 10);
        let muted = bg.mix(fg, 6, 10);
        let input_bg = bg.mix(Rgba(0, 0, 0, 255), 3, 10);
        Self {
            bg,
            surface,
            fg,
            accent,
            border,
            muted,
            input_bg,
        }
    }
}

pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Canvas {
    pub fn new(width: u32, height: u32, clear: Rgba) -> Self {
        let count = (width as usize) * (height as usize);
        let mut pixels = Vec::with_capacity(count * 4);
        for _ in 0..count {
            pixels.extend_from_slice(&[clear.0, clear.1, clear.2, clear.3]);
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    #[inline]
    fn set_px(&mut self, x: i32, y: i32, c: Rgba) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let idx = ((y as u32 * self.width + x as u32) * 4) as usize;
        let dst = Rgba(
            self.pixels[idx],
            self.pixels[idx + 1],
            self.pixels[idx + 2],
            self.pixels[idx + 3],
        );
        let out = c.blend(dst);
        self.pixels[idx] = out.0;
        self.pixels[idx + 1] = out.1;
        self.pixels[idx + 2] = out.2;
        self.pixels[idx + 3] = out.3;
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: Rgba) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + w).min(self.width as i32);
        let y1 = (y + h).min(self.height as i32);
        for py in y0..y1 {
            for px in x0..x1 {
                self.set_px(px, py, c);
            }
        }
    }

    pub fn fill_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: Rgba) {
        let r = r.min(w / 2).min(h / 2).max(0);
        if r == 0 {
            self.fill_rect(x, y, w, h, c);
            return;
        }
        let rr = r * r;
        for py in y..(y + h) {
            for px in x..(x + w) {
                let lx = px - x;
                let ly = py - y;
                let dx = if lx < r {
                    r - lx
                } else if lx >= w - r {
                    lx - (w - r - 1)
                } else {
                    0
                };
                let dy = if ly < r {
                    r - ly
                } else if ly >= h - r {
                    ly - (h - r - 1)
                } else {
                    0
                };
                if dx * dx + dy * dy <= rr {
                    self.set_px(px, py, c);
                }
            }
        }
    }

    pub fn stroke_round_rect(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: Rgba) {
        let r = r.min(w / 2).min(h / 2).max(0);
        let outer = r * r;
        let inner = (r - 1).max(0) * (r - 1).max(0);
        for py in y..(y + h) {
            for px in x..(x + w) {
                let lx = px - x;
                let ly = py - y;
                let on_edge = lx == 0 || lx == w - 1 || ly == 0 || ly == h - 1;
                let dx = if lx < r {
                    r - lx
                } else if lx >= w - r {
                    lx - (w - r - 1)
                } else {
                    0
                };
                let dy = if ly < r {
                    r - ly
                } else if ly >= h - r {
                    ly - (h - r - 1)
                } else {
                    0
                };
                let d2 = dx * dx + dy * dy;
                if (dx == 0 || dy == 0) && on_edge
                    || (dx > 0 && dy > 0 && d2 <= outer && d2 >= inner)
                {
                    self.set_px(px, py, c);
                }
            }
        }
    }

    pub fn fill_circle(&mut self, cx: i32, cy: i32, r: i32, c: Rgba) {
        let rr = r * r;
        for dy in -r..=r {
            for dx in -r..=r {
                if dx * dx + dy * dy <= rr {
                    self.set_px(cx + dx, cy + dy, c);
                }
            }
        }
    }

    pub fn draw_line(&mut self, mut x0: i32, mut y0: i32, x1: i32, y1: i32, thickness: i32, c: Rgba) {
        let dx = (x1 - x0).abs();
        let dy = -(y1 - y0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let r = (thickness / 2).max(0);
        loop {
            for oy in -r..=r {
                for ox in -r..=r {
                    self.set_px(x0 + ox, y0 + oy, c);
                }
            }
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    #[inline]
    fn blend_px(&mut self, x: i32, y: i32, color: Rgba, coverage: f32) {
        if coverage <= 0.001 {
            return;
        }
        let a = ((color.3 as f32) * coverage.clamp(0.0, 1.0)).round() as u8;
        self.set_px(x, y, Rgba(color.0, color.1, color.2, a));
    }

    pub fn draw_text_aa(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        px_size: f32,
        bold: bool,
        color: Rgba,
    ) {
        if let Some(font) = pick_font(bold) {
            let scale = PxScale::from(px_size);
            let scaled = font.as_scaled(scale);
            let baseline = y as f32 + scaled.ascent();
            let mut caret = x as f32;
            let mut prev = None;
            for ch in text.chars() {
                let gid = scaled.glyph_id(ch);
                if let Some(p) = prev {
                    caret += scaled.kern(p, gid);
                }
                let glyph = gid.with_scale_and_position(scale, point(caret, baseline));
                if let Some(outlined) = font.outline_glyph(glyph) {
                    let bounds = outlined.px_bounds();
                    let bx = bounds.min.x as i32;
                    let by = bounds.min.y as i32;
                    outlined.draw(|gx, gy, cov| {
                        self.blend_px(bx + gx as i32, by + gy as i32, color, cov);
                    });
                }
                caret += scaled.h_advance(gid);
                prev = Some(gid);
            }
            return;
        }
        let scale = if px_size >= 22.0 { 3 } else { 2 };
        self.draw_text(x, y, text, scale, color);
    }

    pub fn draw_text(&mut self, x: i32, y: i32, text: &str, scale: i32, color: Rgba) {
        let s = scale.max(1);
        let adv = 6 * s;
        let mut cx = x;
        for ch in text.chars() {
            let glyph = glyph_5x7(ch);
            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..5 {
                    if (bits >> (4 - col)) & 1 != 0 {
                        self.fill_rect(cx + col * s, y + row as i32 * s, s, s, color);
                    }
                }
            }
            cx += adv;
        }
    }
}

fn text_width(text: &str, scale: i32) -> i32 {
    let n = text.chars().count() as i32;
    if n == 0 {
        0
    } else {
        n * 6 * scale.max(1) - scale.max(1)
    }
}

fn resolve_bound_value(heap: &Heap, states: &BTreeMap<i64, V>, binding: Option<&V>) -> Option<V> {
    let V::Object(bh) = binding? else { return None };
    let bf = heap.object(*bh).ok()?;
    let V::Int(state_id) = bf.get("state_id")? else {
        return None;
    };
    let V::Text(key) = bf.get("key")? else {
        return None;
    };
    let state_val = states.get(state_id)?;
    match state_val {
        V::Object(sh) => heap.object(*sh).ok()?.get(key.as_str()).cloned(),
        V::Map(mh) => heap.map(*mh).ok()?.get(key.as_str()).cloned(),
        other => Some(other.clone()),
    }
}

fn format_bound(val: &V) -> String {
    match val {
        V::Int(n) => n.to_string(),
        V::F64(n) => format!("{n:.0}"),
        V::F32(n) => format!("{n:.0}"),
        V::Bool(b) => b.to_string(),
        V::Text(t) => t.as_str().to_owned(),
        V::Null => String::new(),
        _ => String::new(),
    }
}

#[derive(Clone)]
struct Widget {
    id: String,
    kind: String,
    direction: String,
    spacing: i32,
    padding: i32,
    text: String,
    placeholder: String,
    bold: bool,
    checked: bool,
    value: f64,
    min: f64,
    max: f64,
    children: Vec<Widget>,
}

impl Widget {
    fn from_heap(heap: &Heap, states: &BTreeMap<i64, V>, val: &V) -> Option<Self> {
        let V::Object(h) = val else { return None };
        let f = heap.object(*h).ok()?;
        let get_str = |k: &str| match f.get(k) {
            Some(V::Text(t)) => Some(t.as_str().to_owned()),
            _ => None,
        };
        let get_num = |k: &str| match f.get(k) {
            Some(V::Int(n)) => Some(*n as f64),
            Some(V::F64(n)) => Some(*n),
            Some(V::F32(n)) => Some(*n as f64),
            _ => None,
        };
        let id = match f.get("id") {
            Some(V::Text(t)) => t.as_str().to_owned(),
            Some(V::Int(n)) => n.to_string(),
            _ => String::new(),
        };
        let kind = get_str("kind").unwrap_or_else(|| String::from("stack"));
        let direction = get_str("direction").unwrap_or_else(|| {
            if kind == "row" {
                String::from("horizontal")
            } else {
                String::from("vertical")
            }
        });
        let spacing = get_num("spacing").map(|n| n as i32).unwrap_or(10);
        let default_pad = if kind == "panel" { 16 } else { 0 };
        let padding = get_num("padding").map(|n| n as i32).unwrap_or(default_pad);
        let bound = resolve_bound_value(heap, states, f.get("binding"));
        let prefix = get_str("prefix").unwrap_or_default();
        let mut text = get_str("text")
            .or_else(|| get_str("label"))
            .or_else(|| get_str("value"))
            .unwrap_or_default();
        if kind == "label" {
            if let Some(ref bv) = bound {
                text = format!("{prefix}{}", format_bound(bv));
            }
        } else if kind == "textbox"
            && let Some(ref bv) = bound
        {
            let s = format_bound(bv);
            if !s.is_empty() {
                text = s;
            }
        }
        let placeholder = get_str("placeholder").unwrap_or_default();
        let bold = matches!(f.get("bold"), Some(V::Bool(true)));
        let checked = match (&bound, kind.as_str()) {
            (Some(V::Bool(b)), "checkbox") => *b,
            _ => matches!(f.get("checked"), Some(V::Bool(true))),
        };
        let value = match (&bound, kind.as_str()) {
            (Some(V::Int(n)), "slider") => *n as f64,
            (Some(V::F64(n)), "slider") => *n,
            _ => get_num("value").unwrap_or(0.0),
        };
        let min = get_num("min").unwrap_or(0.0);
        let max = get_num("max").unwrap_or(100.0);
        let mut children = Vec::new();
        if let Some(V::List(lh)) = f.get("children")
            && let Ok(list) = heap.list(*lh)
        {
            for item in list {
                if let Some(w) = Self::from_heap(heap, states, item) {
                    children.push(w);
                }
            }
        }
        Some(Self {
            id,
            kind,
            direction,
            spacing,
            padding,
            text,
            placeholder,
            bold,
            checked,
            value,
            min,
            max,
            children,
        })
    }

    fn measure(&self, avail_w: i32) -> (i32, i32) {
        match self.kind.as_str() {
            "label" => {
                let px = if self.bold { 26.0 } else { 15.5 };
                let (tw, th) = measure_text(&self.text, px, self.bold);
                (tw + 6, th + 6)
            }
            "button" => {
                let (tw, _) = measure_text(&self.text, 16.0, true);
                let w = (tw + 38).max(120);
                (w, 42)
            }
            "textbox" => (avail_w.min(320).max(180), 42),
            "checkbox" => {
                let (tw, th) = measure_text(&self.text, 16.0, false);
                (32 + tw + 8, th.max(26) + 4)
            }
            "slider" => {
                let h = if self.text.is_empty() { 34 } else { 54 };
                (avail_w.min(380).max(180), h)
            }
            "image" => (avail_w.min(220).max(120), 100),
            _ => {
                let inner_w = (avail_w - self.padding * 2).max(100);
                let horizontal = self.direction == "horizontal";
                let mut main = 0i32;
                let mut cross = 0i32;
                for (i, ch) in self.children.iter().enumerate() {
                    let (cw, chgt) = ch.measure(inner_w);
                    if i > 0 {
                        main += self.spacing;
                    }
                    if horizontal {
                        main += cw;
                        cross = cross.max(chgt);
                    } else {
                        main += chgt;
                        cross = cross.max(cw);
                    }
                }
                let (w, h) = if horizontal {
                    (main + self.padding * 2, cross + self.padding * 2)
                } else {
                    (avail_w.max(cross + self.padding * 2), main + self.padding * 2)
                };
                (w, h)
            }
        }
    }

    fn paint(
        &self,
        canvas: &mut Canvas,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        theme: &ThemeColors,
        focused_id: Option<&str>,
        hitboxes: &mut Vec<HitBox>,
    ) {
        let is_focused = focused_id.is_some() && !self.id.is_empty() && focused_id == Some(self.id.as_str());
        match self.kind.as_str() {
            "label" => {
                let px = if self.bold { 26.0 } else { 15.5 };
                let color = if self.bold { theme.fg } else { theme.muted };
                let (_, th) = measure_text(&self.text, px, self.bold);
                let ty = y + (h - th) / 2;
                canvas.draw_text_aa(x + 2, ty, &self.text, px, self.bold, color);
            }
            "button" => {
                hitboxes.push(HitBox {
                    id: self.id.clone(),
                    kind: self.kind.clone(),
                    x: x.max(0) as u32,
                    y: y.max(0) as u32,
                    w: w.max(0) as u32,
                    h: h.max(0) as u32,
                });
                canvas.fill_round_rect(x, y, w, h, 8, theme.accent);
                let (tw, th) = measure_text(&self.text, 16.0, true);
                let tx = x + (w - tw) / 2;
                let ty = y + (h - th) / 2 - 1;
                let btn_fg = if theme.accent.luminance() > 140 {
                    Rgba(18, 16, 30, 255)
                } else {
                    Rgba(248, 250, 252, 255)
                };
                canvas.draw_text_aa(tx, ty, &self.text, 16.0, true, btn_fg);
            }
            "textbox" => {
                hitboxes.push(HitBox {
                    id: self.id.clone(),
                    kind: self.kind.clone(),
                    x: x.max(0) as u32,
                    y: y.max(0) as u32,
                    w: w.max(0) as u32,
                    h: h.max(0) as u32,
                });
                canvas.fill_round_rect(x, y, w, h, 6, theme.input_bg);
                let border_color = if is_focused { theme.accent } else { theme.border };
                canvas.stroke_round_rect(x, y, w, h, 6, border_color);
                if is_focused {
                    canvas.stroke_round_rect(x + 1, y + 1, w - 2, h - 2, 5, theme.accent);
                }
                let display = if !self.text.is_empty() {
                    if is_focused {
                        format!("{}|", self.text)
                    } else {
                        self.text.clone()
                    }
                } else if is_focused {
                    String::from("|")
                } else {
                    self.placeholder.clone()
                };
                let color = if !self.text.is_empty() || is_focused {
                    theme.fg
                } else {
                    theme.muted
                };
                let (_, th) = measure_text(&display, 16.0, false);
                let ty = y + (h - th) / 2 - 1;
                canvas.draw_text_aa(x + 12, ty, &display, 16.0, false, color);
            }
            "checkbox" => {
                hitboxes.push(HitBox {
                    id: self.id.clone(),
                    kind: self.kind.clone(),
                    x: x.max(0) as u32,
                    y: y.max(0) as u32,
                    w: w.max(0) as u32,
                    h: h.max(0) as u32,
                });
                let box_size = 20;
                let by = y + (h - box_size) / 2;
                if self.checked {
                    canvas.fill_round_rect(x, by, box_size, box_size, 5, theme.accent);
                    let fg = if theme.accent.luminance() > 140 {
                        Rgba(18, 16, 30, 255)
                    } else {
                        Rgba(248, 250, 252, 255)
                    };
                    canvas.draw_line(x + 4, by + 10, x + 8, by + 14, 2, fg);
                    canvas.draw_line(x + 8, by + 14, x + 15, by + 5, 2, fg);
                } else {
                    canvas.fill_round_rect(x, by, box_size, box_size, 5, theme.input_bg);
                    canvas.stroke_round_rect(x, by, box_size, box_size, 5, theme.border);
                }
                let (_, th) = measure_text(&self.text, 16.0, false);
                let ty = y + (h - th) / 2 - 1;
                canvas.draw_text_aa(x + box_size + 10, ty, &self.text, 16.0, false, theme.fg);
            }
            "slider" => {
                hitboxes.push(HitBox {
                    id: self.id.clone(),
                    kind: self.kind.clone(),
                    x: x.max(0) as u32,
                    y: y.max(0) as u32,
                    w: w.max(0) as u32,
                    h: h.max(0) as u32,
                });
                let mut track_y = y + h / 2;
                if !self.text.is_empty() {
                    let val_text = format!("{}: {:.0}", self.text, self.value);
                    canvas.draw_text_aa(x, y + 2, &val_text, 15.5, false, theme.fg);
                    track_y = y + 36;
                }
                let track_h = 8;
                let track_w = w.max(60);
                let span = (self.max - self.min).abs().max(f64::EPSILON);
                let t = ((self.value - self.min) / span).clamp(0.0, 1.0);
                let fill_w = (track_w as f64 * t) as i32;
                canvas.fill_round_rect(x, track_y - track_h / 2, track_w, track_h, 4, theme.input_bg);
                canvas.stroke_round_rect(x, track_y - track_h / 2, track_w, track_h, 4, theme.border);
                if fill_w > 0 {
                    canvas.fill_round_rect(
                        x,
                        track_y - track_h / 2,
                        fill_w.max(8),
                        track_h,
                        4,
                        theme.accent,
                    );
                }
                let knob_x = x + fill_w.clamp(8, track_w - 8);
                canvas.fill_circle(knob_x, track_y, 9, theme.accent);
                canvas.fill_circle(knob_x, track_y, 4, theme.fg);
            }
            "image" => {
                canvas.fill_round_rect(x, y, w, h, 8, theme.surface);
                canvas.stroke_round_rect(x, y, w, h, 8, theme.border);
                canvas.draw_line(x + 12, y + 12, x + w - 12, y + h - 12, 1, theme.border);
                canvas.draw_line(x + w - 12, y + 12, x + 12, y + h - 12, 1, theme.border);
            }
            _ => {
                if self.kind == "panel" {
                    canvas.fill_round_rect(x, y, w, h, 10, theme.surface);
                    canvas.stroke_round_rect(x, y, w, h, 10, theme.border);
                }
                let ix = x + self.padding;
                let iy = y + self.padding;
                let iw = (w - self.padding * 2).max(1);
                let horizontal = self.direction == "horizontal";
                let mut cx = ix;
                let mut cy = iy;
                for ch in &self.children {
                    let (cw, chgt) = ch.measure(iw);
                    if horizontal {
                        let draw_w = cw.min((ix + iw - cx).max(40));
                        ch.paint(canvas, cx, cy, draw_w, chgt, theme, focused_id, hitboxes);
                        cx += draw_w + self.spacing;
                    } else {
                        ch.paint(canvas, cx, cy, iw, chgt, theme, focused_id, hitboxes);
                        cy += chgt + self.spacing;
                    }
                }
            }
        }
    }
}

/// Render a Horizon.UI window client area directly into an RGBA8 buffer
/// (no faux traffic lights or fake title bar; native OS chrome provides them).
pub fn render_window(
    heap: &Heap,
    states: &BTreeMap<i64, V>,
    width: u32,
    height: u32,
    theme_val: Option<&V>,
    root_val: &V,
    focused_id: Option<&str>,
) -> RenderResult {
    let w = width.clamp(240, 2560);
    let h = height.clamp(160, 1600);
    let theme = ThemeColors::from_heap(heap, theme_val);
    let mut canvas = Canvas::new(w, h, theme.bg);
    // Crisp 2px top accent bar inside the native window client area.
    canvas.fill_rect(0, 0, w as i32, 2, theme.accent);

    let mut hitboxes = Vec::new();
    if let Some(root) = Widget::from_heap(heap, states, root_val) {
        let body_w = (w as i32 - 32).max(100);
        let body_h = (h as i32 - 36).max(60);
        root.paint(&mut canvas, 16, 18, body_w, body_h, &theme, focused_id, &mut hitboxes);
    }

    RenderResult {
        width: canvas.width,
        height: canvas.height,
        rgba: canvas.pixels,
        hitboxes,
    }
}

/// Write an RGBA8 pixel buffer as a standards-compliant PNG file using
/// uncompressed zlib stored blocks (zero external dependencies).
pub fn write_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(rgba.len() + 1024);
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8);
    ihdr.push(6);
    ihdr.push(0);
    ihdr.push(0);
    ihdr.push(0);
    write_chunk(&mut out, b"IHDR", &ihdr);

    let stride = (width as usize) * 4;
    let mut raw = Vec::with_capacity((stride + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0);
        let row = &rgba[y * stride..(y + 1) * stride];
        raw.extend_from_slice(row);
    }

    let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78);
    zlib.push(0x01);
    let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, chunk) in chunks.iter().enumerate() {
        let is_last = i + 1 == chunks.len();
        zlib.push(u8::from(is_last));
        let len = chunk.len() as u16;
        let nlen = !len;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&nlen.to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    write_chunk(&mut out, b"IDAT", &zlib);

    write_chunk(&mut out, b"IEND", &[]);
    fs::write(path, out)
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(kind);
    crc_data.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let mut a = 1u32;
    let mut b = 0u32;
    for &byte in bytes {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// Crisp 5x7 ASCII bitmap font (32..=126). Each byte holds 5 pixel bits (LSB right).
fn glyph_5x7(ch: char) -> [u8; 7] {
    let c = match ch {
        'a'..='z' => ch.to_ascii_uppercase(),
        _ => ch,
    };
    match c {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b00110, 0b01000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00010, 0b01100],
        '+' => [0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b01100, 0b01100],
        ',' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100, 0b01000],
        ':' => [0b00000, 0b01100, 0b01100, 0b00000, 0b01100, 0b01100, 0b00000],
        '|' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '?' => [0b01110, 0b10001, 0b00001, 0b00110, 0b00100, 0b00000, 0b00100],
        '(' => [0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010],
        ')' => [0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000],
        '/' => [0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000],
        '%' => [0b11001, 0b11010, 0b00010, 0b00100, 0b01000, 0b01011, 0b10011],
        '_' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111],
        '=' => [0b00000, 0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000],
        _ => [0; 7],
    }
}
