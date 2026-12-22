//! The floating overlay: top bar pills, zoom pill, bottom dock, empty-state
//! home actions, popovers/menus, modal dialogs, the undecorated window chrome
//! handling and the inline text editor.

use std::time::Duration;

use egui::{
    pos2, vec2, Align, Align2, Area, Color32, Context, CornerRadius, CursorIcon, FontId, Frame, Id, Key,
    Layout, Margin, Order, PointerButton, Pos2, Rect, ResizeDirection, RichText, Sense, Stroke, StrokeKind,
    TextEdit, TextureHandle, TextureOptions, Ui, Vec2, ViewportCommand,
};

use crate::app::{CaptureKind, Dialog, Menu, PickerTarget, TextSession, TransformAction, WaytatorApp};
use crate::document::*;
use crate::icons::Icons;
use crate::ui::*;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ZoomFold {
    Full,
    Chip,
    Menu,
}

#[derive(Clone, Copy)]
struct ChromeFolds {
    margin: f32,
    tight: bool,
    title: bool,
    open_menu: bool,
    save: bool,
    zoom: ZoomFold,
}

impl ChromeFolds {
    fn for_width(width: f32) -> Self {
        let tight = width < 560.0;
        let zoom = if width >= 840.0 {
            ZoomFold::Full
        } else if width >= 620.0 {
            ZoomFold::Chip
        } else {
            ZoomFold::Menu
        };
        Self {
            margin: if tight { 8.0 } else { 16.0 },
            tight,
            title: width >= 760.0,
            open_menu: width < 640.0,
            save: width >= 520.0,
            zoom,
        }
    }
}

#[derive(Clone, Copy)]
enum HAlign {
    Left,
    Right,
    Center,
}

#[derive(Clone, Copy)]
enum BtnKind {
    Normal,
    Primary,
    Danger,
}

fn menu_placement(anchor: Rect, screen: Rect, above: bool, align: HAlign) -> (Pos2, Align2) {
    let x = match align {
        HAlign::Left => anchor.left().clamp(screen.left() + 8.0, screen.right() - 8.0),
        HAlign::Right => anchor.right().clamp(screen.left() + 8.0, screen.right() - 8.0),
        HAlign::Center => anchor.center().x.clamp(screen.left() + 8.0, screen.right() - 8.0),
    };
    let y = if above { anchor.top() - 6.0 } else { anchor.bottom() + 6.0 };
    let pivot = match (align, above) {
        (HAlign::Left, false) => Align2::LEFT_TOP,
        (HAlign::Left, true) => Align2::LEFT_BOTTOM,
        (HAlign::Right, false) => Align2::RIGHT_TOP,
        (HAlign::Right, true) => Align2::RIGHT_BOTTOM,
        (HAlign::Center, false) => Align2::CENTER_TOP,
        (HAlign::Center, true) => Align2::CENTER_BOTTOM,
    };
    (pos2(x, y), pivot)
}

fn auto_side(anchor: Rect, screen: Rect) -> HAlign {
    if anchor.center().x < screen.center().x {
        HAlign::Left
    } else {
        HAlign::Right
    }
}

/// Middle-ellipsize `text` so it fits in `max_w` pixels with `font` (keeping
/// both the start and the end of the name visible).
fn elide_middle(ui: &Ui, text: &str, font: &FontId, max_w: f32) -> String {
    if max_w <= 4.0 {
        return String::new();
    }
    if text_width_font(ui, text, font) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let ell_w = text_width_font(ui, "…", font);
    for removed in 1..=chars.len() {
        let keep = chars.len() - removed;
        if keep == 0 {
            break;
        }
        let left = (keep + 1) / 2;
        let right = keep / 2;
        let mut s = String::new();
        s.extend(chars.iter().take(left));
        s.push('…');
        s.extend(chars.iter().skip(chars.len() - right));
        if text_width_font(ui, &s, font) <= max_w.max(ell_w) {
            return s;
        }
    }
    "…".to_string()
}

fn record_timer_button(ui: &mut Ui, icons: &mut Icons, elapsed: Duration) -> egui::Response {
    let secs = elapsed.as_secs();
    let text = format!("{:02}:{:02}", secs / 60, secs % 60);
    let font = font_sb(12.6);
    let tw = text_width_font(ui, &text, &font);
    let w = 10.0 + 16.0 + 6.0 + tw + 10.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
    let hovered = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let bg = if down {
        Color32::from_rgba_premultiplied(51, 51, 51, 51)
    } else if hovered {
        WHITE_14
    } else {
        WHITE_14
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(10), bg);
    let ic = pos2(rect.left() + 10.0 + 8.0, rect.center().y);
    icons.paint(ui.ctx(), painter, "record_stop", ic, 16.0, WHITE);
    painter.text(
        pos2(ic.x + 8.0 + 6.0, rect.center().y),
        Align2::LEFT_CENTER,
        &text,
        font,
        WHITE,
    );
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Stop recording")
}

/// A full-width home action row: icon, label, shortcut hint.
fn home_action(
    ui: &mut Ui,
    icons: &mut Icons,
    icon: &'static str,
    label: &str,
    hint: Option<&str>,
    enabled: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(308.0, 40.0), if enabled { Sense::click() } else { Sense::hover() });
    let hovered = enabled && resp.hovered();
    let down = enabled && resp.is_pointer_button_down_on();
    let painter = ui.painter();
    let bg = if down {
        Color32::from_rgba_premultiplied(36, 36, 36, 30)
    } else if hovered {
        HOVER
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, CornerRadius::same(10), bg);
    }
    let icon_col = Color32::from_rgba_premultiplied(217, 217, 217, 217);
    let ic = pos2(rect.left() + 12.0 + 9.0, rect.center().y);
    icons.paint(ui.ctx(), painter, icon, ic, 18.0, icon_col);
    painter.text(
        pos2(rect.left() + 12.0 + 18.0 + 12.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font(14.0),
        WHITE,
    );
    if let Some(h) = hint {
        painter.text(
            pos2(rect.right() - 12.0, rect.center().y),
            Align2::RIGHT_CENTER,
            h,
            font(12.6),
            Color32::from_rgba_premultiplied(115, 115, 115, 115),
        );
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Shape cell in the Shapes popover: 40x40 icon with a key hint in the corner.
fn shape_choice(ui: &mut Ui, icons: &mut Icons, icon: &'static str, hint: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(40.0), Sense::click());
    let hovered = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let painter = ui.painter();
    let bg = if selected {
        if hovered || down {
            Color32::from_rgba_premultiplied(71, 71, 71, 71)
        } else {
            Color32::from_rgba_premultiplied(56, 56, 56, 56)
        }
    } else if down {
        WHITE_14
    } else if hovered {
        HOVER
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, CornerRadius::same(10), bg);
    }
    icons.paint(ui.ctx(), painter, icon, rect.center(), 20.0, WHITE);
    paint_key_hint(painter, rect, hint, TEXT_SOFT);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn action_button(ui: &mut Ui, text: &str, kind: BtnKind) -> egui::Response {
    let f = font_sb(13.5);
    let tw = text_width_font(ui, text, &f);
    let w = (tw + 32.0).max(88.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 34.0), Sense::click());
    let hovered = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let (bg, fg) = match kind {
        BtnKind::Primary => {
            let bg = if down {
                Color32::from_rgba_premultiplied(204, 204, 204, 255)
            } else if hovered {
                Color32::from_rgba_premultiplied(224, 224, 224, 255)
            } else {
                WHITE
            };
            (bg, INK)
        }
        BtnKind::Danger => {
            let bg = if down {
                Color32::from_rgb(170, 42, 42)
            } else if hovered {
                Color32::from_rgb(214, 62, 62)
            } else {
                Color32::from_rgb(190, 52, 52)
            };
            (bg, WHITE)
        }
        BtnKind::Normal => {
            let bg = if down {
                Color32::from_rgba_premultiplied(46, 46, 46, 46)
            } else if hovered {
                Color32::from_rgba_premultiplied(36, 36, 36, 36)
            } else {
                WHITE_10
            };
            (bg, WHITE)
        }
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(10), bg);
    painter.text(rect.center(), Align2::CENTER_CENTER, text, f, fg);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn app_icon_texture(ctx: &Context) -> Option<TextureHandle> {
    let id = Id::new("waytator-about-icon-tex");
    if let Some(t) = ctx.data(|d| d.get_temp::<TextureHandle>(id)) {
        return Some(t);
    }
    let bytes = include_bytes!("../assets/icon.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let tex = ctx.load_texture(
        "waytator-about-icon",
        crate::document::rgba_to_texture_image(&img),
        TextureOptions::LINEAR,
    );
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    Some(tex)
}

fn edge_direction(p: Pos2, screen: Rect, m: f32) -> Option<ResizeDirection> {
    let l = p.x <= screen.left() + m && p.x >= screen.left() - 1.0;
    let r = p.x >= screen.right() - m && p.x <= screen.right() + 1.0;
    let t = p.y <= screen.top() + m && p.y >= screen.top() - 1.0;
    let b = p.y >= screen.bottom() - m && p.y <= screen.bottom() + 1.0;
    match (l, r, t, b) {
        (true, _, true, _) => Some(ResizeDirection::NorthWest),
        (true, _, _, true) => Some(ResizeDirection::SouthWest),
        (_, true, true, _) => Some(ResizeDirection::NorthEast),
        (_, true, _, true) => Some(ResizeDirection::SouthEast),
        (true, _, _, _) => Some(ResizeDirection::West),
        (_, true, _, _) => Some(ResizeDirection::East),
        (_, _, true, _) => Some(ResizeDirection::North),
        (_, _, _, true) => Some(ResizeDirection::South),
        _ => None,
    }
}

/// Horizontal slider revealed by the size drawer: 220x22 track with an amber
/// fill and a round white knob. Returns the new rounded value when moved.
fn size_slider(ui: &mut Ui, value: f32, min: f32, max: f32, width: f32) -> Option<f32> {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 22.0), Sense::click_and_drag());
    let mut changed = None;
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let frac = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
            let v = (min + frac * (max - min)).round().clamp(min, max);
            changed = Some(v);
        }
    }
    let shown = changed.unwrap_or(value);
    let frac = ((shown - min) / (max - min)).clamp(0.0, 1.0);
    let painter = ui.painter();
    let cy = rect.center().y;
    let track = Rect::from_min_max(pos2(rect.left(), cy - 2.0), pos2(rect.right(), cy + 2.0));
    painter.rect_filled(track, CornerRadius::same(2), Color32::from_rgba_premultiplied(56, 56, 56, 56));
    let x = rect.left() + frac * rect.width();
    if x > rect.left() + 0.5 {
        let fill_rect = Rect::from_min_max(pos2(rect.left(), cy - 2.0), pos2(x, cy + 2.0));
        painter.rect_filled(fill_rect, CornerRadius::same(2), AMBER);
    }
    painter.circle_filled(pos2(x, cy), 7.0, Color32::from_rgba_premultiplied(0, 0, 0, 90));
    painter.circle_filled(pos2(x, cy), 5.5, WHITE);
    let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
    let _ = resp.on_hover_text(format!("{} px", shown.round() as i32));
    changed
}

impl WaytatorApp {
    fn toggle_menu(&mut self, menu: Menu, anchor: Rect) {
        if self.menu == menu && menu != Menu::None {
            self.menu = Menu::None;
            self.menu_rect = None;
            self.menu_just_opened = false;
        } else {
            self.menu = menu;
            self.menu_anchor = anchor;
            self.menu_rect = None;
            self.menu_just_opened = true;
        }
    }

    fn open_picker(&mut self, target: PickerTarget, color: Color32, opaque: bool, anchor: Rect) {
        self.picker_target = target;
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        let a = if a == 0 || opaque { 255 } else { a };
        self.picker_hsva = egui::ecolor::Hsva::from_srgba_unmultiplied([r, g, b, a]);
        self.picker_color = Color32::from_rgba_unmultiplied(r, g, b, a);
        self.menu = Menu::Picker;
        self.menu_anchor = anchor;
        self.menu_rect = None;
        self.menu_just_opened = true;
    }

    fn recolor_pinned(&mut self, old: Color32, new: Color32, idx: usize) {
        let same = |a: Color32, b: Color32| a.r() == b.r() && a.g() == b.g() && a.b() == b.b();
        if same(self.color, old) {
            self.color = new;
            self.palette_idx = idx as i32;
        }
        if same(self.marker_color, old) {
            self.marker_color = new;
            self.marker_idx = idx as i32;
        }
        if self.fill_color[3] > 0
            && self.fill_color[0] == old.r()
            && self.fill_color[1] == old.g()
            && self.fill_color[2] == old.b()
        {
            self.fill_color[0] = new.r();
            self.fill_color[1] = new.g();
            self.fill_color[2] = new.b();
        }
    }

    fn apply_picker_color(&mut self, target: PickerTarget, c: [u8; 4]) {
        match target {
            PickerTarget::Stroke => {
                let col = Color32::from_rgb(c[0], c[1], c[2]);
                self.set_stroke_color(col, -1);
                self.picker_color = col;
            }
            PickerTarget::Fill => {
                self.fill_color = [c[0], c[1], c[2], c[3]];
                self.picker_color = Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
            }
            PickerTarget::Pin(i) => {
                if i < self.palette.len() {
                    let old = self.palette[i];
                    let new = Color32::from_rgb(c[0], c[1], c[2]);
                    self.palette[i] = new;
                    self.recolor_pinned(old, new, i);
                    self.picker_color = new;
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Settings row widgets
    // -----------------------------------------------------------------------

    fn palette_box(&mut self, ui: &mut Ui, _ctx: &Context) {
        let old_spacing = ui.spacing().item_spacing.x;
        ui.spacing_mut().item_spacing.x = 2.0;

        let active_idx = self.current_palette_idx();
        let active_color = self.active_stroke_color();
        let len = self.palette_len.min(self.palette.len());
        let expanded = self.palette_expanded;
        let few = 4usize;

        // Big current-colour swatch.
        {
            let (rect, resp) = ui.allocate_exact_size(vec2(44.0, 32.0), Sense::click());
            let hovered = resp.hovered();
            let down = resp.is_pointer_button_down_on();
            let painter = ui.painter();
            let bg = if active_idx < 0 {
                if hovered || down {
                    PICKED_HOVER
                } else {
                    PICKED
                }
            } else if hovered || down {
                HOVER
            } else {
                Color32::TRANSPARENT
            };
            if bg != Color32::TRANSPARENT {
                painter.rect_filled(rect, CornerRadius::same(10), bg);
            }
            let chip = Rect::from_center_size(rect.center(), vec2(36.0, 22.0));
            paint_chip(painter, chip, 7, Color32::from_rgb(active_color.r(), active_color.g(), active_color.b()));
            let tip = if active_idx < 0 { "Another color, in use" } else { "Another color" };
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
            if resp.clicked() {
                let color = Color32::from_rgb(active_color.r(), active_color.g(), active_color.b());
                self.open_picker(PickerTarget::Stroke, color, true, rect);
            }
        }

        // Pinned swatches.
        let shown = if expanded { len } else { len.min(few) };
        for i in 0..shown {
            let c = self.palette[i];
            let selected = active_idx == i as i32;
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
            let hovered = resp.hovered();
            let down = resp.is_pointer_button_down_on();
            let painter = ui.painter();
            let bg = if selected {
                if hovered || down {
                    PICKED_HOVER
                } else {
                    PICKED
                }
            } else if hovered || down {
                HOVER
            } else {
                Color32::TRANSPARENT
            };
            if bg != Color32::TRANSPARENT {
                painter.rect_filled(rect, CornerRadius::same(10), bg);
            }
            let center = rect.center();
            painter.circle_filled(center, 10.0, c);
            if selected {
                ring(painter, center, 13.0, 2.0, WHITE);
            }
            let key = format!("{}", i + 1);
            paint_key_hint(painter, rect, &key, if selected { WHITE } else { TEXT_SOFT });
            let tip = format!("Pinned color {}", i + 1);
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
            if resp.clicked() {
                self.pick_pinned(i);
            } else if resp.secondary_clicked() {
                let opaque = Color32::from_rgb(c.r(), c.g(), c.b());
                self.open_picker(PickerTarget::Pin(i), opaque, true, rect);
            }
        }

        // Expand / collapse chevron when there are more pins than fit collapsed.
        if len > few {
            let (rect, resp) = ui.allocate_exact_size(vec2(22.0, 32.0), Sense::click());
            let hovered = resp.hovered();
            let down = resp.is_pointer_button_down_on();
            let painter = ui.painter();
            if hovered || down {
                painter.rect_filled(rect, CornerRadius::same(9), if down { WHITE_14 } else { HOVER });
            }
            let icon = if expanded { "pan_start" } else { "pan_end" };
            let tint = if hovered { WHITE } else { TEXT_DIM };
            self.icons.paint(ui.ctx(), painter, icon, rect.center(), 12.0, tint);
            let tip = if expanded { "Show fewer colors" } else { "Show all colors" };
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
            if resp.clicked() {
                self.palette_expanded = !expanded;
            }
        }

        // "Another colour" rainbow ring.
        {
            let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
            let hovered = resp.hovered();
            let down = resp.is_pointer_button_down_on();
            let painter = ui.painter();
            if hovered || down {
                painter.rect_filled(rect, CornerRadius::same(10), if down { WHITE_14 } else { HOVER });
            }
            let center = rect.center();
            let r = 8.0_f32;
            let segs = 72;
            for i in 0..segs {
                let a0 = i as f32 / segs as f32 * std::f32::consts::TAU;
                let a1 = (i + 1) as f32 / segs as f32 * std::f32::consts::TAU;
                let p0 = center + vec2(a0.cos(), a0.sin()) * r;
                let p1 = center + vec2(a1.cos(), a1.sin()) * r;
                let hue = i as f32 / segs as f32;
                let col = Color32::from(egui::ecolor::Hsva::new(hue, 1.0, 1.0, 1.0));
                painter.line_segment([p0, p1], Stroke::new(4.0_f32, col));
            }
            painter.circle_filled(center, 6.0, Color32::from_rgba_premultiplied(18, 19, 22, 240));
            if active_idx < 0 {
                painter.circle_filled(center, 3.5, Color32::from_rgb(active_color.r(), active_color.g(), active_color.b()));
            }
            let tip = if active_idx < 0 { "Another color, in use" } else { "Another color" };
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip);
            if resp.clicked() {
                let color = Color32::from_rgb(active_color.r(), active_color.g(), active_color.b());
                self.open_picker(PickerTarget::Stroke, color, true, rect);
            }
        }

        ui.spacing_mut().item_spacing.x = old_spacing;
    }

    fn fill_button(&mut self, ui: &mut Ui) {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::click());
        let hovered = resp.hovered();
        let down = resp.is_pointer_button_down_on();
        let [r, g, b, a] = self.fill_color;
        {
            let painter = ui.painter();
            btn_bg(rect, painter, 10, hovered, down, false);
            let chip = Rect::from_center_size(rect.center(), Vec2::splat(20.0));
            let clipped = painter.with_clip_rect(chip);
            paint_checker(&clipped, chip, 5.0);
            if a > 0 {
                painter.rect_filled(chip, CornerRadius::same(5), Color32::from_rgba_unmultiplied(r, g, b, a));
            } else {
                painter.line_segment(
                    [pos2(chip.left() + 3.0, chip.bottom() - 3.0), pos2(chip.right() - 3.0, chip.top() + 3.0)],
                    Stroke::new(2.0_f32, Color32::from_rgb(255, 84, 84)),
                );
            }
            painter.rect_stroke(
                chip,
                CornerRadius::same(5),
                Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(51, 51, 51, 51)),
                StrokeKind::Inside,
            );
        }
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Fill color");
        if resp.clicked() {
            let alpha = if a == 0 { 255 } else { a };
            let col = Color32::from_rgba_unmultiplied(r, g, b, alpha);
            self.open_picker(PickerTarget::Fill, col, false, rect);
        }
    }

    fn blur_dropdown(&mut self, ui: &mut Ui) {
        let label = match self.blur_style {
            BlurStyle::Blur => "Blur",
            BlurStyle::Pixelate => "Pixelate",
        };
        let f = font(13.5);
        let tw = text_width_font(ui, label, &f);
        let w = 10.0 + tw + 4.0 + 12.0 + 10.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
        let hovered = resp.hovered();
        let down = resp.is_pointer_button_down_on();
        {
            let painter = ui.painter();
            btn_bg(rect, painter, 10, hovered, down, false);
            painter.text(pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, label, f, WHITE);
            self.icons.paint(
                ui.ctx(),
                painter,
                "chevron_down",
                pos2(rect.left() + 10.0 + tw + 4.0 + 6.0, rect.center().y),
                12.0,
                WHITE,
            );
        }
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        if resp.clicked() {
            self.toggle_menu(Menu::Blur, rect);
        }
    }

    fn size_presets_ui(&mut self, ui: &mut Ui, tool: Tool) {
        let presets = tool.size_presets();
        let icons: [&'static str; 3] = ["stroke_thin", "stroke_medium", "stroke_thick"];
        let labels: [&'static str; 3] = ["Thin", "Medium", "Thick"];
        let cur = self.width_for(tool);
        let mut pick: Option<f32> = None;
        for i in 0..3 {
            let selected = (cur - presets[i]).abs() < 0.5;
            let tip = format!("{}, {} px", labels[i], presets[i].round() as i32);
            let r = icon_btn(
                ui,
                &mut self.icons,
                icons[i],
                Vec2::splat(32.0),
                16.0,
                selected,
                true,
                None,
                tip.as_str(),
            );
            if r.clicked() {
                pick = Some(presets[i]);
            }
        }
        if let Some(v) = pick {
            self.set_active_width(v);
        }
    }

    fn size_readout_ui(&mut self, ui: &mut Ui, ctx: &Context, tool: Tool) {
        let cur = self.width_for(tool);
        let box_w = 60.0;

        // Inline typing mode.
        if let Some(mut text) = self.size_typing.take() {
            let (rect, _) = ui.allocate_exact_size(vec2(box_w, 32.0), Sense::hover());
            ui.painter().rect_filled(rect, CornerRadius::same(10), PICKED);
            let edit_rect = Rect::from_min_size(pos2(rect.left() + 6.0, rect.top() + 4.0), vec2(28.0, 24.0));
            let edit_id = Id::new("waytator-size-typing");
            let edit = TextEdit::singleline(&mut text)
                .id(edit_id)
                .frame(false)
                .char_limit(3)
                .horizontal_align(Align::RIGHT)
                .font(font_sb(14.0))
                .text_color(WHITE)
                .margin(Margin::same(0))
                .desired_width(28.0);
            let eresp = ui.put(edit_rect, edit);
            // Keep only digits, at most three.
            let filtered: String = text.chars().filter(|c| c.is_ascii_digit()).take(3).collect();
            if filtered != text {
                text = filtered;
            }
            let painter = ui.painter();
            painter.text(
                pos2(rect.left() + 6.0 + 28.0 + 3.0, rect.center().y),
                Align2::LEFT_CENTER,
                "px",
                font(12.5),
                TEXT_SOFT,
            );
            let esc = ctx.input(|i| i.key_pressed(Key::Escape));
            let enter = ctx.input(|i| i.key_pressed(Key::Enter));
            if esc {
                let _ = eresp;
                // cancelled: leave size_typing cleared
            } else if enter || eresp.lost_focus() {
                if let Ok(v) = text.trim().parse::<f32>() {
                    self.set_width(tool, v);
                }
            } else {
                self.size_typing = Some(text);
            }
            return;
        }

        let (rect, resp) = ui.allocate_exact_size(vec2(box_w, 32.0), Sense::click_and_drag());
        let hovered = resp.hovered();
        let down = resp.is_pointer_button_down_on();
        {
            let painter = ui.painter();
            let bg = if self.size_drawer_open {
                if hovered || down {
                    PICKED_HOVER
                } else {
                    PICKED
                }
            } else if hovered || down {
                HOVER
            } else {
                Color32::TRANSPARENT
            };
            if bg != Color32::TRANSPARENT {
                painter.rect_filled(rect, CornerRadius::same(10), bg);
            }
            let val_text = format!("{:.0}", cur);
            painter.text(
                pos2(rect.left() + 6.0 + 28.0, rect.center().y),
                Align2::RIGHT_CENTER,
                &val_text,
                font_sb(14.0),
                WHITE,
            );
            painter.text(
                pos2(rect.left() + 6.0 + 28.0 + 3.0, rect.center().y),
                Align2::LEFT_CENTER,
                "px",
                font(12.5),
                TEXT_SOFT,
            );
        }

        let mut new_val: Option<f32> = None;
        if resp.drag_started() {
            if let Some(p) = resp.interact_pointer_pos() {
                self.size_scrub = Some((cur, p.x));
            }
        }
        if resp.dragged() {
            if let Some((start_val, start_x)) = self.size_scrub {
                if let Some(p) = resp.interact_pointer_pos() {
                    let dx = p.x - start_x;
                    if dx.abs() >= 4.0 {
                        new_val = Some((start_val + dx * 0.5).round());
                    }
                }
            }
        }
        if resp.drag_stopped() {
            self.size_scrub = None;
        }
        if let Some(v) = new_val {
            self.set_active_width(v);
        }
        let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
        let resp = resp.on_hover_text("Drag to change, click to type");
        if resp.clicked() {
            self.size_scrub = None;
            self.size_typing = Some(format!("{:.0}", self.width_for(tool)));
            ctx.memory_mut(|m| m.request_focus(Id::new("waytator-size-typing")));
        }
    }

    fn text_size_spin(&mut self, ui: &mut Ui, ctx: &Context, tool: Tool) {
        let cur = self.width_for(tool);
        let (rect, resp) = ui.allocate_exact_size(vec2(60.0, 32.0), Sense::click_and_drag());
        let hovered = resp.hovered();
        let down = resp.is_pointer_button_down_on();
        {
            let painter = ui.painter();
            let bg = if hovered || down { PICKED_HOVER } else { WHITE_10 };
            painter.rect_filled(rect, CornerRadius::same(10), bg);
            let val_text = format!("{:.0}", cur);
            painter.text(
                pos2(rect.left() + 6.0 + 28.0, rect.center().y),
                Align2::RIGHT_CENTER,
                &val_text,
                font_sb(14.0),
                WHITE,
            );
            painter.text(
                pos2(rect.left() + 6.0 + 28.0 + 3.0, rect.center().y),
                Align2::LEFT_CENTER,
                "px",
                font(12.5),
                TEXT_SOFT,
            );
        }
        let drag_id = Id::new("waytator-text-size-drag");
        let mut new_val: Option<f32> = None;
        if resp.drag_started() {
            if let Some(p) = resp.interact_pointer_pos() {
                ctx.data_mut(|d| d.insert_temp(drag_id, (cur, p.x)));
            }
        }
        if resp.dragged() {
            if let Some((start_val, start_x)) = ctx.data(|d| d.get_temp::<(f32, f32)>(drag_id)) {
                if let Some(p) = resp.interact_pointer_pos() {
                    let dx = (p.x - start_x).round();
                    new_val = Some((start_val + dx).clamp(8.0, 200.0));
                }
            }
        }
        if let Some(v) = new_val {
            self.set_width(tool, v);
        }
        let resp = resp.on_hover_cursor(CursorIcon::ResizeHorizontal);
        let _ = resp.on_hover_text("Drag to change text size");
    }

    // -----------------------------------------------------------------------
    // Top bar
    // -----------------------------------------------------------------------

    fn overlay_top_left(&mut self, ctx: &Context, has_doc: bool, folds: ChromeFolds) {
        let recording = self.recording;
        if !has_doc && !recording {
            return;
        }
        let can_undo = self.active_index().map(|i| self.docs[i].can_undo()).unwrap_or(false);
        let can_redo = self.active_index().map(|i| self.docs[i].can_redo()).unwrap_or(false);
        let rec_elapsed = self.record_started.map(|t| t.elapsed()).unwrap_or_default();
        let mut capture_clicked = false;
        let mut capture_rect = Rect::ZERO;
        let gap = if folds.tight { 6.0 } else { 10.0 };

        let area = Area::new(Id::new("overlay-top-left"))
            .order(Order::Foreground)
            .anchor(Align2::LEFT_TOP, vec2(folds.margin, folds.margin))
            .constrain(false)
            .movable(false)
            .interactable(true)
            .show(ctx, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    pill_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            if folds.open_menu {
                                let menu_btn = icon_btn(
                                    ui,
                                    &mut self.icons,
                                    "menu",
                                    Vec2::splat(32.0),
                                    16.0,
                                    false,
                                    true,
                                    None,
                                    "Open, screenshot or record",
                                );
                                capture_rect = menu_btn.rect;
                                if menu_btn.clicked() {
                                    capture_clicked = true;
                                }
                                if recording && record_timer_button(ui, &mut self.icons, rec_elapsed).clicked() {
                                    self.record_toggle();
                                }
                            } else {
                                if text_btn(ui, "Open", 14.0, 32.0, 0.0, false, true, WHITE, 14.0, "Open image (Ctrl+O)").clicked() {
                                    self.open_file_dialog(ctx);
                                }
                                vsep(ui, 22.0, 4.0);
                                if icon_btn(
                                    ui,
                                    &mut self.icons,
                                    "camera_photo",
                                    Vec2::splat(32.0),
                                    16.0,
                                    false,
                                    true,
                                    None,
                                    "Screenshot area (Ctrl+Shift+A)",
                                )
                                .clicked()
                                {
                                    self.do_capture(CaptureKind::Area, ctx);
                                }
                                let rec_resp = if recording {
                                    record_timer_button(ui, &mut self.icons, rec_elapsed)
                                } else {
                                    icon_btn(
                                        ui,
                                        &mut self.icons,
                                        "camera_video",
                                        Vec2::splat(32.0),
                                        16.0,
                                        false,
                                        true,
                                        None,
                                        "Record",
                                    )
                                };
                                if rec_resp.clicked() {
                                    self.record_toggle();
                                }
                                let chev = icon_btn(
                                    ui,
                                    &mut self.icons,
                                    "chevron_down",
                                    Vec2::splat(32.0),
                                    14.0,
                                    false,
                                    true,
                                    None,
                                    "Open, screenshot or record",
                                );
                                capture_rect = chev.rect;
                                if chev.clicked() {
                                    capture_clicked = true;
                                }
                            }
                        });
                    });
                    if has_doc {
                        pill_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if flat_icon(ui, &mut self.icons, "undo", false, can_undo, "Undo (Ctrl+Z)").clicked() {
                                    self.undo_active();
                                }
                                if flat_icon(ui, &mut self.icons, "redo", false, can_redo, "Redo (Ctrl+Y)").clicked() {
                                    self.redo_active();
                                }
                            });
                        });
                    }
                });
            });
        self.chrome_rects.push(area.response.rect);
        if capture_clicked {
            self.toggle_menu(Menu::Capture, capture_rect);
        }
    }

    fn overlay_top_center(&mut self, ctx: &Context, screen: Rect, folds: ChromeFolds) {
        if !folds.title {
            return;
        }
        let Some(idx) = self.active_index() else { return };
        let name = self.docs[idx].name.clone();
        let max_w = (screen.width() - 420.0).clamp(80.0, 360.0);
        let mut clicked = false;
        let mut btn_rect = Rect::ZERO;

        let area = Area::new(Id::new("overlay-top-center"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_TOP, vec2(0.0, folds.margin))
            .constrain(false)
            .movable(false)
            .interactable(true)
            .show(ctx, |ui| {
                pill_frame().show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let f = font_sb(14.5);
                        let shown = elide_middle(ui, &name, &f, max_w);
                        let tw = text_width_font(ui, &shown, &f);
                        let (rect, resp) = ui.allocate_exact_size(vec2(tw + 28.0, 32.0), Sense::click());
                        {
                            let painter = ui.painter();
                            btn_bg(rect, painter, 10, resp.hovered(), resp.is_pointer_button_down_on(), false);
                            painter.text(rect.center(), Align2::CENTER_CENTER, &shown, f, WHITE);
                        }
                        let resp = resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(name.as_str());
                        if resp.clicked() {
                            clicked = true;
                            btn_rect = rect;
                        }
                    });
                });
            });
        self.chrome_rects.push(area.response.rect);
        if clicked {
            self.toggle_menu(Menu::File, btn_rect);
        }
    }

    fn overlay_top_right(&mut self, ctx: &Context, _has_doc: bool, folds: ChromeFolds) {
        let active_doc = self.active_index();
        let copy_flash = self.copy_flash.map(|t| t.elapsed() < Duration::from_millis(1400)).unwrap_or(false);
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let max_icon = if maximized { "window_restore" } else { "window_max" };
        let max_tip = if maximized { "Restore" } else { "Maximize" };
        let mut save_clicked = false;
        let mut save_rect = Rect::ZERO;
        let mut more_clicked = false;
        let mut more_rect = Rect::ZERO;
        let gap = if folds.tight { 6.0 } else { 10.0 };

        let area = Area::new(Id::new("overlay-top-right"))
            .order(Order::Foreground)
            .anchor(Align2::RIGHT_TOP, vec2(-folds.margin, folds.margin))
            .constrain(false)
            .movable(false)
            .interactable(true)
            .show(ctx, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    if let Some(idx) = active_doc {
                        pill_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if folds.save {
                                    let save = flat_icon(ui, &mut self.icons, "save", false, true, "Save");
                                    if save.clicked() {
                                        save_clicked = true;
                                        save_rect = save.rect;
                                    }
                                }
                                let copy_icon: &'static str = if copy_flash { "check" } else { "copy" };
                                if flat_icon(ui, &mut self.icons, copy_icon, false, true, "Copy and close").clicked() {
                                    self.copy_doc(idx, true, ctx);
                                }
                            });
                        });
                    }
                    chrome_pill_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let more = icon_btn(
                                ui,
                                &mut self.icons,
                                "more",
                                vec2(36.0, 36.0),
                                16.0,
                                false,
                                true,
                                None,
                                "Menu",
                            );
                            if more.clicked() {
                                more_clicked = true;
                                more_rect = more.rect;
                            }
                            if icon_btn(
                                ui,
                                &mut self.icons,
                                "window_min",
                                Vec2::splat(32.0),
                                16.0,
                                false,
                                true,
                                None,
                                "Minimize",
                            )
                            .clicked()
                            {
                                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                            }
                            if icon_btn(
                                ui,
                                &mut self.icons,
                                max_icon,
                                Vec2::splat(32.0),
                                16.0,
                                false,
                                true,
                                None,
                                max_tip,
                            )
                            .clicked()
                            {
                                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                            }
                            if icon_btn(
                                ui,
                                &mut self.icons,
                                "window_close",
                                Vec2::splat(32.0),
                                16.0,
                                false,
                                true,
                                None,
                                "Close",
                            )
                            .clicked()
                            {
                                self.request_quit(ctx);
                            }
                        });
                    });
                });
            });
        self.chrome_rects.push(area.response.rect);
        if save_clicked {
            self.toggle_menu(Menu::Save, save_rect);
        }
        if more_clicked {
            self.toggle_menu(Menu::App, more_rect);
        }
    }

    fn overlay_zoom(&mut self, ctx: &Context, folds: ChromeFolds) {
        if folds.zoom == ZoomFold::Menu {
            self.zoom_drawer_open = false;
            return;
        }
        let Some(idx) = self.active_index() else { return };
        let zoom = self.docs[idx].zoom;
        let fit = self.docs[idx].fit_next;
        let chip = folds.zoom == ZoomFold::Chip;
        let drawer_open = chip && self.zoom_drawer_open;
        if !chip {
            self.zoom_drawer_open = false;
        }

        let area = Area::new(Id::new("overlay-zoom"))
            .order(Order::Foreground)
            .anchor(Align2::RIGHT_BOTTOM, vec2(-folds.margin, -folds.margin))
            .constrain(false)
            .movable(false)
            .interactable(true)
            .show(ctx, |ui| {
                ui.with_layout(Layout::top_down(Align::Max), |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
                    if drawer_open {
                        pill_frame().show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if icon_btn(
                                    ui,
                                    &mut self.icons,
                                    "zoom_out",
                                    vec2(24.0, 24.0),
                                    13.0,
                                    false,
                                    true,
                                    None,
                                    "Zoom out",
                                )
                                .clicked()
                                {
                                    self.zoom_active(0.8, ctx);
                                }
                                if icon_btn(
                                    ui,
                                    &mut self.icons,
                                    "zoom_in",
                                    vec2(24.0, 24.0),
                                    13.0,
                                    false,
                                    true,
                                    None,
                                    "Zoom in",
                                )
                                .clicked()
                                {
                                    self.zoom_active(1.25, ctx);
                                }
                                if text_btn(ui, "Fit", 8.0, 24.0, 0.0, fit, true, WHITE, 12.5, "Fit to window").clicked() {
                                    self.fit_active(ctx);
                                }
                            });
                        });
                    }
                    pill_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            if !chip
                                && icon_btn(
                                    ui,
                                    &mut self.icons,
                                    "zoom_out",
                                    Vec2::splat(32.0),
                                    16.0,
                                    false,
                                    true,
                                    None,
                                    "Zoom out",
                                )
                                .clicked()
                            {
                                self.zoom_active(0.8, ctx);
                            }
                            let pct = format!("{:.0}%", zoom * 100.0);
                            if text_btn_sb(ui, &pct, 6.0, 32.0, 0.0, false, true, WHITE, 14.0, "Reset zoom to 100%").clicked() {
                                self.actual_size(ctx);
                            }
                            if !chip
                                && icon_btn(
                                    ui,
                                    &mut self.icons,
                                    "zoom_in",
                                    Vec2::splat(32.0),
                                    16.0,
                                    false,
                                    true,
                                    None,
                                    "Zoom in",
                                )
                                .clicked()
                            {
                                self.zoom_active(1.25, ctx);
                            }
                            if !chip
                                && text_btn(ui, "Fit", 12.0, 32.0, 0.0, fit, true, WHITE, 14.0, "Fit to window").clicked()
                            {
                                self.fit_active(ctx);
                            }
                            if chip {
                                let toggle_icon: &'static str = if drawer_open { "chevron_down" } else { "chevron_up" };
                                let tip = if drawer_open { "Hide zoom controls" } else { "Show zoom controls" };
                                if icon_btn(
                                    ui,
                                    &mut self.icons,
                                    toggle_icon,
                                    vec2(28.0, 32.0),
                                    12.0,
                                    drawer_open,
                                    true,
                                    None,
                                    tip,
                                )
                                .clicked()
                                {
                                    self.zoom_drawer_open = !drawer_open;
                                }
                            }
                        });
                    });
                });
            });
        self.chrome_rects.push(area.response.rect);
    }

    // -----------------------------------------------------------------------
    // Bottom dock and empty state
    // -----------------------------------------------------------------------

    fn overlay_dock(&mut self, ctx: &Context, screen: Rect, folds: ChromeFolds) {
        if self.active_index().is_none() {
            return;
        }
        let tool = self.tool;
        let toast_text = self
            .toast
            .as_ref()
            .and_then(|(msg, at)| if at.elapsed() < Duration::from_secs(4) { Some(msg.clone()) } else { None });
        let show_settings = !matches!(tool, Tool::Pan | Tool::Select | Tool::Ocr);
        let mut shape_clicked = false;
        let mut shape_rect = Rect::ZERO;

        let area = Area::new(Id::new("overlay-dock"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -folds.margin))
            .constrain(false)
            .movable(false)
            .interactable(true)
            .show(ctx, |ui| {
                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 8.0);

                    if let Some(msg) = &toast_text {
                        let frame = Frame::new()
                            .fill(Color32::from_rgba_premultiplied(0, 0, 0, 188))
                            .stroke(Stroke::new(1.0_f32, HAIRLINE))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::symmetric(14, 8));
                        frame.show(ui, |ui| {
                            ui.set_max_width((screen.width() - 96.0).max(200.0));
                            ui.add(
                                egui::Label::new(RichText::new(msg).font(font(13.0)).color(WHITE)).wrap(),
                            );
                        });
                    }

                    // Options row: settings group + OCR pill.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        if show_settings {
                            pill_frame().show(ui, |ui| {
                                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    if self.size_drawer_open && tool.has_size_control() && tool.has_size_presets() {
                                        let v = self.width_for(tool);
                                        if let Some(nv) = size_slider(ui, v, 1.0, 100.0, 220.0) {
                                            self.set_active_width(nv);
                                        }
                                    }
                                    if tool == Tool::Color {
                                        self.color_panel_ui(ui);
                                    } else {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            match tool {
                                                Tool::Transform => {
                                                    let f = font(13.5);
                                                    let tw = text_width_font(ui, "Drag to crop", &f);
                                                    let (rect, _) =
                                                        ui.allocate_exact_size(vec2(tw + 16.0, 32.0), Sense::hover());
                                                    ui.painter().text(
                                                        pos2(rect.left() + 10.0, rect.center().y),
                                                        Align2::LEFT_CENTER,
                                                        "Drag to crop",
                                                        f,
                                                        TEXT_SOFT,
                                                    );
                                                    if flat_icon(
                                                        ui,
                                                        &mut self.icons,
                                                        "rotate",
                                                        false,
                                                        true,
                                                        "Rotate counter clockwise (Shift+Ctrl+R)",
                                                    )
                                                    .clicked()
                                                    {
                                                        if let Some(i) = self.active_index() {
                                                            self.apply_transform(i, TransformAction::RotateCcw);
                                                        }
                                                    }
                                                    if flat_icon(
                                                        ui,
                                                        &mut self.icons,
                                                        "flip_h",
                                                        false,
                                                        true,
                                                        "Flip horizontal (Shift+Ctrl+H)",
                                                    )
                                                    .clicked()
                                                    {
                                                        if let Some(i) = self.active_index() {
                                                            self.apply_transform(i, TransformAction::FlipH);
                                                        }
                                                    }
                                                    if flat_icon(
                                                        ui,
                                                        &mut self.icons,
                                                        "flip_v",
                                                        false,
                                                        true,
                                                        "Flip vertical (Shift+Ctrl+V)",
                                                    )
                                                    .clicked()
                                                    {
                                                        if let Some(i) = self.active_index() {
                                                            self.apply_transform(i, TransformAction::FlipV);
                                                        }
                                                    }
                                                }
                                                _ => {
                                                    if tool.has_stroke_color() {
                                                        self.palette_box(ui, ctx);
                                                    }
                                                    if tool.has_fill_color() {
                                                        self.fill_button(ui);
                                                    }
                                                    if tool == Tool::Blur {
                                                        self.blur_dropdown(ui);
                                                    }
                                                    if tool.has_size_presets() {
                                                        self.size_presets_ui(ui, tool);
                                                        self.size_readout_ui(ui, ctx, tool);
                                                        let drawer_open = self.size_drawer_open;
                                                        let chev_icon = if drawer_open { "chevron_down" } else { "chevron_up" };
                                                        let chev_tip = if drawer_open { "Hide size slider" } else { "Show size slider" };
                                                        if icon_btn(
                                                            ui,
                                                            &mut self.icons,
                                                            chev_icon,
                                                            vec2(28.0, 32.0),
                                                            12.0,
                                                            drawer_open,
                                                            true,
                                                            None,
                                                            chev_tip,
                                                        )
                                                        .clicked()
                                                        {
                                                            self.size_drawer_open = !drawer_open;
                                                        }
                                                    }
                                                    if tool == Tool::Text {
                                                        self.text_size_spin(ui, ctx, tool);
                                                    }
                                                }
                                            }
                                        });
                                    }
                                });
                            });
                        }
                        if tool == Tool::Ocr {
                            let frame = Frame::new()
                                .fill(Color32::from_rgba_premultiplied(0, 0, 0, 178))
                                .stroke(Stroke::new(1.0_f32, HAIRLINE))
                                .corner_radius(CornerRadius::same(14))
                                .inner_margin(Margin::same(4));
                            frame.show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    if text_btn(ui, "OCR", 14.0, 32.0, 0.0, false, true, WHITE, 14.0, "Show OCR text panel").clicked() {
                                        self.toast("OCR text recognition is not implemented in the Windows port yet");
                                    }
                                });
                            });
                        }
                    });

                    // Tool group: all 11 tools matching upstream window.ui.
                    pill_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = if folds.tight { 1.0 } else { 4.0 };
                            let btn_side = if folds.tight { 28.0 } else { 32.0 };
                            let tools: [(Tool, &'static str, Option<&'static str>, &'static str); 11] = [
                                (Tool::Pan, "pan", Some("P"), "Pan (P)"),
                                (Tool::Select, "select", Some("V"), "Select (V)"),
                                (Tool::Transform, "transform", Some("C"), "Transform (C)"),
                                (Tool::Brush, "brush", Some("B"), "Brush (B)"),
                                (Tool::Highlighter, "highlighter", Some("H"), "Highlighter (H)"),
                                (Tool::Eraser, "eraser", Some("E"), "Eraser (E)"),
                                (Tool::Rectangle, "shapes", None, "Shapes"),
                                (Tool::Ocr, "scanner", Some("G"), "Recognize text (G)"),
                                (Tool::Text, "text", Some("T"), "Text (T)"),
                                (Tool::Blur, "blur", Some("U"), "Blur (U)"),
                                (Tool::Color, "color", Some("K"), "Color (K)"),
                            ];
                            for (t, base_icon, hint, tip) in tools {
                                let is_shapes = t == Tool::Rectangle;
                                let (icon, selected) = if is_shapes {
                                    let ic: &'static str = match self.tool {
                                        Tool::Rectangle => "rectangle",
                                        Tool::Circle => "circle",
                                        Tool::Line => "line",
                                        Tool::Arrow => "arrow",
                                        _ => "shapes",
                                    };
                                    (ic, self.tool.is_shape())
                                } else {
                                    (base_icon, self.tool == t)
                                };
                                let hint = if is_shapes { None } else { hint };
                                let r = icon_btn(
                                    ui,
                                    &mut self.icons,
                                    icon,
                                    Vec2::splat(btn_side),
                                    16.0,
                                    selected,
                                    true,
                                    hint,
                                    tip,
                                );
                                if r.clicked() {
                                    if is_shapes {
                                        shape_rect = r.rect;
                                        shape_clicked = true;
                                    } else {
                                        self.set_tool(t, ctx);
                                    }
                                }
                            }
                        });
                    });
                });
            });
        self.dock_rect = area.response.rect;
        self.chrome_rects.push(area.response.rect);
        if shape_clicked {
            self.toggle_menu(Menu::Shapes, shape_rect);
        }
    }

    fn overlay_home(&mut self, ctx: &Context) {
        let recording = self.recording;
        let rec_icon: &'static str = if recording { "record_stop" } else { "camera_video" };
        let frame = Frame::new()
            .fill(Color32::from_rgba_premultiplied(0, 0, 0, 178))
            .stroke(Stroke::new(1.0_f32, HAIRLINE))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(6))
            .shadow(egui::epaint::Shadow {
                offset: [0, 8],
                blur: 24,
                spread: 0,
                color: Color32::from_rgba_premultiplied(0, 0, 0, 46),
            });

        let area = Area::new(Id::new("overlay-home"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .constrain(false)
            .movable(false)
            .interactable(true)
            .show(ctx, |ui| {
                frame.show(ui, |ui| {
                    ui.with_layout(Layout::top_down(Align::Center), |ui| {
                        ui.set_width(308.0);
                        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                        if home_action(ui, &mut self.icons, "camera_photo", "Screenshot", Some("Ctrl+Shift+A"), true).clicked() {
                            self.do_capture(CaptureKind::Area, ctx);
                        }
                        if home_action(ui, &mut self.icons, rec_icon, "Record", None, true).clicked() {
                            self.record_toggle();
                        }
                        // separator
                        let (rect, _) = ui.allocate_exact_size(vec2(308.0, 9.0), Sense::hover());
                        let y = rect.center().y;
                        ui.painter().line_segment(
                            [pos2(rect.left() + 8.0, y), pos2(rect.right() - 8.0, y)],
                            Stroke::new(1.0_f32, Color32::from_rgba_premultiplied(26, 26, 26, 26)),
                        );
                        if home_action(ui, &mut self.icons, "folder_open", "Open", Some("Ctrl+O"), true).clicked() {
                            self.open_file_dialog(ctx);
                        }
                    });
                });
            });
        self.chrome_rects.push(area.response.rect);
    }

    // -----------------------------------------------------------------------
    // Menus and popovers
    // -----------------------------------------------------------------------

    fn overlay_menus(&mut self, ctx: &Context, screen: Rect, folds: ChromeFolds) {
        let menu = self.menu;
        if menu == Menu::None {
            return;
        }
        let anchor = self.menu_anchor;
        let (above, align, width) = match menu {
            Menu::Capture => (false, HAlign::Left, 248.0),
            Menu::App => (false, HAlign::Right, 244.0),
            Menu::File => (false, HAlign::Center, 260.0),
            Menu::Save => (false, HAlign::Right, 212.0),
            Menu::Shapes => (true, HAlign::Center, 92.0),
            Menu::Blur => (true, auto_side(anchor, screen), 190.0),
            Menu::Picker => (true, auto_side(anchor, screen), 260.0),
            Menu::None => return,
        };
        let (pos, pivot) = menu_placement(anchor, screen, above, align);
        let has_doc = self.active_index().is_some();
        let file_names: Vec<String> = if menu == Menu::File {
            self.docs.iter().map(|d| d.name.clone()).collect()
        } else {
            Vec::new()
        };
        let active = self.active;
        let current_tool = self.tool;
        let recording = self.recording;
        let blur_style = self.blur_style;
        let picker_target = self.picker_target;

        let area = Area::new(Id::new("overlay-menu"))
            .order(Order::Foreground)
            .fixed_pos(pos)
            .pivot(pivot)
            .movable(false)
            .constrain(false)
            .interactable(true)
            .show(ctx, |ui| {
                popover_frame().show(ui, |ui| {
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                        match menu {
                            Menu::None => {}
                            Menu::Capture => {
                                if folds.open_menu {
                                    if menu_row(ui, None, width, "Open", Some("Ctrl+O"), true, false, false).clicked() {
                                        self.menu = Menu::None;
                                        self.menu_rect = None;
                                        self.open_file_dialog(ctx);
                                    }
                                    menu_separator(ui, width);
                                }
                                if menu_row(ui, None, width, "Screenshot", Some("Ctrl+Shift+A"), true, false, false).clicked() {
                                    self.menu = Menu::None;
                                    self.menu_rect = None;
                                    self.do_capture(CaptureKind::Area, ctx);
                                }
                                if menu_row(ui, None, width, "Screenshot screen", Some("Ctrl+Shift+S"), true, false, false).clicked() {
                                    self.menu = Menu::None;
                                    self.menu_rect = None;
                                    self.do_capture(CaptureKind::Screen, ctx);
                                }
                                if menu_row(ui, None, width, "Screenshot all screens", None, true, false, false).clicked() {
                                    self.menu = Menu::None;
                                    self.menu_rect = None;
                                    self.do_capture(CaptureKind::All, ctx);
                                }
                                menu_separator(ui, width);
                                let label = if recording { "Stop recording" } else { "Record" };
                                if menu_row(ui, None, width, label, None, true, false, false).clicked() {
                                    self.menu = Menu::None;
                                    self.menu_rect = None;
                                    self.record_toggle();
                                }
                            }
                            Menu::App => {
                                if has_doc {
                                    if menu_row(ui, None, width, "Save", Some("Ctrl+S"), true, false, false).clicked() {
                                        self.menu = Menu::None;
                                        self.menu_rect = None;
                                        self.save_active(false);
                                    }
                                    if menu_row(ui, None, width, "Save as…", None, true, false, false).clicked() {
                                        self.menu = Menu::None;
                                        self.menu_rect = None;
                                        self.save_active(true);
                                    }
                                    if menu_row(ui, None, width, "Copy without closing", Some("Ctrl+Shift+C"), true, false, false).clicked() {
                                        self.menu = Menu::None;
                                        self.menu_rect = None;
                                        if let Some(idx) = self.active_index() {
                                            self.copy_doc(idx, false, ctx);
                                        }
                                    }
                                    if menu_row(ui, None, width, "Open file", Some("Ctrl+O"), true, false, false).clicked() {
                                        self.menu = Menu::None;
                                        self.menu_rect = None;
                                        self.open_file_dialog(ctx);
                                    }
                                    if menu_row(ui, None, width, "Open containing folder", None, true, false, false).clicked() {
                                        self.menu = Menu::None;
                                        self.menu_rect = None;
                                        self.open_containing_folder();
                                    }
                                    if folds.zoom == ZoomFold::Menu {
                                        menu_separator(ui, width);
                                        if menu_row(ui, None, width, "Zoom in", Some("Ctrl++"), true, false, false).clicked() {
                                            self.menu = Menu::None;
                                            self.menu_rect = None;
                                            self.zoom_active(1.25, ctx);
                                        }
                                        if menu_row(ui, None, width, "Zoom out", Some("Ctrl+-"), true, false, false).clicked() {
                                            self.menu = Menu::None;
                                            self.menu_rect = None;
                                            self.zoom_active(0.8, ctx);
                                        }
                                        if menu_row(ui, None, width, "Reset zoom", Some("Ctrl+1"), true, false, false).clicked() {
                                            self.menu = Menu::None;
                                            self.menu_rect = None;
                                            self.actual_size(ctx);
                                        }
                                        if menu_row(ui, None, width, "Fit to window", Some("Ctrl+0"), true, false, false).clicked() {
                                            self.menu = Menu::None;
                                            self.menu_rect = None;
                                            self.fit_active(ctx);
                                        }
                                    }
                                    menu_separator(ui, width);
                                }
                                if menu_row(ui, None, width, "Preferences", Some("Ctrl+,"), true, false, false).clicked() {
                                    self.menu = Menu::None;
                                    self.menu_rect = None;
                                    self.dialog = Dialog::Preferences;
                                }
                                if menu_row(ui, None, width, "About Waytator", None, true, false, false).clicked() {
                                    self.menu = Menu::None;
                                    self.menu_rect = None;
                                    self.dialog = Dialog::About;
                                }
                                menu_separator(ui, width);
                                if menu_row(ui, None, width, "Quit", None, true, false, false).clicked() {
                                    self.menu = Menu::None;
                                    self.menu_rect = None;
                                    self.request_quit(ctx);
                                }
                            }
                            Menu::File => {
                                if menu_row(ui, None, width, "Open file", Some("Ctrl+O"), true, false, false).clicked() {
                                    self.menu = Menu::None;
                                    self.menu_rect = None;
                                    self.open_file_dialog(ctx);
                                }
                                if !file_names.is_empty() {
                                    menu_separator(ui, width);
                                }
                                for (i, name) in file_names.iter().enumerate() {
                                    let f = font(14.0);
                                    let shown = elide_middle(ui, name, &f, width - 48.0);
                                    let clicked = menu_row(ui, Some(&mut self.icons), width, &shown, None, true, i == active, false).clicked();
                                    if clicked {
                                        self.menu = Menu::None;
                                        self.menu_rect = None;
                                        self.switch_doc(i, ctx);
                                        break;
                                    }
                                }
                            }
                            Menu::Save => {
                                if menu_row(ui, None, width, "Save", Some("Ctrl+S"), true, false, false).clicked() {
                                    self.menu = Menu::None;
                                    self.menu_rect = None;
                                    self.save_active(false);
                                }
                                if menu_row(ui, None, width, "Save as…", None, true, false, false).clicked() {
                                    self.menu = Menu::None;
                                    self.menu_rect = None;
                                    self.save_active(true);
                                }
                            }
                            Menu::Shapes => {
                                ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                                let kinds: [(Tool, &'static str, &'static str); 4] = [
                                    (Tool::Rectangle, "rectangle", "R"),
                                    (Tool::Circle, "circle", "O"),
                                    (Tool::Line, "line", "L"),
                                    (Tool::Arrow, "arrow", "A"),
                                ];
                                for row in 0..2 {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        for col in 0..2 {
                                            let (t, icon, hint) = kinds[row * 2 + col];
                                            let selected = current_tool == t;
                                            let r = shape_choice(ui, &mut self.icons, icon, hint, selected);
                                            if r.clicked() {
                                                self.set_tool(t, ctx);
                                                self.menu = Menu::None;
                                                self.menu_rect = None;
                                            }
                                        }
                                    });
                                }
                            }
                            Menu::Blur => {
                                let styles: [(BlurStyle, &'static str); 2] = [(BlurStyle::Blur, "Blur"), (BlurStyle::Pixelate, "Pixelate")];
                                for (style, label) in styles {
                                    let checked = blur_style == style;
                                    let clicked = menu_row(
                                        ui,
                                        Some(&mut self.icons),
                                        width,
                                        label,
                                        None,
                                        true,
                                        checked,
                                        false,
                                    )
                                    .clicked();
                                    if clicked {
                                        self.blur_style = style;
                                        self.menu = Menu::None;
                                        self.menu_rect = None;
                                    }
                                }
                            }
                            Menu::Picker => {
                                let title = match picker_target {
                                    PickerTarget::Stroke => "Stroke color",
                                    PickerTarget::Fill => "Fill color",
                                    PickerTarget::Pin(_) => "Pinned color",
                                };
                                ui.add(egui::Label::new(RichText::new(title).font(font_sb(13.5)).color(WHITE)));
                                ui.add_space(4.0);
                                let alpha_mode = if matches!(picker_target, PickerTarget::Fill) {
                                    egui::color_picker::Alpha::BlendOrAdditive
                                } else {
                                    egui::color_picker::Alpha::Opaque
                                };
                                let changed = egui::color_picker::color_picker_hsva_2d(ui, &mut self.picker_hsva, alpha_mode);
                                if changed {
                                    let c = self.picker_hsva.to_srgba_unmultiplied();
                                    let target = self.picker_target;
                                    self.apply_picker_color(target, c);
                                }
                            }
                        }
                    });
                });
            });
        let rect = area.response.rect;
        if self.menu == menu {
            self.menu_rect = Some(rect);
        }
        self.chrome_rects.push(rect);
        ctx.move_to_top(egui::LayerId::new(Order::Foreground, Id::new("overlay-menu")));
    }

    // -----------------------------------------------------------------------
    // Dialogs
    // -----------------------------------------------------------------------

    fn overlay_dialogs(&mut self, ctx: &Context, screen: Rect) {
        let dialog = self.dialog;
        if dialog == Dialog::None {
            return;
        }
        let icon = if dialog == Dialog::About { app_icon_texture(ctx) } else { None };

        // Dim, click-absorbing scrim.
        let scrim_id = Id::new("overlay-dialog-scrim");
        Area::new(scrim_id)
            .order(Order::Foreground)
            .fixed_pos(screen.min)
            .constrain(false)
            .movable(false)
            .interactable(true)
            .show(ctx, |ui| {
                let (rect, _resp) = ui.allocate_exact_size(screen.size(), Sense::click_and_drag());
                ui.painter().rect_filled(rect, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(0, 0, 0, 120));
            });
        ctx.move_to_top(egui::LayerId::new(Order::Foreground, scrim_id));
        self.chrome_rects.push(screen);

        let id = Id::new("overlay-dialog");
        let area = Area::new(id)
            .order(Order::Foreground)
            .fixed_pos(screen.center())
            .pivot(Align2::CENTER_CENTER)
            .constrain(false)
            .movable(false)
            .interactable(true)
            .show(ctx, |ui| {
                dialog_frame().show(ui, |ui| match dialog {
                    Dialog::None => {}
                    Dialog::About => {
                        ui.with_layout(Layout::top_down(Align::Center), |ui| {
                            ui.set_width(340.0);
                            ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                            if let Some(tex) = &icon {
                                let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
                                ui.painter().image(
                                    tex.id(),
                                    r,
                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            }
                            ui.add_space(2.0);
                            ui.add(egui::Label::new(RichText::new("Waytator").font(font_sb(20.0)).color(WHITE)));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                                        .font(font(13.0))
                                        .color(TEXT_DIM),
                                ),
                            );
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Native Windows port in Rust").font(font(13.0)).color(WHITE),
                                ),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new("GPL-3.0-or-later").font(font(13.0)).color(TEXT_DIM),
                                ),
                            );
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Based on Waytator by adewale (GTK4 / Wayland)")
                                        .font(font(12.5))
                                        .color(TEXT_DIM),
                                ),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new("ported by https://github.com/vederl")
                                        .font(font(12.5))
                                        .color(Color32::from_rgb(125, 180, 255)),
                                ),
                            );
                            ui.add_space(10.0);
                            if action_button(ui, "Close", BtnKind::Primary).clicked() {
                                self.dialog = Dialog::None;
                            }
                        });
                    }
                    Dialog::Preferences => {
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.set_width(340.0);
                            ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                            dialog_heading(ui, "Preferences");
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Waytator's settings are built into the overlay.")
                                        .font(font(13.0))
                                        .color(TEXT_DIM),
                                )
                                .wrap(),
                            );
                            ui.add(
                                egui::Label::new(
                                    RichText::new("A full Preferences dialog is not implemented in the Windows port yet.")
                                        .font(font(13.0))
                                        .color(TEXT_DIM),
                                )
                                .wrap(),
                            );
                            ui.add_space(10.0);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if action_button(ui, "Close", BtnKind::Primary).clicked() {
                                    self.dialog = Dialog::None;
                                }
                            });
                        });
                    }
                    Dialog::Unsaved => {
                        let dirty_count = self.docs.iter().filter(|d| d.dirty).count();
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            ui.set_width(380.0);
                            ui.spacing_mut().item_spacing = vec2(0.0, 6.0);
                            dialog_heading(ui, "Unsaved changes");
                            let msg = if dirty_count == 1 {
                                "You have 1 document with unsaved changes.".to_string()
                            } else {
                                format!("You have {dirty_count} documents with unsaved changes.")
                            };
                            ui.add(egui::Label::new(RichText::new(msg).font(font(13.0)).color(TEXT_DIM)).wrap());
                            ui.add(
                                egui::Label::new(
                                    RichText::new("Save them before closing Waytator?").font(font(13.0)).color(TEXT_DIM),
                                )
                                .wrap(),
                            );
                            ui.add_space(12.0);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                if action_button(ui, "Save all", BtnKind::Primary).clicked() {
                                    let dirty: Vec<usize> = self
                                        .docs
                                        .iter()
                                        .enumerate()
                                        .filter(|(_, d)| d.dirty)
                                        .map(|(i, _)| i)
                                        .collect();
                                    let mut all_ok = true;
                                    for i in dirty {
                                        if !self.save_doc(i, false) {
                                            all_ok = false;
                                            break;
                                        }
                                    }
                                    if all_ok {
                                        self.dialog = Dialog::None;
                                        self.allow_close = true;
                                        ctx.send_viewport_cmd(ViewportCommand::Close);
                                    }
                                }
                                if action_button(ui, "Cancel", BtnKind::Normal).clicked() {
                                    self.dialog = Dialog::None;
                                }
                                if action_button(ui, "Discard", BtnKind::Danger).clicked() {
                                    for d in self.docs.iter_mut() {
                                        d.dirty = false;
                                    }
                                    self.dialog = Dialog::None;
                                    self.allow_close = true;
                                    ctx.send_viewport_cmd(ViewportCommand::Close);
                                }
                            });
                        });
                    }
                });
            });
        self.chrome_rects.push(area.response.rect);
        ctx.move_to_top(egui::LayerId::new(Order::Foreground, id));
    }

    // -----------------------------------------------------------------------
    // Undecorated window: drag on the top strip, resize on the edges
    // -----------------------------------------------------------------------

    fn overlay_window_chrome(&mut self, ctx: &Context, screen: Rect) {
        if self.dialog != Dialog::None {
            return;
        }
        let existing = self.chrome_rects.clone();
        let (pos, primary_pressed, dbl) = ctx.input(|i| {
            (
                i.pointer.interact_pos(),
                i.pointer.primary_pressed(),
                i.pointer.button_double_clicked(PointerButton::Primary),
            )
        });
        let m = 5.0_f32;
        if let Some(p) = pos {
            if let Some(dir) = edge_direction(p, screen, m) {
                let cursor = match dir {
                    ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
                    ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
                    ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
                    ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
                };
                ctx.set_cursor_icon(cursor);
                if primary_pressed && !existing.iter().any(|r| r.contains(p)) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
                }
            }
        }
        // Edge strips swallow canvas presses.
        self.chrome_rects
            .push(Rect::from_min_max(screen.min, pos2(screen.right(), screen.top() + m)));
        self.chrome_rects
            .push(Rect::from_min_max(pos2(screen.left(), screen.bottom() - m), screen.max));
        self.chrome_rects
            .push(Rect::from_min_max(screen.min, pos2(screen.left() + m, screen.bottom())));
        self.chrome_rects
            .push(Rect::from_min_max(pos2(screen.right() - m, screen.top()), screen.max));

        // Top strip drag.
        let top_strip = Rect::from_min_max(screen.min, pos2(screen.right(), screen.top() + 56.0));
        if let Some(p) = pos {
            if top_strip.contains(p) && !existing.iter().any(|r| r.contains(p)) && primary_pressed {
                if dbl {
                    let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                } else {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
            }
        }
        self.chrome_rects.push(top_strip);
    }

    // -----------------------------------------------------------------------
    // Entry point
    // -----------------------------------------------------------------------

    pub(crate) fn draw_overlay(&mut self, ctx: &Context) {
        let screen = ctx.screen_rect();
        let has_doc = self.active_index().is_some();
        let folds = ChromeFolds::for_width(screen.width());

        self.overlay_top_left(ctx, has_doc, folds);
        self.overlay_top_center(ctx, screen, folds);
        self.overlay_top_right(ctx, has_doc, folds);
        self.overlay_zoom(ctx, folds);
        self.overlay_dock(ctx, screen, folds);
        if !has_doc {
            self.overlay_home(ctx);
        }
        self.overlay_menus(ctx, screen, folds);
        self.overlay_dialogs(ctx, screen);

        // A press outside an open popover and its anchor closes it.
        if self.menu != Menu::None && !self.menu_just_opened && self.dialog == Dialog::None {
            let (pressed, pos) = ctx.input(|i| (i.pointer.primary_pressed(), i.pointer.interact_pos()));
            if pressed {
                if let Some(p) = pos {
                    let in_menu = self.menu_rect.map(|r| r.contains(p)).unwrap_or(false);
                    let in_anchor = self.menu_anchor.contains(p);
                    if !in_menu && !in_anchor {
                        self.menu = Menu::None;
                        self.menu_rect = None;
                    }
                }
            }
        }
        self.overlay_window_chrome(ctx, screen);
        self.menu_just_opened = false;
    }

    // -----------------------------------------------------------------------
    // Inline text editor over the canvas
    // -----------------------------------------------------------------------

    pub(crate) fn text_edit_ui(&mut self, ctx: &Context) {
        if self.text_edit.is_none() {
            return;
        }
        let Some(idx) = self.active_index() else {
            self.text_edit = None;
            return;
        };
        let screen = ctx.screen_rect();
        let canvas = self.canvas_rect.unwrap_or(screen);
        let (screen_pos, color, size) = {
            let Some(sess) = self.text_edit.as_ref() else { return };
            if sess.doc != idx {
                self.text_edit = None;
                return;
            }
            let Some(doc) = self.docs.get(idx) else {
                self.text_edit = None;
                return;
            };
            let Some(shape) = doc.shapes.get(sess.shape_idx) else {
                self.text_edit = None;
                return;
            };
            let ShapeKind::Text { pos, color, size, .. } = &shape.kind else {
                self.text_edit = None;
                return;
            };
            let p = canvas.min + doc.pan + pos.to_vec2() * doc.zoom;
            (p, *color, *size)
        };
        let Some(mut sess): Option<TextSession> = self.text_edit.take() else { return };
        let zoom = self.docs[idx].zoom;
        let font_px = (size * zoom).clamp(12.0, 72.0);

        let mut enter_plain = false;
        let mut escape = false;
        let mut lost_focus = false;
        let mut just_started = sess.just_started;
        let mut buf = std::mem::take(&mut sess.buf);

        let id = Id::new("overlay-text-edit");
        let area = Area::new(id)
            .order(Order::Foreground)
            .fixed_pos(screen_pos - vec2(6.0, 4.0))
            .constrain(false)
            .movable(false)
            .interactable(true)
            .show(ctx, |ui| {
                Frame::new()
                    .fill(Color32::from_rgba_premultiplied(14, 15, 18, 224))
                    .stroke(Stroke::new(1.0_f32, CHROME_BORDER))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(6, 4))
                    .show(ui, |ui| {
                        ui.with_layout(Layout::top_down(Align::Min), |ui| {
                            let resp = ui.add(
                                TextEdit::multiline(&mut buf)
                                    .frame(false)
                                    .font(FontId::proportional(font_px))
                                    .text_color(color)
                                    .desired_width(240.0)
                                    .desired_rows(1)
                                    .margin(Margin::same(0)),
                            );
                            if just_started {
                                resp.request_focus();
                                if let Some(mut state) = TextEdit::load_state(ui.ctx(), resp.id) {
                                    let cc = egui::text::CCursor::new(buf.chars().count());
                                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(cc)));
                                    state.store(ui.ctx(), resp.id);
                                }
                                just_started = false;
                            }
                            enter_plain = ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
                            escape = ui.input(|i| i.key_pressed(Key::Escape));
                            lost_focus = resp.lost_focus();
                        });
                    });
            });
        let rect = area.response.rect;
        self.chrome_rects.push(rect);
        ctx.move_to_top(egui::LayerId::new(Order::Foreground, id));

        let clicked_outside = ctx.input(|i| {
            i.pointer.primary_pressed()
                && i.pointer
                    .interact_pos()
                    .map(|p| !rect.contains(p))
                    .unwrap_or(false)
        });

        sess.buf = buf;
        sess.just_started = just_started;
        if escape {
            self.cancel_text_session(sess);
        } else if enter_plain || lost_focus || clicked_outside {
            let _ = self.commit_text_buffer(sess, true);
        } else {
            self.text_edit = Some(sess);
        }
    }
}
