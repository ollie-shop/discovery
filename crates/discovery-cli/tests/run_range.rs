//! A run with an invalid `--range` fails before it creates its run directory (#97 review).

use std::path::Path;
use std::process::Command;

#[test]
fn a_run_with_an_invalid_range_fails_and_leaves_no_run_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let runs = tmp.path().join("runs");
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/datasets/demo-shop");
    let out = Command::new(env!("CARGO_BIN_EXE_discovery"))
        .args(["-t", "http://localhost:8765", "-p", "commerce", "--data"])
        .arg(&data)
        .args([
            "-m",
            "mock/demo",
            "-n",
            "--phases",
            "data",
            "--range",
            "3x",
            "--out",
        ])
        .arg(&runs)
        .current_dir(tmp.path())
        .env("XDG_CONFIG_HOME", tmp.path().join("config"))
        .env_remove("DISCOVERY_PROFILE_PATH")
        .env_remove("DISCOVERY_PROFILE")
        .env_remove("DISCOVERY_CONFIG")
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success(), "{text}");
    assert!(
        text.contains("--range: invalid range unit in '3x'"),
        "{text}"
    );
    let left: Vec<_> = std::fs::read_dir(&runs)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "run directory created: {left:?}\n{text}");
}
