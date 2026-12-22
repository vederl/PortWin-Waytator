//! Image document model: annotations, transformations, colour adjustments and
//! software rendering (used for export, clipboard and tests).
//!
//! The upstream Linux waytator keeps this logic in Cairo/GTK widgets; this port
//! keeps an equivalent vector model in plain Rust so it can be previewed by
//! egui and rendered offline without any GUI dependency.

use std::sync::OnceLock;

use egui::{pos2, vec2, Color32, Pos2, Rect, Vec2};
use image::{imageops, Rgba, RgbaImage};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Tool {
    Pan,
    Select,
    Transform,
    Brush,
    Highlighter,
    Eraser,
    Rectangle,
    Circle,
    Line,
    Arrow,
    Ocr,
    Text,
    Blur,
    Color,
}

impl Tool {
    pub const ALL: [Tool; 14] = [
        Tool::Pan,
        Tool::Select,
        Tool::Transform,
        Tool::Brush,
        Tool::Highlighter,
        Tool::Eraser,
        Tool::Rectangle,
        Tool::Circle,
        Tool::Line,
        Tool::Arrow,
        Tool::Ocr,
        Tool::Text,
        Tool::Blur,
        Tool::Color,
    ];

    pub fn index(self) -> usize {
        match self {
            Tool::Pan => 0,
            Tool::Select => 1,
            Tool::Transform => 2,
            Tool::Brush => 3,
            Tool::Highlighter => 4,
            Tool::Eraser => 5,
            Tool::Rectangle => 6,
            Tool::Circle => 7,
            Tool::Line => 8,
            Tool::Arrow => 9,
            Tool::Ocr => 10,
            Tool::Text => 11,
            Tool::Blur => 12,
            Tool::Color => 13,
        }
    }

    /// Single-key shortcut, matching upstream waytator defaults.
    pub fn shortcut(self) -> char {
        match self {
            Tool::Pan => 'p',
            Tool::Select => 'v',
            Tool::Transform => 'c',
            Tool::Brush => 'b',
            Tool::Highlighter => 'h',
            Tool::Eraser => 'e',
            Tool::Rectangle => 'r',
            Tool::Circle => 'o',
            Tool::Line => 'l',
            Tool::Arrow => 'a',
            Tool::Ocr => 'g',
            Tool::Text => 't',
            Tool::Blur => 'u',
            Tool::Color => 'k',
        }
    }

    pub fn is_shape(self) -> bool {
        matches!(self, Tool::Rectangle | Tool::Circle | Tool::Line | Tool::Arrow)
    }

    pub fn is_non_drawing(self) -> bool {
        matches!(self, Tool::Pan | Tool::Select | Tool::Transform | Tool::Ocr | Tool::Color)
    }

    pub fn has_size_control(self) -> bool {
        !self.is_non_drawing()
    }

    /// Text keeps its own spinner; everything else with a size gets presets.
    pub fn has_size_presets(self) -> bool {
        self.has_size_control() && self != Tool::Text
    }

    pub fn has_stroke_color(self) -> bool {
        matches!(
            self,
            Tool::Brush
                | Tool::Highlighter
                | Tool::Rectangle
                | Tool::Circle
                | Tool::Line
                | Tool::Arrow
                | Tool::Text
        )
    }

    pub fn has_fill_color(self) -> bool {
        matches!(self, Tool::Rectangle | Tool::Circle)
    }

    /// Default size for the tool, matching upstream waytator-stroke.c.
    pub fn default_width(self) -> f32 {
        match self {
            Tool::Pan | Tool::Select | Tool::Transform | Tool::Ocr | Tool::Color => 0.0,
            Tool::Highlighter => 24.0,
            Tool::Eraser => 28.0,
            Tool::Rectangle | Tool::Circle | Tool::Line | Tool::Arrow | Tool::Brush => 8.0,
            Tool::Blur => 32.0,
            Tool::Text => 24.0,
        }
    }

    /// Thin / medium / thick presets in pixels.
    pub fn size_presets(self) -> [f32; 3] {
        match self {
            Tool::Highlighter => [16.0, 24.0, 40.0],
            Tool::Eraser => [16.0, 28.0, 48.0],
            Tool::Blur => [20.0, 32.0, 56.0],
            _ => [8.0, 14.0, 24.0],
        }
    }
}

#[derive(Clone, Debug)]
pub enum ShapeKind {
    Brush {
        points: Vec<Pos2>,
        color: Color32,
        width: f32,
    },
    Highlighter {
        points: Vec<Pos2>,
        color: Color32,
        width: f32,
    },
    Rectangle {
        a: Pos2,
        b: Pos2,
        stroke: Color32,
        width: f32,
        fill: Option<Color32>,
    },
    Circle {
        a: Pos2,
        b: Pos2,
        stroke: Color32,
        width: f32,
        fill: Option<Color32>,
    },
    Line {
        a: Pos2,
        b: Pos2,
        color: Color32,
        width: f32,
    },
    Arrow {
        a: Pos2,
        b: Pos2,
        color: Color32,
        width: f32,
    },
    Text {
        pos: Pos2,
        text: String,
        color: Color32,
        size: f32,
    },
    Blur {
        a: Pos2,
        b: Pos2,
        block: u32,
        style: BlurStyle,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum BlurStyle {
    #[default]
    Blur,
    Pixelate,
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub kind: ShapeKind,
}

impl Shape {
    pub fn new(kind: ShapeKind) -> Self {
        Self { kind }
    }

    pub fn rect_from(a: Pos2, b: Pos2) -> Rect {
        Rect::from_two_pos(a, b)
    }

    pub fn bounds(&self) -> Rect {
        match &self.kind {
            ShapeKind::Brush { points, width, .. } | ShapeKind::Highlighter { points, width, .. } => {
                let mut min = pos2(f32::INFINITY, f32::INFINITY);
                let mut max = pos2(f32::NEG_INFINITY, f32::NEG_INFINITY);
                for p in points {
                    min.x = min.x.min(p.x);
                    min.y = min.y.min(p.y);
                    max.x = max.x.max(p.x);
                    max.y = max.y.max(p.y);
                }
                if points.is_empty() {
                    return Rect::from_min_size(Pos2::ZERO, Vec2::ZERO);
                }
                let mut r = Rect::from_min_max(min, max);
                let extra = if matches!(self.kind, ShapeKind::Highlighter { .. }) {
                    *width * 1.5
                } else {
                    *width
                };
                r = r.expand(extra);
                r
            }
            ShapeKind::Rectangle { a, b, width, .. }
            | ShapeKind::Circle { a, b, width, .. } => Self::rect_from(*a, *b).expand(*width),
            ShapeKind::Line { a, b, width, .. } | ShapeKind::Arrow { a, b, width, .. } => {
                let mut r = Self::rect_from(*a, *b);
                r = r.expand(width.max(12.0) * 2.0);
                r
            }
            ShapeKind::Text { pos, text, size, .. } => {
                // Rough estimate; good enough for selection and moving.
                let lines = text.lines().count().max(1) as f32;
                let cols = text.chars().map(|c| c.to_string().len()).max().unwrap_or(0);
                let w = (cols as f32 * *size * 0.6).max(*size);
                let h = lines * *size * 1.2;
                Rect::from_min_size(*pos, vec2(w, h)).expand(2.0)
            }
            ShapeKind::Blur { a, b, .. } => Self::rect_from(*a, *b),
        }
    }

    pub fn translate(&mut self, delta: Vec2) {
        match &mut self.kind {
            ShapeKind::Brush { points, .. } | ShapeKind::Highlighter { points, .. } => {
                for p in points.iter_mut() {
                    *p += delta;
                }
            }
            ShapeKind::Rectangle { a, b, .. }
            | ShapeKind::Circle { a, b, .. }
            | ShapeKind::Line { a, b, .. }
            | ShapeKind::Arrow { a, b, .. }
            | ShapeKind::Blur { a, b, .. } => {
                *a += delta;
                *b += delta;
            }
            ShapeKind::Text { pos, .. } => *pos += delta,
        }
    }

    /// Hit test in image coordinates. `tol` is extra tolerance in image pixels.
    pub fn hit_test(&self, p: Pos2, tol: f32) -> bool {
        match &self.kind {
            ShapeKind::Brush { points, width, .. }
            | ShapeKind::Highlighter { points, width, .. } => {
                let r = *width / 2.0 + tol;
                if points.len() == 1 {
                    return points[0].distance(p) <= r;
                }
                points
                    .windows(2)
                    .any(|w| dist_point_segment(p, w[0], w[1]) <= r)
            }
            ShapeKind::Rectangle { a, b, .. }
            | ShapeKind::Circle { a, b, .. }
            | ShapeKind::Blur { a, b, .. } => Self::rect_from(*a, *b).expand(tol).contains(p),
            ShapeKind::Line { a, b, width, .. } | ShapeKind::Arrow { a, b, width, .. } => {
                dist_point_segment(p, *a, *b) <= width / 2.0 + tol.max(6.0)
            }
            ShapeKind::Text { .. } => self.bounds().expand(tol).contains(p),
        }
    }

    /// Map every anchor point through `f` (used for crop/rotate/flip).
    pub fn map_points(&mut self, f: impl Fn(Pos2) -> Pos2) {
        match &mut self.kind {
            ShapeKind::Brush { points, .. } | ShapeKind::Highlighter { points, .. } => {
                for p in points.iter_mut() {
                    *p = f(*p);
                }
            }
            ShapeKind::Rectangle { a, b, .. }
            | ShapeKind::Circle { a, b, .. }
            | ShapeKind::Line { a, b, .. }
            | ShapeKind::Arrow { a, b, .. }
            | ShapeKind::Blur { a, b, .. } => {
                let na = f(*a);
                let nb = f(*b);
                *a = na;
                *b = nb;
            }
            ShapeKind::Text { pos, .. } => *pos = f(*pos),
        }
    }

}

pub fn dist_point_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 <= f32::EPSILON {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
    let proj = a + ab * t;
    p.distance(proj)
}

pub fn dist_point_segment_f(x: f32, y: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let len2 = abx * abx + aby * aby;
    if len2 <= f32::EPSILON {
        return ((x - ax).powi(2) + (y - ay).powi(2)).sqrt();
    }
    let t = (((x - ax) * abx + (y - ay) * aby) / len2).clamp(0.0, 1.0);
    let px = ax + abx * t;
    let py = ay + aby * t;
    ((x - px).powi(2) + (y - py).powi(2)).sqrt()
}

/// Constrain a drag end point for shape tools. `shift` snaps squares/circles
/// and 45-degree line angles, mirroring upstream's snap modifier.
pub fn constrain(tool: Tool, start: Pos2, mut cur: Pos2, shift: bool) -> Pos2 {
    if !shift {
        return cur;
    }
    let d = cur - start;
    match tool {
        Tool::Rectangle | Tool::Circle | Tool::Blur => {
            let m = d.x.abs().max(d.y.abs());
            cur.x = start.x + m.copysign(d.x);
            cur.y = start.y + m.copysign(d.y);
        }
        Tool::Line | Tool::Arrow => {
            let len = d.length();
            if len > 0.0 {
                let step = std::f32::consts::FRAC_PI_4;
                let a = (d.y.atan2(d.x) / step).round() * step;
                cur = start + vec2(a.cos(), a.sin()) * len;
            }
        }
        _ => {}
    }
    cur
}

// ---------------------------------------------------------------------------
// Software rendering
// ---------------------------------------------------------------------------

fn blend_pixel(img: &mut RgbaImage, x: i32, y: i32, src: [u8; 4], coverage: f32) {
    if x < 0 || y < 0 || x >= img.width() as i32 || y >= img.height() as i32 {
        return;
    }
    let a = (src[3] as f32 / 255.0) * coverage.clamp(0.0, 1.0);
    if a <= 0.0001 {
        return;
    }
    let p = img.get_pixel_mut(x as u32, y as u32);
    let da = p[3] as f32 / 255.0;
    let oa = a + da * (1.0 - a);
    if oa <= 0.0001 {
        return;
    }
    let inv = da * (1.0 - a);
    let out = [
        ((src[0] as f32 * a + p[0] as f32 * inv) / oa).round().clamp(0.0, 255.0) as u8,
        ((src[1] as f32 * a + p[1] as f32 * inv) / oa).round().clamp(0.0, 255.0) as u8,
        ((src[2] as f32 * a + p[2] as f32 * inv) / oa).round().clamp(0.0, 255.0) as u8,
        (oa * 255.0).round().clamp(0.0, 255.0) as u8,
    ];
    p.0 = out;
}

fn stroke_segment(img: &mut RgbaImage, a: Pos2, b: Pos2, width: f32, color: [u8; 4]) {
    let half = (width / 2.0).max(0.5);
    let pad = half + 1.5;
    let minx = (a.x.min(b.x) - pad).floor().max(0.0) as i32;
    let miny = (a.y.min(b.y) - pad).floor().max(0.0) as i32;
    let maxx = (a.x.max(b.x) + pad).ceil().min(img.width() as f32 - 1.0) as i32;
    let maxy = (a.y.max(b.y) + pad).ceil().min(img.height() as f32 - 1.0) as i32;
    for y in miny..=maxy {
        for x in minx..=maxx {
            let d = dist_point_segment_f(x as f32 + 0.5, y as f32 + 0.5, a.x, a.y, b.x, b.y);
            let cov = (half + 0.5 - d).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_pixel(img, x, y, color, cov);
            }
        }
    }
}

fn stroke_polyline(img: &mut RgbaImage, points: &[Pos2], width: f32, color: [u8; 4]) {
    if points.is_empty() {
        return;
    }
    if points.len() == 1 {
        stroke_segment(img, points[0], points[0], width, color);
        return;
    }
    for w in points.windows(2) {
        stroke_segment(img, w[0], w[1], width, color);
    }
}

fn fill_rect(img: &mut RgbaImage, r: Rect, color: [u8; 4]) {
    let x0 = r.min.x.floor().max(0.0) as i32;
    let y0 = r.min.y.floor().max(0.0) as i32;
    let x1 = r.max.x.ceil().min(img.width() as f32) as i32;
    let y1 = r.max.y.ceil().min(img.height() as f32) as i32;
    for y in y0..y1 {
        for x in x0..x1 {
            // Pixel centre coverage against the analytic rectangle.
            let cx = x as f32 + 0.5;
            let cy = y as f32 + 0.5;
            let cov_x = (r.max.x.min(cx + 0.5) - r.min.x.max(cx - 0.5)).clamp(0.0, 1.0);
            let cov_y = (r.max.y.min(cy + 0.5) - r.min.y.max(cy - 0.5)).clamp(0.0, 1.0);
            let cov = cov_x * cov_y;
            if cov > 0.0 {
                blend_pixel(img, x, y, color, cov);
            }
        }
    }
}

fn stroke_rect(img: &mut RgbaImage, r: Rect, width: f32, color: [u8; 4]) {
    let half = (width / 2.0).max(0.5);
    let pad = half + 1.5;
    let x0 = (r.min.x - pad).floor().max(0.0) as i32;
    let y0 = (r.min.y - pad).floor().max(0.0) as i32;
    let x1 = (r.max.x + pad).ceil().min(img.width() as f32 - 1.0) as i32;
    let y1 = (r.max.y + pad).ceil().min(img.height() as f32 - 1.0) as i32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let dx = (r.min.x - px).max(px - r.max.x).max(0.0);
            let dy = (r.min.y - py).max(py - r.max.y).max(0.0);
            let outside = (dx * dx + dy * dy).sqrt();
            let dist = if outside > 0.0 {
                outside
            } else {
                // Inside: distance to the nearest edge.
                (px - r.min.x)
                    .min(r.max.x - px)
                    .min(py - r.min.y)
                    .min(r.max.y - py)
            };
            let cov = (half + 0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_pixel(img, x, y, color, cov);
            }
        }
    }
}

fn stroke_ellipse(img: &mut RgbaImage, r: Rect, width: f32, color: [u8; 4], filled: bool) {
    let rx = (r.width() / 2.0).max(0.5);
    let ry = (r.height() / 2.0).max(0.5);
    let c = r.center();
    let half = (width / 2.0).max(0.5);
    let pad = half + 2.0;
    let x0 = (r.min.x - pad).floor().max(0.0) as i32;
    let y0 = (r.min.y - pad).floor().max(0.0) as i32;
    let x1 = (r.max.x + pad).ceil().min(img.width() as f32 - 1.0) as i32;
    let y1 = (r.max.y + pad).ceil().min(img.height() as f32 - 1.0) as i32;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let dx = (x as f32 + 0.5 - c.x) / rx;
            let dy = (y as f32 + 0.5 - c.y) / ry;
            let n = (dx * dx + dy * dy).sqrt();
            if filled {
                let cov = ((1.0 - n) * rx.min(ry) + 0.5).clamp(0.0, 1.0);
                if cov > 0.0 {
                    blend_pixel(img, x, y, color, cov);
                }
            }
            // Outline: normalised distance scaled back to pixels.
            let norm = dx * dx + dy * dy;
            let gradient = 2.0 * (dx * dx / rx + dy * dy / ry).max(1e-6).sqrt();
            let approx = (norm - 1.0).abs() / gradient;
            let cov = (half + 0.5 - approx).clamp(0.0, 1.0);
            if cov > 0.0 {
                blend_pixel(img, x, y, color, cov);
            }
        }
    }
}

fn fill_triangle(img: &mut RgbaImage, p0: Pos2, p1: Pos2, p2: Pos2, color: [u8; 4]) {
    let minx = p0.x.min(p1.x).min(p2.x).floor().max(0.0) as i32;
    let miny = p0.y.min(p1.y).min(p2.y).floor().max(0.0) as i32;
    let maxx = p0.x.max(p1.x).max(p2.x).ceil().min(img.width() as f32 - 1.0) as i32;
    let maxy = p0.y.max(p1.y).max(p2.y).ceil().min(img.height() as f32 - 1.0) as i32;
    let sign = |a: Pos2, b: Pos2, c: Pos2| (a.x - c.x) * (b.y - c.y) - (b.x - c.x) * (a.y - c.y);
    let d1 = sign(pos2(p0.x, p0.y), pos2(p1.x, p1.y), pos2(p2.x, p2.y));
    for y in miny..=maxy {
        for x in minx..=maxx {
            let p = pos2(x as f32 + 0.5, y as f32 + 0.5);
            let a = sign(p0, p1, p);
            let b = sign(p1, p2, p);
            let c = sign(p2, p0, p);
            let neg = a < 0.0 || b < 0.0 || c < 0.0;
            let posv = a > 0.0 || b > 0.0 || c > 0.0;
            if !(neg && posv) && d1.abs() > 1e-4 {
                blend_pixel(img, x, y, color, 1.0);
            }
        }
    }
}

fn mosaic(img: &mut RgbaImage, source: &RgbaImage, rect: Rect, block: u32) {
    let block = block.max(2);
    let x0 = rect.min.x.floor().max(0.0) as u32;
    let y0 = rect.min.y.floor().max(0.0) as u32;
    let x1 = rect.max.x.ceil().min(img.width() as f32) as u32;
    let y1 = rect.max.y.ceil().min(img.height() as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let mut by = y0;
    while by < y1 {
        let mut bx = x0;
        let ey = (by + block).min(y1);
        while bx < x1 {
            let ex = (bx + block).min(x1);
            let mut sum = [0u64; 4];
            let mut count = 0u64;
            for y in by..ey {
                for x in bx..ex {
                    let p = source.get_pixel(x, y);
                    sum[0] += p[0] as u64;
                    sum[1] += p[1] as u64;
                    sum[2] += p[2] as u64;
                    sum[3] += p[3] as u64;
                    count += 1;
                }
            }
            if count > 0 {
                let avg = [
                    (sum[0] / count) as u8,
                    (sum[1] / count) as u8,
                    (sum[2] / count) as u8,
                    (sum[3] / count) as u8,
                ];
                for y in by..ey {
                    for x in bx..ex {
                        img.put_pixel(x, y, Rgba(avg));
                    }
                }
            }
            bx = ex;
        }
        by = ey;
    }
}

/// Average colour of `rect` in the source image, used by the egui mosaic preview.
pub fn average_color(img: &RgbaImage, rect: Rect) -> Color32 {
    let x0 = rect.min.x.floor().max(0.0) as u32;
    let y0 = rect.min.y.floor().max(0.0) as u32;
    let x1 = rect.max.x.ceil().min(img.width() as f32) as u32;
    let y1 = rect.max.y.ceil().min(img.height() as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return Color32::TRANSPARENT;
    }
    let mut sum = [0u64; 4];
    let mut count = 0u64;
    // Sample at most a 16x16 grid so previews stay cheap on large images.
    let step_x = ((x1 - x0) / 16).max(1);
    let step_y = ((y1 - y0) / 16).max(1);
    let mut y = y0;
    while y < y1 {
        let mut x = x0;
        while x < x1 {
            let p = img.get_pixel(x, y);
            for i in 0..4 {
                sum[i] += p[i] as u64;
            }
            count += 1;
            x += step_x;
        }
        y += step_y;
    }
    if count == 0 {
        return Color32::TRANSPARENT;
    }
    Color32::from_rgba_unmultiplied(
        (sum[0] / count) as u8,
        (sum[1] / count) as u8,
        (sum[2] / count) as u8,
        (sum[3] / count) as u8,
    )
}

fn font_bytes() -> Option<&'static [u8]> {
    static FONT: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    FONT.get_or_init(|| {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
        let candidates = [
            format!("{windir}\\Fonts\\segoeui.ttf"),
            format!("{windir}\\Fonts\\arial.ttf"),
            format!("{windir}\\Fonts\\calibri.ttf"),
            format!("{windir}\\Fonts\\tahoma.ttf"),
        ];
        for path in candidates {
            if let Ok(bytes) = std::fs::read(&path) {
                return Some(bytes);
            }
        }
        None
    })
    .as_deref()
}

pub fn arrow_head_points(a: Pos2, b: Pos2, width: f32) -> (Pos2, Pos2) {
    let dir = b - a;
    let len = dir.length();
    if len < 1e-3 {
        return (b, b);
    }
    let u = dir / len;
    let head_len = (width * 4.0).max(14.0).min(len);
    let head_w = head_len * 0.45;
    let base = b - u * head_len;
    let perp = vec2(-u.y, u.x);
    (base + perp * head_w, base - perp * head_w)
}

/// Render all annotations onto `base` at full resolution.
pub fn render_to_rgba(base: &RgbaImage, shapes: &[Shape]) -> RgbaImage {
    let mut out = base.clone();
    let font_data = font_bytes();
    let font = font_data.and_then(|bytes| ab_glyph::FontVec::try_from_vec(bytes.to_vec()).ok());
    for shape in shapes {
        match &shape.kind {
            ShapeKind::Brush { points, color, width } => {
                let c = color.to_srgba_unmultiplied();
                stroke_polyline(&mut out, points, *width, c);
            }
            ShapeKind::Highlighter { points, color, width } => {
                let [r, g, b, _] = color.to_srgba_unmultiplied();
                stroke_polyline(&mut out, points, *width, [r, g, b, 110]);
            }
            ShapeKind::Rectangle {
                a,
                b,
                stroke,
                width,
                fill,
            } => {
                let r = Shape::rect_from(*a, *b);
                if let Some(f) = fill {
                    fill_rect(&mut out, r, f.to_srgba_unmultiplied());
                }
                stroke_rect(&mut out, r, *width, stroke.to_srgba_unmultiplied());
            }
            ShapeKind::Circle {
                a,
                b,
                stroke,
                width,
                fill,
            } => {
                let r = Shape::rect_from(*a, *b);
                if let Some(f) = fill {
                    stroke_ellipse(&mut out, r, 0.0, f.to_srgba_unmultiplied(), true);
                }
                stroke_ellipse(&mut out, r, *width, stroke.to_srgba_unmultiplied(), false);
            }
            ShapeKind::Line { a, b, color, width } => {
                stroke_segment(&mut out, *a, *b, *width, color.to_srgba_unmultiplied());
            }
            ShapeKind::Arrow { a, b, color, width } => {
                let c = color.to_srgba_unmultiplied();
                let (h1, h2) = arrow_head_points(*a, *b, *width);
                let dir = (*b - *a).normalized();
                let base_pt = *b - dir * ((*width * 4.0).max(14.0).min((*b - *a).length()));
                stroke_segment(&mut out, *a, base_pt, *width, c);
                fill_triangle(&mut out, *b, h1, h2, c);
                // Anti-aliased outline so the head matches the stroke.
                stroke_segment(&mut out, *b, h1, (*width * 0.5).max(1.0), c);
                stroke_segment(&mut out, *b, h2, (*width * 0.5).max(1.0), c);
            }
            ShapeKind::Text {
                pos,
                text,
                color,
                size,
            } => {
                if let Some(font) = &font {
                    let c = color.to_srgba_unmultiplied();
                    let scale = ab_glyph::PxScale::from(*size);
                    let line_height = (*size * 1.2).max(1.0);
                    for (line_idx, line) in text.split('\n').enumerate() {
                        if line.is_empty() {
                            continue;
                        }
                        imageproc::drawing::draw_text_mut(
                            &mut out,
                            Rgba([c[0], c[1], c[2], c[3]]),
                            pos.x.round() as i32,
                            (pos.y + line_idx as f32 * line_height).round() as i32,
                            scale,
                            font,
                            line,
                        );
                    }
                }
            }
            ShapeKind::Blur { a, b, block, style } => {
                let r = Shape::rect_from(*a, *b);
                match style {
                    BlurStyle::Pixelate => mosaic(&mut out, base, r, *block),
                    BlurStyle::Blur => blur_region(&mut out, base, r, *block),
                }
            }
        }
    }
    out
}

/// Soft box blur of `rect`, reading pixels from `source` so overlapping shapes
/// stay independent. Exported images use this for the Blur variant of the tool.
fn blur_region(img: &mut RgbaImage, source: &RgbaImage, rect: Rect, block: u32) {
    let radius = (block / 3).clamp(2, 24) as i32;
    let x0 = rect.min.x.floor().max(0.0) as i32;
    let y0 = rect.min.y.floor().max(0.0) as i32;
    let x1 = rect.max.x.ceil().min(img.width() as f32) as i32;
    let y1 = rect.max.y.ceil().min(img.height() as f32) as i32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let sw = source.width() as i32;
    let sh = source.height() as i32;
    for y in y0..y1 {
        for x in x0..x1 {
            let mut sum = [0u32; 4];
            let mut n = 0u32;
            let step = (radius / 3).max(1);
            let mut yy = y - radius;
            while yy <= y + radius {
                let sy = yy.clamp(0, sh - 1);
                let mut xx = x - radius;
                while xx <= x + radius {
                    let sx = xx.clamp(0, sw - 1);
                    let p = source.get_pixel(sx as u32, sy as u32);
                    for i in 0..4 {
                        sum[i] += p[i] as u32;
                    }
                    n += 1;
                    xx += step;
                }
                yy += step;
            }
            if n > 0 {
                img.put_pixel(
                    x as u32,
                    y as u32,
                    Rgba([
                        (sum[0] / n) as u8,
                        (sum[1] / n) as u8,
                        (sum[2] / n) as u8,
                        (sum[3] / n) as u8,
                    ]),
                );
            }
        }
    }
}

/// Mosaic preview used in egui: returns (image-space rect, colour) tiles.
pub fn mosaic_tiles(base: &RgbaImage, a: Pos2, b: Pos2, block: u32) -> Vec<(Rect, Color32)> {
    let r = Shape::rect_from(a, b);
    let block = block.max(2) as f32;
    let x0 = r.min.x.floor().max(0.0) as u32;
    let y0 = r.min.y.floor().max(0.0) as u32;
    let x1 = r.max.x.ceil().min(base.width() as f32) as u32;
    let y1 = r.max.y.ceil().min(base.height() as f32) as u32;
    let mut tiles = Vec::new();
    let mut y = y0 as f32;
    while y < y1 as f32 {
        let mut x = x0 as f32;
        while x < x1 as f32 {
            let tr = Rect::from_min_max(
                pos2(x, y),
                pos2((x + block).min(x1 as f32), (y + block).min(y1 as f32)),
            );
            let c = average_color(base, tr);
            tiles.push((tr, c));
            x += block;
        }
        y += block;
    }
    tiles
}

// ---------------------------------------------------------------------------
// Colour adjustments ("Color" tool) — faithful port of upstream waytator-color.c
// ---------------------------------------------------------------------------

const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];
const AUTO_CLIP: f64 = 0.005;
const THRESHOLD_SLOPE: f32 = 2000.0;

pub const THRESHOLD_MIN: i32 = 1;
pub const THRESHOLD_MAX: i32 = 99;
pub const THRESHOLD_DEFAULT: i32 = 50;
pub const LEVELS_MIN: i32 = 2;
pub const LEVELS_MAX: i32 = 8;
pub const LEVELS_DEFAULT: i32 = 4;

/// `out = matrix * in + offset`, then clamped to 0..1. Alpha is untouched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorMatrix {
    pub m: [[f64; 3]; 3],
    pub offset: [f64; 3],
}

impl ColorMatrix {
    pub fn identity() -> Self {
        Self {
            m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            offset: [0.0; 3],
        }
    }

    pub fn rows(rows: [[f64; 3]; 3]) -> Self {
        Self { m: rows, offset: [0.0; 3] }
    }

    pub fn grayscale() -> Self {
        Self::rows([LUMA, LUMA, LUMA])
    }

    pub fn invert() -> Self {
        Self {
            m: [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]],
            offset: [1.0; 3],
        }
    }

    pub fn is_identity(&self) -> bool {
        for i in 0..3 {
            if self.offset[i].abs() > 1e-9 {
                return false;
            }
            for j in 0..3 {
                let want = if i == j { 1.0 } else { 0.0 };
                if (self.m[i][j] - want).abs() > 1e-9 {
                    return false;
                }
            }
        }
        true
    }

    /// `self` first, then `second`, as one matrix.
    pub fn then(&mut self, second: &ColorMatrix) {
        let mut result = ColorMatrix::identity();
        for i in 0..3 {
            result.offset[i] = second.offset[i];
            for j in 0..3 {
                result.m[i][j] = 0.0;
                for k in 0..3 {
                    result.m[i][j] += second.m[i][k] * self.m[k][j];
                }
                result.offset[i] += second.m[i][j] * self.offset[j];
            }
        }
        *self = result;
    }

    /// The matrix only part of the way from leaving the image alone.
    pub fn mix(&mut self, fraction: f64) {
        for i in 0..3 {
            self.offset[i] *= fraction;
            for j in 0..3 {
                self.m[i][j] = if i == j { 1.0 - fraction } else { 0.0 } + self.m[i][j] * fraction;
            }
        }
    }
}

/// Six dials, each 0 leaves the image as it is. Hue runs -180..180.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct ColorAdjust {
    pub brightness: f64,
    pub contrast: f64,
    pub saturation: f64,
    pub temperature: f64,
    pub tint: f64,
    pub hue: f64,
}

impl ColorAdjust {
    pub fn is_identity(&self) -> bool {
        self.brightness == 0.0
            && self.contrast == 0.0
            && self.saturation == 0.0
            && self.temperature == 0.0
            && self.tint == 0.0
            && self.hue == 0.0
    }

    pub fn field(&self, dial: usize) -> f64 {
        match dial {
            0 => self.brightness,
            1 => self.contrast,
            2 => self.saturation,
            3 => self.temperature,
            4 => self.tint,
            _ => self.hue,
        }
    }

    pub fn field_mut(&mut self, dial: usize) -> &mut f64 {
        match dial {
            0 => &mut self.brightness,
            1 => &mut self.contrast,
            2 => &mut self.saturation,
            3 => &mut self.temperature,
            4 => &mut self.tint,
            _ => &mut self.hue,
        }
    }

    pub fn matrix(&self) -> ColorMatrix {
        let temperature = self.temperature.clamp(-100.0, 100.0) / 100.0;
        let tint = self.tint.clamp(-100.0, 100.0) / 100.0;
        let brightness = self.brightness.clamp(-100.0, 100.0) / 100.0;
        let contrast = 4.0_f64.powf(self.contrast.clamp(-100.0, 100.0) / 100.0);
        let saturation = 1.0 + self.saturation.clamp(-100.0, 100.0) / 100.0;
        let hue = self.hue.clamp(-180.0, 180.0).to_radians();
        let cos_hue = hue.cos();
        let sin_hue = hue.sin();

        // White balance first, as a camera would.
        let mut matrix = ColorMatrix::identity();
        matrix.m[0][0] = 1.0 + 0.25 * temperature;
        matrix.m[1][1] = 1.0 - 0.25 * tint;
        matrix.m[2][2] = 1.0 - 0.25 * temperature;

        // Brightness lifts or lowers every channel; contrast spreads about mid grey.
        let mut step = ColorMatrix::identity();
        for i in 0..3 {
            step.m[i][i] = contrast;
            step.offset[i] = 0.5 - 0.5 * contrast + 0.5 * brightness;
        }
        matrix.then(&step);

        // Towards or away from the pixel's own grey.
        let mut step = ColorMatrix::identity();
        for i in 0..3 {
            for j in 0..3 {
                step.m[i][j] = (1.0 - saturation) * LUMA[j] + if i == j { saturation } else { 0.0 };
            }
        }
        matrix.then(&step);

        // Hue rotation, the same matrix as SVG's hueRotate.
        if hue != 0.0 {
            let rows = [
                [
                    0.213 + cos_hue * 0.787 - sin_hue * 0.213,
                    0.715 - cos_hue * 0.715 - sin_hue * 0.715,
                    0.072 - cos_hue * 0.072 + sin_hue * 0.928,
                ],
                [
                    0.213 - cos_hue * 0.213 + sin_hue * 0.143,
                    0.715 + cos_hue * 0.285 + sin_hue * 0.140,
                    0.072 - cos_hue * 0.072 - sin_hue * 0.283,
                ],
                [
                    0.213 - cos_hue * 0.213 - sin_hue * 0.787,
                    0.715 - cos_hue * 0.715 + sin_hue * 0.715,
                    0.072 + cos_hue * 0.928 + sin_hue * 0.072,
                ],
            ];
            let step = ColorMatrix::rows(rows);
            matrix.then(&step);
        }
        matrix
    }
}

/// Dials in the order the Color panel shows them.
pub const COLOR_DIALS: [(&str, &str, i32, &str); 6] = [
    ("Brightness", "color_brightness", 100, ""),
    ("Contrast", "color", 100, ""),
    ("Saturation", "color_saturation", 100, ""),
    ("Warmth", "color_warmth", 100, ""),
    ("Tint", "color_tint", 100, ""),
    ("Hue", "color_hue", 180, "°"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Original,
    Vivid,
    Warm,
    Cool,
    Fade,
    Noir,
    Sepia,
}

impl Look {
    pub const ALL: [Look; 7] = [
        Look::Original,
        Look::Vivid,
        Look::Warm,
        Look::Cool,
        Look::Fade,
        Look::Noir,
        Look::Sepia,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Look::Original => "Original",
            Look::Vivid => "Vivid",
            Look::Warm => "Warm",
            Look::Cool => "Cool",
            Look::Fade => "Fade",
            Look::Noir => "Noir",
            Look::Sepia => "Sepia",
        }
    }

    /// The look at full strength.
    pub fn matrix(self) -> ColorMatrix {
        let sepia = [
            [0.393, 0.769, 0.189],
            [0.349, 0.686, 0.168],
            [0.272, 0.534, 0.131],
        ];
        let mut adjust = ColorAdjust::default();
        match self {
            Look::Original => return ColorMatrix::identity(),
            Look::Vivid => {
                adjust.saturation = 35.0;
                adjust.contrast = 15.0;
            }
            Look::Warm => {
                adjust.temperature = 40.0;
                adjust.saturation = 6.0;
            }
            Look::Cool => {
                adjust.temperature = -40.0;
            }
            Look::Fade => {
                adjust.contrast = -35.0;
                adjust.brightness = 8.0;
                adjust.saturation = -25.0;
            }
            Look::Noir => {
                let mut m = ColorMatrix::grayscale();
                adjust.contrast = 45.0;
                adjust.brightness = -6.0;
                m.then(&adjust.matrix());
                return m;
            }
            Look::Sepia => return ColorMatrix::rows(sepia),
        }
        adjust.matrix()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect {
    Grayscale,
    BlackWhite,
    Posterize,
    Invert,
}

impl Effect {
    pub const ALL: [Effect; 4] = [Effect::Grayscale, Effect::BlackWhite, Effect::Posterize, Effect::Invert];

    pub fn label(self) -> &'static str {
        match self {
            Effect::Grayscale => "Grayscale",
            Effect::BlackWhite => "Black & white",
            Effect::Posterize => "Posterize",
            Effect::Invert => "Invert",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Effect::Grayscale => "effect_grayscale",
            Effect::BlackWhite => "effect_black_white",
            Effect::Posterize => "effect_posterize",
            Effect::Invert => "effect_invert",
        }
    }

    pub fn has_setting(self) -> bool {
        matches!(self, Effect::BlackWhite | Effect::Posterize)
    }
}

/// Everything the Color tool can be set to before it is applied.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorEdit {
    pub automatic: bool,
    pub adjust: ColorAdjust,
    pub look: Look,
    pub strength: i32,
    pub effects: [bool; 4],
    pub threshold: i32,
    pub levels: i32,
}

impl Default for ColorEdit {
    fn default() -> Self {
        Self {
            automatic: false,
            adjust: ColorAdjust::default(),
            look: Look::Original,
            strength: 100,
            effects: [false; 4],
            threshold: THRESHOLD_DEFAULT,
            levels: LEVELS_DEFAULT,
        }
    }
}

impl ColorEdit {
    pub fn is_default(&self) -> bool {
        !self.automatic && self.look == Look::Original && self.adjust.is_identity() && !self.effects.iter().any(|e| *e)
    }

    /// The edit the Looks thumbnails preview: fixed strength, look varied.
    fn for_look(&self, look: Look) -> ColorEdit {
        let mut e = self.clone();
        e.strength = 100;
        e.look = look;
        e
    }
}

/// What an edit does to pixels: matrix, then posterize, then black & white, then invert.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColorStage {
    pub matrix: ColorMatrix,
    pub levels: i32,
    pub threshold: i32,
    pub invert: bool,
}

impl ColorStage {
    pub fn is_identity(&self) -> bool {
        self.levels == 0 && self.threshold == 0 && !self.invert && self.matrix.is_identity()
    }
}

/// Each channel stretched so its darkest and lightest bits reach black and white,
/// ignoring half a percent of outliers at either end.
pub fn auto_matrix(base: &RgbaImage) -> ColorMatrix {
    let mut counts = [[0u64; 256]; 3];
    let mut total = 0u64;
    for p in base.pixels() {
        let a = p[3] as u32;
        if a == 0 {
            continue;
        }
        for c in 0..3 {
            let v = if a == 255 {
                p[c] as u32
            } else {
                ((p[c] as u32 * 255 + a / 2) / a).min(255)
            };
            counts[c][v as usize] += 1;
        }
        total += 1;
    }
    let mut matrix = ColorMatrix::identity();
    if total == 0 {
        return matrix;
    }
    let clip = (total as f64 * AUTO_CLIP).floor() as u64;
    for c in 0..3 {
        let mut seen = 0u64;
        let mut low = 0usize;
        while low < 255 {
            seen += counts[c][low];
            if seen > clip {
                break;
            }
            low += 1;
        }
        seen = 0;
        let mut high = 255usize;
        while high > 0 {
            seen += counts[c][high];
            if seen > clip {
                break;
            }
            high -= 1;
        }
        if high <= low {
            continue;
        }
        let span = (high - low) as f64;
        matrix.m[c][c] = 255.0 / span;
        matrix.offset[c] = -(low as f64) / span;
    }
    matrix
}

pub fn color_stage(edit: &ColorEdit, auto_m: Option<&ColorMatrix>) -> ColorStage {
    let mut matrix = if edit.automatic {
        auto_m.copied().unwrap_or_else(ColorMatrix::identity)
    } else {
        ColorMatrix::identity()
    };

    let step = edit.adjust.matrix();
    matrix.then(&step);

    let mut step = edit.look.matrix();
    step.mix((edit.strength.clamp(0, 100) as f64) / 100.0);
    matrix.then(&step);

    let mut levels = 0;
    let mut threshold = 0;
    let mut invert = false;

    if edit.effects[Effect::Grayscale as usize] {
        matrix.then(&ColorMatrix::grayscale());
    }
    if edit.effects[Effect::Posterize as usize] {
        levels = edit.levels.clamp(LEVELS_MIN, LEVELS_MAX);
    }
    if edit.effects[Effect::BlackWhite as usize] {
        threshold = edit.threshold.clamp(THRESHOLD_MIN, THRESHOLD_MAX);
    }
    if edit.effects[Effect::Invert as usize] {
        if levels == 0 && threshold == 0 {
            matrix.then(&ColorMatrix::invert());
        } else {
            invert = true;
        }
    }
    ColorStage {
        matrix,
        levels,
        threshold,
        invert,
    }
}

/// Apply a stage to an image, returning a new image.
pub fn color_apply(base: &RgbaImage, stage: &ColorStage) -> RgbaImage {
    if stage.is_identity() {
        return base.clone();
    }
    let mut out = base.clone();
    let mut m = [[0.0f32; 3]; 3];
    let mut offset = [0.0f32; 3];
    for i in 0..3 {
        offset[i] = stage.matrix.offset[i] as f32;
        for j in 0..3 {
            m[i][j] = stage.matrix.m[i][j] as f32;
        }
    }
    let slope = THRESHOLD_SLOPE;
    let threshold_offset = 1.0f32 - slope * stage.threshold as f32 / 100.0;
    for p in out.pixels_mut() {
        let a = p[3];
        if a == 0 {
            continue;
        }
        let inv_a = 1.0 / (a as f32 / 255.0);
        let input = [p[0] as f32 / 255.0 * inv_a, p[1] as f32 / 255.0 * inv_a, p[2] as f32 / 255.0 * inv_a];
        let mut value = [0.0f32; 3];
        for i in 0..3 {
            value[i] = (m[i][0] * input[0] + m[i][1] * input[1] + m[i][2] * input[2] + offset[i]).clamp(0.0, 1.0);
        }
        if stage.levels > 0 {
            let levels = stage.levels as f32;
            for v in value.iter_mut() {
                let step = ((*v * levels).floor()).min(levels - 1.0).max(0.0);
                *v = step / (levels - 1.0);
            }
        }
        if stage.threshold > 0 {
            let grey = (LUMA[0] as f32 * value[0] + LUMA[1] as f32 * value[1] + LUMA[2] as f32 * value[2]).clamp(0.0, 1.0);
            let g = (slope * grey + threshold_offset).clamp(0.0, 1.0);
            value = [g, g, g];
        }
        if stage.invert {
            for v in value.iter_mut() {
                *v = 1.0 - *v;
            }
        }
        for i in 0..3 {
            p[i] = (value[i].clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
    out
}

/// Apply a full edit with an optional precomputed Auto matrix.
pub fn apply_color_edit(base: &RgbaImage, edit: &ColorEdit, auto_m: Option<&ColorMatrix>) -> RgbaImage {
    let stage = color_stage(edit, auto_m);
    color_apply(base, &stage)
}

/// One 58x40 thumbnail of `base_small` with `look` applied over the other settings.
pub fn color_look_thumb(base_small: &RgbaImage, edit: &ColorEdit, auto_m: Option<&ColorMatrix>, look: Look) -> RgbaImage {
    let e = edit.for_look(look);
    let stage = color_stage(&e, auto_m);
    color_apply(base_small, &stage)
}

/// The small 116x80 (twice-size) centre-cropped cover copy of `base` that
/// the Looks thumbnails are rendered from.
pub fn color_thumb_source(base: &RgbaImage) -> RgbaImage {
    const TW: u32 = 116;
    const TH: u32 = 80;
    let (w, h) = (base.width().max(1), base.height().max(1));
    let scale = (TW as f64 / w as f64).max(TH as f64 / h as f64);
    let crop_w = (TW as f64 / scale).min(w as f64);
    let crop_h = (TH as f64 / scale).min(h as f64);
    let x = ((w as f64 - crop_w) / 2.0).round() as u32;
    let y = ((h as f64 - crop_h) / 2.0).round() as u32;
    let cropped = image::imageops::crop_imm(base, x, y, (crop_w.round() as u32).clamp(1, w), (crop_h.round() as u32).clamp(1, h)).to_image();
    image::imageops::resize(&cropped, TW, TH, image::imageops::FilterType::Triangle)
}

// ---------------------------------------------------------------------------
// Transforms (crop / rotate / flip), annotations follow the picture
// ---------------------------------------------------------------------------

#[cfg_attr(not(test), allow(dead_code))]
pub fn rotate_cw(base: &RgbaImage, shapes: &mut [Shape]) -> RgbaImage {
    let old_w = base.width();
    let old_h = base.height();
    let mut out = RgbaImage::new(old_h, old_w);
    for y in 0..old_h {
        for x in 0..old_w {
            let p = *base.get_pixel(x, y);
            out.put_pixel(old_h - 1 - y, x, p);
        }
    }
    for s in shapes.iter_mut() {
        s.map_points(|p| pos2(old_h as f32 - 1.0 - p.y, p.x));
    }
    out
}

pub fn rotate_ccw(base: &RgbaImage, shapes: &mut [Shape]) -> RgbaImage {
    let old_w = base.width();
    let old_h = base.height();
    let mut out = RgbaImage::new(old_h, old_w);
    for y in 0..old_h {
        for x in 0..old_w {
            let p = *base.get_pixel(x, y);
            out.put_pixel(y, old_w - 1 - x, p);
        }
    }
    for s in shapes.iter_mut() {
        s.map_points(|p| pos2(p.y, old_w as f32 - 1.0 - p.x));
    }
    out
}

pub fn flip_horizontal(base: &RgbaImage, shapes: &mut [Shape]) -> RgbaImage {
    let w = base.width();
    let mut out = imageops::flip_horizontal(base);
    for s in shapes.iter_mut() {
        s.map_points(|p| pos2(w as f32 - 1.0 - p.x, p.y));
    }
    // Keep pattern sane in case anything relied on laziness.
    let _ = &mut out;
    out
}

pub fn flip_vertical(base: &RgbaImage, shapes: &mut [Shape]) -> RgbaImage {
    let h = base.height();
    let out = imageops::flip_vertical(base);
    for s in shapes.iter_mut() {
        s.map_points(|p| pos2(p.x, h as f32 - 1.0 - p.y));
    }
    out
}

/// Crop to `rect` in image coordinates (floats are rounded and clamped).
pub fn crop_image(base: &RgbaImage, shapes: &[Shape], rect: Rect) -> Option<(RgbaImage, Vec<Shape>)> {
    let x0 = rect.min.x.floor().max(0.0) as u32;
    let y0 = rect.min.y.floor().max(0.0) as u32;
    let x1 = rect.max.x.ceil().min(base.width() as f32) as u32;
    let y1 = rect.max.y.ceil().min(base.height() as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let cropped = imageops::crop_imm(base, x0, y0, x1 - x0, y1 - y0).to_image();
    let offset = vec2(-(x0 as f32), -(y0 as f32));
    let mut mapped = shapes.to_vec();
    for s in mapped.iter_mut() {
        s.map_points(|p| p + offset);
    }
    Some((cropped, mapped))
}

pub fn image_from_rgba_bytes(bytes: &[u8]) -> Result<RgbaImage, String> {
    image::load_from_memory(bytes)
        .map(|d| d.to_rgba8())
        .map_err(|e| format!("Could not decode image: {e}"))
}

pub fn rgba_to_texture_image(img: &RgbaImage) -> egui::ColorImage {
    let (w, h) = (img.width() as usize, img.height() as usize);
    egui::ColorImage::from_rgba_unmultiplied([w, h], img.as_raw())
}


#[cfg(test)]
mod tests {
    use super::*;

    fn red_image(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, Rgba([200, 10, 10, 255]))
    }

    #[test]
    fn identity_edit_is_noop() {
        let img = red_image(4, 4);
        let out = apply_color_edit(&img, &ColorEdit::default(), None);
        assert_eq!(img.as_raw(), out.as_raw());
    }

    #[test]
    fn invert_effect_flips_channels_and_keeps_alpha() {
        let img = RgbaImage::from_pixel(2, 2, Rgba([0, 100, 255, 255]));
        let mut edit = ColorEdit::default();
        edit.effects[Effect::Invert as usize] = true;
        let out = apply_color_edit(&img, &edit, None);
        assert_eq!(out.get_pixel(0, 0).0, [255, 155, 0, 255]);
        let clear = RgbaImage::from_pixel(1, 1, Rgba([0, 0, 0, 0]));
        let out = apply_color_edit(&clear, &edit, None);
        assert_eq!(out.get_pixel(0, 0).0, [0, 0, 0, 0]);
    }

    #[test]
    fn grayscale_keeps_channels_close() {
        let img = RgbaImage::from_pixel(2, 2, Rgba([200, 100, 50, 255]));
        let mut edit = ColorEdit::default();
        edit.effects[Effect::Grayscale as usize] = true;
        let out = apply_color_edit(&img, &edit, None);
        let p = out.get_pixel(0, 0).0;
        assert!((p[0] as i32 - p[1] as i32).abs() <= 1);
        assert!((p[1] as i32 - p[2] as i32).abs() <= 1);
    }

    #[test]
    fn invert_folds_into_matrix_without_pixel_effects() {
        let mut edit = ColorEdit::default();
        edit.effects[Effect::Invert as usize] = true;
        let stage = color_stage(&edit, None);
        assert!(!stage.invert, "invert should fold into the matrix alone");
        edit.effects[Effect::Posterize as usize] = true;
        let stage = color_stage(&edit, None);
        assert!(stage.invert, "invert must run after posterize");
        assert_eq!(stage.levels, 4);
    }

    #[test]
    fn brightness_moves_mid_grey() {
        let img = RgbaImage::from_pixel(1, 1, Rgba([128, 128, 128, 255]));
        let mut edit = ColorEdit::default();
        edit.adjust.brightness = 100.0;
        let out = apply_color_edit(&img, &edit, None);
        assert_eq!(out.get_pixel(0, 0).0, [255, 255, 255, 255]);
    }

    #[test]
    fn posterize_and_threshold_quantise() {
        let img = RgbaImage::from_pixel(1, 1, Rgba([100, 170, 220, 255]));
        let mut edit = ColorEdit::default();
        edit.effects[Effect::Posterize as usize] = true;
        edit.levels = 2;
        let out = apply_color_edit(&img, &edit, None);
        assert_eq!(out.get_pixel(0, 0).0, [0, 255, 255, 255]);
        let mut edit = ColorEdit::default();
        edit.effects[Effect::BlackWhite as usize] = true;
        let out = apply_color_edit(&img, &edit, None);
        let p = out.get_pixel(0, 0).0;
        assert!(p[0] == p[1] && p[1] == p[2], "thresholded pixel should be grey, got {p:?}");
        assert_eq!(p[0], 255);
    }

    #[test]
    fn auto_matrix_stretches_range() {
        let mut img = RgbaImage::new(4, 1);
        img.put_pixel(0, 0, Rgba([40, 40, 40, 255]));
        img.put_pixel(1, 0, Rgba([120, 120, 120, 255]));
        img.put_pixel(2, 0, Rgba([200, 200, 200, 255]));
        img.put_pixel(3, 0, Rgba([200, 200, 200, 255]));
        let m = auto_matrix(&img);
        assert!((m.m[0][0] - 255.0 / 160.0).abs() < 1e-6);
        assert!((m.offset[0] + 40.0 / 160.0).abs() < 1e-6);
        let mut edit = ColorEdit::default();
        edit.automatic = true;
        let out = apply_color_edit(&img, &edit, Some(&m));
        assert_eq!(out.get_pixel(0, 0).0[0], 0);
        assert_eq!(out.get_pixel(2, 0).0[0], 255);
    }

    #[test]
    fn look_mixes_toward_identity() {
        let img = RgbaImage::from_pixel(1, 1, Rgba([200, 80, 40, 255]));
        let mut edit = ColorEdit::default();
        edit.look = Look::Noir;
        let full = color_apply(&img, &color_stage(&edit, None)).get_pixel(0, 0).0;
        edit.strength = 0;
        let none = color_apply(&img, &color_stage(&edit, None)).get_pixel(0, 0).0;
        assert_eq!(none, [200, 80, 40, 255]);
        assert_eq!(full[0], full[1]);
        assert_eq!(full[1], full[2]);
    }

    #[test]
    fn rotate_cw_swaps_dimensions_and_moves_pixels() {
        let mut img = RgbaImage::new(3, 2);
        img.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        img.put_pixel(2, 1, Rgba([0, 255, 0, 255]));
        let mut shapes = vec![Shape::new(ShapeKind::Line {
            a: pos2(0.0, 0.0),
            b: pos2(2.0, 1.0),
            color: Color32::RED,
            width: 2.0,
        })];
        let out = rotate_cw(&img, &mut shapes);
        assert_eq!((out.width(), out.height()), (2, 3));
        // (0,0) -> (old_h-1-0, 0) = (1,0)
        assert_eq!(out.get_pixel(1, 0).0, [255, 0, 0, 255]);
        // (2,1) -> (0,2)
        assert_eq!(out.get_pixel(0, 2).0, [0, 255, 0, 255]);
        if let ShapeKind::Line { a, b, .. } = &shapes[0].kind {
            assert_eq!((a.x, a.y), (1.0, 0.0));
            assert_eq!((b.x, b.y), (0.0, 2.0));
        } else {
            panic!("expected line");
        }
    }

    #[test]
    fn render_draws_rectangle_pixels() {
        let img = RgbaImage::from_pixel(20, 20, Rgba([0, 0, 0, 255]));
        let shapes = vec![Shape::new(ShapeKind::Rectangle {
            a: pos2(5.0, 5.0),
            b: pos2(15.0, 15.0),
            stroke: Color32::from_rgb(255, 255, 255),
            width: 2.0,
            fill: None,
        })];
        let out = render_to_rgba(&img, &shapes);
        let edge = out.get_pixel(5, 10).0;
        let centre = out.get_pixel(10, 10).0;
        assert!(edge[0] > 200, "edge should be painted, got {edge:?}");
        assert_eq!(centre, [0, 0, 0, 255]);
    }

    #[test]
    fn crop_offsets_shapes() {
        let img = RgbaImage::from_pixel(10, 10, Rgba([1, 2, 3, 255]));
        let shapes = vec![Shape::new(ShapeKind::Text {
            pos: pos2(6.0, 7.0),
            text: "hi".into(),
            color: Color32::WHITE,
            size: 16.0,
        })];
        let (out, mapped) = crop_image(&img, &shapes, Rect::from_min_max(pos2(4.0, 5.0), pos2(9.0, 9.0))).unwrap();
        assert_eq!((out.width(), out.height()), (5, 4));
        if let ShapeKind::Text { pos, .. } = &mapped[0].kind {
            assert_eq!((pos.x, pos.y), (2.0, 2.0));
        } else {
            panic!("expected text");
        }
    }

    #[test]
    fn constrain_makes_squares_and_snaps_lines() {
        let p = constrain(Tool::Rectangle, pos2(0.0, 0.0), pos2(10.0, 4.0), true);
        assert_eq!((p.x.abs(), p.y.abs()), (10.0, 10.0));
        let p = constrain(Tool::Line, pos2(0.0, 0.0), pos2(10.0, 1.0), true);
        assert!(p.y.abs() < 0.001, "line should snap to horizontal, got {p:?}");
    }

    #[test]
    fn hit_test_finds_rectangle_and_misses_outside() {
        let s = Shape::new(ShapeKind::Rectangle {
            a: pos2(10.0, 10.0),
            b: pos2(30.0, 30.0),
            stroke: Color32::WHITE,
            width: 2.0,
            fill: None,
        });
        assert!(s.hit_test(pos2(20.0, 20.0), 1.0));
        assert!(!s.hit_test(pos2(60.0, 20.0), 1.0));
    }

    #[test]
    fn blur_mosaic_averages_pixels() {
        let mut img = RgbaImage::new(8, 8);
        for y in 0..8 {
            for x in 0..8 {
                img.put_pixel(x, y, if x < 4 { Rgba([0, 0, 0, 255]) } else { Rgba([200, 200, 200, 255]) });
            }
        }
        let shapes = vec![Shape::new(ShapeKind::Blur {
            a: pos2(0.0, 0.0),
            b: pos2(8.0, 8.0),
            block: 8,
            style: BlurStyle::Pixelate,
        })];
        let out = render_to_rgba(&img, &shapes);
        let p = out.get_pixel(0, 0).0;
        assert!((90..=110).contains(&p[0]), "average should be ~100, got {p:?}");
    }
}
