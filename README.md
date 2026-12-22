# Waytator for Windows

A native Windows port of [waytator](https://github.com/adewale/waytator) — a small screenshot, annotation and image editing app that lives in a single window and is driven from the keyboard.

Ported by https://github.com/vederl

The original app is Linux-only (GTK4 / libadwaita / Wayland / PipeWire). This port keeps the same tools, shortcuts, colour palette, default folders and command line interface, and reimplements them with Rust, `eframe`/`egui`, Win32 GDI screen capture and the Windows clipboard.

Licensed under GPL-3.0-or-later, same as upstream.

## Features

- **Screenshots** — select an area with a full-screen overlay (dimmed background, magnifier, live size badge, `Esc` or right-click cancels), the primary screen, or every monitor joined into one image. Per-monitor DPI aware (PerMonitorV2).
- **Editor** — tabbed, drag & drop, open/save/save as (PNG, JPEG, BMP, GIF, WebP, TIFF), paste from and copy to the clipboard.
- **Annotation tools** — Pan `P`, Select `V`, Transform/Crop `C`, Brush `B`, Highlighter `H`, Eraser `E`, Rectangle `R`, Circle `O`, Line `L`, Arrow `A`, Text `T`, Blur (mosaic) `U`, Color adjustments `K`.
- **Shape styling** — 9-slot colour palette (`1`–`9`), size slider or `[` / `]`, optional fill colour for rectangles and circles, `Shift` constrains rectangles/circles to squares, lines to 45° steps and crops to a square.
- **Select tool** — click a shape to select it, drag to move it, double-click text to edit it, `Delete` removes it.
- **Color tool** — live preview of brightness, contrast, saturation, warmth, tint, hue, looks (Vivid, Warm, Cool, Fade, Noir, Sepia), grayscale, sepia, invert and posterize. Hold `\` to compare with the original, `Enter` applies, `Esc`/Undo cancels.
- **Transform tool** — rotate left/right, flip horizontally/vertically, drag a crop rectangle and press `Crop`.
- **History** — undo/redo (`Ctrl+Z`, `Ctrl+Y`, `Ctrl+Shift+Z`) with 64 steps.
- **Screen recording** — `--record` or the Record button starts/stops a desktop capture through `ffmpeg`'s `gdigrab` input. Output is written fragmented so the MP4 stays playable when recording is stopped.
- **Files** — screenshots go to `%USERPROFILE%\Pictures\Screenshots`, recordings to `%USERPROFILE%\Videos\Screencasts`, named `Screenshot from YYYY-MM-DD HH-MM-SS.png` like upstream. A screenshot is copied to the clipboard by default.

## Not implemented (compared to upstream)

- **Video editing** — opening video files shows a message; only images are edited.
- **OCR** — no text recognition (the `G` shortcut reports that it is unavailable).
- **Window and monitor-number capture modes** — `--screenshot` supports `area`, `screen` and `all`; `window` is rejected with a message. Per-monitor selection is replaced by "all".
- **PipeWire-specific capture** and **GNOME/KDE portal dialogs** are not applicable; recording uses `ffmpeg -f gdigrab -i desktop` and requires `ffmpeg` on `PATH`.

## Build

Requirements: Rust stable with the MSVC toolchain (`x86_64-pc-windows-msvc`). No GTK, Meson or other system libraries are needed.

```powershell
cargo build --release
# executable: target\release\waytator.exe
```

or run the helper script:

```powershell
.\scripts\build.ps1   # writes dist\waytator.exe
```

Run tests:

```powershell
cargo test
```

## Usage

```text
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
  -h, --help                       Show help
  -V, --version                    Show the version
```

Examples:

```powershell
waytator --screenshot area                 # select a region, edit it
waytator --screenshot all --no-editor      # save + copy every monitor, stay headless
waytator --record                          # start recording; run again to stop
waytator screenshot.png                    # open a file
Get-Content pic.png -AsByteStream -Raw | waytator --save-path out.png
ffmpeg -i clip.mp4 -frames:v 1 -f image2pipe -vcodec png - | waytator -
```

### Editor shortcuts

| Keys | Action |
| --- | --- |
| `P` `V` `C` `B` `H` `E` `R` `O` `L` `A` `T` `U` `K` | Pan, Select, Transform, Brush, Highlighter, Eraser, Rectangle, Circle, Line, Arrow, Text, Blur, Color |
| `[` / `]` | Decrease / increase brush size |
| `1`–`9` | Pick a palette colour |
| `\` (hold) | Compare with the original (Color tool) |
| `Ctrl+O` / `Ctrl+V` | Open file / paste image |
| `Ctrl+S` / `Ctrl+Shift+S` | Save / Save as |
| `Ctrl+C` / `Ctrl+Shift+C` | Copy and close / copy and keep open |
| `Ctrl+Z` / `Ctrl+Y` / `Ctrl+Shift+Z` | Undo / redo |
| `Delete` | Remove the selected shape |
| `Enter` | Apply colour adjustment / crop, finish text |
| `Esc` | Cancel crop, adjustment, selection or text; closes the window when nothing is pending |
| Wheel, `Ctrl+0`, `Ctrl+1`, `Ctrl+±` | Zoom around the cursor, fit, 100%, zoom in/out |
| `Space`+drag, middle-drag, Pan tool | Pan the canvas |

`Shift` while drawing constrains shapes. Dragging a new shape or moving a selection pushes one undo step.

## Project layout

```text
src/
  main.rs       command line parsing, screenshot/record flows, editor launch
  app.rs        editor state, tools, colour pipeline, file actions, undo/redo, shortcuts
  overlay.rs    floating overlay: top bar pills, zoom pill, bottom dock, menus, dialogs
  colorpanel.rs Color tool panel: Adjust dials, Looks strip, Effects, value ruler
  ui.rs         shared overlay primitives: translucent pills, buttons, menus
  icons.rs      embedded pre-rasterised UI icons
  canvas.rs     canvas input (pointer tools, crop, pan, zoom) and shape preview rendering
  document.rs   document model, software renderer for export, colour adjustment, transforms
  capture.rs    Win32 GDI screen capture and the interactive region overlay
  platform.rs   paths, timestamps, clipboard, console attachment, ffmpeg recording
tests/
  cli.rs        command line behaviour tests
```

The editor preview and the exported image share one document model: `document.rs` renders shapes, mosaic blur, text and colour adjustments into pixels for saving/copying, while `canvas.rs` draws the same shapes with egui primitives for a live preview.

## Notes

- Release builds use the Windows GUI subsystem, so launching from Explorer does not flash a console. When started from a terminal with arguments, the process attaches to the parent console to print its output.
- The app is per-monitor DPI aware; the selection overlay and the editor are laid out in physical pixels on every display.

## License

GPL-3.0-or-later. See [LICENSE](LICENSE). Waytator is originally by Adéwale (upstream project); this Windows port is ported by https://github.com/vederl.
