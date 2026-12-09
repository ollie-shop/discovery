//! `discovery profiles validate` run as a user would, with a path relative to the current
//! directory or a profile name.

use std::path::Path;
use std::process::Command;

/// A profile `name` extending `commerce` whose `columns` mapping is backwards, so validating it
/// reports an error that only this profile has.
fn write_bad_columns_profile(dir: &Path, name: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(
        dir.join("profile.toml"),
        format!(
            r#"[profile]
name = "{name}"
description = "test"
extends = ["commerce"]

[[data.sources]]
type = "files"
id = "orders"
table = "conversions"
path = "orders.csv"
format = "csv"
columns = {{ order_id = "conversion_id" }}
"#
        ),
    )
    .unwrap();
}

/// Run `discovery profiles validate <arg>` in `cwd`, isolated from the user's profile paths.
/// Returns whether it succeeded and its stdout + stderr.
fn validate(cwd: &Path, arg: &str) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_discovery"))
        .args(["profiles", "validate", arg])
        .current_dir(cwd)
        .env("XDG_CONFIG_HOME", cwd.join("config"))
        .env_remove("DISCOVERY_PROFILE_PATH")
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

const COLUMNS_ERROR: &str = "`order_id` is not a column of `conversions`";

#[test]
fn validate_takes_a_builtin_profile_name() {
    let tmp = tempfile::tempdir().unwrap();
    let (ok, text) = validate(tmp.path(), "commerce");
    assert!(ok, "{text}");
    assert!(text.contains("builtin:profiles/commerce"), "{text}");
}

#[test]
fn validate_finds_a_name_in_the_local_profiles_dir() {
    let tmp = tempfile::tempdir().unwrap();
    write_bad_columns_profile(&tmp.path().join("profiles").join("acme"), "acme");
    let (ok, text) = validate(tmp.path(), "acme");
    assert!(!ok, "{text}");
    assert!(text.contains(COLUMNS_ERROR), "{text}");
}

#[test]
fn validate_says_where_it_looked_for_an_unknown_name() {
    let tmp = tempfile::tempdir().unwrap();
    let (ok, text) = validate(tmp.path(), "nope");
    assert!(!ok, "{text}");
    assert!(text.contains("profile `nope` not found"), "{text}");
    assert!(text.contains("builtin profiles: ["), "{text}");
}

/// Same rule as `-p`: a profile directory in the current directory comes before a profile of
/// the same name found elsewhere, builtins included.
#[test]
fn a_directory_in_the_current_dir_wins_over_a_builtin_of_the_same_name() {
    let tmp = tempfile::tempdir().unwrap();
    write_bad_columns_profile(&tmp.path().join("shopify"), "shopify");
    let (ok, text) = validate(tmp.path(), "shopify");
    assert!(!ok, "{text}");
    assert!(text.contains(COLUMNS_ERROR), "{text}");
}

#[test]
fn validate_checks_columns_for_a_bare_filename_or_directory_name() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("acme");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("profile.toml"),
        r#"[profile]
name = "acme"
description = "test"
extends = ["commerce"]

[[data.sources]]
type = "files"
id = "orders"
table = "conversions"
path = "orders.csv"
format = "csv"
columns = { order_id = "conversion_id" }
"#,
    )
    .unwrap();
    let cases: [(&Path, &str); 2] = [(&dir, "profile.toml"), (tmp.path(), "acme")];
    for (cwd, arg) in cases {
        let out = Command::new(env!("CARGO_BIN_EXE_discovery"))
            .args(["profiles", "validate", arg])
            .current_dir(cwd)
            .env("XDG_CONFIG_HOME", tmp.path().join("config"))
            .env_remove("DISCOVERY_PROFILE_PATH")
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!out.status.success(), "{arg}: {text}");
        assert!(!text.contains("not a profile directory"), "{arg}: {text}");
        assert!(
            text.contains("`order_id` is not a column of `conversions`"),
            "{arg}: {text}"
        );
    }
}
