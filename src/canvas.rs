//! Canvas interaction and preview rendering for the editor.

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Key, Painter, Pos2, Rect, Stroke, StrokeKind, Ui,
};

use crate::app::{DragMode, DragState, EditorDoc, TransformAction, WaytatorApp};
use crate::document::*;

impl WaytatorApp {
    fn new_shape_kind(&self, tool: Tool, a: Pos2, b: Pos2, width: f32) -> ShapeKind {
        let fill = self.fill_opt();
        let color = self.color;
        match tool {
            Tool::Rectangle => ShapeKind::Rectangle {
                a,
                b,
                stroke: color,
                width,
                fill,
            },
            Tool::Circle => ShapeKind::Circle {
                a,
                b,
                stroke: color,
                width,
                fill,
            },
            Tool::Line => ShapeKind::Line {
                a,
                b,
                color,
                width,
            },
            Tool::Arrow => ShapeKind::Arrow {
                a,
                b,
                color,
                width,
            },
            Tool::Blur => {
                let block = match self.blur_style {
                    BlurStyle::Pixelate => (width * 0.5).clamp(4.0, 48.0),
                    BlurStyle::Blur => (width * 0.6).clamp(4.0, 64.0),
                };
                ShapeKind::Blur {
                    a,
                    b,
                    block: block.round() as u32,
                    style: self.blur_style,
                }
            }
            _ => ShapeKind::Line {
                a,
                b,
                color,
                width,
            },
        }
    }

    fn erase_at(&mut self, idx: usize, cur: Pos2) {
        let radius = (self.width_for(Tool::Eraser) * 0.6).max(5.0);
        let doc = &mut self.docs[idx];
        let hits: Vec<usize> = doc
            .shapes
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, s)| s.hit_test(cur, radius))
            .map(|(i, _)| i)
            .collect();
        if hits.is_empty() {
            return;
        }
        let pushed = self.drag.as_ref().map(|d| d.snapshot_pushed).unwrap_or(true);
        if !pushed {
            doc.push_undo();
            if let Some(d) = self.drag.as_mut() {
                d.snapshot_pushed = true;
            }
        }
        for i in hits {
            if i < doc.shapes.len() {
                doc.shapes.remove(i);
            }
        }
        doc.dirty = true;
        self.selected = None;
    }
}

impl WaytatorApp {
    pub(crate) fn handle_canvas_input(
        &mut self,
        ui: &Ui,
        idx: usize,
        canvas: Rect,
        resp: &egui::Response,
        chrome_rects: &[Rect],
    ) {
        if idx >= self.docs.len() || self.text_edit.is_some() {
            self.color_compare_canvas = false;
            return;
        }
        let (pointer_pos, pressed, released, down, middle_down, secondary_pressed, shift, space, delta) =
            ui.input(|i| {
                (
                    i.pointer.interact_pos(),
                    i.pointer.primary_pressed(),
                    i.pointer.primary_released(),
                    i.pointer.primary_down(),
                    i.pointer.middle_down(),
                    i.pointer.secondary_pressed(),
                    i.modifiers.shift,
                    i.key_down(Key::Space),
                    i.pointer.delta(),
                )
            });
        // Floating pills, popovers and menus swallow pointer input even where
        // their children are not interactive.
        let over_chrome = pointer_pos
            .map(|p| chrome_rects.iter().any(|r| r.contains(p)))
            .unwrap_or(false);
        let hovered = pointer_pos.map(|p| canvas.contains(p)).unwrap_or(false) && !over_chrome;

        // In the Color tool, holding the mouse on the canvas compares with the original.
        self.color_compare_canvas = self.tool == Tool::Color && down && hovered;

        // Fit-to-window request.
        {
            let doc = &mut self.docs[idx];
            if doc.fit_next {
                let iw = doc.base.width() as f32;
                let ih = doc.base.height() as f32;
                let cw = canvas.width().max(1.0);
                let ch = canvas.height().max(1.0);
                if iw > 0.0 && ih > 0.0 {
                    let z = ((cw / iw).min(ch / ih) * 0.96).clamp(0.02, 8.0);
                    doc.zoom = z;
                    doc.pan = vec2((cw - iw * z) / 2.0, (ch - ih * z) / 2.0);
                }
                doc.fit_next = false;
            }
        }

        // Middle-button pan works with any tool.
        if middle_down && self.drag.is_none() {
            self.docs[idx].pan += delta;
        }

        // Wheel zoom around the cursor.
        if hovered {
            if let Some(pos) = pointer_pos {
                let scroll = ui.input(|i| i.raw_scroll_delta.y);
                if scroll.abs() > 0.01 {
                    let doc = &mut self.docs[idx];
                    let old = doc.zoom;
                    let new = (old * (scroll * 0.0018).exp()).clamp(0.05, 32.0);
                    if (new - old).abs() > 1e-4 {
                        let img_pt = (pos - canvas.min - doc.pan) / old;
                        doc.pan = (pos - canvas.min) - img_pt * new;
                        doc.zoom = new;
                        doc.fit_next = false;
                    }
                }
            }
        }

        // Right click cancels crop / selection.
        if secondary_pressed && hovered {
            let doc = &mut self.docs[idx];
            if doc.crop_rect.is_some() {
                doc.crop_rect = None;
            } else if self.selected.is_some() {
                self.selected = None;
            }
            self.drag = None;
        }

        let img_rect = {
            let doc = &self.docs[idx];
            Rect::from_min_size(Pos2::ZERO, vec2(doc.base.width() as f32, doc.base.height() as f32))
        };
        let to_img = |p: Pos2, doc: &EditorDoc| -> Pos2 {
            ((p - canvas.min - doc.pan) / doc.zoom.max(0.0001)).to_pos2()
        };
        let clamp_img = |p: Pos2| -> Pos2 {
            pos2(p.x.clamp(img_rect.min.x, img_rect.max.x), p.y.clamp(img_rect.min.y, img_rect.max.y))
        };

        // Begin an interaction.
        if pressed && hovered && self.drag.is_none() {
            if let Some(pos) = pointer_pos {
                let start = to_img(pos, &self.docs[idx]);
                if space {
                    self.drag = Some(DragState {
                        mode: DragMode::Pan,
                        start_img: start,
                        last_img: start,
                        snapshot_pushed: false,
                        _orig_text: None,
                    });
                } else {
                    match self.tool {
                        Tool::Pan => {
                            self.drag = Some(DragState {
                                mode: DragMode::Pan,
                                start_img: start,
                                last_img: start,
                                snapshot_pushed: false,
                                _orig_text: None,
                            });
                        }
                        Tool::Select => {
                            let tol = 6.0 / self.docs[idx].zoom.max(0.01);
                            let hit = self.docs[idx]
                                .shapes
                                .iter()
                                .enumerate()
                                .rev()
                                .find(|(_, s)| s.hit_test(start, tol))
                                .map(|(i, _)| i);
                            if let Some(hit) = hit {
                                self.selected = Some(hit);
                                let is_text = matches!(self.docs[idx].shapes[hit].kind, ShapeKind::Text { .. });
                                if resp.double_clicked() && is_text {
                                    if let ShapeKind::Text { text, .. } = &self.docs[idx].shapes[hit].kind {
                                        let old = text.clone();
                                        self.docs[idx].push_undo();
                                        self.start_text_edit(idx, hit, old.clone(), Some(old));
                                    }
                                } else {
                                    self.drag = Some(DragState {
                                        mode: DragMode::SelectMove { shape_idx: hit },
                                        start_img: start,
                                        last_img: start,
                                        snapshot_pushed: false,
                                        _orig_text: None,
                                    });
                                }
                            } else {
                                self.selected = None;
                            }
                        }
                        Tool::Transform => {
                            self.docs[idx].crop_rect = None;
                            self.selected = None;
                            self.drag = Some(DragState {
                                mode: DragMode::Crop { start },
                                start_img: start,
                                last_img: start,
                                snapshot_pushed: false,
                                _orig_text: None,
                            });
                        }
                        Tool::Brush | Tool::Highlighter => {
                            let highlighter = self.tool == Tool::Highlighter;
                            let kind = if highlighter {
                                ShapeKind::Highlighter {
                                    points: vec![start],
                                    color: self.marker_color,
                                    width: self.width_for(Tool::Highlighter),
                                }
                            } else {
                                ShapeKind::Brush {
                                    points: vec![start],
                                    color: self.color,
                                    width: self.width_for(Tool::Brush),
                                }
                            };
                            let doc = &mut self.docs[idx];
                            doc.push_undo();
                            doc.shapes.push(Shape::new(kind));
                            let shape_idx = doc.shapes.len() - 1;
                            doc.dirty = true;
                            self.selected = None;
                            self.drag = Some(DragState {
                                mode: DragMode::Stroke { shape_idx },
                                start_img: start,
                                last_img: start,
                                snapshot_pushed: true,
                                _orig_text: None,
                            });
                        }
                        Tool::Eraser => {
                            self.drag = Some(DragState {
                                mode: DragMode::Erase,
                                start_img: start,
                                last_img: start,
                                snapshot_pushed: false,
                                _orig_text: None,
                            });
                            self.erase_at(idx, start);
                        }
                        Tool::Rectangle | Tool::Circle | Tool::Line | Tool::Arrow | Tool::Blur => {
                            let width = self.width_for(self.tool);
                            let kind = self.new_shape_kind(self.tool, start, start, width);
                            let doc = &mut self.docs[idx];
                            doc.push_undo();
                            doc.shapes.push(Shape::new(kind));
                            let shape_idx = doc.shapes.len() - 1;
                            doc.dirty = true;
                            self.selected = None;
                            self.drag = Some(DragState {
                                mode: DragMode::Shape { shape_idx },
                                start_img: start,
                                last_img: start,
                                snapshot_pushed: true,
                                _orig_text: None,
                            });
                        }
                        Tool::Text => {
                            let size = self.width_for(Tool::Text);
                            let doc = &mut self.docs[idx];
                            doc.push_undo();
                            doc.shapes.push(Shape::new(ShapeKind::Text {
                                pos: start,
                                text: String::new(),
                                color: self.color,
                                size,
                            }));
                            doc.dirty = true;
                            let shape_idx = doc.shapes.len() - 1;
                            self.selected = Some(shape_idx);
                            self.start_text_edit(idx, shape_idx, String::new(), None);
                        }
                        Tool::Ocr | Tool::Color => {}
                    }
                }
            }
        }

        // Continue the active interaction.
        if down && self.drag.is_some() {
            if let Some(pos) = pointer_pos {
                let cur = to_img(pos, &self.docs[idx]);
                let mode_name = match self.drag.as_ref().unwrap().mode {
                    DragMode::Pan => 0,
                    DragMode::Stroke { .. } => 1,
                    DragMode::Shape { .. } => 2,
                    DragMode::Erase => 3,
                    DragMode::SelectMove { .. } => 4,
                    DragMode::Crop { .. } => 5,
                };
                match mode_name {
                    0 => {
                        self.docs[idx].pan += delta;
                    }
                    1 => {
                        let zoom = self.docs[idx].zoom.max(0.05);
                        let drag = self.drag.as_mut().unwrap();
                        if let DragMode::Stroke { shape_idx } = drag.mode {
                            if cur.distance(drag.last_img) >= 0.75 / zoom {
                                drag.last_img = cur;
                                if let Some(shape) = self.docs[idx].shapes.get_mut(shape_idx) {
                                    match &mut shape.kind {
                                        ShapeKind::Brush { points, .. }
                                        | ShapeKind::Highlighter { points, .. } => points.push(cur),
                                        _ => {}
                                    }
                                }
                            }
                        }
                    }
                    2 => {
                        let tool = self.tool;
                        let drag = self.drag.as_mut().unwrap();
                        if let DragMode::Shape { shape_idx } = drag.mode {
                            let b = constrain(tool, drag.start_img, cur, shift);
                            drag.last_img = cur;
                            if let Some(shape) = self.docs[idx].shapes.get_mut(shape_idx) {
                                match &mut shape.kind {
                                    ShapeKind::Rectangle { b: bb, .. }
                                    | ShapeKind::Circle { b: bb, .. }
                                    | ShapeKind::Line { b: bb, .. }
                                    | ShapeKind::Arrow { b: bb, .. }
                                    | ShapeKind::Blur { b: bb, .. } => *bb = b,
                                    _ => {}
                                }
                            }
                        }
                    }
                    3 => {
                        self.erase_at(idx, cur);
                    }
                    4 => {
                        let zoom = self.docs[idx].zoom.max(0.05);
                        let drag = self.drag.as_mut().unwrap();
                        if let DragMode::SelectMove { shape_idx } = drag.mode {
                            let d = cur - drag.last_img;
                            if d.length() > 0.0 {
                                let doc = &mut self.docs[idx];
                                if !drag.snapshot_pushed && d.length() > 0.25 / zoom {
                                    doc.push_undo();
                                    drag.snapshot_pushed = true;
                                }
                                if drag.snapshot_pushed {
                                    if let Some(shape) = doc.shapes.get_mut(shape_idx) {
                                        shape.translate(d);
                                    }
                                    doc.dirty = true;
                                }
                                drag.last_img = cur;
                            }
                        }
                    }
                    5 => {
                        let drag = self.drag.as_mut().unwrap();
                        if let DragMode::Crop { start } = drag.mode {
                            let a = clamp_img(start);
                            let b = clamp_img(constrain(Tool::Rectangle, start, cur, shift));
                            let r = Rect::from_min_max(a.min(b), a.max(b));
                            self.docs[idx].crop_rect = Some(r);
                            drag.last_img = cur;
                        }
                    }
                    _ => {}
                }
            }
        }

        // Finish the interaction.
        if released {
            if let Some(st) = self.drag.take() {
                match st.mode {
                    DragMode::Shape { shape_idx } => {
                        let zoom = self.docs[idx].zoom.max(0.05);
                        let doc = &mut self.docs[idx];
                        let degenerate = match doc.shapes.get(shape_idx).map(|s| &s.kind) {
                            Some(ShapeKind::Line { a, b, .. })
                            | Some(ShapeKind::Arrow { a, b, .. })
                            | Some(ShapeKind::Rectangle { a, b, .. })
                            | Some(ShapeKind::Circle { a, b, .. })
                            | Some(ShapeKind::Blur { a, b, .. }) => a.distance(*b) < 2.0 / zoom,
                            _ => false,
                        };
                        if degenerate {
                            if shape_idx < doc.shapes.len() {
                                doc.shapes.remove(shape_idx);
                            }
                            doc.drop_last_undo();
                        }
                    }
                    DragMode::Crop { .. } => {
                        // Upstream crops straight away when the drag ends.
                        let valid = match self.docs[idx].crop_rect {
                            Some(r) => r.width() >= 2.0 && r.height() >= 2.0,
                            None => false,
                        };
                        if valid {
                            self.apply_transform(idx, TransformAction::Crop);
                        } else {
                            self.docs[idx].crop_rect = None;
                        }
                    }
                    _ => {}
                }
            }
        }

        if hovered {
            let icon = match self.tool {
                Tool::Pan => egui::CursorIcon::Grab,
                Tool::Select => egui::CursorIcon::Default,
                Tool::Text => egui::CursorIcon::Text,
                _ => egui::CursorIcon::Crosshair,
            };
            ui.ctx().set_cursor_icon(icon);
        }
    }
}

fn img_to_screen(doc: &EditorDoc, canvas: Rect, p: Pos2) -> Pos2 {
    canvas.min + doc.pan + p.to_vec2() * doc.zoom
}

fn draw_shape_preview(painter: &Painter, doc: &EditorDoc, canvas: Rect, shape: &Shape) {
    let z = doc.zoom;
    let map = |p: Pos2| img_to_screen(doc, canvas, p);
    match &shape.kind {
        ShapeKind::Brush { points, color, width } => {
            let w = (*width * z).max(1.0);
            let pts: Vec<Pos2> = points.iter().map(|p| map(*p)).collect();
            if pts.len() == 1 {
                painter.circle_filled(pts[0], w / 2.0, *color);
            } else if pts.len() > 1 {
                painter.add(egui::Shape::line(pts.clone(), Stroke::new(w, *color)));
                painter.circle_filled(pts[0], w / 2.0, *color);
                if let Some(last) = pts.last() {
                    painter.circle_filled(*last, w / 2.0, *color);
                }
            }
        }
        ShapeKind::Highlighter { points, color, width } => {
            let w = (*width * z).max(1.0);
            let c = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 110);
            let pts: Vec<Pos2> = points.iter().map(|p| map(*p)).collect();
            if pts.len() == 1 {
                painter.circle_filled(pts[0], w / 2.0, c);
            } else if pts.len() > 1 {
                painter.add(egui::Shape::line(pts.clone(), Stroke::new(w, c)));
                painter.circle_filled(pts[0], w / 2.0, c);
                if let Some(last) = pts.last() {
                    painter.circle_filled(*last, w / 2.0, c);
                }
            }
        }
        ShapeKind::Rectangle { a, b, stroke, width, fill } => {
            let r = Rect::from_two_pos(map(*a), map(*b));
            if let Some(f) = fill {
                painter.rect_filled(r, CornerRadius::ZERO, *f);
            }
            painter.rect_stroke(
                r,
                CornerRadius::ZERO,
                Stroke::new((*width * z).max(1.0), *stroke),
                StrokeKind::Middle,
            );
        }
        ShapeKind::Circle { a, b, stroke, width, fill } => {
            let ra = map(*a);
            let rb = map(*b);
            let r = Rect::from_two_pos(ra, rb);
            let center = r.center();
            let radius = vec2(r.width() / 2.0, r.height() / 2.0);
            if let Some(f) = fill {
                painter.add(egui::Shape::ellipse_filled(center, radius, *f));
            }
            painter.add(egui::Shape::ellipse_stroke(
                center,
                radius,
                Stroke::new((*width * z).max(1.0), *stroke),
            ));
        }
        ShapeKind::Line { a, b, color, width } => {
            painter.line_segment([map(*a), map(*b)], Stroke::new((*width * z).max(1.0), *color));
        }
        ShapeKind::Arrow { a, b, color, width } => {
            let w = (*width * z).max(1.0);
            let (h1, h2) = arrow_head_points(*a, *b, *width);
            let dir = (*b - *a).normalized();
            let head_len = (*width * 4.0).max(14.0).min((*b - *a).length());
            let base_pt = *b - dir * head_len;
            painter.line_segment([map(*a), map(base_pt)], Stroke::new(w, *color));
            painter.add(egui::Shape::convex_polygon(
                vec![map(*b), map(h1), map(h2)],
                *color,
                Stroke::NONE,
            ));
        }
        ShapeKind::Text { pos, text, color, size } => {
            if !text.is_empty() {
                let font_px = (*size * z).max(1.0);
                painter.text(
                    map(*pos),
                    Align2::LEFT_TOP,
                    text,
                    FontId::proportional(font_px),
                    *color,
                );
            }
        }
        ShapeKind::Blur { a, b, block, .. } => {
            for (tr, c) in mosaic_tiles(&doc.base, *a, *b, *block) {
                let sr = Rect::from_two_pos(map(tr.min), map(tr.max));
                painter.rect_filled(sr, CornerRadius::ZERO, c);
            }
        }
    }
}

impl WaytatorApp {
    pub(crate) fn draw_document(&self, ui: &Ui, idx: usize, canvas: Rect) {
        let Some(doc) = self.docs.get(idx) else { return };
        let painter = ui.painter().with_clip_rect(canvas);
        let iw = doc.base.width() as f32;
        let ih = doc.base.height() as f32;
        let z = doc.zoom;
        let image_rect = Rect::from_min_size(canvas.min + doc.pan, vec2(iw * z, ih * z));

        // Soft frame around the picture.
        painter.rect_filled(image_rect.expand(6.0), CornerRadius::same(2), Color32::from_black_alpha(70));

        let compare = ui.input(|i| i.key_down(Key::Backslash))
            || self.color_compare_hold
            || self.color_compare_canvas;
        let use_color_preview = self.tool == Tool::Color
            && self.color_doc == Some(idx)
            && !self.color_edit.is_default()
            && !compare;
        let tex = if use_color_preview {
            self.color_tex.as_ref().or(doc.texture.as_ref())
        } else {
            doc.texture.as_ref()
        };
        if let Some(tex) = tex {
            painter.image(
                tex.id(),
                image_rect,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        for shape in &doc.shapes {
            draw_shape_preview(&painter, doc, canvas, shape);
        }

        // Selection box and handles.
        if let Some(sel) = self.selected {
            if let Some(shape) = doc.shapes.get(sel) {
                let b = shape.bounds();
                let sr = Rect::from_two_pos(
                    img_to_screen(doc, canvas, b.min),
                    img_to_screen(doc, canvas, b.max),
                );
                let accent = Color32::from_rgb(90, 175, 255);
                painter.rect_stroke(sr, CornerRadius::ZERO, Stroke::new(1.5_f32, accent), StrokeKind::Middle);
                let h = 3.5;
                for c in [sr.left_top(), sr.right_top(), sr.left_bottom(), sr.right_bottom()] {
                    let hr = Rect::from_min_max(c - vec2(h, h), c + vec2(h, h));
                    painter.rect_filled(hr, CornerRadius::ZERO, Color32::WHITE);
                    painter.rect_stroke(hr, CornerRadius::ZERO, Stroke::new(1.0_f32, accent), StrokeKind::Inside);
                }
            }
        }

        // Crop selection for the Transform tool.
        if let Some(crop) = doc.crop_rect {
            let clamp_rect = crop.intersect(Rect::from_min_size(Pos2::ZERO, vec2(iw, ih)));
            if clamp_rect.width() > 0.0 && clamp_rect.height() > 0.0 {
                let sr = Rect::from_two_pos(
                    img_to_screen(doc, canvas, clamp_rect.min),
                    img_to_screen(doc, canvas, clamp_rect.max),
                );
                let dim = Color32::from_black_alpha(120);
                // Dim the image outside the crop within image_rect.
                painter.rect_filled(
                    Rect::from_min_max(image_rect.min, pos2(image_rect.max.x, sr.min.y)),
                    CornerRadius::ZERO,
                    dim,
                );
                painter.rect_filled(
                    Rect::from_min_max(pos2(image_rect.min.x, sr.max.y), image_rect.max),
                    CornerRadius::ZERO,
                    dim,
                );
                painter.rect_filled(
                    Rect::from_min_max(pos2(image_rect.min.x, sr.min.y), pos2(sr.min.x, sr.max.y)),
                    CornerRadius::ZERO,
                    dim,
                );
                painter.rect_filled(
                    Rect::from_min_max(pos2(sr.max.x, sr.min.y), pos2(image_rect.max.x, sr.max.y)),
                    CornerRadius::ZERO,
                    dim,
                );
                let accent = Color32::from_rgb(90, 175, 255);
                painter.rect_stroke(sr, CornerRadius::ZERO, Stroke::new(2.0_f32, accent), StrokeKind::Middle);
                let label = format!("{:.0} \u{00d7} {:.0}", clamp_rect.width(), clamp_rect.height());
                let label_pos = pos2(sr.min.x, (sr.min.y - 18.0).max(canvas.min.y + 2.0));
                painter.text(
                    label_pos,
                    Align2::LEFT_TOP,
                    label,
                    FontId::proportional(14.0),
                    Color32::WHITE,
                );
            }
        }

    }
}

