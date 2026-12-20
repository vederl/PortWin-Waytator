//! The egui-based editor window: toolbar, tools, canvas, panels and export.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{
    vec2, Align2, Color32, Context, CornerRadius, Key, Pos2, Rect, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2,
};
use image::RgbaImage;

use crate::capture;
use crate::document::*;
use crate::platform;

static TEX_COUNTER: AtomicUsize = AtomicUsize::new(1);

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
    RotateCw,
    RotateCcw,
    FlipH,
    FlipV,
    Crop,
    ClearCrop,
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
    pub(crate) color: Color32,
    pub(crate) fill_enabled: bool,
    pub(crate) fill_color: Color32,
    pub(crate) palette: [Color32; 9],
    pub(crate) active_palette: usize,
    pub(crate) width: f32,
    pub(crate) drag: Option<DragState>,
    pub(crate) selected: Option<usize>,
    pub(crate) text_edit: Option<TextSession>,
    pub(crate) adjust: Adjust,
    pub(crate) adjust_doc: Option<usize>,
    pub(crate) adjust_tex: Option<TextureHandle>,
    pub(crate) adjust_tex_key: Option<Adjust>,
    pub(crate) canvas_rect: Option<Rect>,
    pub(crate) toast: Option<(String, Instant)>,
    pub(crate) confirm_close: bool,
}

impl WaytatorApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<InitialDoc>) -> Self {
        // A dark, neutral editor theme.
        cc.egui_ctx.set_visuals(egui::Visuals::dark());
        let mut app = Self {
            docs: Vec::new(),
            active: 0,
            tool: Tool::Brush,
            color: Color32::from_rgb(245, 51, 71),
            fill_enabled: false,
            fill_color: Color32::from_rgba_unmultiplied(255, 232, 51, 110),
            palette: [
                Color32::from_rgb(245, 51, 71),
                Color32::from_rgb(51, 199, 89),
                Color32::from_rgb(51, 133, 245),
                Color32::from_rgb(255, 232, 51),
                Color32::from_rgb(255, 140, 26),
                Color32::from_rgb(158, 92, 230),
                Color32::from_rgb(0, 0, 0),
                Color32::from_rgb(255, 255, 255),
                Color32::from_rgb(255, 115, 179),
            ],
            active_palette: 0,
            width: 6.0,
            drag: None,
            selected: None,
            text_edit: None,
            adjust: Adjust::default(),
            adjust_doc: None,
            adjust_tex: None,
            adjust_tex_key: None,
            canvas_rect: None,
            toast: None,
            confirm_close: false,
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

    pub(crate) fn add_doc(&mut self, doc: EditorDoc, ctx: &Context) {
        self.finish_tool_state(ctx);
        self.docs.push(doc);
        self.active = self.docs.len() - 1;
        self.selected = None;
        self.drag = None;
        self.text_edit = None;
        if self.tool == Tool::Color {
            self.adjust_doc = Some(self.active);
            self.adjust = Adjust::default();
            self.adjust_tex_key = None;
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
            self.adjust_doc = Some(idx);
            self.adjust = Adjust::default();
            self.adjust_tex_key = None;
            self.adjust_tex = None;
        }
    }

    /// Commit any pending colour adjustment and reset transient interaction
    /// state before switching tools, tabs, or opening a new image.
    pub(crate) fn finish_tool_state(&mut self, _ctx: &Context) {
        self.commit_adjust_if_needed();
        if let Some(sess) = self.text_edit.take() {
            let _ = self.commit_text_buffer(sess, true);
        }
        self.drag = None;
    }

    pub(crate) fn set_tool(&mut self, tool: Tool, ctx: &Context) {
        if self.tool == tool {
            return;
        }
        self.finish_tool_state(ctx);
        self.tool = tool;
        self.selected = None;
        if tool == Tool::Color {
            self.adjust_doc = self.active_index();
            self.adjust = Adjust::default();
            self.adjust_tex = None;
            self.adjust_tex_key = None;
        } else {
            self.adjust_doc = None;
            self.adjust_tex = None;
            self.adjust_tex_key = None;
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
                        doc.texture = Some(ctx.load_texture(format!("doc-base-{id}"), img, TextureOptions::LINEAR));
                    }
                }
                doc.texture_dirty = false;
            }
        }
        // Colour tool live preview texture.
        if let Some(idx) = self.adjust_doc {
            if idx == self.active && !self.adjust.is_identity() {
                if self.adjust_tex_key.as_ref() != Some(&self.adjust) {
                    if let Some(doc) = self.docs.get(idx) {
                        let adjusted = apply_adjust(&doc.base, &self.adjust);
                        let img = rgba_to_texture_image(&adjusted);
                        match &mut self.adjust_tex {
                            Some(tex) => tex.set(img, TextureOptions::LINEAR),
                            None => {
                                let id = TEX_COUNTER.fetch_add(1, Ordering::Relaxed);
                                self.adjust_tex = Some(ctx.load_texture(
                                    format!("doc-adjust-{id}"),
                                    img,
                                    TextureOptions::LINEAR,
                                ));
                            }
                        }
                        self.adjust_tex_key = Some(self.adjust.clone());
                    }
                }
            } else {
                self.adjust_tex_key = None;
            }
        } else {
            self.adjust_tex_key = None;
        }
    }

    pub(crate) fn commit_adjust_if_needed(&mut self) {
        let Some(idx) = self.adjust_doc else { return };
        if idx != self.active || self.adjust.is_identity() {
            return;
        }
        if let Some(doc) = self.docs.get_mut(idx) {
            let adjusted = apply_adjust(&doc.base, &self.adjust);
            doc.push_undo();
            doc.base = Arc::new(adjusted);
            doc.dirty = true;
            doc.texture_dirty = true;
        }
        self.adjust = Adjust::default();
        self.adjust_tex_key = None;
        self.adjust_tex = None;
    }

    pub(crate) fn cancel_adjust(&mut self) {
        self.adjust = Adjust::default();
        self.adjust_tex_key = None;
        self.adjust_tex = None;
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
        if self.tool == Tool::Color && !self.adjust.is_identity() {
            self.cancel_adjust();
            return;
        }
        if let Some(idx) = self.active_index() {
            if self.docs[idx].undo() {
                self.selected = None;
            }
        }
    }

    pub(crate) fn redo_active(&mut self) {
        if let Some(idx) = self.active_index() {
            if self.docs[idx].redo() {
                self.selected = None;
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
                    self.toast("Cropped");
                }
            }
            TransformAction::ClearCrop => {
                doc.crop_rect = None;
            }
            other => {
                let mut shapes = doc.shapes.clone();
                let base = doc.base.clone();
                let new_base = match other {
                    TransformAction::RotateCw => rotate_cw(&base, &mut shapes),
                    TransformAction::RotateCcw => rotate_ccw(&base, &mut shapes),
                    TransformAction::FlipH => flip_horizontal(&base, &mut shapes),
                    TransformAction::FlipV => flip_vertical(&base, &mut shapes),
                    _ => unreachable!(),
                };
                doc.push_undo();
                doc.base = Arc::new(new_base);
                doc.shapes = shapes;
                doc.crop_rect = None;
                doc.dirty = true;
                doc.texture_dirty = true;
                doc.fit_next = true;
                self.selected = None;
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
        if self.adjust_doc == Some(idx) {
            self.commit_adjust_if_needed();
        }
        let (existing_path, name, img) = {
            let doc = &self.docs[idx];
            let img = render_to_rgba(&doc.base, &doc.shapes);
            (doc.path.clone(), doc.name.clone(), img)
        };
        let path = if !save_as {
            existing_path
        } else {
            None
        };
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
        if self.adjust_doc == Some(idx) {
            self.commit_adjust_if_needed();
        }
        let img = {
            let doc = &self.docs[idx];
            render_to_rgba(&doc.base, &doc.shapes)
        };
        match platform::copy_image_to_clipboard(&img) {
            Ok(()) => {
                self.toast("Copied to clipboard");
                if close {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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
        self.commit_adjust_if_needed();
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
            Ok(msg) => self.toast(msg),
            Err(e) => self.toast(e),
        }
    }

    pub(crate) fn close_tab(&mut self, idx: usize, ctx: &Context) {
        if idx >= self.docs.len() {
            return;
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
        if self.adjust_doc == Some(idx) {
            self.adjust = Adjust::default();
            self.adjust_doc = None;
            self.adjust_tex = None;
            self.adjust_tex_key = None;
        } else if let Some(d) = self.adjust_doc {
            if d > idx {
                self.adjust_doc = Some(d - 1);
            }
        }
        self.docs.remove(idx);
        self.drag = None;
        self.text_edit = None;
        self.selected = None;
        if self.docs.is_empty() {
            self.active = 0;
            self.adjust_doc = None;
        } else {
            if self.active >= idx && self.active > 0 {
                self.active -= 1;
            }
            self.active = self.active.min(self.docs.len() - 1);
            if self.tool == Tool::Color {
                self.adjust_doc = Some(self.active);
                self.adjust = Adjust::default();
                self.adjust_tex = None;
                self.adjust_tex_key = None;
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

    /// Confirmation dialog for closing with unsaved documents.
    pub(crate) fn close_modal(&mut self, ctx: &Context) {
        let mut save_and_close = false;
        let mut discard = false;
        let mut cancel = false;
        let dirty: Vec<String> = self
            .docs
            .iter()
            .filter(|d| d.dirty)
            .map(|d| d.name.clone())
            .collect();
        egui::Window::new("Unsaved changes")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(format!(
                    "{} image{} with unsaved changes.",
                    dirty.len(),
                    if dirty.len() == 1 { "" } else { "s" }
                ));
                for name in dirty.iter().take(6) {
                    ui.label(format!("  \u{2022} {name}"));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Save and close").clicked() {
                        save_and_close = true;
                    }
                    if ui.button("Discard and close").clicked() {
                        discard = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if save_and_close {
            let indices: Vec<usize> = self
                .docs
                .iter()
                .enumerate()
                .filter(|(_, d)| d.dirty)
                .map(|(i, _)| i)
                .collect();
            let mut all_ok = true;
            for i in indices {
                if !self.save_doc(i, false) {
                    all_ok = false;
                    break;
                }
            }
            if all_ok {
                self.confirm_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        } else if discard {
            self.confirm_close = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if cancel {
            self.confirm_close = false;
        }
    }

    pub(crate) fn handle_shortcuts(&mut self, ctx: &Context) {
        if self.text_edit.is_some() {
            return;
        }
        let typing = ctx.wants_keyboard_input();
        let (ctrl, shift, enter, esc, delete, key_pressed) = ctx.input(|i| {
            let keys: Vec<Key> = Vec::new();
            (
                i.modifiers.ctrl,
                i.modifiers.shift,
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::Delete),
                keys,
            )
        });
        let _ = key_pressed;
        if ctrl {
            let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
            if pressed(Key::S) {
                self.save_active(shift);
            } else if pressed(Key::O) {
                self.open_file_dialog(ctx);
            } else if pressed(Key::C) {
                if let Some(idx) = self.active_index() {
                    self.copy_doc(idx, !shift, ctx);
                }
            } else if pressed(Key::V) {
                self.paste_from_clipboard(ctx);
            } else if pressed(Key::Z) {
                if shift {
                    self.redo_active();
                } else {
                    self.undo_active();
                }
            } else if pressed(Key::Y) {
                self.redo_active();
            } else if pressed(Key::Num0) {
                self.fit_active(ctx);
            } else if pressed(Key::Num1) {
                self.actual_size(ctx);
            } else if pressed(Key::Equals) || pressed(Key::Plus) {
                self.zoom_active(1.25, ctx);
            } else if pressed(Key::Minus) {
                self.zoom_active(0.8, ctx);
            }
            return;
        }
        if typing {
            return;
        }
        if enter {
            if self.tool == Tool::Color && !self.adjust.is_identity() {
                self.commit_adjust_if_needed();
            } else if self.tool == Tool::Transform {
                if let Some(idx) = self.active_index() {
                    self.apply_transform(idx, TransformAction::Crop);
                }
            }
        }
        if esc {
            if self.tool == Tool::Color && !self.adjust.is_identity() {
                self.cancel_adjust();
            } else if let Some(idx) = self.active_index() {
                if self.docs[idx].crop_rect.is_some() {
                    self.docs[idx].crop_rect = None;
                } else if self.selected.is_some() {
                    self.selected = None;
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        if delete {
            self.delete_selected();
        }
        let tool_keys: [Key; 13] = [
            Key::P, Key::V, Key::C, Key::B, Key::H, Key::E, Key::R, Key::O, Key::L, Key::A, Key::T,
            Key::U, Key::K,
        ];
        for (tool, key) in Tool::ALL.iter().zip(tool_keys.iter()) {
            if ctx.input(|i| i.key_pressed(*key)) {
                self.set_tool(*tool, ctx);
            }
        }
        if ctx.input(|i| i.key_pressed(Key::G)) {
            self.toast("OCR is not implemented in the Windows port yet");
        }
        if ctx.input(|i| i.key_pressed(Key::OpenBracket)) {
            self.width = (self.width - 2.0).clamp(1.0, 80.0);
        }
        if ctx.input(|i| i.key_pressed(Key::CloseBracket)) {
            self.width = (self.width + 2.0).clamp(1.0, 80.0);
        }
        let digit_keys: [Key; 9] = [
            Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8,
            Key::Num9,
        ];
        for (i, key) in digit_keys.iter().enumerate() {
            if ctx.input(|i| i.key_pressed(*key)) {
                self.active_palette = i;
                self.color = self.palette[i];
            }
        }
    }
}

impl WaytatorApp {
    fn top_ui(&mut self, ctx: &Context) {
        egui::TopBottomPanel::top("waytator-top").show(ctx, |ui| {
            ui.add_space(4.0);
            // File / screenshot / history row.
            ui.horizontal_wrapped(|ui| {
                if ui.button("Open").on_hover_text("Open an image (Ctrl+O)").clicked() {
                    self.open_file_dialog(ctx);
                }
                if ui.button("Paste").on_hover_text("Paste an image from the clipboard (Ctrl+V)").clicked() {
                    self.paste_from_clipboard(ctx);
                }
                ui.separator();
                if ui.button("Save").on_hover_text("Save (Ctrl+S)").clicked() {
                    self.save_active(false);
                }
                if ui.button("Save As").on_hover_text("Save as a new file (Ctrl+Shift+S)").clicked() {
                    self.save_active(true);
                }
                if ui.button("Copy").on_hover_text("Copy to clipboard and keep open (Ctrl+Shift+C)").clicked() {
                    if let Some(idx) = self.active_index() {
                        self.copy_doc(idx, false, ctx);
                    }
                }
                ui.separator();
                if ui.button("Undo").on_hover_text("Undo (Ctrl+Z)").clicked() {
                    self.undo_active();
                }
                if ui.button("Redo").on_hover_text("Redo (Ctrl+Y)").clicked() {
                    self.redo_active();
                }
                ui.separator();
                if ui.button("Shot area").on_hover_text("Select an area of the screen and open it").clicked() {
                    self.do_capture(CaptureKind::Area, ctx);
                }
                if ui.button("Shot screen").clicked() {
                    self.do_capture(CaptureKind::Screen, ctx);
                }
                if ui.button("Shot all").on_hover_text("Screenshot every monitor in one picture").clicked() {
                    self.do_capture(CaptureKind::All, ctx);
                }
                if ui.button("Record").on_hover_text("Start/stop desktop recording with ffmpeg (gdigrab)").clicked() {
                    self.record_toggle();
                }
                ui.separator();
                if ui.button("Fit").on_hover_text("Fit to window (Ctrl+0)").clicked() {
                    self.fit_active(ctx);
                }
                if ui.button("100%").on_hover_text("Actual size (Ctrl+1)").clicked() {
                    self.actual_size(ctx);
                }
            });

            // Tool row.
            ui.horizontal_wrapped(|ui| {
                for tool in Tool::ALL {
                    let label = format!("{} ({})", tool.label(), tool.shortcut().to_ascii_uppercase());
                    let selected = self.tool == tool;
                    if ui
                        .selectable_label(selected, label)
                        .on_hover_text(tool.hint())
                        .clicked()
                    {
                        self.set_tool(tool, ctx);
                    }
                }
            });

            // Options row: size, colour, palette, fill.
            ui.horizontal_wrapped(|ui| {
                ui.label("Size");
                ui.add(egui::Slider::new(&mut self.width, 1.0..=80.0).show_value(true));
                ui.separator();
                ui.label("Color");
                if ui.color_edit_button_srgba(&mut self.color).changed() {
                    self.palette[self.active_palette] = self.color;
                }
                for i in 0..self.palette.len() {
                    let (rect, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), egui::Sense::click());
                    ui.painter().rect_filled(rect, CornerRadius::same(3), self.palette[i]);
                    if i == self.active_palette {
                        ui.painter().rect_stroke(
                            rect.expand(1.5),
                            CornerRadius::same(4),
                            Stroke::new(1.5_f32, Color32::WHITE),
                            StrokeKind::Outside,
                        );
                    }
                    let resp = resp.on_hover_text(format!("Color {} (key {})", i + 1, i + 1));
                    if resp.clicked() {
                        self.active_palette = i;
                        self.color = self.palette[i];
                    }
                }
                ui.separator();
                ui.checkbox(&mut self.fill_enabled, "Fill");
                if self.fill_enabled {
                    ui.color_edit_button_srgba(&mut self.fill_color);
                }
            });

            // Tabs.
            if !self.docs.is_empty() {
                let mut switch_to = None;
                let mut close_idx = None;
                ui.horizontal_wrapped(|ui| {
                    for i in 0..self.docs.len() {
                        let doc = &self.docs[i];
                        let label = format!("{}{}", doc.name, if doc.dirty { " *" } else { "" });
                        let size = (self.docs[i].base.width(), self.docs[i].base.height());
                        if ui
                            .selectable_label(i == self.active, label)
                            .on_hover_text(format!("{} \u{00d7} {}", size.0, size.1))
                            .clicked()
                        {
                            switch_to = Some(i);
                        }
                        if ui.small_button("x").on_hover_text("Close tab").clicked() {
                            close_idx = Some(i);
                        }
                        ui.separator();
                    }
                });
                if let Some(i) = switch_to {
                    self.switch_doc(i, ctx);
                }
                if let Some(i) = close_idx {
                    self.close_tab(i, ctx);
                }
            }
            ui.add_space(4.0);
        });
    }

    fn side_ui(&mut self, ctx: &Context) {
        let Some(idx) = self.active_index() else { return };
        if self.tool == Tool::Color {
            let mut look: Option<Look> = None;
            let mut apply = false;
            let mut reset = false;
            egui::SidePanel::right("waytator-color-panel")
                .resizable(false)
                .default_width(270.0)
                .show(ctx, |ui| {
                    ui.heading("Color");
                    ui.label("Adjust");
                    ui.add(egui::Slider::new(&mut self.adjust.brightness, -100.0..=100.0).text("Brightness"));
                    ui.add(egui::Slider::new(&mut self.adjust.contrast, -100.0..=100.0).text("Contrast"));
                    ui.add(egui::Slider::new(&mut self.adjust.saturation, -100.0..=100.0).text("Saturation"));
                    ui.add(egui::Slider::new(&mut self.adjust.warmth, -100.0..=100.0).text("Warmth"));
                    ui.add(egui::Slider::new(&mut self.adjust.tint, -100.0..=100.0).text("Tint"));
                    ui.add(egui::Slider::new(&mut self.adjust.hue, -180.0..=180.0).text("Hue"));
                    ui.separator();
                    ui.label("Looks");
                    ui.horizontal_wrapped(|ui| {
                        for l in Look::ALL {
                            if ui.button(l.label()).clicked() {
                                look = Some(l);
                            }
                        }
                    });
                    ui.separator();
                    ui.label("Effects");
                    ui.add(egui::Slider::new(&mut self.adjust.grayscale, 0.0..=100.0).text("Grayscale"));
                    ui.add(egui::Slider::new(&mut self.adjust.sepia, 0.0..=100.0).text("Sepia"));
                    ui.add(egui::Slider::new(&mut self.adjust.posterize, 0..=8).text("Posterize"));
                    ui.checkbox(&mut self.adjust.invert, "Invert");
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Apply").on_hover_text("Keep changes (Enter)").clicked() {
                            apply = true;
                        }
                        if ui.button("Reset").clicked() {
                            reset = true;
                        }
                    });
                    ui.add_space(6.0);
                    ui.label("Changes show live. Hold \\ to compare with the original.");
                    ui.label("Enter or Apply keeps them; Esc or Undo puts everything back.");
                });
            if let Some(l) = look {
                self.adjust.apply_look(l);
            }
            if reset {
                self.cancel_adjust();
            }
            if apply {
                self.commit_adjust_if_needed();
            }
        } else if self.tool == Tool::Transform {
            let mut action: Option<TransformAction> = None;
            egui::SidePanel::right("waytator-transform-panel")
                .resizable(false)
                .default_width(240.0)
                .show(ctx, |ui| {
                    ui.heading("Transform");
                    ui.label("Drag over the image to mark a crop, then press Crop.");
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Rotate left").clicked() {
                            action = Some(TransformAction::RotateCcw);
                        }
                        if ui.button("Rotate right").clicked() {
                            action = Some(TransformAction::RotateCw);
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Flip horizontal").clicked() {
                            action = Some(TransformAction::FlipH);
                        }
                        if ui.button("Flip vertical").clicked() {
                            action = Some(TransformAction::FlipV);
                        }
                    });
                    ui.separator();
                    let has_crop = self.docs.get(idx).and_then(|d| d.crop_rect).is_some();
                    ui.horizontal(|ui| {
                        if ui.add_enabled(has_crop, egui::Button::new("Crop")).on_hover_text("Enter").clicked() {
                            action = Some(TransformAction::Crop);
                        }
                        if ui.add_enabled(has_crop, egui::Button::new("Clear crop")).clicked() {
                            action = Some(TransformAction::ClearCrop);
                        }
                    });
                    if let Some(r) = self.docs.get(idx).and_then(|d| d.crop_rect) {
                        ui.label(format!("Crop: {:.0} \u{00d7} {:.0}", r.width(), r.height()));
                    }
                });
            if let Some(a) = action {
                self.apply_transform(idx, a);
            }
        }
    }

    fn status_ui(&mut self, ctx: &Context) {
        egui::TopBottomPanel::bottom("waytator-status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some(idx) = self.active_index() {
                    let doc = &self.docs[idx];
                    ui.label(format!(
                        "{} \u{00d7} {}  |  {:.0}%",
                        doc.base.width(),
                        doc.base.height(),
                        doc.zoom * 100.0
                    ));
                    ui.separator();
                }
                ui.label(self.tool.hint());
                if let Some((msg, at)) = &self.toast {
                    if at.elapsed() < Duration::from_secs(8) {
                        ui.separator();
                        ui.colored_label(Color32::from_rgb(255, 214, 102), msg);
                    }
                }
            });
        });
    }
}

impl WaytatorApp {
    fn text_edit_ui(&mut self, ctx: &Context) {
        let Some(mut sess) = self.text_edit.take() else { return };
        if sess.doc >= self.docs.len() {
            return;
        }
        let (pos, zoom, color, size) = match self.docs[sess.doc].shapes.get(sess.shape_idx).map(|s| &s.kind) {
            Some(ShapeKind::Text { pos, color, size, .. }) => (*pos, self.docs[sess.doc].zoom, *color, *size),
            _ => return,
        };
        let canvas = self
            .canvas_rect
            .unwrap_or_else(|| Rect::from_min_size(Pos2::ZERO, vec2(900.0, 600.0)));
        let doc = &self.docs[sess.doc];
        let screen = canvas.min + doc.pan + pos.to_vec2() * zoom;
        let font_px = (size * zoom).max(12.0);
        let area = egui::Area::new(egui::Id::new("waytator-text-editor"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen - vec2(3.0, 3.0))
            .show(ctx, |ui| {
                egui::Frame::default()
                    .fill(Color32::from_black_alpha(70))
                    .inner_margin(2.0)
                    .show(ui, |ui| {
                        let output = egui::TextEdit::multiline(&mut sess.buf)
                            .font(egui::FontId::proportional(font_px))
                            .text_color(color)
                            .frame(false)
                            .desired_width(240.0)
                            .desired_rows(1)
                            .show(ui);
                        if sess.just_started {
                            output.response.request_focus();
                        }
                    });
            });
        sess.just_started = false;
        let area_rect = area.response.rect;
        if let Some(shape) = self.docs[sess.doc].shapes.get_mut(sess.shape_idx) {
            if let ShapeKind::Text { text, .. } = &mut shape.kind {
                *text = sess.buf.clone();
            }
        }
        let (enter, esc, pressed, pointer) = ctx.input(|i| {
            (
                i.key_pressed(Key::Enter) && !i.modifiers.shift,
                i.key_pressed(Key::Escape),
                i.pointer.primary_pressed(),
                i.pointer.interact_pos(),
            )
        });
        let clicked_outside = pressed && pointer.map(|p| !area_rect.contains(p)).unwrap_or(false);
        if enter || clicked_outside {
            self.commit_text_buffer(sess, true);
        } else if esc {
            self.cancel_text_session(sess);
        } else {
            self.text_edit = Some(sess);
        }
    }
}

impl eframe::App for WaytatorApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // Intercept the window close request when there is unsaved work.
        if ctx.input(|i| i.viewport().close_requested()) && !self.confirm_close {
            if self.docs.iter().any(|d| d.dirty) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.confirm_close = true;
                ctx.request_repaint();
            } else {
                self.confirm_close = true;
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

        self.handle_shortcuts(ctx);
        self.ensure_textures(ctx);
        self.top_ui(ctx);
        self.side_ui(ctx);
        self.status_ui(ctx);

        let active = self.active_index();
        let mut dropped_on_canvas = false;
        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(Color32::from_rgb(21, 22, 26)))
            .show(ctx, |ui| {
                if let Some(idx) = active {
                    if idx < self.docs.len() {
                        let (resp, _) = ui.allocate_painter(ui.available_size(), egui::Sense::click_and_drag());
                        let canvas = resp.rect;
                        self.canvas_rect = Some(canvas);
                        self.handle_canvas_input(ui, idx, canvas, &resp);
                        self.draw_document(ui, idx, canvas);
                        return;
                    }
                }
                // Empty state / welcome screen.
                ui.add_space(100.0);
                ui.vertical_centered(|ui| {
                    ui.heading("waytator");
                    ui.label("Screenshot, annotate and edit images. Drop an image here or paste one with Ctrl+V.");
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let width = 620.0;
                        let avail = ui.available_width();
                        if avail > width {
                            ui.add_space((avail - width) / 2.0);
                        }
                        if ui.button("Open image").clicked() {
                            self.open_file_dialog(ctx);
                        }
                        if ui.button("Paste").clicked() {
                            self.paste_from_clipboard(ctx);
                        }
                        if ui.button("Screenshot area").clicked() {
                            self.do_capture(CaptureKind::Area, ctx);
                        }
                        if ui.button("Screenshot screen").clicked() {
                            self.do_capture(CaptureKind::Screen, ctx);
                        }
                        if ui.button("Screenshot all").clicked() {
                            self.do_capture(CaptureKind::All, ctx);
                        }
                    });
                });
                let _ = &mut dropped_on_canvas;
            });

        self.text_edit_ui(ctx);

        if self.confirm_close && self.docs.iter().any(|d| d.dirty) {
            self.close_modal(ctx);
        }

        // Keep repainting while a toast is visible so it expires on time.
        if let Some((_, at)) = &self.toast {
            let elapsed = at.elapsed();
            if elapsed < Duration::from_secs(8) {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }
    }
}



