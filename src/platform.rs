//! Windows integration helpers: folder locations, timestamps, console
//! attachment, message boxes and screen recording via ffmpeg (gdigrab).

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::{
    OpenProcess, TerminateProcess, PROCESS_TERMINATE,
};
use windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn message_box(title: &str, text: &str) {
    unsafe {
        let t = wide(title);
        let x = wide(text);
        MessageBoxW(
            std::ptr::null_mut(),
            x.as_ptr(),
            t.as_ptr(),
            0x0000_0010, // MB_ICONERROR
        );
    }
}

#[allow(dead_code)]
pub fn info_box(title: &str, text: &str) {
    unsafe {
        let t = wide(title);
        let x = wide(text);
        MessageBoxW(std::ptr::null_mut(), x.as_ptr(), t.as_ptr(), 0x0000_0040);
    }
}

/// Release builds use the Windows GUI subsystem so no console flashes up when
/// launched from Explorer. For CLI use we attach to the parent terminal and
/// rebind stdout/stderr so `println!` reaches it.
#[allow(dead_code)]
pub fn attach_parent_console() -> bool {
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn AttachConsole(dw_process_id: u32) -> i32;
            fn SetStdHandle(n_std_handle: u32, h_handle: *mut c_void) -> i32;
            fn GetStdHandle(n_std_handle: u32) -> *mut c_void;
            fn GetFileType(h_file: *mut c_void) -> u32;
        }
        const INVALID_HANDLE_VALUE: isize = -1;
        const FILE_TYPE_UNKNOWN: u32 = 0;
        let handle_usable = |h: *mut c_void| -> bool {
            !h.is_null() && h as isize != INVALID_HANDLE_VALUE && GetFileType(h) != FILE_TYPE_UNKNOWN
        };
        #[link(name = "kernel32")]
        extern "system" {
            fn CreateFileW(
                lp_file_name: *const u16,
                dw_desired_access: u32,
                dw_share_mode: u32,
                lp_security_attributes: *mut c_void,
                dw_creation_disposition: u32,
                dw_flags_and_attributes: u32,
                h_template_file: *mut c_void,
            ) -> *mut c_void;
        }
        let attached = AttachConsole(0xFFFF_FFFF) != 0;
        if attached {
            // Keep any inherited/redirected stdout or stderr (pipes, files); only
            // bind to the console output when the handle is unusable.
            for std_handle in [0xFFFF_FFF5u32, 0xFFFF_FFF4u32] {
                if handle_usable(GetStdHandle(std_handle)) {
                    continue;
                }
                let name_w: Vec<u16> = "CONOUT$\0".encode_utf16().collect();
                let h = CreateFileW(
                    name_w.as_ptr(),
                    0x8000_0000 | 0x4000_0000,
                    0x0000_0003,
                    std::ptr::null_mut(),
                    3,
                    0,
                    std::ptr::null_mut(),
                );
                if h as isize != INVALID_HANDLE_VALUE && !h.is_null() {
                    SetStdHandle(std_handle, h);
                }
            }
        }
        attached
            || handle_usable(GetStdHandle(0xFFFF_FFF5u32))
            || handle_usable(GetStdHandle(0xFFFF_FFF4u32))
    }
}

/// True when standard input is a pipe or a redirected file (so an image may be
/// arriving on stdin). A GUI-subsystem process launched from Explorer has no
/// stdin handle at all; that must count as "interactive", not as piped input.
pub fn stdin_is_piped() -> bool {
    unsafe {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetStdHandle(n_std_handle: u32) -> *mut c_void;
            fn GetFileType(h_file: *mut c_void) -> u32;
        }
        const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6; // -10 as u32
        const FILE_TYPE_DISK: u32 = 1;
        const FILE_TYPE_PIPE: u32 = 3;
        let h = GetStdHandle(STD_INPUT_HANDLE);
        if h.is_null() || h as isize == -1 {
            return false;
        }
        let t = GetFileType(h);
        t == FILE_TYPE_PIPE || t == FILE_TYPE_DISK
    }
}

/// Save an RGBA image, picking the encoder from the file extension.
pub fn save_rgba(img: &image::RgbaImage, path: &Path) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_else(|| "png".to_string());
    let res = match ext.as_str() {
        "jpg" | "jpeg" => {
            // JPEG has no alpha; flatten over white.
            let mut rgb = image::RgbImage::new(img.width(), img.height());
            for (dst, src) in rgb.pixels_mut().zip(img.pixels()) {
                let a = src[3] as f32 / 255.0;
                dst[0] = (src[0] as f32 * a + 255.0 * (1.0 - a)).round() as u8;
                dst[1] = (src[1] as f32 * a + 255.0 * (1.0 - a)).round() as u8;
                dst[2] = (src[2] as f32 * a + 255.0 * (1.0 - a)).round() as u8;
            }
            image::DynamicImage::ImageRgb8(rgb).save_with_format(path, image::ImageFormat::Jpeg)
        }
        "bmp" => image::DynamicImage::ImageRgba8(img.clone()).save_with_format(path, image::ImageFormat::Bmp),
        "gif" => image::DynamicImage::ImageRgba8(img.clone()).save_with_format(path, image::ImageFormat::Gif),
        "webp" => image::DynamicImage::ImageRgba8(img.clone()).save_with_format(path, image::ImageFormat::WebP),
        "tif" | "tiff" => image::DynamicImage::ImageRgba8(img.clone()).save_with_format(path, image::ImageFormat::Tiff),
        _ => image::DynamicImage::ImageRgba8(img.clone()).save_with_format(path, image::ImageFormat::Png),
    };
    res.map_err(|e| format!("Could not write {}: {e}", path.display()))
}

/// Put an RGBA image on the Windows clipboard.
pub fn copy_image_to_clipboard(img: &image::RgbaImage) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| format!("Clipboard unavailable: {e}"))?;
    let data = arboard::ImageData {
        width: img.width() as usize,
        height: img.height() as usize,
        bytes: std::borrow::Cow::Owned(img.as_raw().clone()),
    };
    clipboard
        .set_image(data)
        .map_err(|e| format!("Could not copy image: {e}"))
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| home_dir().join("AppData").join("Local"))
}

pub fn app_data_dir() -> PathBuf {
    let dir = local_app_data().join("waytator");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn screenshots_dir() -> PathBuf {
    let dir = home_dir().join("Pictures").join("Screenshots");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

pub fn recordings_dir() -> PathBuf {
    let dir = home_dir().join("Videos").join("Screencasts");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Local time as (year, month, day, hour, minute, second).
pub fn local_time() -> (u16, u16, u16, u16, u16, u16) {
    unsafe {
        let mut st = std::mem::zeroed();
        GetLocalTime(&mut st);
        (
            st.wYear,
            st.wMonth,
            st.wDay,
            st.wHour,
            st.wMinute,
            st.wSecond,
        )
    }
}

/// `Screenshot from 2026-12-20 14-05-09.png`, matching upstream's default.
pub fn default_screenshot_name() -> String {
    let (y, mo, d, h, mi, s) = local_time();
    format!("Screenshot from {y:04}-{mo:02}-{d:02} {h:02}-{mi:02}-{s:02}.png")
}

pub fn default_recording_name() -> String {
    let (y, mo, d, h, mi, s) = local_time();
    format!("Recording from {y:04}-{mo:02}-{d:02} {h:02}-{mi:02}-{s:02}.mp4")
}

/// Turn a user supplied base name into a file name with an extension.
pub fn with_default_ext(name: &str, ext: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return format!("Screenshot.{ext}");
    }
    if Path::new(trimmed).extension().is_some() {
        trimmed.to_string()
    } else {
        format!("{trimmed}.{ext}")
    }
}

// ---------------------------------------------------------------------------
// Screen recording through ffmpeg's gdigrab input.
// ---------------------------------------------------------------------------

struct RecordingState {
    pid: u32,
    path: PathBuf,
}

fn state_path() -> PathBuf {
    app_data_dir().join("recording.txt")
}

fn read_state() -> Option<RecordingState> {
    let text = std::fs::read_to_string(state_path()).ok()?;
    let mut lines = text.lines();
    let pid: u32 = lines.next()?.trim().parse().ok()?;
    let path = PathBuf::from(lines.next()?.trim());
    Some(RecordingState { pid, path })
}

fn process_alive(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(0x1000, 0, pid); // PROCESS_QUERY_LIMITED_INFORMATION
        if h.is_null() {
            return false;
        }
        let mut code: u32 = 0;
        let ok = windows_sys::Win32::System::Threading::GetExitCodeProcess(h, &mut code);
        CloseHandle(h);
        ok != 0 && code == 259 // STILL_ACTIVE
    }
}

fn kill_process(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return false;
        }
        let ok = TerminateProcess(h, 1);
        CloseHandle(h);
        ok != 0
    }
}

/// True while the ffmpeg recording process recorded in the state file is alive.
pub fn recording_running() -> bool {
    if let Some(state) = read_state() {
        if process_alive(state.pid) {
            return true;
        }
        let _ = std::fs::remove_file(state_path());
    }
    false
}

fn ffmpeg_version() -> Option<String> {
    let out = Command::new("ffmpeg")
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags_no_window()
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.lines().next().unwrap_or("ffmpeg").trim().to_string())
}

use std::os::windows::process::CommandExt;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

trait CommandExtNoWindow {
    fn creation_flags_no_window(&mut self) -> &mut Self;
}

impl CommandExtNoWindow for Command {
    fn creation_flags_no_window(&mut self) -> &mut Self {
        self.creation_flags(CREATE_NO_WINDOW)
    }
}

/// Start recording the whole desktop, or stop one that is already running.
/// `--record` toggles; `--stop-recording` only stops.
pub fn record_toggle(stop_only: bool) -> Result<String, String> {
    if let Some(state) = read_state() {
        if process_alive(state.pid) {
            // Both --record (toggle) and --stop-recording stop a running capture.
            let _ = kill_process(state.pid);
            // Give the OS a moment to flush file handles.
            std::thread::sleep(std::time::Duration::from_millis(300));
            let _ = std::fs::remove_file(state_path());
            if state.path.exists() {
                return Ok(format!(
                    "Recording stopped and saved to {}",
                    state.path.display()
                ));
            }
            return Ok(format!(
                "Recording stopped (file was not written to {})",
                state.path.display()
            ));
        }
        // Stale state: clear it.
        let _ = std::fs::remove_file(state_path());
        if stop_only {
            return Ok("No recording is running".into());
        }
    } else if stop_only {
        return Ok("No recording is running".into());
    }

    let Some(version) = ffmpeg_version() else {
        return Err(
            "ffmpeg was not found on PATH. Install ffmpeg (for example with winget install ffmpeg) to record the screen."
                .into(),
        );
    };
    let _ = version;
    let path = recordings_dir().join(default_recording_name());
    let mut child = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "gdigrab",
            "-framerate",
            "30",
            "-i",
            "desktop",
            "-c:v",
            "libx264",
            "-preset",
            "veryfast",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+frag_keyframe+empty_moov",
            "-y",
        ])
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Could not start ffmpeg: {e}"))?;

    // Give ffmpeg a moment to fail on bad arguments before reporting success.
    std::thread::sleep(std::time::Duration::from_millis(500));
    if let Ok(Some(status)) = child.try_wait() {
        return Err(format!("ffmpeg exited immediately with status {status}"));
    }
    let _ = std::fs::write(state_path(), format!("{}\n{}", child.id(), path.display()));
    Ok(format!("Recording to {}", path.display()))
}
