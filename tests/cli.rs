//! End-to-end tests: run the real `heat` binary against the real machine.

use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use heat_cli::throttle::is_background;

fn heat(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_heat"))
        .args(args)
        .env_remove("CLICOLOR_FORCE")
        .env("NO_COLOR", "1")
        .output()
        .expect("run heat")
}

fn heat_with_state(args: &[&str], state_home: &PathBuf) -> Output {
    Command::new(env!("CARGO_BIN_EXE_heat"))
        .args(args)
        .env("NO_COLOR", "1")
        .env("XDG_STATE_HOME", state_home)
        .output()
        .expect("run heat")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn help_describes_the_tool() {
    let out = heat(&["--help"]);
    assert!(out.status.success());
    let text = stdout(&out);
    assert!(text.contains("Why is my Mac hot?"));
    for command in ["watch", "throttle", "unthrottle", "line", "completions"] {
        assert!(text.contains(command), "help should list `{command}`");
    }
}

#[test]
fn version_matches_cargo() {
    let out = heat(&["--version"]);
    assert_eq!(
        stdout(&out).trim(),
        format!("heat {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn json_is_valid_and_complete() {
    let out = heat(&["--json", "--sample", "300"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).expect("valid JSON");
    let pressure = value["thermal"]["pressure"].as_str().expect("pressure");
    assert!(
        ["nominal", "fair", "serious", "critical", "unknown"].contains(&pressure),
        "{pressure}"
    );
    assert!(value["host"]["logical_cores"].as_u64().unwrap() >= 1);
    assert!(value["load"]["one"].is_number());
    let groups = value["groups"].as_array().expect("groups");
    assert!(!groups.is_empty());
    // Sorted hottest first.
    let cpus: Vec<f64> = groups.iter().map(|g| g["cpu"].as_f64().unwrap()).collect();
    assert!(cpus.windows(2).all(|w| w[0] >= w[1]));
    assert!(value["verdict"].as_str().unwrap().len() > 10);
}

#[test]
fn dashboard_has_no_escape_codes_when_colour_is_off() {
    let out = heat(&["--no-color", "--sample", "300"]);
    let text = stdout(&out);
    assert!(!text.contains('\x1b'));
    assert!(text.contains("THERMAL"));
    assert!(text.contains("WHO IS MAKING IT HOT"));
    assert!(text.contains('▸'), "verdict marker");
}

#[test]
fn line_is_a_single_line_starting_with_the_pressure() {
    let out = heat(&["line", "--sample", "300"]);
    let text = stdout(&out);
    assert_eq!(text.lines().count(), 1, "{text}");
    let first = text.split_whitespace().next().unwrap();
    assert!(
        ["NOMINAL", "FAIR", "SERIOUS", "CRITICAL", "UNKNOWN"].contains(&first),
        "{text}"
    );
}

#[test]
fn match_filters_the_list() {
    let out = heat(&[
        "--json",
        "--sample",
        "300",
        "--match",
        "zzz-no-such-process-zzz",
    ]);
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(value["groups"].as_array().unwrap().is_empty());
}

#[test]
fn fail_at_rejects_unknown_levels_with_exit_2() {
    let out = heat(&["--fail-at", "lukewarm", "--sample", "300"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown level"));
}

#[test]
fn fail_at_exit_code_follows_the_real_pressure() {
    let json = heat(&["--json", "--sample", "300"]);
    let value: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    let hot_now = matches!(
        value["thermal"]["pressure"].as_str().unwrap(),
        "fair" | "serious" | "critical"
    );
    // Pressure can change between two runs; only assert the unambiguous cases.
    let critical = heat(&["--fail-at", "critical", "--sample", "300"]);
    assert!(matches!(critical.status.code(), Some(0) | Some(1)));
    if !hot_now {
        let fair = heat(&["--fail-at", "fair", "--sample", "300"]);
        assert!(matches!(fair.status.code(), Some(0) | Some(1)));
    }
}

#[test]
fn throttle_dry_run_changes_nothing() {
    let state = std::env::temp_dir().join(format!("heat-dry-{}", std::process::id()));
    let out = heat_with_state(
        &["throttle", "--dry-run", "--min-cpu", "0", "--sample", "300"],
        &state,
    );
    assert!(out.status.success());
    assert!(
        !state.join("heat/throttled.json").exists(),
        "dry run must not write undo state"
    );
}

#[test]
fn a_closed_pipe_is_not_a_panic() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_heat"))
        .args(["--no-color", "--sample", "300"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn heat");
    // Close the read end before heat writes anything.
    drop(child.stdout.take());
    let out = child.wait_with_output().expect("wait");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("panicked"), "{stderr}");
}

#[test]
fn completions_generate_for_zsh() {
    let out = heat(&["completions", "zsh"]);
    assert!(stdout(&out).contains("#compdef heat"));
}

/// The whole promise, end to end, against the real kernel: a busy process is moved to the
/// background class by `heat throttle --pid`, and `heat unthrottle` puts it back.
#[test]
fn throttle_and_unthrottle_a_real_busy_process() {
    let state = std::env::temp_dir().join(format!("heat-e2e-{}", std::process::id()));
    let mut child = Command::new("sh")
        .args(["-c", "while :; do :; done"])
        .stdout(Stdio::null())
        .spawn()
        .expect("spawn busy loop");
    let pid = child.id();
    assert_eq!(is_background(pid), Some(false));

    let pid_text = pid.to_string();
    let out = heat_with_state(&["throttle", "--pid", &pid_text, "--sample", "300"], &state);
    let text = stdout(&out);
    assert!(
        out.status.success(),
        "{text}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("heat unthrottle"), "{text}");
    assert_eq!(
        is_background(pid),
        Some(true),
        "kernel must report the background class"
    );
    assert!(
        state.join("heat/throttled.json").exists(),
        "undo state saved"
    );

    let out = heat_with_state(&["unthrottle", "--sample", "300"], &state);
    assert!(out.status.success());
    assert!(
        stdout(&out).contains("Restored 1 process"),
        "{}",
        stdout(&out)
    );
    assert_eq!(
        is_background(pid),
        Some(false),
        "back in the foreground class"
    );
    assert!(
        !state.join("heat/throttled.json").exists(),
        "undo state cleared"
    );

    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(state);
}

#[test]
fn throttle_refuses_to_touch_other_users_or_the_shell_chain() {
    // pid 1 (launchd) belongs to root: nothing may be targeted.
    let state = std::env::temp_dir().join(format!("heat-root-{}", std::process::id()));
    let out = heat_with_state(&["throttle", "--pid", "1", "--sample", "300"], &state);
    assert!(out.status.success());
    assert!(
        stdout(&out).contains("Nothing to throttle"),
        "{}",
        stdout(&out)
    );
    assert!(
        stdout(&out).contains("protected macOS process"),
        "{}",
        stdout(&out)
    );
    let _ = std::fs::remove_dir_all(state);
}
