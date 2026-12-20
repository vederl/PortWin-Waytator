//! Windows screen capture and the interactive area-selection overlay.
//!
//! The overlay is a topmost Win32 popup covering the whole virtual desktop.
//! It paints a dimmed copy of the captured desktop, reveals the original
//! pixels inside the dragged rectangle, shows a pixel-exact magnifier and the
//! current size, and returns the chosen region in physical screen pixels.

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};

use image::RgbaImage;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const SM_XVIRTUALSCREEN: i32 = 76;
const SM_YVIRTUALSCREEN: i32 = 77;
const SM_CXVIRTUALSCREEN: i32 = 78;
const SM_CYVIRTUALSCREEN: i32 = 79;

const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_NCCREATE: u32 = 0x0081;
const WM_KEYDOWN: u32 = 0x0100;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONDOWN: u32 = 0x0204;

const VK_ESCAPE: usize = 0x1B;
const WS_POPUP: u32 = 0x8000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const CS_HREDRAW: u32 = 0x0002;
const CS_VREDRAW: u32 = 0x0001;
const SW_SHOW: i32 = 5;
const SRCCOPY: u32 = 0x00CC_0020;
const CAPTUREBLT: u32 = 0x4000_0000;
const COLORONCOLOR: i32 = 3;
const BI_RGB: u32 = 0;
const DIB_RGB_COLORS: u32 = 0;
const TRANSPARENT: i32 = 1;
const IDC_CROSS: usize = 32515;
const GWLP_USERDATA: i32 = -21;

static DPI_DONE: AtomicBool = AtomicBool::new(false);

/// Opt into per-monitor DPI awareness before any window or DC is created.
/// Without this, screen coordinates are virtualised and captures would come
/// out at the wrong scale on scaled displays.
pub fn init_dpi_awareness() {
    if DPI_DONE.swap(true, Ordering::SeqCst) {
        return;
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// A screen region in physical pixels. `x`/`y` are virtual-screen coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

pub fn virtual_screen() -> (i32, i32, i32, i32) {
    unsafe {
        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if w <= 0 || h <= 0 {
            (0, 0, GetSystemMetrics(0), GetSystemMetrics(1))
        } else {
            (x, y, w, h)
        }
    }
}

pub fn primary_screen() -> (i32, i32, i32, i32) {
    unsafe {
        let w = GetSystemMetrics(0);
        let h = GetSystemMetrics(1);
        (0, 0, w, h)
    }
}

fn bgra_from_rgba(img: &RgbaImage, dim: bool) -> Vec<u8> {
    let mut out = vec![0u8; img.as_raw().len()];
    let factor = if dim { 0.42f32 } else { 1.0 };
    for (src, dst) in img.as_raw().chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        dst[0] = (src[2] as f32 * factor) as u8;
        dst[1] = (src[1] as f32 * factor) as u8;
        dst[2] = (src[0] as f32 * factor) as u8;
        dst[3] = 0;
    }
    out
}

fn make_bitmap_info(w: i32, h: i32) -> BITMAPINFO {
    let mut bmi: BITMAPINFO = unsafe { zeroed() };
    bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = w;
    bmi.bmiHeader.biHeight = -h; // top-down
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    bmi
}

/// Grab a rectangle of the desktop (physical pixels) directly into RGBA.
pub fn capture_rect(x: i32, y: i32, w: u32, h: u32) -> Result<RgbaImage, String> {
    if w == 0 || h == 0 {
        return Err("Nothing to capture".into());
    }
    unsafe {
        let hdc_screen = GetDC(null_mut());
        if hdc_screen.is_null() {
            return Err("GetDC failed".into());
        }
        let hdc_mem = CreateCompatibleDC(hdc_screen);
        if hdc_mem.is_null() {
            ReleaseDC(null_mut(), hdc_screen);
            return Err("CreateCompatibleDC failed".into());
        }
        let bmi = make_bitmap_info(w as i32, h as i32);
        let mut bits: *mut c_void = null_mut();
        let hbmp = CreateDIBSection(
            hdc_mem,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits,
            null_mut(),
            0,
        );
        if hbmp.is_null() || bits.is_null() {
            DeleteDC(hdc_mem);
            ReleaseDC(null_mut(), hdc_screen);
            return Err("CreateDIBSection failed".into());
        }
        let old = SelectObject(hdc_mem, hbmp);
        let ok = BitBlt(
            hdc_mem,
            0,
            0,
            w as i32,
            h as i32,
            hdc_screen,
            x,
            y,
            SRCCOPY | CAPTUREBLT,
        );
        SelectObject(hdc_mem, old);
        let result = if ok == 0 {
            Err("BitBlt failed".into())
        } else {
            let len = (w as usize) * (h as usize) * 4;
            let slice = std::slice::from_raw_parts(bits as *const u8, len);
            let mut img = RgbaImage::new(w, h);
            for (dst, src) in img.as_mut().chunks_exact_mut(4).zip(slice.chunks_exact(4)) {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = 255;
            }
            Ok(img)
        };
        DeleteObject(hbmp as HGDIOBJ);
        DeleteDC(hdc_mem);
        ReleaseDC(null_mut(), hdc_screen);
        result
    }
}

/// Capture a single monitor (primary) with its virtual-screen origin.
pub fn capture_primary() -> Result<(RgbaImage, i32, i32), String> {
    let (x, y, w, h) = primary_screen();
    if w <= 0 || h <= 0 {
        return Err("No primary screen reported".into());
    }
    Ok((capture_rect(x, y, w as u32, h as u32)?, x, y))
}

/// Capture the whole virtual desktop (all monitors in one picture).
pub fn capture_virtual() -> Result<(RgbaImage, i32, i32), String> {
    let (x, y, w, h) = virtual_screen();
    if w <= 0 || h <= 0 {
        return Err("No screens reported".into());
    }
    Ok((capture_rect(x, y, w as u32, h as u32)?, x, y))
}

struct OverlayCtx {
    hwnd: HWND,
    w: i32,
    h: i32,
    _bmi: BITMAPINFO,
    hdc_orig: HDC,
    hbmp_orig: HBITMAP,
    hdc_dim: HDC,
    hbmp_dim: HBITMAP,
    framebuffer_dc: HDC,
    framebuffer_bmp: HBITMAP,
    dragging: bool,
    start: (i32, i32),
    cur: (i32, i32),
    has_cursor: bool,
    result: Option<(i32, i32, i32, i32)>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn paint_overlay(ctx: &OverlayCtx, hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    if hdc.is_null() {
        return;
    }
    let w = ctx.w;
    let h = ctx.h;

    // Double-buffered composition.
    let old_fb = SelectObject(ctx.framebuffer_dc, ctx.framebuffer_bmp);
    BitBlt(ctx.framebuffer_dc, 0, 0, w, h, ctx.hdc_dim, 0, 0, SRCCOPY);

    let (sx, sy, sw, sh) = if ctx.dragging {
        let x0 = ctx.start.0.min(ctx.cur.0).max(0);
        let y0 = ctx.start.1.min(ctx.cur.1).max(0);
        let x1 = ctx.start.0.max(ctx.cur.0).min(w);
        let y1 = ctx.start.1.max(ctx.cur.1).min(h);
        (x0, y0, x1 - x0, y1 - y0)
    } else {
        (0, 0, 0, 0)
    };

    if sw > 0 && sh > 0 {
        BitBlt(ctx.framebuffer_dc, sx, sy, sw, sh, ctx.hdc_orig, sx, sy, SRCCOPY);
        // Bright two-pixel frame and corner ticks around the selection.
        let pen = CreatePen(PS_SOLID, 2, rgb(255, 255, 255));
        let old_pen = SelectObject(ctx.framebuffer_dc, pen);
        let null_brush = GetStockObject(NULL_BRUSH);
        let old_brush = SelectObject(ctx.framebuffer_dc, null_brush);
        Rectangle(ctx.framebuffer_dc, sx - 1, sy - 1, sx + sw + 1, sy + sh + 1);
        let inner_pen = CreatePen(PS_SOLID, 1, rgb(0, 120, 215));
        let old_pen2 = SelectObject(ctx.framebuffer_dc, inner_pen);
        Rectangle(ctx.framebuffer_dc, sx, sy, sx + sw, sy + sh);
        SelectObject(ctx.framebuffer_dc, old_pen2);
        DeleteObject(inner_pen as HGDIOBJ);
        SelectObject(ctx.framebuffer_dc, old_brush);
        SelectObject(ctx.framebuffer_dc, old_pen);
        DeleteObject(pen as HGDIOBJ);
    }

    // Size badge near the selection (or near the cursor while dragging).
    if ctx.dragging && sw > 0 && sh > 0 {
        let label = format!("{sw} \u{00d7} {sh}");
        let wlabel = label.encode_utf16().collect::<Vec<u16>>();
        let font = CreateFontW(
            -16,
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            wide("Segoe UI").as_ptr(),
        );
        let old_font = SelectObject(ctx.framebuffer_dc, font as HGDIOBJ);
        let text_w = (label.chars().count() as i32) * 8 + 12;
        let box_x = sx.clamp(0, (w - text_w).max(0));
        let box_y = if sy > 28 { sy - 26 } else { (sy + 6).min(h - 26) };
        let rect = RECT {
            left: box_x,
            top: box_y,
            right: box_x + text_w,
            bottom: box_y + 22,
        };
        let brush = CreateSolidBrush(rgb(20, 22, 28));
        FillRect(ctx.framebuffer_dc, &rect, brush);
        DeleteObject(brush as HGDIOBJ);
        SetBkMode(ctx.framebuffer_dc, TRANSPARENT);
        SetTextColor(ctx.framebuffer_dc, rgb(255, 255, 255));
        TextOutW(
            ctx.framebuffer_dc,
            box_x + 6,
            box_y + 3,
            wlabel.as_ptr(),
            wlabel.len() as i32,
        );
        SelectObject(ctx.framebuffer_dc, old_font);
        DeleteObject(font as HGDIOBJ);
    }

    // Pixel magnifier next to the cursor.
    if ctx.has_cursor && !ctx.dragging {
        let cx = ctx.cur.0;
        let cy = ctx.cur.1;
        let lens_w = 150;
        let lens_h = 110;
        let zoom = 5;
        let src_w = lens_w / zoom;
        let src_h = lens_h / zoom;
        let mut lx = cx + 22;
        let mut ly = cy + 22;
        if lx + lens_w > w - 4 {
            lx = cx - lens_w - 22;
        }
        if ly + lens_h > h - 4 {
            ly = cy - lens_h - 22;
        }
        lx = lx.max(4);
        ly = ly.max(4);
        let src_x = (cx - src_w / 2).clamp(0, (w - src_w).max(0));
        let src_y = (cy - src_h / 2).clamp(0, (h - src_h).max(0));
        SetStretchBltMode(ctx.framebuffer_dc, COLORONCOLOR);
        StretchBlt(
            ctx.framebuffer_dc,
            lx,
            ly,
            lens_w,
            lens_h,
            ctx.hdc_orig,
            src_x,
            src_y,
            src_w,
            src_h,
            SRCCOPY,
        );
        // Border and crosshair.
        let border = CreatePen(PS_SOLID, 2, rgb(255, 255, 255));
        let old_pen = SelectObject(ctx.framebuffer_dc, border);
        let old_brush = SelectObject(ctx.framebuffer_dc, GetStockObject(NULL_BRUSH));
        Rectangle(ctx.framebuffer_dc, lx - 1, ly - 1, lx + lens_w + 1, ly + lens_h + 1);
        // Highlight the pixel under the cursor.
        let px = lx + (cx - src_x) * zoom;
        let py = ly + (cy - src_y) * zoom;
        let pen = CreatePen(PS_SOLID, 1, rgb(255, 64, 64));
        let old_pen2 = SelectObject(ctx.framebuffer_dc, pen);
        Rectangle(ctx.framebuffer_dc, px, py, px + zoom, py + zoom);
        SelectObject(ctx.framebuffer_dc, old_pen2);
        DeleteObject(pen as HGDIOBJ);
        SelectObject(ctx.framebuffer_dc, old_brush);
        SelectObject(ctx.framebuffer_dc, old_pen);
        DeleteObject(border as HGDIOBJ);
    }

    // Crosshair lines outside drag, subtle so the screen remains readable.
    if !ctx.dragging && ctx.has_cursor {
        let pen = CreatePen(PS_DOT, 1, rgb(220, 220, 220));
        let old_pen = SelectObject(ctx.framebuffer_dc, pen);
        // Dotted pens need a transparent background; harmless either way.
        SetBkMode(ctx.framebuffer_dc, TRANSPARENT);
        let _ = MoveToEx(ctx.framebuffer_dc, ctx.cur.0, 0, null_mut());
        let _ = LineTo(ctx.framebuffer_dc, ctx.cur.0, h);
        let _ = MoveToEx(ctx.framebuffer_dc, 0, ctx.cur.1, null_mut());
        let _ = LineTo(ctx.framebuffer_dc, w, ctx.cur.1);
        SelectObject(ctx.framebuffer_dc, old_pen);
        DeleteObject(pen as HGDIOBJ);
    }

    BitBlt(hdc, 0, 0, w, h, ctx.framebuffer_dc, 0, 0, SRCCOPY);
    SelectObject(ctx.framebuffer_dc, old_fb);
    EndPaint(hwnd, &ps);
}

fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

unsafe extern "system" fn overlay_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = lparam as *const CREATESTRUCTW;
            if !cs.is_null() {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*cs).lpCreateParams as isize);
            }
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        WM_ERASEBKGND => return 1,
        _ => {}
    }

    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayCtx;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let ctx = &mut *ptr;
    match msg {
        WM_PAINT => {
            paint_overlay(ctx, hwnd);
            0
        }
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE {
                ctx.result = None;
                DestroyWindow(hwnd);
            }
            0
        }
        WM_LBUTTONDOWN => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            ctx.dragging = true;
            ctx.start = (x, y);
            ctx.cur = (x, y);
            ctx.has_cursor = true;
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_MOUSEMOVE => {
            let x = (lparam & 0xFFFF) as i16 as i32;
            let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            ctx.cur = (x, y);
            ctx.has_cursor = true;
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_LBUTTONUP => {
            if ctx.dragging {
                let x = (lparam & 0xFFFF) as i16 as i32;
                let y = ((lparam >> 16) & 0xFFFF) as i16 as i32;
                ctx.cur = (x, y);
                let x0 = ctx.start.0.min(x).max(0);
                let y0 = ctx.start.1.min(y).max(0);
                let x1 = ctx.start.0.max(x).min(ctx.w);
                let y1 = ctx.start.1.max(y).min(ctx.h);
                if x1 - x0 >= 2 && y1 - y0 >= 2 {
                    ctx.result = Some((x0, y0, x1 - x0, y1 - y0));
                    ctx.dragging = false;
                    DestroyWindow(hwnd);
                } else {
                    ctx.dragging = false;
                    InvalidateRect(hwnd, null(), 0);
                }
            }
            0
        }
        WM_RBUTTONDOWN | WM_CLOSE => {
            ctx.result = None;
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn create_memory_dib(hdc_screen: HDC, w: i32, h: i32, bgra: &[u8]) -> Result<(HDC, HBITMAP), String> {
    let hdc = CreateCompatibleDC(hdc_screen);
    if hdc.is_null() {
        return Err("CreateCompatibleDC failed".into());
    }
    let bmi = make_bitmap_info(w, h);
    let mut bits: *mut c_void = null_mut();
    let hbmp = CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if hbmp.is_null() || bits.is_null() {
        DeleteDC(hdc);
        return Err("CreateDIBSection failed".into());
    }
    SelectObject(hdc, hbmp);
    if bgra.len() >= (w as usize) * (h as usize) * 4 {
        std::ptr::copy_nonoverlapping(bgra.as_ptr(), bits as *mut u8, (w as usize) * (h as usize) * 4);
    }
    Ok((hdc, hbmp))
}

/// Show the full-desktop selection overlay. Returns the cropped pixels and
/// the selected region in physical screen coordinates, or `None` when
/// cancelled (Esc / right click).
pub fn select_region_interactive() -> Result<Option<(RgbaImage, Region)>, String> {
    let (img, origin_x, origin_y) = capture_virtual()?;
    let w = img.width() as i32;
    let h = img.height() as i32;
    let orig_bgra = bgra_from_rgba(&img, false);
    let dim_bgra = bgra_from_rgba(&img, true);

    unsafe {
        let hinstance = GetModuleHandleW(null());
        let class_name = wide("WaytatorRegionOverlay");
        let wc: WNDCLASSW = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(overlay_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_CROSS as *const u16),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        let _ = RegisterClassW(&wc);

        let hdc_screen = GetDC(null_mut());
        if hdc_screen.is_null() {
            return Err("GetDC failed".into());
        }
        let (hdc_orig, hbmp_orig) = create_memory_dib(hdc_screen, w, h, &orig_bgra)?;
        let (hdc_dim, hbmp_dim) = create_memory_dib(hdc_screen, w, h, &dim_bgra)?;
        let framebuffer_dc = CreateCompatibleDC(hdc_screen);
        let framebuffer_bmp = CreateCompatibleBitmap(hdc_screen, w, h);
        SelectObject(framebuffer_dc, framebuffer_bmp);

        let mut ctx = Box::new(OverlayCtx {
            hwnd: null_mut(),
            w,
            h,
            _bmi: make_bitmap_info(w, h),
            hdc_orig,
            hbmp_orig,
            hdc_dim,
            hbmp_dim,
            framebuffer_dc,
            framebuffer_bmp,
            dragging: false,
            start: (0, 0),
            cur: (0, 0),
            has_cursor: false,
            result: None,
        });

        let (vx, vy, _, _) = virtual_screen();
        let title = wide("waytator screenshot");
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_VISIBLE,
            vx,
            vy,
            w,
            h,
            null_mut(),
            null_mut(),
            hinstance,
            &*ctx as *const OverlayCtx as *const c_void,
        );
        if hwnd.is_null() {
            let _ = DeleteDC(hdc_orig);
            let _ = DeleteObject(hbmp_orig as HGDIOBJ);
            let _ = DeleteDC(hdc_dim);
            let _ = DeleteObject(hbmp_dim as HGDIOBJ);
            let _ = DeleteDC(framebuffer_dc);
            let _ = DeleteObject(framebuffer_bmp as HGDIOBJ);
            ReleaseDC(null_mut(), hdc_screen);
            return Err("CreateWindowEx failed for selection overlay".into());
        }
        ctx.hwnd = hwnd;
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        SetForegroundWindow(hwnd);
        SetFocus(hwnd);

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Cleanup GDI objects.
        DeleteObject(ctx.hbmp_orig as HGDIOBJ);
        DeleteObject(ctx.hbmp_dim as HGDIOBJ);
        DeleteObject(ctx.framebuffer_bmp as HGDIOBJ);
        DeleteDC(ctx.hdc_orig);
        DeleteDC(ctx.hdc_dim);
        DeleteDC(ctx.framebuffer_dc);
        ReleaseDC(null_mut(), hdc_screen);

        let result = ctx.result.and_then(|(sx, sy, sw, sh)| {
            if sx < 0 || sy < 0 || sx + sw > w || sy + sh > h || sw <= 0 || sh <= 0 {
                return None;
            }
            let cropped = image::imageops::crop_imm(&img, sx as u32, sy as u32, sw as u32, sh as u32).to_image();
            Some((
                cropped,
                Region {
                    x: origin_x + sx,
                    y: origin_y + sy,
                    w: sw as u32,
                    h: sh as u32,
                },
            ))
        });
        Ok(result)
    }
}
