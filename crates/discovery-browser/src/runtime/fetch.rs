//! Downloads and the hashes they are checked against.

use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use base64::Engine;
use sha2::{Digest, Sha256, Sha512};

use super::{Progress, RuntimeError};

/// Largest download accepted (the Node archives are ~50 MB, playwright-core ~4 MB).
const MAX_DOWNLOAD_BYTES: u64 = 200 * 1024 * 1024;

/// The hash a download must have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Expected {
    /// Lowercase hex SHA-256 (nodejs.org `SHASUMS256.txt`).
    Sha256Hex(String),
    /// npm `integrity`: `sha512-<base64>`.
    Sha512Base64(String),
}

impl Expected {
    pub fn sha256_hex(hex: &str) -> Expected {
        Expected::Sha256Hex(hex.trim().to_ascii_lowercase())
    }

    /// Parse an npm `integrity` string. Only SHA-512 is accepted.
    pub fn npm_integrity(integrity: &str) -> Result<Expected, RuntimeError> {
        let b64 = integrity
            .trim()
            .strip_prefix("sha512-")
            .ok_or_else(|| RuntimeError::Archive(format!("unsupported integrity `{integrity}`")))?;
        Ok(Expected::Sha512Base64(b64.to_string()))
    }

    fn hasher(&self) -> Hasher {
        match self {
            Expected::Sha256Hex(_) => Hasher::Sha256(Sha256::new()),
            Expected::Sha512Base64(_) => Hasher::Sha512(Sha512::new()),
        }
    }

    fn expected_text(&self) -> &str {
        match self {
            Expected::Sha256Hex(s) | Expected::Sha512Base64(s) => s,
        }
    }
}

enum Hasher {
    Sha256(Sha256),
    Sha512(Sha512),
}

impl Hasher {
    fn update(&mut self, data: &[u8]) {
        match self {
            Hasher::Sha256(h) => h.update(data),
            Hasher::Sha512(h) => h.update(data),
        }
    }

    /// The digest in the same encoding as the matching [`Expected`].
    fn finish(self) -> String {
        match self {
            Hasher::Sha256(h) => h
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>(),
            Hasher::Sha512(h) => base64::engine::general_purpose::STANDARD.encode(h.finalize()),
        }
    }
}

/// Hash `file` and compare it with `expected`. A mismatch is an error naming both hashes.
pub(crate) fn verify_file(
    file: &Path,
    expected: &Expected,
    what: &str,
) -> Result<(), RuntimeError> {
    let mut f = std::fs::File::open(file).map_err(|e| RuntimeError::io(file, e))?;
    let mut hasher = expected.hasher();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf).map_err(|e| RuntimeError::io(file, e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let actual = hasher.finish();
    if actual != expected.expected_text() {
        return Err(RuntimeError::HashMismatch {
            what: what.to_string(),
            expected: expected.expected_text().to_string(),
            actual,
        });
    }
    Ok(())
}

/// Stream `url` into `dest`, reporting progress. The caller checks the hash afterwards.
pub(crate) async fn download(
    url: &str,
    dest: &Path,
    what: &str,
    progress: &dyn Progress,
) -> Result<(), RuntimeError> {
    let fail = |reason: String| RuntimeError::Download {
        url: url.to_string(),
        reason,
    };
    let client = reqwest::Client::builder()
        .user_agent(concat!("discovery-ai/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| fail(e.to_string()))?;
    let mut resp = client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| fail(e.to_string()))?;
    let total = resp.content_length();
    if total.is_some_and(|t| t > MAX_DOWNLOAD_BYTES) {
        return Err(fail(format!(
            "{} bytes is larger than expected",
            total.unwrap_or(0)
        )));
    }
    let mut file = std::fs::File::create(dest).map_err(|e| RuntimeError::io(dest, e))?;
    let mut done: u64 = 0;
    let mut last = Instant::now();
    progress.download(what, 0, total);
    while let Some(chunk) = resp.chunk().await.map_err(|e| fail(e.to_string()))? {
        done += chunk.len() as u64;
        if done > MAX_DOWNLOAD_BYTES {
            return Err(fail("download is larger than expected".into()));
        }
        file.write_all(&chunk)
            .map_err(|e| RuntimeError::io(dest, e))?;
        if last.elapsed() >= Duration::from_millis(200) {
            progress.download(what, done, total);
            last = Instant::now();
        }
    }
    file.flush().map_err(|e| RuntimeError::io(dest, e))?;
    progress.download(what, done, total.or(Some(done)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_are_checked_in_their_registry_encoding() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("x");
        std::fs::write(&f, b"hello").unwrap();
        // sha256("hello")
        let ok = Expected::sha256_hex(
            "2CF24DBA5FB0A30E26E83B2AC5B9E29E1B161E5C1FA7425E73043362938B9824",
        );
        verify_file(&f, &ok, "x").unwrap();
        // sha512("hello"), base64 as npm writes it
        let npm = Expected::npm_integrity(
            "sha512-m3HSJL1i83hdltRq0+o9czGb+8KJDKra4t/3JRlnPKcjI8PZm6XBHXx6zG4UuMXaDEZjR1wuXDre9G9zvN7AQw==",
        )
        .unwrap();
        verify_file(&f, &npm, "x").unwrap();
        std::fs::write(&f, b"hellO").unwrap();
        let err = verify_file(&f, &ok, "x").unwrap_err();
        assert!(matches!(err, RuntimeError::HashMismatch { .. }), "{err}");
        assert!(Expected::npm_integrity("sha1-abc").is_err());
    }
}
