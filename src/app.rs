//! The egui-based editor window: state, tools, colour pipeline, files, shortcuts.
//! The floating overlay drawing lives in `overlay.rs` and `colorpanel.rs`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{vec2, Color32, Context, FontFamily, Key, Pos2, Rect, TextureHandle, TextureOptions, Vec2};
use image::RgbaImage;

use crate::capture;
use crate::document::*;
use crate::icons::Icons;
use crate::platform;

static TEX_COUNTER: AtomicUsize = AtomicUsize::new(1);

/// The default nine pinned colours, from upstream `waytator_default_palette`.
pub(crate) const DEFAULT_PALETTE: [Color32; 9] = [
    Color32::from_rgb(245, 51, 71),
    Color32::from_rgb(51, 199, 89),
    Color32::from_rgb(51, 133, 245),
    Color32::from_rgb(255, 232, 51),
    Color32::from_rgb(255, 140, 26),
    Color32::from_rgb(158, 92, 230),
    Color32::from_rgb(0, 0, 0),
    Color32::from_rgb(255, 255, 255),
    Color32::from_rgb(255, 115, 179),
];

pub(crate) const DEFAULT_MARKER: Color32 = Color32::from_rgb(255, 232, 51);

pub(crate) type BaseKey = (usize, u32, u32);

pub(crate) fn base_key(img: &RgbaImage) -> BaseKey {
    (img.as_raw().as_ptr() as usize, img.width(), img.height())
}

pub struct InitialDoc {
    pub image: RgbaImage,
    pub name: String,
    pub path: Option<PathBuf>,
    pub dirty: bool,
}

struct Snapshot {
    base: Arc<RgbaImage>,
    shapes: Vec<Shape>,
}

pub(crate) struct EditorDoc {
    pub(crate) name: String,
    pub(crate) path: Option<PathBuf>,
    pub(crate) base: Arc<RgbaImage>,
    pub(crate) shapes: Vec<Shape>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    pub(crate) texture: Option<TextureHandle>,
    pub(crate) texture_dirty: bool,
    pub(crate) dirty: bool,
    pub(crate) zoom: f32,
    pub(crate) pan: Vec2,
    pub(crate) fit_next: bool,
    pub(crate) crop_rect: Option<Rect>,
}

impl EditorDoc {
    fn new(base: RgbaImage, name: String, path: Option<PathBuf>, dirty: bool) -> Self {
        Self {
            name,
            path,
            base: Arc::new(base),
            shapes: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            texture: None,
            texture_dirty: true,
            dirty,
            zoom: 1.0,
            pan: Vec2::ZERO,
            fit_next: true,
            crop_rect: None,
        }
    }

    pub(crate) fn push_undo(&mut self) {
        if self.undo.len() >= 64 {
            self.undo.remove(0);
        }
        self.undo.push(Snapshot {
            base: self.base.clone(),
            shapes: self.shapes.clone(),
        });
        self.redo.clear();
    }

    pub(crate) fn drop_last_undo(&mut self) {
        self.undo.pop();
    }

    pub(crate) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(crate) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    fn undo(&mut self) -> bool {
        if let Some(s) = self.undo.pop() {
            self.redo.push(Snapshot {
                base: self.base.clone(),
                shapes: self.shapes.clone(),
            });
            self.base = s.base;
            self.shapes = s.shapes;
            self.dirty = true;
            self.texture_dirty = true;
            true
        } else {
            false
        }
    }

    fn redo(&mut self) -> bool {
        if let Some(s) = self.redo.pop() {
            self.undo.push(Snapshot {
                base: self.base.clone(),
                shapes: self.shapes.clone(),
            });
            self.base = s.base;
            self.shapes = s.shapes;
            self.dirty = true;
            self.texture_dirty = true;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Menu {
    #[default]
    None,
    Capture,
    App,
    File,
    Save,
    Shapes,
    Blur,
    Picker,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum PickerTarget {
    #[default]
    Stroke,
    Fill,
    Pin(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum Dialog {
    #[default]
    None,
    About,
    Preferences,
    Unsaved,
}

pub(crate) enum DragMode {
    Pan,
    Stroke { shape_idx: usize },
    Shape { shape_idx: usize },
    Erase,
    SelectMove { shape_idx: usize },
    Crop { start: Pos2 },
}

pub(crate) struct DragState {
    pub(crate) mode: DragMode,
    pub(crate) start_img: Pos2,
    pub(crate) last_img: Pos2,
    pub(crate) snapshot_pushed: bool,
    pub(crate) _orig_text: Option<String>,
}

pub(crate) struct TextSession {
    pub(crate) doc: usize,
    pub(crate) shape_idx: usize,
    pub(crate) buf: String,
    pub(crate) original: Option<String>,
    pub(crate) just_started: bool,
}

pub(crate) enum TransformAction {
    RotateCcw,
    FlipH,
    FlipV,
    Crop,
}

pub(crate) enum CaptureKind {
    Area,
    Screen,
    All,
}

pub struct WaytatorApp {
    pub(crate) docs: Vec<EditorDoc>,
    pub(crate) active: usize,
    pub(crate) tool: Tool,
    /// Stroke colour shared by the drawing tools (not the highlighter).
    pub(crate) color: Color32,
    /// Index into the pinned palette, or -1 when "another colour" is in use.
    pub(crate) palette_idx: i32,
    pub(crate) marker_color: Color32,
    pub(crate) marker_idx: i32,
    pub(crate) palette: [Color32; 9],
    pub(crate) palette_len: usize,
    pub(crate) palette_expanded: bool,
    /// Fill colour as unmultiplied RGBA; alpha 0 means no fill.
    pub(crate) fill_color: [u8; 4],
    pub(crate) widths: [f32; 14],
    pub(crate) blur_style: BlurStyle,
    pub(crate) size_drawer_open: bool,
    pub(crate) size_typing: Option<String>,
    pub(crate) drag: Option<DragState>,
    pub(crate) selected: Option<usize>,
    pub(crate) text_edit: Option<TextSession>,
    // Color tool.
    pub(crate) color_edit: ColorEdit,
    pub(crate) color_auto: Option<ColorMatrix>,
    pub(crate) color_auto_base: Option<BaseKey>,
    pub(crate) color_doc: Option<usize>,
    pub(crate) color_tex: Option<TextureHandle>,
    pub(crate) color_tex_key: Option<(BaseKey, ColorEdit, Option<ColorMatrix>)>,
    pub(crate) color_tab: u8,
    pub(crate) color_dial: usize,
    pub(crate) color_effect: i8,
    pub(crate) looks_scroll: f32,
    pub(crate) looks_reveal: bool,
    pub(crate) color_compare_hold: bool,
    pub(crate) color_compare_canvas: bool,
    pub(crate) look_base_key: Option<BaseKey>,
    pub(crate) look_base: Option<RgbaImage>,
    pub(crate) look_thumbs: Vec<TextureHandle>,
    pub(crate) look_thumbs_key: Option<(BaseKey, ColorEdit, Option<ColorMatrix>)>,
    // Overlay state.
    pub(crate) icons: Icons,
    pub(crate) menu: Menu,
    pub(crate) menu_anchor: Rect,
    pub(crate) menu_rect: Option<Rect>,
    pub(crate) menu_just_opened: bool,
    pub(crate) size_scrub: Option<(f32, f32)>,
    pub(crate) zoom_drawer_open: bool,
    pub(crate) picker_target: PickerTarget,
    pub(crate) picker_color: Color32,
    pub(crate) picker_hsva: egui::ecolor::Hsva,
    pub(crate) dialog: Dialog,
    pub(crate) allow_close: bool,
    pub(crate) canvas_rect: Option<Rect>,
    pub(crate) chrome_rects: Vec<Rect>,
    pub(crate) dock_rect: Rect,
    pub(crate) toast: Option<(String, Instant)>,
    pub(crate) recording: bool,
    pub(crate) record_started: Option<Instant>,
    pub(crate) copy_flash: Option<Instant>,
    pub(crate) frames: u32,
}

fn install_fonts(ctx: &Context) {
    let mut fonts = egui::FontDefinitions::default();
    let reg = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf").ok();
    let sb = std::fs::read("C:\\Windows\\Fonts\\seguisb.ttf").ok();
    if let Some(data) = reg {
        fonts
            .font_data
            .insert("segoe".to_owned(), Arc::new(egui::FontData::from_owned(data)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe".to_owned());
    }
    let prop = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut sb_list = Vec::new();
    if let Some(data) = sb {
        fonts
            .font_data
            .insert("segoe-semibold".to_owned(), Arc::new(egui::FontData::from_owned(data)));
        sb_list.push("segoe-semibold".to_owned());
    }
    sb_list.extend(prop.iter().cloned());
    fonts.families.insert(FontFamily::Name("semibold".into()), sb_list);
    ctx.set_fonts(fonts);
}

impl WaytatorApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<InitialDoc>) -> Self {
        install_fonts(&cc.egui_ctx);
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = crate::ui::CANVAS_BG;
        visuals.window_fill = Color32::from_rgba_premultiplied(38, 39, 43, 253);
        visuals.window_stroke = egui::Stroke::new(1.0_f32, crate::ui::CHROME_BORDER);
        visuals.window_corner_radius = egui::CornerRadius::same(12);
        visuals.override_text_color = Some(crate::ui::WHITE);
        cc.egui_ctx.set_visuals(visuals);
        let mut style = (*cc.egui_ctx.style()).clone();
        style.spacing.item_spacing = vec2(8.0, 6.0);
        style.spacing.button_padding = vec2(10.0, 4.0);
        style.spacing.interact_size = vec2(32.0, 32.0);
        cc.egui_ctx.set_style(style);

        let mut app = Self {
            docs: Vec::new(),
            active: 0,
            tool: Tool::Brush,
            color: DEFAULT_PALETTE[0],
            palette_idx: 0,
            marker_color: DEFAULT_MARKER,
            marker_idx: -1,
            palette: DEFAULT_PALETTE,
            palette_len: 3,
            palette_expanded: false,
            fill_color: [245, 51, 71, 0],
            widths: std::array::from_fn(|i| Tool::ALL[i].default_width()),
            blur_style: BlurStyle::Blur,
            size_drawer_open: false,
            size_typing: None,
            drag: None,
            selected: None,
            text_edit: None,
            color_edit: ColorEdit::default(),
            color_auto: None,
            color_auto_base: None,
            color_doc: None,
            color_tex: None,
            color_tex_key: None,
            color_tab: 0,
            color_dial: 0,
            color_effect: -1,
            looks_scroll: 0.0,
            looks_reveal: false,
            color_compare_hold: false,
            color_compare_canvas: false,
            look_base_key: None,
            look_base: None,
            look_thumbs: Vec::new(),
            look_thumbs_key: None,
            icons: Icons::new(),
            menu: Menu::None,
            menu_anchor: Rect::ZERO,
            menu_rect: None,
            menu_just_opened: false,
            size_scrub: None,
            zoom_drawer_open: false,
            picker_target: PickerTarget::Stroke,
            picker_color: DEFAULT_PALETTE[0],
            picker_hsva: egui::ecolor::Hsva::new(0.0, 1.0, 1.0, 1.0),
            dialog: Dialog::None,
            allow_close: false,
            canvas_rect: None,
            chrome_rects: Vec::new(),
            dock_rect: Rect::from_min_size(Pos2::ZERO, vec2(400.0, 100.0)),
            toast: None,
            recording: false,
            record_started: None,
            copy_flash: None,
            frames: 0,
        };
        if let Some(init) = initial {
            let doc = EditorDoc::new(init.image, init.name, init.path, init.dirty);
            app.docs.push(doc);
        }
        app
    }

    pub(crate) fn toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub(crate) fn active_index(&self) -> Option<usize> {
        if self.docs.is_empty() {
            None
        } else {
            Some(self.active.min(self.docs.len() - 1))
        }
    }

    // -----------------------------------------------------------------------
    // Tools, sizes, colours
    // -----------------------------------------------------------------------

    pub(crate) fn width_for(&self, tool: Tool) -> f32 {
        self.widths[tool.index()]
    }

    pub(crate) fn set_width(&mut self, tool: Tool, v: f32) {
        let (lo, hi) = if tool == Tool::Text { (8.0, 200.0) } else { (1.0, 100.0) };
        self.widths[tool.index()] = v.round().clamp(lo, hi);
    }

    pub(crate) fn set_active_width(&mut self, v: f32) {
        self.set_width(self.tool, v);
    }

    pub(crate) fn step_tool_size(&mut self, dir: f32) {
        let tool = self.tool;
        if !tool.has_size_control() {
            return;
        }
        let value = self.width_for(tool);
        if !tool.has_size_presets() || self.size_drawer_open {
            let step = (value * 0.1).round().max(1.0);
            self.set_width(tool, value + dir * step);
            return;
        }
        let presets = tool.size_presets();
        let target: Option<f32> = if dir > 0.0 {
            presets.iter().copied().find(|p| *p > value)
        } else {
            presets.iter().copied().rev().find(|p| *p < value)
        };
        if let Some(p) = target {
            self.set_width(tool, p);
        }
    }

    /// Index of the pinned colour in use by the active stroke tool, or -1.
    pub(crate) fn current_palette_idx(&self) -> i32 {
        if self.tool == Tool::Highlighter {
            self.marker_idx
        } else {
            self.palette_idx
        }
    }

    pub(crate) fn active_stroke_color(&self) -> Color32 {
        if self.tool == Tool::Highlighter {
            self.marker_color
        } else {
            self.color
        }
    }

    /// Set the active tool's colour. `idx` is the pinned swatch index or -1 for a custom colour.
    pub(crate) fn set_stroke_color(&mut self, c: Color32, idx: i32) {
        let c = Color32::from_rgb(c.r(), c.g(), c.b());
        if self.tool == Tool::Highlighter {
            self.marker_color = c;
            self.marker_idx = idx;
        } else {
            self.color = c;
            self.palette_idx = idx;
        }
    }

    pub(crate) fn pick_pinned(&mut self, i: usize) {
        if i < self.palette_len {
            let c = self.palette[i];
            self.set_stroke_color(c, i as i32);
        }
    }

    pub(crate) fn fill_opt(&self) -> Option<Color32> {
        let [r, g, b, a] = self.fill_color;
        if a == 0 {
            None
        } else {
            Some(Color32::from_rgba_unmultiplied(r, g, b, a))
        }
    }

    pub(crate) fn set_tool(&mut self, tool: Tool, ctx: &Context) {
        if self.tool == tool {
            return;
        }
        self.finish_tool_state(ctx);
        self.tool = tool;
        self.selected = None;
        if tool == Tool::Color {
            self.enter_color_state();
        } else {
            self.color_doc = None;
            self.color_compare_hold = false;
            self.color_compare_canvas = false;
        }
    }

    fn enter_color_state(&mut self) {
        self.color_doc = self.active_index();
        self.color_edit = ColorEdit::default();
        self.color_effect = -1;
        self.color_auto = None;
        self.color_auto_base = None;
        self.color_tex_key = None;
        self.look_thumbs_key = None;
        self.color_compare_hold = false;
        self.color_compare_canvas = false;
        self.looks_scroll = 0.0;
        self.looks_reveal = false;
    }

    // -----------------------------------------------------------------------
    // Color tool pipeline
    // -----------------------------------------------------------------------

    pub(crate) fn color_pending(&self) -> bool {
        self.tool == Tool::Color
            && self.color_doc.is_some()
            && self.color_doc == self.active_index()
            && !self.color_edit.is_default()
    }

    pub(crate) fn reset_color_edit(&mut self) {
        self.color_edit = ColorEdit::default();
        self.color_effect = -1;
        self.color_tex_key = None;
        self.look_thumbs_key = None;
        self.color_compare_hold = false;
        self.color_compare_canvas = false;
    }

    /// Apply the pending edit to the document (Enter / Apply / leaving the tool).
    pub(crate) fn apply_color(&mut self) {
        if self.tool != Tool::Color {
            return;
        }
        let Some(idx) = self.color_doc else {
            self.reset_color_edit();
            return;
        };
        if idx != self.active || idx >= self.docs.len() {
            self.reset_color_edit();
            return;
        }
        if !self.color_edit.is_default() {
            let stage = color_stage(&self.color_edit, self.color_auto.as_ref());
            if !stage.is_identity() {
                let doc = &mut self.docs[idx];
                let result = color_apply(&doc.base, &stage);
                doc.push_undo();
                doc.base = Arc::new(result);
                doc.dirty = true;
                doc.texture_dirty = true;
            }
        }
        self.reset_color_edit();
        // The base may have changed, so the Auto matrix has to be recomputed.
        self.color_auto_base = None;
        self.color_auto = None;
        self.color_tex = None;
    }

    fn invalidate_color_caches(&mut self) {
        self.color_auto_base = None;
        self.color_auto = None;
        self.color_tex_key = None;
        self.look_thumbs_key = None;
        self.look_base_key = None;
    }

    // -----------------------------------------------------------------------
    // Documents and tools
    // -----------------------------------------------------------------------

    pub(crate) fn add_doc(&mut self, doc: EditorDoc, ctx: &Context) {
        self.finish_tool_state(ctx);
        self.docs.push(doc);
        self.active = self.docs.len() - 1;
        self.selected = None;
        self.drag = None;
        self.text_edit = None;
        if self.tool == Tool::Color {
            self.enter_color_state();
        }
    }

    pub(crate) fn switch_doc(&mut self, idx: usize, ctx: &Context) {
        if idx == self.active || idx >= self.docs.len() {
            return;
        }
        self.finish_tool_state(ctx);
        self.active = idx;
        self.selected = None;
        self.drag = None;
        self.text_edit = None;
        if self.tool == Tool::Color {
            self.enter_color_state();
        }
    }

    /// Commit any pending colour edit and the text session, and reset transient
    /// interaction state before switching tools, documents or opening a new image.
    pub(crate) fn finish_tool_state(&mut self, _ctx: &Context) {
        if self.tool == Tool::Color {
            self.apply_color();
        }
        if let Some(sess) = self.text_edit.take() {
            let _ = self.commit_text_buffer(sess, true);
        }
        self.drag = None;
        self.size_typing = None;
    }

    pub(crate) fn ensure_color_state(&mut self) {
        if self.tool != Tool::Color {
            self.color_doc = None;
            self.color_compare_canvas = false;
            return;
        }
        let active = self.active_index();
        if self.color_doc != active {
            self.enter_color_state();
        }
        let Some(idx) = self.color_doc else { return };
        let Some(doc) = self.docs.get(idx) else { return };
        let key = base_key(&doc.base);
        if self.color_auto_base != Some(key) {
            self.color_auto_base = Some(key);
            self.color_auto = Some(auto_matrix(&doc.base));
            self.color_tex_key = None;
            self.look_thumbs_key = None;
            self.look_base_key = None;
        }
    }

    pub(crate) fn ensure_textures(&mut self, ctx: &Context) {
        for doc in self.docs.iter_mut() {
            if doc.texture.is_none() || doc.texture_dirty {
                let img = rgba_to_texture_image(&doc.base);
                match &mut doc.texture {
                    Some(tex) => tex.set(img, TextureOptions::LINEAR),
                    None => {
                        let id = TEX_COUNTER.fetch_add(1, Ordering::Relaxed);
                        doc.texture =
                            Some(ctx.load_texture(format!("doc-base-{id}"), img, TextureOptions::LINEAR));
                    }
                }
                doc.texture_dirty = false;
            }
        }
        // Live preview texture for the Color tool.
        if self.tool == Tool::Color {
            let mut update: Option<(BaseKey, ColorEdit, Option<ColorMatrix>)> = None;
            if let Some(idx) = self.color_doc {
                if idx == self.active && !self.color_edit.is_default() {
                    if let Some(doc) = self.docs.get(idx) {
                        let key = (base_key(&doc.base), self.color_edit.clone(), self.color_auto);
                        if self.color_tex_key.as_ref() != Some(&key) {
                            let edited = apply_color_edit(&doc.base, &self.color_edit, self.color_auto.as_ref());
                            let img = rgba_to_texture_image(&edited);
                            match &mut self.color_tex {
                                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                                None => {
                                    let id = TEX_COUNTER.fetch_add(1, Ordering::Relaxed);
                                    self.color_tex = Some(ctx.load_texture(
                                        format!("doc-color-{id}"),
                                        img,
                                        TextureOptions::LINEAR,
                                    ));
                                }
                            }
                            update = Some(key);
                        }
                    }
                } else if self.color_tex_key.is_some() {
                    self.color_tex_key = None;
                }
            }
            if let Some(key) = update {
                self.color_tex_key = Some(key);
            }
        }
    }

    pub(crate) fn ensure_looks(&mut self, ctx: &Context) {
        if self.tool != Tool::Color || self.color_tab != 1 {
            return;
        }
        let Some(doc) = self.color_doc.and_then(|i| self.docs.get(i)) else { return };
        let bkey = base_key(&doc.base);
        let key = (bkey, self.color_edit.clone(), self.color_auto);
        if self.look_thumbs_key.as_ref() == Some(&key) && self.look_thumbs.len() == Look::ALL.len() {
            return;
        }
        if self.look_base_key != Some(bkey) || self.look_base.is_none() {
            self.look_base_key = Some(bkey);
            self.look_base = Some(color_thumb_source(&doc.base));
        }
        let Some(src) = self.look_base.as_ref() else { return };
        let mut thumbs: Vec<TextureHandle> = Vec::with_capacity(Look::ALL.len());
        for (i, look) in Look::ALL.iter().enumerate() {
            let mut img = color_look_thumb(src, &self.color_edit, self.color_auto.as_ref(), *look);
            round_corners(&mut img, 18);
            let tex_img = rgba_to_texture_image(&img);
            if let Some(existing) = self.look_thumbs.get_mut(i) {
                existing.set(tex_img, TextureOptions::LINEAR);
                thumbs.push(existing.clone());
            } else {
                thumbs.push(ctx.load_texture(format!("look-thumb-{i}"), tex_img, TextureOptions::LINEAR));
            }
        }
        self.look_thumbs = thumbs;
        self.look_thumbs_key = Some(key);
    }

    pub(crate) fn delete_selected(&mut self) {
        let Some(idx) = self.active_index() else { return };
        let Some(sel) = self.selected else { return };
        let doc = &mut self.docs[idx];
        if sel < doc.shapes.len() {
            doc.push_undo();
            doc.shapes.remove(sel);
            doc.dirty = true;
        }
        self.selected = None;
    }

    pub(crate) fn undo_active(&mut self) {
        if self.tool == Tool::Color && !self.color_edit.is_default() {
            self.reset_color_edit();
            return;
        }
        if let Some(idx) = self.active_index() {
            if self.docs[idx].undo() {
                self.selected = None;
                if self.tool == Tool::Color && self.color_doc == Some(idx) {
                    self.enter_color_state();
                } else {
                    self.invalidate_color_caches();
                }
            }
        }
    }

    pub(crate) fn redo_active(&mut self) {
        if let Some(idx) = self.active_index() {
            if self.docs[idx].redo() {
                self.selected = None;
                if self.tool == Tool::Color && self.color_doc == Some(idx) {
                    self.enter_color_state();
                } else {
                    self.invalidate_color_caches();
                }
            }
        }
    }

    pub(crate) fn apply_transform(&mut self, idx: usize, action: TransformAction) {
        if idx >= self.docs.len() {
            return;
        }
        let doc = &mut self.docs[idx];
        match action {
            TransformAction::Crop => {
                let Some(sel) = doc.crop_rect else { return };
                let img_rect = Rect::from_min_size(Pos2::ZERO, vec2(doc.base.width() as f32, doc.base.height() as f32));
                let sel = sel.intersect(img_rect);
                if let Some((cropped, mapped)) = crop_image(&doc.base, &doc.shapes, sel) {
                    doc.push_undo();
                    doc.base = Arc::new(cropped);
                    doc.shapes = mapped;
                    doc.crop_rect = None;
                    doc.dirty = true;
                    doc.texture_dirty = true;
                    doc.fit_next = true;
                    self.selected = None;
                    self.invalidate_color_caches();
                    self.toast("Cropped");
                }
            }
            other => {
                let mut shapes = doc.shapes.clone();
                let base = doc.base.clone();
                let new_base = match other {
                    TransformAction::RotateCcw => rotate_ccw(&base, &mut shapes),
                    TransformAction::FlipH => flip_horizontal(&base, &mut shapes),
                    TransformAction::FlipV => flip_vertical(&base, &mut shapes),
                    TransformAction::Crop => unreachable!(),
                };
                doc.push_undo();
                doc.base = Arc::new(new_base);
                doc.shapes = shapes;
                doc.crop_rect = None;
                doc.dirty = true;
                doc.texture_dirty = true;
                doc.fit_next = true;
                self.selected = None;
                self.invalidate_color_caches();
                self.toast("Transformed image");
            }
        }
    }

    pub(crate) fn start_text_edit(&mut self, doc: usize, shape_idx: usize, buf: String, original: Option<String>) {
        self.text_edit = Some(TextSession {
            doc,
            shape_idx,
            buf,
            original,
            just_started: true,
        });
    }

    /// Commit the live text session. `remove_if_empty` controls whether an
    /// empty new text is deleted (true on commit, false never used).
    pub(crate) fn commit_text_buffer(&mut self, sess: TextSession, remove_if_empty: bool) -> bool {
        let Some(doc) = self.docs.get_mut(sess.doc) else { return false };
        let text = sess.buf.trim_end_matches(['\r', '\n']).to_string();
        if text.trim().is_empty() && remove_if_empty {
            if sess.shape_idx < doc.shapes.len() {
                doc.shapes.remove(sess.shape_idx);
            }
            if sess.original.is_none() {
                doc.undo.pop();
            }
            return false;
        }
        if let Some(shape) = doc.shapes.get_mut(sess.shape_idx) {
            if let ShapeKind::Text { text: t, .. } = &mut shape.kind {
                *t = text;
            }
        }
        doc.dirty = true;
        true
    }

    pub(crate) fn cancel_text_session(&mut self, sess: TextSession) {
        let Some(doc) = self.docs.get_mut(sess.doc) else { return };
        match sess.original {
            Some(orig) => {
                if let Some(shape) = doc.shapes.get_mut(sess.shape_idx) {
                    if let ShapeKind::Text { text, .. } = &mut shape.kind {
                        *text = orig;
                    }
                }
            }
            None => {
                if sess.shape_idx < doc.shapes.len() {
                    doc.shapes.remove(sess.shape_idx);
                }
                doc.undo.pop();
            }
        }
    }
}

/// Clear the pixels outside a rounded rectangle of radius `r` (in pixels).
pub(crate) fn round_corners(img: &mut RgbaImage, r: u32) {
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 || r == 0 {
        return;
    }
    let rf = r as f32;
    let (wf, hf) = (w as f32, h as f32);
    for y in 0..h {
        for x in 0..w {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            // Distance inside the rounded rect (negative = outside).
            let qx = (px - wf / 2.0).abs() - (wf / 2.0 - rf);
            let qy = (py - hf / 2.0).abs() - (hf / 2.0 - rf);
            let outside = (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt() + qx.max(qy).min(0.0) - rf;
            let cover = (0.5 - outside).clamp(0.0, 1.0);
            if cover < 1.0 {
                let p = img.get_pixel_mut(x, y);
                p[3] = (p[3] as f32 * cover).round() as u8;
            }
        }
    }
}

fn file_display_name(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".to_string())
}

fn is_video_path(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(),
        Some("mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v")
    )
}

impl WaytatorApp {
    /// Load an image from memory, applying/committing any pending edits on the
    /// current document first (callers that hold a doc borrow handle it).
    pub(crate) fn load_path(&mut self, path: PathBuf, ctx: &Context) {
        if is_video_path(&path) {
            self.toast("Video editing is not implemented in the Windows port yet (images only)");
            return;
        }
        match image::open(&path) {
            Ok(dynimg) => {
                let rgba = dynimg.to_rgba8();
                let name = file_display_name(&path);
                let doc = EditorDoc::new(rgba, name, Some(path), false);
                self.add_doc(doc, ctx);
            }
            Err(e) => self.toast(format!("Could not open {}: {e}", path.display())),
        }
    }

    pub(crate) fn load_bytes(&mut self, bytes: &[u8], name: String, path: Option<PathBuf>, dirty: bool, ctx: &Context) {
        match image_from_rgba_bytes(bytes) {
            Ok(img) => {
                let doc = EditorDoc::new(img, name, path, dirty);
                self.add_doc(doc, ctx);
            }
            Err(e) => self.toast(e),
        }
    }

    pub(crate) fn open_file_dialog(&mut self, ctx: &Context) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Images", &["png", "jpg", "jpeg", "bmp", "gif", "webp", "tif", "tiff"])
            .pick_file()
        {
            self.load_path(path, ctx);
        }
    }

    pub(crate) fn paste_clipboard(&mut self, ctx: &Context) {
        match arboard::Clipboard::new().and_then(|mut c| c.get_image()) {
            Ok(data) => {
                match RgbaImage::from_raw(data.width as u32, data.height as u32, data.bytes.into_owned()) {
                    Some(img) => {
                        let doc = EditorDoc::new(img, "Pasted image".to_string(), None, true);
                        self.add_doc(doc, ctx);
                    }
                    None => self.toast("Clipboard image had unexpected dimensions"),
                }
            }
            Err(_) => self.toast("Clipboard does not contain an image"),
        }
    }

    pub(crate) fn save_doc(&mut self, idx: usize, save_as: bool) -> bool {
        if idx >= self.docs.len() {
            return false;
        }
        if self.tool == Tool::Color && self.color_doc == Some(idx) {
            self.apply_color();
        }
        let (existing_path, name, img) = {
            let doc = &self.docs[idx];
            let img = render_to_rgba(&doc.base, &doc.shapes);
            (doc.path.clone(), doc.name.clone(), img)
        };
        let path = if !save_as { existing_path } else { None };
        let path = match path {
            Some(p) => p,
            None => {
                let default_name = if Path::new(&name).extension().is_some() {
                    name.clone()
                } else {
                    format!("{name}.png")
                };
                match rfd::FileDialog::new()
                    .set_file_name(default_name)
                    .add_filter("PNG image", &["png"])
                    .add_filter("JPEG image", &["jpg", "jpeg"])
                    .add_filter("BMP image", &["bmp"])
                    .save_file()
                {
                    Some(p) => p,
                    None => return false,
                }
            }
        };
        match platform::save_rgba(&img, &path) {
            Ok(()) => {
                let doc = &mut self.docs[idx];
                doc.path = Some(path.clone());
                doc.name = file_display_name(&path);
                doc.dirty = false;
                self.toast(format!("Saved {}", path.display()));
                true
            }
            Err(e) => {
                self.toast(format!("Save failed: {e}"));
                false
            }
        }
    }

    pub(crate) fn copy_doc(&mut self, idx: usize, close: bool, ctx: &Context) {
        if idx >= self.docs.len() {
            return;
        }
        if self.tool == Tool::Color && self.color_doc == Some(idx) {
            self.apply_color();
        }
        let img = {
            let doc = &self.docs[idx];
            render_to_rgba(&doc.base, &doc.shapes)
        };
        match platform::copy_image_to_clipboard(&img) {
            Ok(()) => {
                self.copy_flash = Some(Instant::now());
                self.toast("Copied to clipboard");
                if close {
                    self.request_quit(ctx);
                }
            }
            Err(e) => self.toast(format!("Copy failed: {e}")),
        }
    }

    pub(crate) fn save_active(&mut self, save_as: bool) {
        if let Some(idx) = self.active_index() {
            self.save_doc(idx, save_as);
        }
    }

    pub(crate) fn paste_from_clipboard(&mut self, ctx: &Context) {
        self.paste_clipboard(ctx);
    }

    pub(crate) fn open_containing_folder(&mut self) {
        let Some(idx) = self.active_index() else { return };
        let Some(path) = self.docs[idx].path.clone() else {
            self.toast("Save the image first to open its folder");
            return;
        };
        let arg = format!("/select,{}", path.display());
        if std::process::Command::new("explorer").arg(arg).spawn().is_err() {
            self.toast("Could not open the containing folder");
        }
    }

    /// Hide the foreground window (normally our own editor) so it does not
    /// appear in its own screenshot, then restore it afterwards.
    fn with_editor_hidden<T>(f: impl FnOnce() -> T) -> T {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, SetForegroundWindow, ShowWindow, SW_HIDE, SW_SHOW,
        };
        unsafe {
            let hwnd = GetForegroundWindow();
            if !hwnd.is_null() {
                ShowWindow(hwnd, SW_HIDE);
            }
            std::thread::sleep(Duration::from_millis(220));
            let out = f();
            if !hwnd.is_null() {
                ShowWindow(hwnd, SW_SHOW);
                SetForegroundWindow(hwnd);
            }
            out
        }
    }

    pub(crate) fn do_capture(&mut self, kind: CaptureKind, ctx: &Context) {
        // Commit colour preview so a capture never discards pending work.
        if self.tool == Tool::Color {
            self.apply_color();
        }
        let result: Result<Option<RgbaImage>, String> = Self::with_editor_hidden(|| match kind {
            CaptureKind::Area => capture::select_region_interactive().map(|opt| opt.map(|(img, _)| img)),
            CaptureKind::Screen => capture::capture_primary().map(|(img, _, _)| Some(img)),
            CaptureKind::All => capture::capture_virtual().map(|(img, _, _)| Some(img)),
        });
        ctx.request_repaint();
        match result {
            Ok(Some(img)) => {
                let name = platform::default_screenshot_name();
                let path = platform::screenshots_dir().join(&name);
                let saved = platform::save_rgba(&img, &path);
                let copied = platform::copy_image_to_clipboard(&img).is_ok();
                match saved {
                    Ok(()) => {
                        let doc = EditorDoc::new(img, name, Some(path.clone()), false);
                        self.add_doc(doc, ctx);
                        let mut msg = format!("Screenshot saved to {}", path.display());
                        if copied {
                            msg.push_str(" and copied");
                        }
                        self.toast(msg);
                    }
                    Err(e) => self.toast(format!("Screenshot captured but saving failed: {e}")),
                }
            }
            Ok(None) => self.toast("Screenshot cancelled"),
            Err(e) => self.toast(format!("Screenshot failed: {e}")),
        }
    }

    pub(crate) fn record_toggle(&mut self) {
        match platform::record_toggle(false) {
            Ok(msg) => {
                self.toast(msg);
                let running = platform::recording_running();
                if running && !self.recording {
                    self.recording = true;
                    self.record_started = Some(Instant::now());
                } else if !running {
                    self.recording = false;
                    self.record_started = None;
                }
            }
            Err(e) => self.toast(e),
        }
    }

    pub(crate) fn poll_recording(&mut self) {
        let running = platform::recording_running();
        if running && !self.recording {
            self.recording = true;
            self.record_started = Some(Instant::now());
        } else if !running && self.recording {
            self.recording = false;
            self.record_started = None;
        }
    }

    pub(crate) fn close_tab(&mut self, idx: usize, ctx: &Context) {
        if idx >= self.docs.len() {
            return;
        }
        if self.tool == Tool::Color && self.color_doc == Some(idx) {
            self.apply_color();
        }
        if self.docs[idx].dirty {
            let answer = rfd::MessageDialog::new()
                .set_title("Unsaved changes")
                .set_description(format!("Close \"{}\" without saving?", self.docs[idx].name))
                .set_buttons(rfd::MessageButtons::YesNo)
                .show();
            if answer != rfd::MessageDialogResult::Yes {
                return;
            }
        }
        self.docs.remove(idx);
        self.drag = None;
        self.text_edit = None;
        self.selected = None;
        if self.docs.is_empty() {
            self.active = 0;
            self.color_doc = None;
        } else {
            if self.active >= idx && self.active > 0 {
                self.active -= 1;
            }
            self.active = self.active.min(self.docs.len() - 1);
            if self.tool == Tool::Color {
                self.enter_color_state();
            } else {
                self.invalidate_color_caches();
            }
        }
        ctx.request_repaint();
    }

    pub(crate) fn zoom_active(&mut self, factor: f32, ctx: &Context) {
        if let Some(idx) = self.active_index() {
            let doc = &mut self.docs[idx];
            let canvas = self.canvas_rect.unwrap_or(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)));
            let old = doc.zoom;
            let new = (old * factor).clamp(0.05, 32.0);
            let center = canvas.center();
            let img_pt = (center - canvas.min - doc.pan) / old;
            doc.pan = center - canvas.min - img_pt * new;
            doc.zoom = new;
            doc.fit_next = false;
            ctx.request_repaint();
        }
    }

    pub(crate) fn actual_size(&mut self, ctx: &Context) {
        if let Some(idx) = self.active_index() {
            let canvas = self.canvas_rect.unwrap_or(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)));
            let doc = &mut self.docs[idx];
            let iw = doc.base.width() as f32;
            let ih = doc.base.height() as f32;
            doc.zoom = 1.0;
            doc.pan = vec2((canvas.width() - iw) / 2.0, (canvas.height() - ih) / 2.0);
            doc.fit_next = false;
        }
        ctx.request_repaint();
    }

    pub(crate) fn fit_active(&mut self, ctx: &Context) {
        if let Some(idx) = self.active_index() {
            self.docs[idx].fit_next = true;
        }
        ctx.request_repaint();
    }

    pub(crate) fn request_quit(&mut self, ctx: &Context) {
        if self.docs.iter().any(|d| d.dirty) {
            self.dialog = Dialog::Unsaved;
        } else {
            self.allow_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    // -----------------------------------------------------------------------
    // Keyboard
    // -----------------------------------------------------------------------

    fn key_for_char(c: char) -> Option<Key> {
        Some(match c.to_ascii_lowercase() {
            'p' => Key::P,
            'v' => Key::V,
            'c' => Key::C,
            'b' => Key::B,
            'h' => Key::H,
            'e' => Key::E,
            'r' => Key::R,
            'o' => Key::O,
            'l' => Key::L,
            'a' => Key::A,
            'g' => Key::G,
            't' => Key::T,
            'u' => Key::U,
            'k' => Key::K,
            _ => return None,
        })
    }

    pub(crate) fn handle_shortcuts(&mut self, ctx: &Context) {
        if self.text_edit.is_some() {
            return;
        }
        let (escape, enter) = ctx.input(|i| (i.key_pressed(Key::Escape), i.key_pressed(Key::Enter)));
        if self.dialog != Dialog::None {
            if escape {
                self.dialog = Dialog::None;
            }
            return;
        }
        let (ctrl, shift, alt) = ctx.input(|i| (i.modifiers.ctrl, i.modifiers.shift, i.modifiers.alt));
        if ctrl && alt {
            return;
        }
        // An open menu or popover takes Escape and swallows plain keys until closed.
        if self.menu != Menu::None {
            if escape && !ctrl {
                self.menu = Menu::None;
                self.menu_rect = None;
            }
            if !ctrl {
                return;
            }
        }
        if ctrl {
            if self.size_typing.is_some() {
                return;
            }
            let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
            if shift && pressed(Key::A) {
                self.do_capture(CaptureKind::Area, ctx);
            } else if shift && pressed(Key::S) {
                self.do_capture(CaptureKind::Screen, ctx);
            } else if pressed(Key::S) {
                if self.tool == Tool::Color {
                    self.apply_color();
                }
                self.save_active(false);
            } else if pressed(Key::O) {
                self.open_file_dialog(ctx);
            } else if shift && pressed(Key::C) {
                if let Some(idx) = self.active_index() {
                    self.copy_doc(idx, false, ctx);
                }
            } else if pressed(Key::C) {
                if let Some(idx) = self.active_index() {
                    self.copy_doc(idx, true, ctx);
                }
            } else if shift && pressed(Key::V) {
                if let Some(idx) = self.active_index() {
                    self.apply_transform(idx, TransformAction::FlipV);
                }
            } else if pressed(Key::V) {
                self.paste_from_clipboard(ctx);
            } else if shift && pressed(Key::Z) {
                self.redo_active();
            } else if pressed(Key::Z) {
                self.undo_active();
            } else if pressed(Key::Y) {
                self.redo_active();
            } else if shift && pressed(Key::R) {
                if let Some(idx) = self.active_index() {
                    self.apply_transform(idx, TransformAction::RotateCcw);
                }
            } else if shift && pressed(Key::H) {
                if let Some(idx) = self.active_index() {
                    self.apply_transform(idx, TransformAction::FlipH);
                }
            } else if pressed(Key::Num0) {
                self.fit_active(ctx);
            } else if pressed(Key::Num1) {
                self.actual_size(ctx);
            } else if pressed(Key::Equals) || pressed(Key::Plus) {
                self.zoom_active(1.25, ctx);
            } else if pressed(Key::Minus) {
                self.zoom_active(0.8, ctx);
            } else if pressed(Key::Comma) {
                self.dialog = Dialog::Preferences;
            } else if pressed(Key::W) {
                if let Some(idx) = self.active_index() {
                    self.close_tab(idx, ctx);
                }
            } else if pressed(Key::Q) {
                self.request_quit(ctx);
            }
            return;
        }
        if self.size_typing.is_some() || ctx.wants_keyboard_input() {
            return;
        }
        if enter {
            if self.tool == Tool::Color && !self.color_edit.is_default() {
                self.apply_color();
            } else if self.tool == Tool::Transform {
                if let Some(idx) = self.active_index() {
                    self.apply_transform(idx, TransformAction::Crop);
                }
            }
        }
        if escape {
            if self.menu != Menu::None {
                self.menu = Menu::None;
            } else if self.tool == Tool::Color && !self.color_edit.is_default() {
                self.reset_color_edit();
            } else if let Some(idx) = self.active_index() {
                if self.docs[idx].crop_rect.is_some() {
                    self.docs[idx].crop_rect = None;
                } else if self.selected.is_some() {
                    self.selected = None;
                } else {
                    self.request_quit(ctx);
                }
            }
        }
        if ctx.input(|i| i.key_pressed(Key::Delete)) {
            self.delete_selected();
        }
        for tool in Tool::ALL {
            if let Some(key) = Self::key_for_char(tool.shortcut()) {
                if ctx.input(|i| i.key_pressed(key)) {
                    self.set_tool(tool, ctx);
                }
            }
        }
        if ctx.input(|i| i.key_pressed(Key::OpenBracket)) {
            self.step_tool_size(-1.0);
        }
        if ctx.input(|i| i.key_pressed(Key::CloseBracket)) {
            self.step_tool_size(1.0);
        }
        let digit_keys: [Key; 9] = [
            Key::Num1,
            Key::Num2,
            Key::Num3,
            Key::Num4,
            Key::Num5,
            Key::Num6,
            Key::Num7,
            Key::Num8,
            Key::Num9,
        ];
        for (i, key) in digit_keys.iter().enumerate() {
            if ctx.input(|i| i.key_pressed(*key)) {
                self.pick_pinned(i);
            }
        }
    }
}

impl eframe::App for WaytatorApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // Intercept the window close request when there is unsaved work.
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            if self.docs.iter().any(|d| d.dirty) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.dialog = Dialog::Unsaved;
                ctx.request_repaint();
            } else {
                self.allow_close = true;
            }
        }

        // Dropped files.
        let dropped: Vec<egui::DroppedFile> = ctx.input(|i| i.raw.dropped_files.clone());
        for f in dropped {
            if let Some(path) = f.path {
                self.load_path(path, ctx);
            } else if let Some(bytes) = f.bytes {
                let name = if f.name.is_empty() { "Dropped image".to_string() } else { f.name.clone() };
                self.load_bytes(&bytes, name, None, true, ctx);
            }
        }

        self.poll_recording();
        self.handle_shortcuts(ctx);
        self.ensure_color_state();
        self.ensure_textures(ctx);
        self.ensure_looks(ctx);

        // Overlay first so pointer rejection sees this frame's chrome rects.
        self.chrome_rects.clear();
        self.draw_overlay(ctx);

        let active = self.active_index();
        let chrome = std::mem::take(&mut self.chrome_rects);
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(crate::ui::CANVAS_BG))
            .show(ctx, |ui| {
                let (resp, _) = ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());
                let canvas = resp.rect;
                self.canvas_rect = Some(canvas);
                if let Some(idx) = active {
                    if idx < self.docs.len() {
                        self.handle_canvas_input(ui, idx, canvas, &resp, &chrome);
                        self.draw_document(ui, idx, canvas);
                    }
                }
            });
        self.chrome_rects = chrome;

        self.text_edit_ui(ctx);

        // First frames settle the auto-sized floating areas.
        if self.frames < 4 {
            self.frames += 1;
            ctx.request_repaint();
        }
        // Keep repainting while a toast is visible or a recording runs.
        if let Some((_, at)) = &self.toast {
            if at.elapsed() < Duration::from_secs(8) {
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
        if self.recording || self.copy_flash.is_some() {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        if self.copy_flash.map(|t| t.elapsed() > Duration::from_millis(1400)).unwrap_or(false) {
            self.copy_flash = None;
        }
    }
}
