#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod canvas;
mod capture;
mod colorpanel;
mod document;
mod icons;
mod overlay;
mod platform;
mod ui;

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use app::{InitialDoc, WaytatorApp};

const VERSION: &str = env!("CARGO_PKG_VERSION");

const USAGE: &str = "\
waytator - screenshot, annotate and edit images (native Windows port)

Usage:
  waytator [IMAGE]                 Open an image in the editor (or start empty)
  waytator -                       Read an image from piped stdin
  waytator --screenshot [MODE]     Take a screenshot: MODE is area (default), screen, or all
  waytator --record                Start or stop recording the desktop (needs ffmpeg on PATH)
  waytator --stop-recording        Stop a running recording, never start one

Options:
  --delay SECONDS                  Wait before taking a screenshot (0-300)
  --notify, --no-editor            Save and copy the screenshot without opening the editor
  --name NAME                      Base name for a screenshot or piped image
  --save-path PATH                 Save a piped image there without asking (or screenshot output)
  --no-copy                        Do not copy screenshots to the clipboard
  -h, --help                       Show this help
  -V, --version                    Show the version

In the editor:
  Tools      P pan, V select, C transform, B brush, H highlighter, E eraser,
             R rectangle, O circle, L line, A arrow, T text, U blur, K color
  Size       [ and ]          Colors  1 to 9
  File       Ctrl+O open, Ctrl+S save, Ctrl+Shift+S save as, Ctrl+V paste
  Export     Ctrl+C copy and close, Ctrl+Shift+C copy and keep open
  Edit       Ctrl+Z undo, Ctrl+Y redo, Delete remove selection, Esc cancel/close
  View       Wheel zoom, Ctrl+0 fit, Ctrl+1 100%, Space+drag or middle-drag pan

Waytator is licensed under GPL-3.0-or-later.
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum ShotMode {
    Area,
    Screen,
    All,
}

struct ShotArgs {
    mode: ShotMode,
    delay: u32,
    background: bool,
    save_path: Option<PathBuf>,
    name: Option<String>,
    copy: bool,
}

struct EditArgs {
    file: Option<PathBuf>,
    stdin: bool,
    /// True when `-` was passed explicitly, so an empty stdin is an error
    /// rather than an invitation to open the empty editor.
    explicit_stdin: bool,
    name: Option<String>,
    save_path: Option<PathBuf>,
}

enum Action {
    Help,
    Version,
    Edit(EditArgs),
    Screenshot(ShotArgs),
    Record { stop_only: bool },
}

fn expand_tilde(value: &str) -> PathBuf {
    let home = platform::home_dir();
    if value == "~" {
        return home;
    }
    if let Some(rest) = value.strip_prefix("~/").or_else(|| value.strip_prefix("~\\")) {
        return home.join(rest);
    }
    PathBuf::from(value)
}

fn parse_args(args: &[String]) -> Result<Action, String> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        return Ok(Action::Help);
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        return Ok(Action::Version);
    }
    if args.iter().any(|a| a == "--stop-recording") {
        if args.len() != 1 {
            return Err("--stop-recording takes no other arguments".to_string());
        }
        return Ok(Action::Record { stop_only: true });
    }

    let mut screenshot: Option<ShotMode> = None;
    let mut record = false;
    let mut delay: u32 = 0;
    let mut notify = false;
    let mut no_editor = false;
    let mut name: Option<String> = None;
    let mut save_path: Option<PathBuf> = None;
    let mut copy = true;
    let mut positionals: Vec<String> = Vec::new();
    let mut only_positionals = false;

    let mut i = 0;
    while i < args.len() {
        let raw = &args[i];
        if only_positionals {
            positionals.push(raw.clone());
            i += 1;
            continue;
        }
        if raw == "--" {
            only_positionals = true;
            i += 1;
            continue;
        }
        let (flag, inline) = match raw.split_once('=') {
            Some((a, b)) if a.starts_with("--") => (a, Some(b.to_string())),
            _ => (raw.as_str(), None),
        };
        match flag {
            "-h" | "--help" => return Ok(Action::Help),
            "-V" | "--version" => return Ok(Action::Version),
            "--screenshot" => {
                if let Some(v) = inline.clone() {
                    screenshot = Some(parse_shot_mode(&v)?);
                } else {
                    let mut mode = ShotMode::Area;
                    if i + 1 < args.len() && !args[i + 1].starts_with('-') {
                        mode = parse_shot_mode(&args[i + 1])?;
                        i += 1;
                    }
                    screenshot = Some(mode);
                }
            }
            "--record" => {
                record = true;
                // Accept and ignore an optional capture mode token for CLI parity.
                if i + 1 < args.len() && matches!(args[i + 1].as_str(), "area" | "screen" | "window" | "all") {
                    i += 1;
                }
            }
            "--delay" => {
                let v = take_value(args, &mut i, inline.clone(), "--delay")?;
                delay = v
                    .parse::<u32>()
                    .map_err(|_| format!("--delay needs a number of seconds, got '{v}'"))?
                    .min(300);
            }
            "--notify" => notify = true,
            "--no-editor" => no_editor = true,
            "--name" => name = Some(take_value(args, &mut i, inline.clone(), "--name")?),
            "--save-path" => {
                let v = take_value(args, &mut i, inline.clone(), "--save-path")?;
                save_path = Some(expand_tilde(&v));
            }
            "--no-copy" => copy = false,
            "-" => positionals.push("-".to_string()),
            _ if flag.starts_with('-') => return Err(format!("Unknown option: {flag}")),
            _ => positionals.push(raw.clone()),
        }
        i += 1;
    }

    if screenshot.is_some() && record {
        return Err("--screenshot and --record cannot be combined".to_string());
    }
    if record {
        return Ok(Action::Record { stop_only: false });
    }
    if let Some(mode) = screenshot {
        return Ok(Action::Screenshot(ShotArgs {
            mode,
            delay,
            background: notify || no_editor,
            save_path,
            name,
            copy,
        }));
    }

    if positionals.len() > 1 {
        return Err("Only one image can be opened at a time".to_string());
    }
    let file_arg = positionals.into_iter().next();
    let stdin_requested = match &file_arg {
        Some(f) if f == "-" => true,
        Some(_) => false,
        None => platform::stdin_is_piped(),
    };
    let explicit_stdin = matches!(&file_arg, Some(f) if f == "-");
    let file = match file_arg {
        Some(f) if f == "-" => None,
        Some(f) => Some(expand_tilde(&f)),
        None => None,
    };
    if save_path.is_some() {
        if let Some(f) = &file {
            let save = save_path.as_ref().unwrap().display();
            return Err(format!(
                "--save-path only works with stdin, try: waytator --save-path \"{save}\" < \"{}\"",
                f.display()
            ));
        }
        if !stdin_requested {
            return Err(
                "--save-path only works with stdin. To choose where screenshots go, use --screenshot --save-path PATH"
                    .to_string(),
            );
        }
        if name.is_some() {
            return Err("--save-path already names the file, remove --name".to_string());
        }
    }
    if let Some(p) = &save_path {
        if p.as_os_str().is_empty() {
            return Err("--save-path needs a file name".to_string());
        }
        if p.is_dir() || p.to_string_lossy().ends_with(['/', '\\']) {
            return Err("--save-path needs a file name, not a folder".to_string());
        }
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() && !parent.is_dir() {
                return Err(format!(
                    "--save-path names a folder that doesn't exist: {}",
                    parent.display()
                ));
            }
        }
    }
    Ok(Action::Edit(EditArgs {
        file,
        stdin: stdin_requested,
        explicit_stdin,
        name,
        save_path,
    }))
}

fn take_value(
    args: &[String],
    i: &mut usize,
    inline: Option<String>,
    flag_name: &str,
) -> Result<String, String> {
    if let Some(v) = inline {
        return Ok(v);
    }
    if *i + 1 < args.len() {
        *i += 1;
        Ok(args[*i].clone())
    } else {
        Err(format!("{flag_name} needs a value"))
    }
}

fn parse_shot_mode(value: &str) -> Result<ShotMode, String> {
    match value.to_ascii_lowercase().as_str() {
        "area" => Ok(ShotMode::Area),
        "screen" => Ok(ShotMode::Screen),
        "all" => Ok(ShotMode::All),
        "window" => Err("window capture is not implemented yet; use area, screen or all".to_string()),
        // Numeric monitor names from the Linux version are treated as the primary screen.
        _ => Err(format!(
            "unknown screenshot mode '{value}'; expected area, screen or all"
        )),
    }
}

fn file_display_name(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "image".to_string())
}

fn report_error(msg: &str, console: bool) {
    if console {
        eprintln!("waytator: {msg}");
    } else {
        platform::message_box("waytator", msg);
    }
}

fn load_app_icon() -> Option<Arc<egui::IconData>> {
    let bytes = include_bytes!("../assets/icon.png");
    let dynimg = image::load_from_memory(bytes).ok()?;
    let rgba = dynimg.to_rgba8();
    let (width, height) = (rgba.width(), rgba.height());
    Some(Arc::new(egui::IconData {
        rgba: rgba.into_raw().into(),
        width,
        height,
    }))
}

fn launch_editor(initial: Option<InitialDoc>, console: bool) -> i32 {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1120.0, 760.0])
        .with_min_inner_size([620.0, 420.0])
        .with_decorations(false)
        .with_resizable(true)
        .with_transparent(false)
        .with_title("waytator")
        .with_app_id("dev.faetalize.waytator.win");
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    match eframe::run_native(
        "waytator",
        options,
        Box::new(move |cc| Ok(Box::new(WaytatorApp::new(cc, initial)))),
    ) {
        Ok(()) => 0,
        Err(e) => {
            report_error(&format!("Could not start the editor UI: {e}"), console);
            1
        }
    }
}

fn run_screenshot(args: ShotArgs, console: bool) -> i32 {
    if args.delay > 0 {
        println!("Capturing in {} second{}...", args.delay, if args.delay == 1 { "" } else { "s" });
        std::thread::sleep(Duration::from_secs(args.delay as u64));
    }
    let result: Result<Option<image::RgbaImage>, String> = match args.mode {
        ShotMode::Area => capture::select_region_interactive().map(|opt| opt.map(|(img, _)| img)),
        ShotMode::Screen => capture::capture_primary().map(|(img, _, _)| Some(img)),
        ShotMode::All => capture::capture_virtual().map(|(img, _, _)| Some(img)),
    };
    let img = match result {
        Ok(Some(img)) => img,
        Ok(None) => return 0,
        Err(e) => {
            report_error(&format!("Screenshot failed: {e}"), console);
            return 1;
        }
    };
    let out_path = if let Some(p) = args.save_path {
        let p = if p.extension().is_none() { p.with_extension("png") } else { p };
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        p
    } else {
        let file = match &args.name {
            Some(n) => platform::with_default_ext(n, "png"),
            None => platform::default_screenshot_name(),
        };
        platform::screenshots_dir().join(file)
    };
    if let Err(e) = platform::save_rgba(&img, &out_path) {
        report_error(&format!("Could not save screenshot: {e}"), console);
        return 1;
    }
    let copied = if args.copy {
        platform::copy_image_to_clipboard(&img).is_ok()
    } else {
        false
    };
    println!(
        "Saved screenshot to {}{}",
        out_path.display(),
        if copied { " (copied to clipboard)" } else { "" }
    );
    if args.background {
        return 0;
    }
    launch_editor(
        Some(InitialDoc {
            image: img,
            name: file_display_name(&out_path),
            path: Some(out_path),
            dirty: false,
        }),
        console,
    )
}

fn run_edit(args: EditArgs, console: bool) -> i32 {
    let mut initial: Option<InitialDoc> = None;
    if let Some(file) = &args.file {
        if !file.exists() {
            report_error(&format!("No such file: {}", file.display()), console);
            return 1;
        }
        match image::open(file) {
            Ok(dynimg) => {
                initial = Some(InitialDoc {
                    image: dynimg.to_rgba8(),
                    name: file_display_name(file),
                    path: Some(file.clone()),
                    dirty: false,
                });
            }
            Err(e) => {
                report_error(&format!("Could not open {}: {e}", file.display()), console);
                return 1;
            }
        }
    } else if args.stdin {
        let mut buf = Vec::new();
        if let Err(e) = std::io::stdin().read_to_end(&mut buf) {
            report_error(&format!("Could not read stdin: {e}"), console);
            return 1;
        }
        if buf.is_empty() {
            if args.explicit_stdin {
                report_error("Nothing was piped on stdin", console);
                return 1;
            }
            // A launcher handed us an empty pipe; just start with an empty editor.
            return launch_editor(None, console);
        }
        match document::image_from_rgba_bytes(&buf) {
            Ok(img) => {
                let (name, path, dirty) = match &args.save_path {
                    Some(p) => (file_display_name(p), Some(p.clone()), true),
                    None => (
                        args.name.clone().unwrap_or_else(|| "Pasted image".to_string()),
                        None,
                        true,
                    ),
                };
                initial = Some(InitialDoc {
                    image: img,
                    name,
                    path,
                    dirty,
                });
            }
            Err(e) => {
                report_error(&e, console);
                return 1;
            }
        }
    }
    launch_editor(initial, console)
}

fn main() {
    capture::init_dpi_awareness();
    #[cfg(not(debug_assertions))]
    let console = platform::attach_parent_console();
    #[cfg(debug_assertions)]
    let console = true;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match parse_args(&args) {
        Err(e) => {
            report_error(&format!("{e}\n\nRun `waytator --help` for usage."), console);
            2
        }
        Ok(Action::Help) => {
            println!("{USAGE}");
            0
        }
        Ok(Action::Version) => {
            println!("waytator {VERSION}");
            0
        }
        Ok(Action::Screenshot(shot)) => run_screenshot(shot, console),
        Ok(Action::Edit(edit)) => run_edit(edit, console),
        Ok(Action::Record { stop_only }) => match platform::record_toggle(stop_only) {
            Ok(msg) => {
                println!("{msg}");
                0
            }
            Err(e) => {
                report_error(&e, console);
                1
            }
        },
    };
    std::process::exit(code);
}
