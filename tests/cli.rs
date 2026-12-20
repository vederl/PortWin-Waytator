use std::process::Command;

fn waytator() -> Command {
    Command::new(env!("CARGO_BIN_EXE_waytator"))
}

#[test]
fn version_prints_name_and_semver() {
    let out = waytator().arg("--version").output().expect("run --version");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.starts_with("waytator "), "unexpected version output: {text}");
    assert!(text.split_whitespace().nth(1).unwrap().contains('.'));
}

#[test]
fn help_lists_core_commands() {
    let out = waytator().arg("--help").output().expect("run --help");
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("--screenshot"));
    assert!(text.contains("--record"));
    assert!(text.contains("--stop-recording"));
    assert!(text.contains("Ctrl+S"));
}

#[test]
fn unknown_option_is_usage_error() {
    let out = waytator().arg("--definitely-not-an-option").output().expect("run");
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("Unknown option"));
}

#[test]
fn stop_recording_takes_no_other_arguments() {
    let out = waytator()
        .args(["--stop-recording", "--help"])
        .output()
        .expect("run");
    // --help wins, matching upstream's "help always gets the help" rule.
    assert!(out.status.success());
    let out = waytator()
        .args(["--stop-recording", "--name"])
        .output()
        .expect("run");
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("--stop-recording takes no other arguments"));
}

#[test]
fn screenshot_rejects_unknown_mode() {
    let out = waytator()
        .args(["--screenshot", "purple"])
        .output()
        .expect("run");
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("unknown screenshot mode 'purple'"),
        "unexpected stderr: {err}"
    );
}

#[test]
fn screenshot_rejects_bad_delay() {
    let out = waytator()
        .args(["--screenshot", "--delay", "soon"])
        .output()
        .expect("run");
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("--delay needs a number"));
}

#[test]
fn save_path_with_file_is_rejected() {
    let out = waytator()
        .args(["--save-path", "out.png", "input.png"])
        .output()
        .expect("run");
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("--save-path only works with stdin"));
}

#[test]
fn save_path_without_stdin_is_rejected() {
    // In CI stdin is not a terminal and may be empty; pass a terminal-like device
    // is not portable, so only assert on the message when the run is rejected.
    let out = waytator()
        .args(["--save-path", "out.png", "--", "-"])
        .output()
        .expect("run");
    // "-" reads stdin (empty in this test), so it fails before opening a window.
    assert!(!out.status.success());
}

#[test]
fn screenshot_with_record_is_rejected() {
    let out = waytator()
        .args(["--screenshot", "screen", "--record"])
        .output()
        .expect("run");
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("cannot be combined"));
}
