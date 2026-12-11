//! `discovery profiles test` run as a user would: it loads a profile's data without a model and
//! fails when a source fails or loads nothing, or a funnel or segment rule can't be evaluated.

use std::path::{Path, PathBuf};
use std::process::Command;

fn demo_data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/datasets/demo-shop")
}

/// Run `discovery profiles test <args…>` in `cwd`, isolated from the user's profile paths.
/// Returns whether it succeeded and its stdout + stderr.
fn profiles_test(cwd: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_discovery"))
        .args(["profiles", "test"])
        .args(args)
        .current_dir(cwd)
        .env("XDG_CONFIG_HOME", cwd.join("config"))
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
    (out.status.success(), text)
}

/// A profile `name` in `dir` extending `commerce`, with the given extra TOML.
fn write_profile(dir: &Path, name: &str, extra: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("profile.toml"),
        format!(
            "[profile]\nname = \"{name}\"\ndescription = \"test\"\nextends = [\"commerce\"]\n\n{extra}"
        ),
    )
    .unwrap();
}

#[test]
fn the_demo_dataset_loads_every_table_with_funnels_and_segments() {
    let tmp = tempfile::tempdir().unwrap();
    let data = demo_data();
    let (ok, text) = profiles_test(
        tmp.path(),
        &[
            "commerce",
            "-t",
            "http://localhost:8765",
            "--data",
            data.to_str().unwrap(),
        ],
    );
    assert!(ok, "{text}");
    assert!(
        text.contains("profile  commerce (builtin:profiles/commerce)"),
        "{text}"
    );
    for (source, rows) in [
        ("local:sessions", 3800),
        ("local:events", 24537),
        ("local:conversions", 909),
        ("local:conversion_items", 1533),
        ("local:errors", 614),
    ] {
        let line = format!("✓ source {source} (files): {rows} rows");
        assert!(text.contains(&line), "missing `{line}` in\n{text}");
    }
    // mapped columns and the time range of what the source loaded
    assert!(text.contains("mapped   session_id, visitor_id"), "{text}");
    assert!(text.contains("2026-10-"), "{text}");
    // after finalize: the profile's primary funnel and its personas, sized
    assert!(text.contains("funnel `checkout` (sessions)"), "{text}");
    assert!(text.contains("cart           |    3800"), "{text}");
    assert!(text.contains("persona:new_visitor"), "{text}");
    assert!(text.contains("2433 sessions (64.0%)"), "{text}");
    // the `web` funnel's steps match nothing in this dataset: one warning, not a failure
    assert!(
        text.contains("! funnel web: no session matched any step"),
        "{text}"
    );
    assert!(
        text.contains("✓ 5 source(s), 5 table load(s), 31393 rows"),
        "{text}"
    );
}

#[test]
fn a_profile_path_works_like_a_name() {
    let tmp = tempfile::tempdir().unwrap();
    let data = demo_data();
    let extra = format!(
        "[[data.sources]]\ntype = \"files\"\nid = \"shop\"\ndir = '{}'\n",
        data.display()
    );
    write_profile(&tmp.path().join("acme"), "acme", &extra);
    let (ok, text) = profiles_test(tmp.path(), &["./acme", "-t", "shop.example.test"]);
    assert!(ok, "{text}");
    assert!(text.contains("✓ source shop (files): "), "{text}");
    assert!(text.contains("    sessions "), "{text}");
}

#[test]
fn a_failing_source_fails_the_command_and_names_the_source() {
    let tmp = tempfile::tempdir().unwrap();
    let extra = "[[data.sources]]\ntype = \"files\"\nid = \"orders\"\ndir = \"exports\"\n";
    write_profile(&tmp.path().join("profiles").join("acme"), "acme", extra);
    let (ok, text) = profiles_test(tmp.path(), &["acme", "-t", "shop.example.test"]);
    assert!(!ok, "{text}");
    assert!(
        text.contains("✗ source orders (files): failed: directory not found"),
        "{text}"
    );
    assert!(text.contains("1 problem(s)"), "{text}");
}

#[test]
fn a_source_that_loads_no_rows_fails_the_command() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("profiles").join("acme");
    let extra = "[[data.sources]]\ntype = \"files\"\nid = \"orders\"\ntable = \"conversions\"\n\
                 path = \"orders.csv\"\nformat = \"csv\"\n";
    write_profile(&dir, "acme", extra);
    std::fs::write(dir.join("orders.csv"), "conversion_id,value\n").unwrap();
    let (ok, text) = profiles_test(tmp.path(), &["acme", "-t", "shop.example.test"]);
    assert!(!ok, "{text}");
    assert!(
        text.contains("✗ source orders (files) loaded no rows"),
        "{text}"
    );
}

#[test]
fn a_profile_whose_sources_are_all_disabled_fails_the_command() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("profiles").join("acme");
    let extra = "[[data.sources]]\ntype = \"files\"\nid = \"orders\"\ntable = \"conversions\"\n\
                 path = \"orders.csv\"\nformat = \"csv\"\nenabled = false\n";
    write_profile(&dir, "acme", extra);
    let (ok, text) = profiles_test(tmp.path(), &["acme", "-t", "shop.example.test"]);
    assert!(!ok, "{text}");
    assert!(text.contains("no source is enabled"), "{text}");
}

#[test]
fn a_broken_segment_rule_fails_the_command_but_keeps_the_others() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("profiles").join("acme");
    let data = demo_data();
    let extra = format!(
        "[segmentation]\npersonas = [\"personas.toml\"]\n\n[[data.sources]]\ntype = \"files\"\n\
         id = \"shop\"\ndir = '{}'\n",
        data.display()
    );
    write_profile(&dir, "acme", &extra);
    std::fs::write(
        dir.join("personas.toml"),
        "[[personas]]\nid = \"broken\"\nlabel = \"Broken\"\nrule = \"no_such_column > 1\"\n\
         falsifier = \"none\"\n",
    )
    .unwrap();
    let (ok, text) = profiles_test(tmp.path(), &["acme", "-t", "shop.example.test"]);
    assert!(!ok, "{text}");
    assert!(text.contains("✗ segment persona:broken"), "{text}");
    assert!(text.contains("persona:new_visitor"), "{text}");
}

#[test]
fn a_profile_without_data_sources_says_how_to_add_one() {
    let tmp = tempfile::tempdir().unwrap();
    let (ok, text) = profiles_test(tmp.path(), &["commerce", "-t", "shop.example.test"]);
    assert!(!ok, "{text}");
    assert!(text.contains("declares no data source"), "{text}");
    assert!(text.contains("--data DIR"), "{text}");
}

#[test]
fn an_invalid_range_is_an_error_not_thirty_days() {
    let tmp = tempfile::tempdir().unwrap();
    let data = demo_data();
    let (ok, text) = profiles_test(
        tmp.path(),
        &[
            "commerce",
            "-t",
            "http://localhost:8765",
            "--data",
            data.to_str().unwrap(),
            "--range",
            "3x",
        ],
    );
    assert!(!ok, "{text}");
    assert!(text.contains("invalid range unit in '3x'"), "{text}");
    assert!(!text.contains("source local:"), "{text}");
}
