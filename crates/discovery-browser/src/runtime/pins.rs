//! Versions and hashes of the managed browser runtime, compiled into the binary (ADR 0019).
//!
//! Bump them together, deliberately: compare `--help`, `tools/list` and a demo run of the new
//! `playwright-core` against the current one first (the wrapper tools depend on exact tool names
//! and on the snapshot format), then take the hashes from the registries:
//!
//! * Node: `https://nodejs.org/dist/v<version>/SHASUMS256.txt` (the release's signed sums).
//! * playwright-core: `npm view playwright-core@<version> dist.integrity`.

/// Node.js release downloaded when `node` on PATH is missing or too old (an LTS line).
pub const NODE_VERSION: &str = "24.24.0";

/// Oldest Node major the pinned `playwright-core` runs on (its `engines.node` is `>=20`).
pub const MIN_NODE_MAJOR: u64 = 20;

/// `playwright-core` release whose `lib/entry/mcp.js` is the Playwright MCP server we run.
pub const PLAYWRIGHT_CORE_VERSION: &str = "1.65.2";

/// npm `dist.integrity` of the `playwright-core` tarball (Subresource Integrity, SHA-512).
pub const PLAYWRIGHT_CORE_INTEGRITY: &str = "sha512-aHu9F46Mx5ha9iiB+VLZMUUtex3PBw4am9MHptc0IXaJhz++6YXsH96eEyThwCwMkIUiB8TdZcwXqnb3xKDzmA==";

pub(crate) const NODE_DIST_URL: &str = "https://nodejs.org/dist";
pub(crate) const NPM_REGISTRY_URL: &str = "https://registry.npmjs.org";

/// How a Node download is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NodeFile {
    /// `node-v<version>-<platform>.tar.gz` with `bin/node` under one top folder.
    TarGz,
    /// The standalone `node.exe` (Windows): no archive to unpack.
    Exe,
}

/// One platform's Node download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NodePin {
    /// Node's platform name (`darwin-arm64`, `win-x64`, …).
    pub platform: &'static str,
    /// Path under `https://nodejs.org/dist/v<version>/`.
    pub file: &'static str,
    /// SHA-256 from `SHASUMS256.txt`.
    pub sha256: &'static str,
    pub kind: NodeFile,
}

/// Every platform the release workflow builds (`dist-workspace.toml` targets).
const NODE_PINS: &[(&str, &str, NodePin)] = &[
    (
        "macos",
        "aarch64",
        NodePin {
            platform: "darwin-arm64",
            file: "node-v24.24.0-darwin-arm64.tar.gz",
            sha256: "a729e07b7a04780eaf657544ab0a6d6c25a64a06f835cbc4caf50d9fe4126e14",
            kind: NodeFile::TarGz,
        },
    ),
    (
        "macos",
        "x86_64",
        NodePin {
            platform: "darwin-x64",
            file: "node-v24.24.0-darwin-x64.tar.gz",
            sha256: "584e8ea7a28ae61bd74d550c23883026b6febf7c0def35588a0ff62128875272",
            kind: NodeFile::TarGz,
        },
    ),
    (
        "linux",
        "aarch64",
        NodePin {
            platform: "linux-arm64",
            file: "node-v24.24.0-linux-arm64.tar.gz",
            sha256: "b6f6681e3560e4d61ffbcd6686e25640624276f4b6b28015647bbeee0fb9a5a8",
            kind: NodeFile::TarGz,
        },
    ),
    (
        "linux",
        "x86_64",
        NodePin {
            platform: "linux-x64",
            file: "node-v24.24.0-linux-x64.tar.gz",
            sha256: "dde10a3a9dc4b3a942ecd0aef322dd9ed3ad869eebe7988cfba8101efd6ea937",
            kind: NodeFile::TarGz,
        },
    ),
    (
        "windows",
        "x86_64",
        NodePin {
            platform: "win-x64",
            file: "win-x64/node.exe",
            sha256: "48d1892809ac34d21aed7b21b3fbf6d6a4273b34a6637215e02f2d8fcefcb38e",
            kind: NodeFile::Exe,
        },
    ),
];

/// The Node download for an OS / architecture (`std::env::consts` names), if we pin one.
pub(crate) fn node_pin(os: &str, arch: &str) -> Option<NodePin> {
    NODE_PINS
        .iter()
        .find(|(o, a, _)| *o == os && *a == arch)
        .map(|(_, _, pin)| *pin)
}

/// The Node download for this machine.
pub(crate) fn node_pin_here() -> Option<NodePin> {
    node_pin(std::env::consts::OS, std::env::consts::ARCH)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_release_target_has_a_node_pin() {
        for (os, arch) in [
            ("macos", "aarch64"),
            ("macos", "x86_64"),
            ("linux", "aarch64"),
            ("linux", "x86_64"),
            ("windows", "x86_64"),
        ] {
            let pin = node_pin(os, arch).unwrap_or_else(|| panic!("{os}/{arch}"));
            assert_eq!(pin.sha256.len(), 64);
            assert!(pin.sha256.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(
                pin.file.contains(NODE_VERSION) || pin.kind == NodeFile::Exe,
                "{}",
                pin.file
            );
        }
        assert!(node_pin("freebsd", "x86_64").is_none());
        assert!(PLAYWRIGHT_CORE_INTEGRITY.starts_with("sha512-"));
    }
}
