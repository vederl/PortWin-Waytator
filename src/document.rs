//! Image document model: annotations, transformations, colour adjustments and
//! software rendering (used for export, clipboard and tests).
//!
//! The upstream Linux waytator keeps this logic in Cairo/GTK widgets; this port
//! keeps an equivalent vector model in plain Rust so it can be previewed by
//! egui and rendered offline without any GUI dependency.

use std::sync::OnceLock;

use egui::{pos2, vec2, Color32, Pos2, Rect, Vec2};
use image::{imageops, Rgba, RgbaImage};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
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
    Text,
    Blur,
    Color,
}

impl Tool {
    pub const ALL: [Tool; 13] = [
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
        Tool::Text,
        Tool::Blur,
        Tool::Color,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tool::Pan => "Pan",
            Tool::Select => "Select",
            Tool::Transform => "Transform",
            Tool::Brush => "Brush",
            Tool::Highlighter => "Highlighter",
            Tool::Eraser => "Eraser",
            Tool::Rectangle => "Rectangle",
            Tool::Circle => "Circle",
            Tool::Line => "Line",
            Tool::Arrow => "Arrow",
            Tool::Text => "Text",
            Tool::Blur => "Blur",
            Tool::Color => "Color",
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
            Tool::Text => 't',
            Tool::Blur => 'u',
            Tool::Color => 'k',
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Tool::Pan => "Drag to pan. Scroll to zoom.",
            Tool::Select => "Click an annotation to select and drag it. Delete removes it.",
            Tool::Transform => "Drag to mark a crop, then use the Transform panel.",
            Tool::Brush => "Draw a freehand stroke. Hold Shift to constrain.",
            Tool::Highlighter => "Draw a translucent highlight.",
            Tool::Eraser => "Drag over annotations to erase them.",
            Tool::Rectangle => "Drag to draw a rectangle. Hold Shift for a square.",
            Tool::Circle => "Drag to draw an ellipse. Hold Shift for a circle.",
            Tool::Line => "Drag to draw a line. Hold Shift to snap to 45 degrees.",
            Tool::Arrow => "Drag to draw an arrow. Hold Shift to snap to 45 degrees.",
            Tool::Text => "Click to place text, type, Enter to commit, Esc to cancel.",
            Tool::Blur => "Drag over a region to pixelate it.",
            Tool::Color => "Adjust the whole image. Enter applies, Esc reverts.",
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
    },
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
            ShapeKind::Blur { a, b, block } => {
                let r = Shape::rect_from(*a, *b);
                mosaic(&mut out, base, r, *block);
            }
        }
    }
    out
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
// Colour adjustments ("Color" tool)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Adjust {
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub warmth: f32,
    pub tint: f32,
    pub hue: f32,
    pub grayscale: f32,
    pub sepia: f32,
    pub invert: bool,
    pub posterize: u8,
}

impl Default for Adjust {
    fn default() -> Self {
        Self {
            brightness: 0.0,
            contrast: 0.0,
            saturation: 0.0,
            warmth: 0.0,
            tint: 0.0,
            hue: 0.0,
            grayscale: 0.0,
            sepia: 0.0,
            invert: false,
            posterize: 0,
        }
    }
}

impl Adjust {
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }

    pub fn apply_look(&mut self, look: Look) {
        match look {
            Look::Vivid => {
                self.saturation = 40.0;
                self.contrast = 18.0;
            }
            Look::Warm => {
                self.warmth = 45.0;
                self.brightness = 4.0;
            }
            Look::Cool => {
                self.warmth = -45.0;
                self.tint = -8.0;
            }
            Look::Fade => {
                self.contrast = -25.0;
                self.brightness = 10.0;
                self.saturation = -30.0;
            }
            Look::Noir => {
                self.grayscale = 100.0;
                self.contrast = 22.0;
            }
            Look::Sepia => {
                self.sepia = 100.0;
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Vivid,
    Warm,
    Cool,
    Fade,
    Noir,
    Sepia,
}

impl Look {
    pub const ALL: [Look; 6] = [
        Look::Vivid,
        Look::Warm,
        Look::Cool,
        Look::Fade,
        Look::Noir,
        Look::Sepia,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Look::Vivid => "Vivid",
            Look::Warm => "Warm",
            Look::Cool => "Cool",
            Look::Fade => "Fade",
            Look::Noir => "Noir",
            Look::Sepia => "Sepia",
        }
    }
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let mut h = if d <= 1e-6 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d) % 6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    if h < 0.0 {
        h += 360.0;
    }
    let s = if max <= 1e-6 { 0.0 } else { d / max };
    (h, s, max)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = v - c;
    let (r, g, b) = match (h / 60.0) as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (r + m, g + m, b + m)
}

/// Apply colour adjustments to a whole image, returning a new image.
pub fn apply_adjust(base: &RgbaImage, adj: &Adjust) -> RgbaImage {
    if adj.is_identity() {
        return base.clone();
    }
    let mut out = base.clone();
    let brightness = adj.brightness / 100.0 * 0.5;
    let contrast = 1.0 + adj.contrast / 100.0;
    let saturation = 1.0 + adj.saturation / 100.0;
    let warmth = adj.warmth / 100.0;
    let tint = adj.tint / 100.0;
    let gray = adj.grayscale / 100.0;
    let sepia = adj.sepia / 100.0;
    let levels = adj.posterize;
    let post = |v: f32| -> f32 {
        if levels >= 2 {
            let n = (levels as f32 - 1.0).max(1.0);
            (v.clamp(0.0, 1.0) * n).round() / n
        } else {
            v
        }
    };
    for p in out.pixels_mut() {
        let a = p[3];
        let mut r = p[0] as f32 / 255.0;
        let mut g = p[1] as f32 / 255.0;
        let mut b = p[2] as f32 / 255.0;
        r += brightness;
        g += brightness;
        b += brightness;
        r = (r - 0.5) * contrast + 0.5;
        g = (g - 0.5) * contrast + 0.5;
        b = (b - 0.5) * contrast + 0.5;
        r += warmth * 0.18;
        b -= warmth * 0.18;
        r += tint * 0.10;
        b += tint * 0.10;
        g -= tint * 0.18;
        r = r.clamp(0.0, 1.0);
        g = g.clamp(0.0, 1.0);
        b = b.clamp(0.0, 1.0);
        if adj.hue != 0.0 || adj.saturation != 0.0 {
            let (h, s, v) = rgb_to_hsv(r, g, b);
            let (nr, ng, nb) = hsv_to_rgb(h + adj.hue, (s * saturation).clamp(0.0, 1.0), v);
            r = nr;
            g = ng;
            b = nb;
        }
        if gray > 0.0 {
            let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            r += (l - r) * gray;
            g += (l - g) * gray;
            b += (l - b) * gray;
        }
        if sepia > 0.0 {
            let sr = (0.393 * r + 0.769 * g + 0.189 * b).min(1.0);
            let sg = (0.349 * r + 0.686 * g + 0.168 * b).min(1.0);
            let sb = (0.272 * r + 0.534 * g + 0.131 * b).min(1.0);
            r += (sr - r) * sepia;
            g += (sg - g) * sepia;
            b += (sb - b) * sepia;
        }
        if adj.invert {
            r = 1.0 - r;
            g = 1.0 - g;
            b = 1.0 - b;
        }
        r = post(r);
        g = post(g);
        b = post(b);
        p[0] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
        p[1] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
        p[2] = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
        p[3] = a;
    }
    out
}

// ---------------------------------------------------------------------------
// Transforms (crop / rotate / flip), annotations follow the picture
// ---------------------------------------------------------------------------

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
    fn identity_adjust_is_noop() {
        let img = red_image(4, 4);
        let out = apply_adjust(&img, &Adjust::default());
        assert_eq!(img.as_raw(), out.as_raw());
    }

    #[test]
    fn invert_adjust_flips_channels_and_keeps_alpha() {
        let img = RgbaImage::from_pixel(2, 2, Rgba([0, 100, 255, 255]));
        let mut adj = Adjust::default();
        adj.invert = true;
        let out = apply_adjust(&img, &adj);
        assert_eq!(out.get_pixel(0, 0).0, [255, 155, 0, 255]);
    }

    #[test]
    fn grayscale_keeps_channels_close() {
        let img = RgbaImage::from_pixel(2, 2, Rgba([200, 100, 50, 255]));
        let mut adj = Adjust::default();
        adj.grayscale = 100.0;
        let out = apply_adjust(&img, &adj);
        let p = out.get_pixel(0, 0).0;
        assert!((p[0] as i32 - p[1] as i32).abs() <= 1);
        assert!((p[1] as i32 - p[2] as i32).abs() <= 1);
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
        })];
        let out = render_to_rgba(&img, &shapes);
        let p = out.get_pixel(0, 0).0;
        assert!((90..=110).contains(&p[0]), "average should be ~100, got {p:?}");
    }
}
