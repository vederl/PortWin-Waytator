//! Shared drawing primitives for the floating overlay: translucent pills,
//! flat 32 px icon buttons, label buttons, menus and tiny key hints.

use egui::{
    pos2, Align2, Color32, CornerRadius, CursorIcon, FontFamily, FontId, Frame, Margin, Pos2, Rect,
    Response, Sense, Shadow, Stroke, StrokeKind, Ui, Vec2,
};

use crate::icons::Icons;

pub const WHITE: Color32 = Color32::WHITE;
/// white at 70 %, premultiplied: used for inactive text and icons.
pub const TEXT_DIM: Color32 = Color32::from_rgba_premultiplied(178, 178, 178, 178);
/// white at 60 % (crop hint, key hints).
pub const TEXT_SOFT: Color32 = Color32::from_rgba_premultiplied(153, 153, 153, 153);
/// white at 35 %, premultiplied: disabled controls.
pub const TEXT_OFF: Color32 = Color32::from_rgba_premultiplied(89, 89, 89, 89);
/// the fill of anything picked or switched on in the floating controls (white .26).
pub const PICKED: Color32 = Color32::from_rgba_premultiplied(66, 66, 66, 66);
pub const PICKED_HOVER: Color32 = Color32::from_rgba_premultiplied(82, 82, 82, 82);
/// hover fills: white at 6 / 8 / 10 / 14 %.
pub const WHITE_06: Color32 = Color32::from_rgba_premultiplied(15, 15, 15, 15);
pub const HOVER: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 20);
pub const WHITE_10: Color32 = Color32::from_rgba_premultiplied(26, 26, 26, 26);
pub const WHITE_14: Color32 = Color32::from_rgba_premultiplied(36, 36, 36, 36);
/// dark ink used on white / amber faces.
pub const INK: Color32 = Color32::from_rgb(29, 29, 31);
/// the yellow marking what is set: dial arcs, Auto, the ruler mark.
pub const AMBER: Color32 = Color32::from_rgb(255, 210, 94);
pub const POPOVER_FILL: Color32 = Color32::from_rgba_premultiplied(38, 39, 43, 253);
pub const POPOVER_STROKE: Color32 = Color32::from_rgba_premultiplied(36, 36, 36, 36);
pub const CANVAS_BG: Color32 = Color32::from_rgb(23, 24, 27);
pub const HAIRLINE: Color32 = Color32::from_rgba_premultiplied(31, 31, 31, 31);
pub const CHROME_BORDER: Color32 = Color32::from_rgba_premultiplied(41, 41, 41, 41);

/// Proportional UI font (Segoe UI on Windows, with the egui default as fallback).
pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

/// Semibold proportional font for labels, readouts and tabs.
pub fn font_sb(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn pill_frame() -> Frame {
    Frame::new()
        .fill(Color32::from_rgba_premultiplied(0, 0, 0, 178))
        .stroke(Stroke::new(1.0_f32, HAIRLINE))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(4))
        .shadow(Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_rgba_premultiplied(0, 0, 0, 46),
        })
}

/// Like `pill_frame` but with the slightly stronger border of the app chrome.
pub fn chrome_pill_frame() -> Frame {
    pill_frame().stroke(Stroke::new(1.0_f32, CHROME_BORDER))
}

pub fn popover_frame() -> Frame {
    Frame::new()
        .fill(POPOVER_FILL)
        .stroke(Stroke::new(1.0_f32, POPOVER_STROKE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(6, 6))
        .shadow(Shadow {
            offset: [0, 6],
            blur: 20,
            spread: 0,
            color: Color32::from_rgba_premultiplied(0, 0, 0, 90),
        })
}

pub fn dialog_frame() -> Frame {
    Frame::new()
        .fill(Color32::from_rgba_premultiplied(30, 31, 35, 252))
        .stroke(Stroke::new(1.0_f32, CHROME_BORDER))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(20))
        .shadow(Shadow {
            offset: [0, 12],
            blur: 36,
            spread: 0,
            color: Color32::from_rgba_premultiplied(0, 0, 0, 130),
        })
}

pub fn text_width_font(ui: &Ui, text: &str, font: &FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_owned(), font.clone(), WHITE).size().x
}

pub fn text_width(ui: &Ui, text: &str, size: f32) -> f32 {
    text_width_font(ui, text, &font(size))
}

/// The key letter in the corner of a tool button.
pub fn paint_key_hint(painter: &egui::Painter, rect: Rect, text: &str, color: Color32) {
    painter.text(
        pos2(rect.right() - 4.0, rect.bottom() - 3.0),
        Align2::RIGHT_BOTTOM,
        text,
        font_sb(9.0),
        color,
    );
}

/// Flat rounded button background for hover / picked states.
pub fn btn_bg(rect: Rect, painter: &egui::Painter, radius: u8, hovered: bool, down: bool, selected: bool) {
    let bg = if selected {
        if hovered || down {
            PICKED_HOVER
        } else {
            PICKED
        }
    } else if down {
        Color32::from_rgba_premultiplied(36, 36, 36, 36)
    } else if hovered {
        HOVER
    } else {
        Color32::TRANSPARENT
    };
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, CornerRadius::same(radius), bg);
    }
}

/// Flat square icon button with the upstream hover / picked fills.
#[allow(clippy::too_many_arguments)]
pub fn icon_btn(
    ui: &mut Ui,
    icons: &mut Icons,
    icon: &'static str,
    size: Vec2,
    icon_size: f32,
    selected: bool,
    enabled: bool,
    hint: Option<&str>,
    tooltip: &str,
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    let hovered = enabled && resp.hovered();
    let down = enabled && resp.is_pointer_button_down_on();
    let bg = if selected {
        if hovered || down {
            PICKED_HOVER
        } else {
            PICKED
        }
    } else if down {
        WHITE_14
    } else if hovered {
        HOVER
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, CornerRadius::same(10), bg);
    }
    let tint = if enabled { WHITE } else { TEXT_OFF };
    icons.paint(ui.ctx(), painter, icon, rect.center(), icon_size, tint);
    if let Some(h) = hint {
        let hc = if enabled { TEXT_SOFT } else { TEXT_OFF };
        paint_key_hint(painter, rect, h, hc);
    }
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    if enabled && !tooltip.is_empty() {
        resp.on_hover_text(tooltip)
    } else {
        resp
    }
}

/// Flat 32x32 icon button.
pub fn flat_icon(
    ui: &mut Ui,
    icons: &mut Icons,
    icon: &'static str,
    selected: bool,
    enabled: bool,
    tooltip: &str,
) -> Response {
    icon_btn(ui, icons, icon, Vec2::splat(32.0), 16.0, selected, enabled, None, tooltip)
}

/// A pill-shaped label button ("Open", "Fit", tabs...). Width is the text
/// width plus `pad_x` on either side; height is `height`.
#[allow(clippy::too_many_arguments)]
pub fn text_btn(
    ui: &mut Ui,
    text: &str,
    pad_x: f32,
    height: f32,
    min_width: f32,
    selected: bool,
    enabled: bool,
    color: Color32,
    font_size: f32,
    tooltip: &str,
) -> Response {
    let w = (text_width(ui, text, font_size) + pad_x * 2.0).max(min_width);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), sense);
    let hovered = enabled && resp.hovered();
    let down = enabled && resp.is_pointer_button_down_on();
    let bg = if selected {
        if hovered || down {
            PICKED_HOVER
        } else {
            PICKED
        }
    } else if down {
        WHITE_14
    } else if hovered {
        HOVER
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, CornerRadius::same(10), bg);
    }
    let col = if enabled { color } else { TEXT_OFF };
    painter.text(rect.center(), Align2::CENTER_CENTER, text, font(font_size), col);
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    if enabled && !tooltip.is_empty() {
        resp.on_hover_text(tooltip)
    } else {
        resp
    }
}

/// A pill-shaped label button drawn in the semibold face.
#[allow(clippy::too_many_arguments)]
pub fn text_btn_sb(
    ui: &mut Ui,
    text: &str,
    pad_x: f32,
    height: f32,
    min_width: f32,
    selected: bool,
    enabled: bool,
    color: Color32,
    font_size: f32,
    tooltip: &str,
) -> Response {
    let w = (text_width_font(ui, text, &font_sb(font_size)) + pad_x * 2.0).max(min_width);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, height), sense);
    let hovered = enabled && resp.hovered();
    let down = enabled && resp.is_pointer_button_down_on();
    let bg = if selected {
        if hovered || down {
            PICKED_HOVER
        } else {
            PICKED
        }
    } else if down {
        WHITE_14
    } else if hovered {
        HOVER
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    if bg != Color32::TRANSPARENT {
        painter.rect_filled(rect, CornerRadius::same(10), bg);
    }
    let col = if enabled { color } else { TEXT_OFF };
    painter.text(rect.center(), Align2::CENTER_CENTER, text, font_sb(font_size), col);
    let resp = if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    };
    if enabled && !tooltip.is_empty() {
        resp.on_hover_text(tooltip)
    } else {
        resp
    }
}

/// Vertical hairline separator with horizontal margin, as in the Open pill.
pub fn vsep(ui: &mut Ui, height: f32, margin: f32) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(1.0 + 2.0 * margin, height), Sense::hover());
    let x = rect.center().x;
    ui.painter().line_segment(
        [pos2(x, rect.center().y - height / 2.0), pos2(x, rect.center().y + height / 2.0)],
        Stroke::new(1.0_f32, CHROME_BORDER),
    );
    resp
}

/// A menu row inside popovers. Returns the response so callers can react to clicks.
#[allow(clippy::too_many_arguments)]
pub fn menu_row(
    ui: &mut Ui,
    icons: Option<&mut Icons>,
    width: f32,
    label: &str,
    hint: Option<&str>,
    enabled: bool,
    checked: bool,
    danger: bool,
) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 34.0), sense);
    let hovered = enabled && resp.hovered();
    let painter = ui.painter();
    if hovered {
        painter.rect_filled(rect, CornerRadius::same(8), HOVER);
    }
    let col = if !enabled {
        TEXT_OFF
    } else if danger {
        Color32::from_rgb(255, 123, 123)
    } else {
        WHITE
    };
    let has_icon_column = icons.is_some();
    if let Some(icons) = icons {
        if checked {
            icons.paint(ui.ctx(), painter, "check", pos2(rect.left() + 16.0, rect.center().y), 13.0, WHITE);
        }
    }
    let text_x = rect.left() + if has_icon_column { 34.0 } else { 12.0 };
    painter.text(pos2(text_x, rect.center().y), Align2::LEFT_CENTER, label, font(14.0), col);
    if let Some(h) = hint {
        painter.text(
            pos2(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            h,
            font(12.0),
            if enabled { TEXT_SOFT } else { TEXT_OFF },
        );
    }
    if enabled {
        resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Horizontal hairline inside popovers.
pub fn menu_separator(ui: &mut Ui, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 9.0), Sense::hover());
    let y = rect.center().y;
    ui.painter().line_segment(
        [pos2(rect.left() + 6.0, y), pos2(rect.right() - 6.0, y)],
        Stroke::new(1.0_f32, HAIRLINE),
    );
}

/// Thin rounded bar used for the title strip of a menu section.
pub fn paint_checker(painter: &egui::Painter, rect: Rect, cell: f32) {
    let light = Color32::from_rgb(190, 190, 190);
    let dark = Color32::from_rgb(140, 140, 140);
    painter.rect_filled(rect, CornerRadius::ZERO, light);
    let mut y = rect.top();
    let mut row = 0;
    while y < rect.bottom() {
        let mut x = rect.left() + if row % 2 == 0 { 0.0 } else { cell };
        while x < rect.right() {
            let r = Rect::from_min_max(pos2(x, y), pos2((x + cell).min(rect.right()), (y + cell).min(rect.bottom())));
            painter.rect_filled(r, CornerRadius::ZERO, dark);
            x += cell * 2.0;
        }
        y += cell;
        row += 1;
    }
}

/// Paint a small rounded-rectangle or rounded-square colour chip, clipped by the
/// painter's current clip rect. `radius` in pixels.
pub fn paint_chip(painter: &egui::Painter, rect: Rect, radius: u8, color: Color32) {
    painter.rect_filled(rect, CornerRadius::same(radius), color);
}

/// Draw a circle outline (used for selection rings around swatches and look thumbs).
pub fn ring(painter: &egui::Painter, center: Pos2, radius: f32, width: f32, color: Color32) {
    painter.circle_stroke(center, radius, Stroke::new(width, color));
}

/// Simple centered title + body text for dialogs.
pub fn dialog_heading(ui: &mut Ui, title: &str) {
    ui.label(egui::RichText::new(title).font(font_sb(18.0)).color(WHITE));
}

/// A filled rounded rectangle outline drawn inside `rect`.
pub fn inset_outline(painter: &egui::Painter, rect: Rect, radius: u8, width: f32, color: Color32) {
    painter.rect_stroke(
        rect.shrink(width / 2.0),
        CornerRadius::same(radius),
        Stroke::new(width, color),
        StrokeKind::Inside,
    );
}
