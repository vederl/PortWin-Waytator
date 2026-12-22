//! Embedded white 64x64 PNG icons (pre-rasterised from upstream SVGs) and a
//! small cache that loads them into egui textures on first use.

use std::collections::HashMap;

use egui::{Color32, ColorImage, Context, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2};

fn bytes(name: &str) -> Option<&'static [u8]> {
    Some(match name {
        "alarm" => include_bytes!("../assets/icons/alarm.png"),
        "arrow" => include_bytes!("../assets/icons/arrow.png"),
        "blur" => include_bytes!("../assets/icons/blur.png"),
        "brush" => include_bytes!("../assets/icons/brush.png"),
        "camera_photo" => include_bytes!("../assets/icons/camera_photo.png"),
        "camera_video" => include_bytes!("../assets/icons/camera_video.png"),
        "check" => include_bytes!("../assets/icons/check.png"),
        "chevron_down" => include_bytes!("../assets/icons/chevron_down.png"),
        "chevron_up" => include_bytes!("../assets/icons/chevron_up.png"),
        "circle" => include_bytes!("../assets/icons/circle.png"),
        "color" => include_bytes!("../assets/icons/color.png"),
        "color_auto" => include_bytes!("../assets/icons/color_auto.png"),
        "color_brightness" => include_bytes!("../assets/icons/color_brightness.png"),
        "color_compare" => include_bytes!("../assets/icons/color_compare.png"),
        "color_hue" => include_bytes!("../assets/icons/color_hue.png"),
        "color_reset" => include_bytes!("../assets/icons/color_reset.png"),
        "color_saturation" => include_bytes!("../assets/icons/color_saturation.png"),
        "color_tint" => include_bytes!("../assets/icons/color_tint.png"),
        "color_warmth" => include_bytes!("../assets/icons/color_warmth.png"),
        "copy" => include_bytes!("../assets/icons/copy.png"),
        "copy_close" => include_bytes!("../assets/icons/copy_close.png"),
        "effect_black_white" => include_bytes!("../assets/icons/effect_black_white.png"),
        "effect_grayscale" => include_bytes!("../assets/icons/effect_grayscale.png"),
        "effect_invert" => include_bytes!("../assets/icons/effect_invert.png"),
        "effect_posterize" => include_bytes!("../assets/icons/effect_posterize.png"),
        "eraser" => include_bytes!("../assets/icons/eraser.png"),
        "flip_h" => include_bytes!("../assets/icons/flip_h.png"),
        "flip_v" => include_bytes!("../assets/icons/flip_v.png"),
        "folder_open" => include_bytes!("../assets/icons/folder_open.png"),
        "help_about" => include_bytes!("../assets/icons/help_about.png"),
        "highlighter" => include_bytes!("../assets/icons/highlighter.png"),
        "line" => include_bytes!("../assets/icons/line.png"),
        "magnifier" => include_bytes!("../assets/icons/magnifier.png"),
        "menu" => include_bytes!("../assets/icons/menu.png"),
        "more" => include_bytes!("../assets/icons/more.png"),
        "open" => include_bytes!("../assets/icons/open.png"),
        "pan" => include_bytes!("../assets/icons/pan.png"),
        "pan_end" => include_bytes!("../assets/icons/pan_end.png"),
        "pan_start" => include_bytes!("../assets/icons/pan_start.png"),
        "preferences" => include_bytes!("../assets/icons/preferences.png"),
        "record" => include_bytes!("../assets/icons/record.png"),
        "record_stop" => include_bytes!("../assets/icons/record_stop.png"),
        "rectangle" => include_bytes!("../assets/icons/rectangle.png"),
        "redo" => include_bytes!("../assets/icons/redo.png"),
        "refresh" => include_bytes!("../assets/icons/refresh.png"),
        "rotate" => include_bytes!("../assets/icons/rotate.png"),
        "rotate_cw" => include_bytes!("../assets/icons/rotate_cw.png"),
        "save" => include_bytes!("../assets/icons/save.png"),
        "scanner" => include_bytes!("../assets/icons/scanner.png"),
        "select" => include_bytes!("../assets/icons/select.png"),
        "shapes" => include_bytes!("../assets/icons/shapes.png"),
        "stroke_medium" => include_bytes!("../assets/icons/stroke_medium.png"),
        "stroke_thick" => include_bytes!("../assets/icons/stroke_thick.png"),
        "stroke_thin" => include_bytes!("../assets/icons/stroke_thin.png"),
        "text" => include_bytes!("../assets/icons/text.png"),
        "transform" => include_bytes!("../assets/icons/transform.png"),
        "undo" => include_bytes!("../assets/icons/undo.png"),
        "warning" => include_bytes!("../assets/icons/warning.png"),
        "window_close" => include_bytes!("../assets/icons/window_close.png"),
        "window_max" => include_bytes!("../assets/icons/window_max.png"),
        "window_min" => include_bytes!("../assets/icons/window_min.png"),
        "window_restore" => include_bytes!("../assets/icons/window_restore.png"),
        "zoom_in" => include_bytes!("../assets/icons/zoom_in.png"),
        "zoom_out" => include_bytes!("../assets/icons/zoom_out.png"),
        _ => return None,
    })
}

#[derive(Default)]
pub struct Icons {
    map: HashMap<&'static str, TextureHandle>,
}

impl Icons {
    pub fn new() -> Self {
        Self::default()
    }

    fn texture(&mut self, ctx: &Context, name: &'static str) -> Option<&TextureHandle> {
        if !self.map.contains_key(name) {
            let data = bytes(name)?;
            let img = image::load_from_memory(data).ok()?.to_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            let color = ColorImage::from_rgba_unmultiplied(size, img.as_raw());
            let tex = ctx.load_texture(format!("icon-{name}"), color, TextureOptions::LINEAR);
            self.map.insert(name, tex);
        }
        self.map.get(name)
    }

    /// Paint a tinted icon centred on `center`, scaled to a square of `size`.
    pub fn paint(&mut self, ctx: &Context, painter: &Painter, name: &'static str, center: Pos2, size: f32, tint: Color32) {
        if let Some(tex) = self.texture(ctx, name) {
            let rect = Rect::from_center_size(center, Vec2::splat(size));
            painter.image(
                tex.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                tint,
            );
        }
    }
}
