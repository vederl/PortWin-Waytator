//! The Color tool panel: Adjust (Auto + six dials), Looks (thumbnail strip),
//! Effects, plus the sliding value ruler above them. A faithful port of
//! upstream `waytator-color-widgets.c` and `waytator-window-color.c`.

use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Layout, Margin,
    Painter, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::app::WaytatorApp;
use crate::document::*;
use crate::icons::Icons;
use crate::ui::*;

/// Width of the panel content (matches upstream's natural Looks row width).
const PANEL_WIDTH: f32 = 462.0;
const RULER_HEIGHT: f32 = 58.0;
/// How far apart a step of the ruler's -100 to 100 is, in pixels.
const RULER_PX: f32 = 2.6;
/// Where a drag lets go of 0 again, in steps of -100 to 100.
const RULER_CATCH: f64 = 1.6;
const DIAL_SIZE: f32 = 48.0;
const LOOK_THUMB_W: f32 = 58.0;
const LOOK_THUMB_H: f32 = 40.0;
const LOOK_SPACING: f32 = 8.0;
const LOOKS_PAD: f32 = 4.0;
const LOOKS_VIEW_H: f32 = 70.0;

const TAB_LABELS: [&str; 3] = ["Adjust", "Looks", "Effects"];

// ---------------------------------------------------------------------------
// Small painting helpers
// ---------------------------------------------------------------------------

fn spaced_text_width(painter: &Painter, text: &str, font: &FontId, spacing: f32) -> f32 {
    let mut w = 0.0;
    let n = text.chars().count();
    for (i, ch) in text.chars().enumerate() {
        let mut buf = [0u8; 4];
        w += painter
            .layout_no_wrap(ch.encode_utf8(&mut buf).to_owned(), font.clone(), WHITE)
            .size()
            .x;
        if i + 1 < n {
            w += spacing;
        }
    }
    w
}

fn paint_spaced_text(
    painter: &Painter,
    start: Pos2,
    text: &str,
    font: &FontId,
    color: Color32,
    spacing: f32,
) {
    let mut x = start.x;
    for ch in text.chars() {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        let w = painter
            .layout_no_wrap(s.to_owned(), font.clone(), color)
            .size()
            .x;
        painter.text(pos2(x, start.y), Align2::LEFT_CENTER, s, font.clone(), color);
        x += w + spacing;
    }
}

fn dial_text(value: f64, unit: &str) -> String {
    if value > 0.0 {
        format!("+{:.0}{}", value, unit)
    } else if value < 0.0 {
        // A real minus sign, as wide as the plus.
        format!("−{:.0}{}", -value, unit)
    } else {
        format!("0{}", unit)
    }
}

fn color_tab_button(ui: &mut Ui, label: &str, selected: bool) -> egui::Response {
    let f = font_sb(13.0);
    let w = text_width_font(ui, label, &f) + 24.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    let hovered = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let selected_now = selected;
    let painter = ui.painter();
    if selected_now {
        painter.rect_filled(rect, CornerRadius::same(8), PICKED);
    } else if hovered || down {
        painter.rect_filled(rect, CornerRadius::same(8), WHITE_06);
    }
    let col = if selected_now { WHITE } else { TEXT_DIM };
    painter.text(rect.center(), Align2::CENTER_CENTER, label, f, col);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Flat 32x32 header button (Compare / Reset). `solid` draws the white Apply
/// button instead; `icon_tint` is the icon colour when enabled.
#[allow(clippy::too_many_arguments)]
fn header_button(
    ui: &mut Ui,
    icons: &mut Icons,
    icon: &'static str,
    enabled: bool,
    icon_tint: Color32,
    hint: Option<&str>,
    hint_col: Color32,
) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0), sense);
    let hovered = enabled && resp.hovered();
    let down = enabled && resp.is_pointer_button_down_on();
    {
        let painter = ui.painter();
        if down {
            painter.rect_filled(rect, CornerRadius::same(10), WHITE_14);
        } else if hovered {
            painter.rect_filled(rect, CornerRadius::same(10), HOVER);
        }
        icons.paint(ui.ctx(), painter, icon, rect.center(), 16.0, icon_tint);
        if let Some(h) = hint {
            paint_key_hint(painter, rect, h, hint_col);
        }
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn apply_button(ui: &mut Ui, icons: &mut Icons, enabled: bool) -> egui::Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0), sense);
    let hovered = enabled && resp.hovered();
    let down = enabled && resp.is_pointer_button_down_on();
    let (bg, tint) = if enabled {
        let bg = if hovered || down {
            Color32::from_rgba_premultiplied(224, 224, 224, 224)
        } else {
            WHITE
        };
        (bg, INK)
    } else {
        // white .12 background, white icon, both at half opacity
        (
            Color32::from_rgba_premultiplied(15, 15, 15, 15),
            Color32::from_rgba_premultiplied(128, 128, 128, 128),
        )
    };
    {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(10), bg);
        icons.paint(ui.ctx(), painter, "check", rect.center(), 16.0, tint);
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// One of the round dials. Returns its response so the caller can wire the
/// click / wheel / reset behaviour.
fn dial_widget(
    ui: &mut Ui,
    icons: &mut Icons,
    icon: &'static str,
    size: f32,
    fraction: f32,
    selected: bool,
    lit: bool,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let hovered = resp.hovered();
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tooltip);
    let center = rect.center();
    let ring_r = size / 2.0 - 3.0;
    let painter = ui.painter();
    let face = if selected {
        Some(WHITE)
    } else if lit {
        Some(AMBER)
    } else if hovered {
        Some(HOVER)
    } else {
        None
    };
    if let Some(face) = face {
        painter.circle_filled(center, size / 2.0 - 6.0, face);
    }
    painter.circle_stroke(center, ring_r, Stroke::new(2.0_f32, WHITE_14));
    let frac = fraction.clamp(-1.0, 1.0);
    if frac.abs() > 0.001 {
        let stroke = Stroke::new(2.5_f32, AMBER);
        if frac.abs() >= 0.999 {
            painter.circle_stroke(center, ring_r, stroke);
        } else {
            // From the top, clockwise for more.
            let steps = ((frac.abs() * 64.0).ceil() as usize).max(2);
            let mut pts: Vec<Pos2> = Vec::with_capacity(steps + 1);
            for k in 0..=steps {
                let t = frac * (k as f32 / steps as f32);
                let ang = -std::f32::consts::FRAC_PI_2 + t * std::f32::consts::TAU;
                pts.push(pos2(center.x + ring_r * ang.cos(), center.y + ring_r * ang.sin()));
            }
            painter.add(egui::Shape::line(pts.clone(), stroke));
            // Round caps.
            painter.circle_filled(pts[0], 1.25, AMBER);
            if let Some(last) = pts.last() {
                painter.circle_filled(*last, 1.25, AMBER);
            }
        }
    }
    let tint = if selected || lit {
        INK
    } else {
        Color32::from_rgba_premultiplied(204, 204, 204, 204)
    };
    icons.paint(ui.ctx(), painter, icon, center, 20.0, tint);
    resp
}

/// The value ruler: name + value at the top, ticks underneath, amber mark in
/// the middle. Returns a new integer value when the user changed it.
fn color_ruler_widget(
    ui: &mut Ui,
    min: i32,
    max: i32,
    reset_to: i32,
    value: i32,
    name: &str,
    value_text: &str,
) -> Option<i32> {
    let ctx = ui.ctx().clone();
    let (rect, resp) = ui.allocate_exact_size(vec2(PANEL_WIDTH, RULER_HEIGHT), Sense::click_and_drag());
    let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);

    let max = max.max(min + 1);
    let centred = min < 0 && max > 0;
    let reset_to = reset_to.clamp(min, max);
    let value = value.clamp(min, max);
    let scale = (max - min) as f64 / 200.0;
    let shown: f32 = if max <= min {
        0.0
    } else {
        (value - min) as f32 / (max - min) as f32 * 200.0 - 100.0
    };

    let drag_id = Id::new("waytator-color-ruler-drag");
    let focus_id = Id::new("waytator-color-ruler-focus");
    let mut new_value: Option<i32> = None;

    if resp.double_clicked() {
        new_value = Some(reset_to);
    } else if resp.drag_started() {
        // Start from where the press began, not where the drag threshold was crossed.
        let origin_x = ctx
            .input(|i| i.pointer.press_origin())
            .or_else(|| resp.interact_pointer_pos())
            .map(|p| p.x)
            .unwrap_or(0.0);
        ctx.data_mut(|d| d.insert_temp(drag_id, (value, origin_x)));
    } else if resp.dragged() {
        if let Some((start_val, start_x)) = ctx.data(|d| d.get_temp::<(i32, f32)>(drag_id)) {
            if let Some(p) = resp.interact_pointer_pos() {
                let offset_x = (p.x - start_x) as f64;
                // Dragging the ticks left brings higher values under the mark.
                let mut v = start_val as f64 - offset_x / RULER_PX as f64 * scale;
                // A small catch at 0, so going back to it needs no aim.
                if centred && v.abs() < RULER_CATCH * scale {
                    v = 0.0;
                }
                let nv = (v.round() as i64).clamp(min as i64, max as i64) as i32;
                if nv != value {
                    new_value = Some(nv);
                }
            }
        }
    }

    // Wheel: one step per notch, ten with Shift, up / right being more.
    if resp.hovered() && new_value.is_none() {
        let (dx, dy, shift) = ctx.input(|i| {
            (
                i.raw_scroll_delta.x,
                i.raw_scroll_delta.y,
                i.modifiers.shift,
            )
        });
        let step = if shift { 10 } else { 1 };
        let steps = if dy > 0.0 || (dy == 0.0 && dx < 0.0) {
            step
        } else if dy < 0.0 || dx > 0.0 {
            -step
        } else {
            0
        };
        if steps != 0 {
            let nv = (value + steps).clamp(min, max);
            if nv != value {
                new_value = Some(nv);
            }
        }
    }

    // The ruler keeps keyboard focus after a click until something else is pressed.
    if resp.clicked() || resp.double_clicked() || resp.drag_started() {
        ctx.data_mut(|d| d.insert_temp(focus_id, true));
    } else if ctx.input(|i| i.pointer.primary_pressed()) {
        if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
            if !rect.contains(p) {
                ctx.data_mut(|d| d.insert_temp(focus_id, false));
            }
        }
    }
    let focused = ctx.data(|d| d.get_temp::<bool>(focus_id).unwrap_or(false));
    if focused && new_value.is_none() {
        let (left, right, shift) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.modifiers.shift,
            )
        });
        let step = if shift { 10 } else { 1 };
        if left {
            let nv = (value - step).clamp(min, max);
            if nv != value {
                new_value = Some(nv);
            }
        } else if right {
            let nv = (value + step).clamp(min, max);
            if nv != value {
                new_value = Some(nv);
            }
        }
    }

    // ----- painting ---------------------------------------------------------
    let width = rect.width();
    let height = rect.height();
    let middle = width / 2.0;
    let base = height - 10.0;
    let painter = ui.painter().with_clip_rect(rect);

    // Name (uppercase, letter-spaced, dim) and value (bold white).
    let name_upper = name.to_uppercase();
    let name_font = font_sb(11.0);
    let value_font = font_sb(15.0);
    let spacing = 0.9_f32;
    let name_w = spaced_text_width(&painter, &name_upper, &name_font, spacing);
    let value_w = painter
        .layout_no_wrap(value_text.to_owned(), value_font.clone(), WHITE)
        .size()
        .x;
    let gap = 6.0;
    let total_w = name_w + gap + value_w;
    let start_x = ((width - total_w) * 0.5).round();
    let text_y = rect.top() + 13.5;
    let name_col = Color32::from_rgba_premultiplied(140, 140, 140, 140);
    if !name_upper.is_empty() {
        paint_spaced_text(
            &painter,
            pos2(start_x, text_y),
            &name_upper,
            &name_font,
            name_col,
            spacing,
        );
    }
    painter.text(
        pos2(start_x + name_w + gap, text_y),
        Align2::LEFT_CENTER,
        value_text,
        value_font,
        WHITE,
    );

    // Ticks from -100 to 100, fading out over the outer fifth either side.
    let mut step = -100;
    while step <= 100 {
        let x = middle + (step as f32 - shown) * RULER_PX;
        let fade = ((middle - (x - middle).abs()) / (0.22 * width)).clamp(0.0, 1.0);
        if fade > 0.0 {
            let zero = centred && step == 0;
            let major = step % 25 == 0;
            let tick_h = if zero {
                16.0
            } else if major {
                13.0
            } else {
                8.0
            };
            let tick_w = if zero { 2.0 } else { 1.0 };
            let a = (if zero {
                0.8
            } else if major {
                0.55
            } else {
                0.32
            }) * fade;
            let c = (255.0 * a).round().clamp(0.0, 255.0) as u8;
            let color = Color32::from_rgba_premultiplied(c, c, c, c);
            let xr = x.round();
            painter.rect_filled(
                Rect::from_min_size(pos2(xr - tick_w / 2.0, base - tick_h), vec2(tick_w, tick_h)),
                CornerRadius::ZERO,
                color,
            );
            if zero {
                let z = (255.0 * fade).round().clamp(0.0, 255.0) as u8;
                let zc = Color32::from_rgba_premultiplied(z, z, z, z);
                painter.rect_filled(
                    Rect::from_min_size(pos2(xr - 2.0, base - tick_h - 6.0), vec2(4.0, 4.0)),
                    CornerRadius::same(2),
                    zc,
                );
            }
        }
        step += 5;
    }

    // The amber mark: a dark outline and the amber bar.
    painter.rect_filled(
        Rect::from_min_size(pos2(middle - 2.5, height - 27.0), vec2(5.0, 26.0)),
        CornerRadius::same(3),
        Color32::from_rgba_premultiplied(0, 0, 0, 64),
    );
    painter.rect_filled(
        Rect::from_min_size(pos2(middle - 1.5, height - 26.0), vec2(3.0, 24.0)),
        CornerRadius::same(2),
        AMBER,
    );

    new_value
}

// ---------------------------------------------------------------------------
// Panel
// ---------------------------------------------------------------------------

impl WaytatorApp {
    fn color_edit_changed(&mut self, ctx: &egui::Context) {
        self.color_tex_key = None;
        self.look_thumbs_key = None;
        ctx.request_repaint();
    }

    fn set_color_ruler_value(&mut self, value: i32) {
        match self.color_tab {
            1 => {
                self.color_edit.strength = value.clamp(0, 100);
            }
            2 => {
                if self.color_effect == Effect::BlackWhite as i8 {
                    self.color_edit.threshold = value.clamp(THRESHOLD_MIN, THRESHOLD_MAX);
                } else if self.color_effect == Effect::Posterize as i8 {
                    self.color_edit.levels = value.clamp(LEVELS_MIN, LEVELS_MAX);
                }
            }
            _ => {
                let dial = self.color_dial.min(COLOR_DIALS.len() - 1);
                *self.color_edit.adjust.field_mut(dial) = value as f64;
            }
        }
    }

    /// Header: Adjust / Looks / Effects tabs, Compare (hold), Reset, Apply.
    fn color_header_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let tab = self.color_tab.min(2);
        let reset_enabled = !self.color_edit.is_default() || self.color_effect != -1;
        let apply_enabled = self.color_pending() || !self.color_edit.is_default();
        let mut clicked_tab: Option<u8> = None;
        let mut compare_down = false;
        let mut reset_clicked = false;
        let mut apply_clicked = false;

        ui.allocate_ui_with_layout(
            vec2(PANEL_WIDTH, 32.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                let tab_font = font_sb(13.0);
                let mut tabs_w = 4.0;
                for label in TAB_LABELS {
                    tabs_w += text_width_font(ui, label, &tab_font) + 24.0;
                }
                Frame::new()
                    .fill(WHITE_06)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                            for (i, label) in TAB_LABELS.iter().enumerate() {
                                if color_tab_button(ui, label, tab == i as u8).clicked() {
                                    clicked_tab = Some(i as u8);
                                }
                            }
                        });
                    });

                let right_w = 3.0 * 32.0 + 2.0 * 4.0;
                let spacer = (PANEL_WIDTH - tabs_w - right_w - 16.0).max(0.0);
                ui.add_space(spacer);

                let compare = header_button(
                    ui,
                    &mut self.icons,
                    "color_compare",
                    true,
                    WHITE,
                    Some("\\"),
                    TEXT_SOFT,
                );
                compare_down = compare.is_pointer_button_down_on();
                let _ = compare.on_hover_text("Hold to compare with the original");

                let reset_tint = if reset_enabled {
                    WHITE
                } else {
                    Color32::from_rgba_premultiplied(77, 77, 77, 77)
                };
                let reset = header_button(
                    ui,
                    &mut self.icons,
                    "color_reset",
                    reset_enabled,
                    reset_tint,
                    None,
                    TEXT_SOFT,
                );
                if reset.clicked() {
                    reset_clicked = true;
                }
                let _ = reset.on_hover_text("Reset (Esc)");

                let apply = apply_button(ui, &mut self.icons, apply_enabled);
                if apply.clicked() {
                    apply_clicked = true;
                }
                let _ = apply.on_hover_text("Apply (Enter)");
            },
        );

        self.color_compare_hold = compare_down;
        if let Some(t) = clicked_tab {
            if t != tab {
                self.color_tab = t;
                if t == 1 {
                    self.looks_reveal = true;
                }
                ctx.request_repaint();
            }
        }
        if reset_clicked {
            self.reset_color_edit();
            ctx.request_repaint();
        }
        if apply_clicked {
            self.apply_color();
            ctx.request_repaint();
        }
    }

    /// The ruler above the page, visible whenever there is something to set.
    fn color_ruler_section(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let tab = self.color_tab.min(2);
        let live;
        let (min, max, reset_to, value);
        let mut name = String::new();
        let mut value_text = String::new();

        match tab {
            1 => {
                let look = self.color_edit.look;
                if look == Look::Original {
                    live = false;
                    (min, max, reset_to, value) = (0, 100, 100, 100);
                } else {
                    live = true;
                    let s = self.color_edit.strength;
                    (min, max, reset_to, value) = (0, 100, 100, s);
                    name = look.label().to_string();
                    value_text = format!("{}%", s);
                }
            }
            2 => {
                let effect = self.color_effect;
                if effect == Effect::BlackWhite as i8 {
                    live = true;
                    let t = self.color_edit.threshold;
                    (min, max, reset_to, value) = (THRESHOLD_MIN, THRESHOLD_MAX, THRESHOLD_DEFAULT, t);
                    name = "Black & white · Threshold".to_string();
                    value_text = format!("{}%", t);
                } else if effect == Effect::Posterize as i8 {
                    live = true;
                    let l = self.color_edit.levels;
                    (min, max, reset_to, value) = (LEVELS_MIN, LEVELS_MAX, LEVELS_DEFAULT, l);
                    name = "Posterize · Levels".to_string();
                    value_text = format!("{}", l);
                } else {
                    live = false;
                    (min, max, reset_to, value) = (0, 1, 0, 0);
                }
            }
            _ => {
                live = true;
                let dial = self.color_dial.min(COLOR_DIALS.len() - 1);
                let (label, _icon, limit, unit) = COLOR_DIALS[dial];
                let v = self.color_edit.adjust.field(dial);
                (min, max, reset_to, value) = (-limit, limit, 0, v as i32);
                name = label.to_string();
                value_text = dial_text(v, unit);
            }
        }

        if !live {
            return;
        }
        if let Some(new_value) = color_ruler_widget(ui, min, max, reset_to, value, &name, &value_text) {
            self.set_color_ruler_value(new_value);
            self.color_edit_changed(&ctx);
        }
        // colorruler margin-bottom: 2px
        ui.add_space(2.0);
    }

    /// Adjust page: Auto, a separator, then the six dials.
    fn color_dials_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let sep_w = 13.0;
        let total = DIAL_SIZE + sep_w + 6.0 * DIAL_SIZE + 7.0 * 2.0;
        let auto_lit = self.color_edit.automatic;
        let current_dial = self.color_dial.min(COLOR_DIALS.len() - 1);
        let mut auto_clicked = false;
        let mut select_dial: Option<usize> = None;
        let mut reset_dial: Option<usize> = None;
        let mut wheel_dial: Option<(usize, f64)> = None;

        ui.allocate_ui_with_layout(
            vec2(PANEL_WIDTH, DIAL_SIZE),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.add_space(((PANEL_WIDTH - total) * 0.5 - 2.0).max(0.0));

                // Auto stands apart from the dials.
                let resp = dial_widget(
                    ui,
                    &mut self.icons,
                    "color_auto",
                    DIAL_SIZE,
                    0.0,
                    false,
                    auto_lit,
                    "Auto",
                );
                if resp.double_clicked() {
                    // Reset does nothing for Auto.
                } else if resp.clicked() {
                    auto_clicked = true;
                }

                // Vertical separator, margin 11px 6px.
                let (sep_rect, _) = ui.allocate_exact_size(vec2(sep_w, DIAL_SIZE), Sense::hover());
                ui.painter().rect_filled(
                    Rect::from_min_size(
                        pos2(sep_rect.center().x - 0.5, sep_rect.top() + 11.0),
                        vec2(1.0, DIAL_SIZE - 22.0),
                    ),
                    CornerRadius::ZERO,
                    WHITE_14,
                );

                for i in 0..COLOR_DIALS.len() {
                    let (label, icon, limit, unit) = COLOR_DIALS[i];
                    let value = self.color_edit.adjust.field(i);
                    let fraction = (value / limit as f64) as f32;
                    let tip = format!("{} · {}", label, dial_text(value, unit));
                    let resp = dial_widget(
                        ui,
                        &mut self.icons,
                        icon,
                        DIAL_SIZE,
                        fraction,
                        current_dial == i,
                        value != 0.0,
                        &tip,
                    );

                    if resp.hovered() {
                        let (dy, shift) = ctx.input(|inp| (inp.raw_scroll_delta.y, inp.modifiers.shift));
                        if dy.abs() > 0.01 {
                            let step = if shift { 10.0 } else { 1.0 };
                            let dir = if dy > 0.0 { 1.0 } else { -1.0 };
                            let nv = (value + dir * step).clamp(-limit as f64, limit as f64);
                            wheel_dial = Some((i, nv));
                        }
                    }

                    if resp.double_clicked() || resp.secondary_clicked() {
                        reset_dial = Some(i);
                    } else if resp.clicked() {
                        select_dial = Some(i);
                    }
                }
            },
        );

        if auto_clicked {
            self.color_edit.automatic = !self.color_edit.automatic;
            self.color_edit_changed(&ctx);
        }
        if let Some(i) = reset_dial {
            *self.color_edit.adjust.field_mut(i) = 0.0;
            self.color_edit_changed(&ctx);
        }
        if let Some((i, nv)) = wheel_dial {
            *self.color_edit.adjust.field_mut(i) = nv;
            self.color_dial = i;
            self.color_edit_changed(&ctx);
        }
        if let Some(i) = select_dial {
            if self.color_dial != i {
                self.color_dial = i;
                ctx.request_repaint();
            }
        }
    }

    /// Looks page: a horizontal strip of 58x40 previews with edge arrows.
    fn color_looks_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let (view_rect, _) = ui.allocate_exact_size(vec2(PANEL_WIDTH, LOOKS_VIEW_H), Sense::hover());
        let avail = PANEL_WIDTH - 2.0 * LOOKS_PAD;
        let content_total = Look::ALL.len() as f32 * LOOK_THUMB_W
            + (Look::ALL.len() as f32 - 1.0) * LOOK_SPACING;
        let max_scroll = (content_total - avail).max(0.0);
        let mut scroll = self.looks_scroll.clamp(0.0, max_scroll);
        let cur_look = self.color_edit.look;

        // The picked look scrolled clear of the arrow and the end it is near.
        if self.looks_reveal {
            let i = Look::ALL.iter().position(|l| *l == cur_look).unwrap_or(0) as f32;
            let x = i * (LOOK_THUMB_W + LOOK_SPACING);
            if x < scroll + 40.0 {
                scroll = x - 40.0;
            } else if x + LOOK_THUMB_W > scroll + avail - 40.0 {
                scroll = x + LOOK_THUMB_W - avail + 40.0;
            }
            scroll = scroll.clamp(0.0, max_scroll);
            self.looks_reveal = false;
        }

        // The wheel over the strip moves it along (only when there is overflow).
        let pointer_in_view = ctx
            .input(|i| i.pointer.hover_pos())
            .map(|p| view_rect.contains(p))
            .unwrap_or(false);
        let mut scrolled_this_frame = false;
        if max_scroll > 0.0 && pointer_in_view {
            let (dx, dy) = ctx.input(|i| (i.raw_scroll_delta.x, i.raw_scroll_delta.y));
            if dy.abs() > dx.abs() && dy.abs() > 0.01 {
                // Wheel down (negative egui delta) moves the strip forward.
                let dir = if dy < 0.0 { 1.0 } else { -1.0 };
                scroll = (scroll + dir * 48.0).clamp(0.0, max_scroll);
                scrolled_this_frame = true;
            }
        }
        let _ = scrolled_this_frame;

        let selected_idx = Look::ALL.iter().position(|l| *l == cur_look).unwrap_or(0);
        let content_x0 = view_rect.left() + LOOKS_PAD;
        let mut clicked_look: Option<usize> = None;

        for (i, look) in Look::ALL.iter().enumerate() {
            let item_x = content_x0 + i as f32 * (LOOK_THUMB_W + LOOK_SPACING) - scroll;
            let hit = Rect::from_min_max(
                pos2(item_x.max(view_rect.left()), view_rect.top() + 1.0),
                pos2(
                    (item_x + LOOK_THUMB_W).min(view_rect.right()),
                    view_rect.bottom() - 1.0,
                ),
            );
            if hit.width() <= 0.5 {
                continue;
            }
            let resp = ui.interact(hit, Id::new(("waytator-color-look", i)), Sense::click());
            let hovered = resp.hovered();
            let selected = i == selected_idx;
            {
                let painter = ui.painter().with_clip_rect(view_rect);
                let thumb = Rect::from_min_size(
                    pos2(item_x, view_rect.top() + LOOKS_PAD),
                    vec2(LOOK_THUMB_W, LOOK_THUMB_H),
                );
                if let Some(tex) = self.look_thumbs.get(i) {
                    painter.image(
                        tex.id(),
                        thumb,
                        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        WHITE,
                    );
                } else {
                    painter.rect_filled(thumb, CornerRadius::same(9), Color32::from_rgb(46, 47, 52));
                }
                // 2px outline with a 2px offset (drawn 1px outside a 3px margin).
                let oc = if selected {
                    WHITE
                } else if hovered {
                    Color32::from_rgba_premultiplied(64, 64, 64, 64)
                } else {
                    Color32::TRANSPARENT
                };
                if oc != Color32::TRANSPARENT {
                    let outline = Rect::from_center_size(thumb.center(), thumb.size() + vec2(6.0, 6.0));
                    painter.rect_stroke(
                        outline,
                        CornerRadius::same(12),
                        Stroke::new(2.0_f32, oc),
                        StrokeKind::Middle,
                    );
                }
                let col = if selected { WHITE } else { TEXT_DIM };
                painter.text(
                    pos2(thumb.center().x, thumb.bottom() + 6.0),
                    Align2::CENTER_TOP,
                    look.label(),
                    font_sb(11.0),
                    col,
                );
            }
            let resp = resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(look.label());
            if resp.clicked() {
                clicked_look = Some(i);
            }
        }

        // Round page arrows at the ends while there is more that way.
        let back_visible = scroll > 1.0;
        let forward_visible = scroll < max_scroll - 1.0;
        let mut page_dir = 0.0_f32;
        for (dir, visible) in [(-1.0_f32, back_visible), (1.0_f32, forward_visible)] {
            if !visible {
                continue;
            }
            let r = if dir < 0.0 {
                Rect::from_min_size(
                    pos2(view_rect.left() + 2.0, view_rect.top() + 13.0),
                    Vec2::splat(22.0),
                )
            } else {
                Rect::from_min_size(
                    pos2(view_rect.right() - 24.0, view_rect.top() + 13.0),
                    Vec2::splat(22.0),
                )
            };
            let resp = ui.interact(r, Id::new(("waytator-color-look-edge", dir < 0.0)), Sense::click());
            let hovered = resp.hovered();
            let down = resp.is_pointer_button_down_on();
            {
                let painter = ui.painter();
                let bg = if hovered || down {
                    Color32::from_rgba_premultiplied(91, 91, 95, 242)
                } else {
                    Color32::from_rgba_premultiplied(67, 67, 70, 242)
                };
                painter.circle_filled(r.center(), 11.0, bg);
                let icon = if dir < 0.0 { "pan_start" } else { "pan_end" };
                self.icons.paint(&ctx, painter, icon, r.center(), 12.0, WHITE);
            }
            let tip = if dir < 0.0 { "Scroll left" } else { "Scroll right" };
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
            if resp.clicked() {
                page_dir = dir;
            }
        }
        if page_dir != 0.0 {
            scroll = (scroll + page_dir * 0.75 * avail).clamp(0.0, max_scroll);
        }

        if let Some(i) = clicked_look {
            let look = Look::ALL[i];
            if look != self.color_edit.look {
                self.color_edit.strength = 100;
            }
            self.color_edit.look = look;
            self.looks_reveal = true;
            self.color_edit_changed(&ctx);
        }

        self.looks_scroll = scroll.clamp(0.0, max_scroll);
    }

    /// Effects page: four equal stacked-icon toggle buttons.
    fn color_effects_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let (row_rect, _) = ui.allocate_exact_size(vec2(PANEL_WIDTH, 56.0), Sense::hover());
        let gap = 4.0;
        let btn_w = (PANEL_WIDTH - gap * 3.0) / 4.0;
        let with_setting = self
            .color_edit
            .effects
            .iter()
            .enumerate()
            .filter(|(i, on)| **on && Effect::ALL[*i].has_setting())
            .count();
        let mut clicked: Option<usize> = None;

        for i in 0..Effect::ALL.len() {
            let effect = Effect::ALL[i];
            let rect = Rect::from_min_size(
                pos2(row_rect.left() + i as f32 * (btn_w + gap), row_rect.top()),
                vec2(btn_w, 56.0),
            );
            let resp = ui.interact(rect, Id::new(("waytator-color-effect", i)), Sense::click());
            let on = self.color_edit.effects[i];
            let hovered = resp.hovered();
            let down = resp.is_pointer_button_down_on();
            let ruled = on && with_setting > 1 && self.color_effect == i as i8;
            {
                let painter = ui.painter();
                let bg = if on {
                    WHITE
                } else if hovered || down {
                    WHITE_10
                } else {
                    WHITE_06
                };
                painter.rect_filled(rect, CornerRadius::same(12), bg);
                if ruled {
                    inset_outline(painter, rect, 12, 2.0, AMBER);
                }
                let fg = if on {
                    INK
                } else {
                    Color32::from_rgba_premultiplied(204, 204, 204, 204)
                };
                // Vertical content: 18px icon, 6px gap, 11px semibold label.
                let text_h = 15.0;
                let total_h = 18.0 + 6.0 + text_h;
                let top = rect.center().y - total_h * 0.5;
                self.icons.paint(
                    &ctx,
                    painter,
                    effect.icon(),
                    pos2(rect.center().x, top + 9.0),
                    18.0,
                    fg,
                );
                painter.text(
                    pos2(rect.center().x, top + 24.0),
                    Align2::CENTER_TOP,
                    effect.label(),
                    font_sb(11.0),
                    fg,
                );
            }
            let resp = resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(effect.label());
            if resp.clicked() {
                clicked = Some(i);
            }
        }

        if let Some(i) = clicked {
            let on = self.color_edit.effects[i];
            let has_setting = Effect::ALL[i].has_setting();
            let mut edit_changed = true;
            if on && has_setting && self.color_effect != i as i8 {
                // Already on: the click moves the ruler to it instead.
                self.color_effect = i as i8;
                edit_changed = false;
            } else {
                self.color_edit.effects[i] = !on;
                if !on && has_setting {
                    self.color_effect = i as i8;
                }
                if on && self.color_effect == i as i8 {
                    self.color_effect = -1;
                    for other in 0..Effect::ALL.len() {
                        if other != i
                            && self.color_edit.effects[other]
                            && Effect::ALL[other].has_setting()
                        {
                            self.color_effect = other as i8;
                        }
                    }
                }
            }
            if edit_changed {
                self.color_edit_changed(&ctx);
            } else {
                ctx.request_repaint();
            }
        }
    }

    /// The whole Color panel (`.color-panel`, 2px padding).
    pub(crate) fn color_panel_ui(&mut self, ui: &mut Ui) {
        if self.active_index().is_none() {
            return;
        }
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.set_width(PANEL_WIDTH);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            ui.add_space(2.0);
            self.color_header_ui(ui);
            ui.add_space(4.0);
            self.color_ruler_section(ui);
            match self.color_tab {
                1 => self.color_looks_ui(ui),
                2 => self.color_effects_ui(ui),
                _ => self.color_dials_ui(ui),
            }
            ui.add_space(2.0);
        });
    }
}
