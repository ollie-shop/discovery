//! `discovery profiles validate` run as a user would, with a path relative to the current
//! directory.

use std::path::Path;
use std::process::Command;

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
