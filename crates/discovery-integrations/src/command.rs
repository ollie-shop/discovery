//! Run external commands (profile data sources, CLIs like `bq`, `psql`, custom scripts).
//!
//! Commands are executed directly (no shell) with an optional working directory, extra
//! environment, stdin payload, timeout and output cap. A timeout is *not* an error: the
//! child is killed and [`CommandOutput::timed_out`] is set, so callers can report it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::Context;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

fn default_timeout() -> u64 {
    120
}
fn default_max_output() -> usize {
    4 * 1024 * 1024
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandSpec {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    /// Extra environment variables (added on top of the inherited environment).
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    /// Text written to the child's stdin (then stdin is closed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdin: Option<String>,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    /// Cap for stdout and for stderr (each). Extra output is drained and discarded.
    #[serde(default = "default_max_output")]
    pub max_output_bytes: usize,
    /// Inherit the parent environment (default true). When false only `env` (+ `PATH`) is set.
    #[serde(default = "default_true")]
    pub inherit_env: bool,
}

impl CommandSpec {
    pub fn new(program: impl Into<String>) -> Self {
        CommandSpec {
            program: program.into(),
            args: vec![],
            env: BTreeMap::new(),
            cwd: None,
            stdin: None,
            timeout_secs: default_timeout(),
            max_output_bytes: default_max_output(),
            inherit_env: true,
        }
    }
    pub fn arg(mut self, a: impl Into<String>) -> Self {
        self.args.push(a.into());
        self
    }
    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }
    pub fn env(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
        self.env.insert(k.into(), v.into());
        self
    }
    pub fn cwd(mut self, dir: impl Into<PathBuf>) -> Self {
        self.cwd = Some(dir.into());
        self
    }
    pub fn stdin(mut self, input: impl Into<String>) -> Self {
        self.stdin = Some(input.into());
        self
    }
    pub fn timeout_secs(mut self, secs: u64) -> Self {
        self.timeout_secs = secs;
        self
    }
    pub fn max_output_bytes(mut self, n: usize) -> Self {
        self.max_output_bytes = n;
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandOutput {
    /// Exit code (`None` when killed by a signal or on timeout).
    pub status: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    /// True when stdout or stderr exceeded `max_output_bytes`.
    pub truncated: bool,
    pub duration_ms: u64,
}

impl CommandOutput {
    pub fn success(&self) -> bool {
        !self.timed_out && self.status == Some(0)
    }
}

/// Run a command to completion (or timeout).
pub async fn run(spec: &CommandSpec) -> anyhow::Result<CommandOutput> {
    let program = which::which(&spec.program).unwrap_or_else(|_| PathBuf::from(&spec.program));
    let mut cmd = Command::new(&program);
    cmd.args(&spec.args)
        .stdin(if spec.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if !spec.inherit_env {
        cmd.env_clear();
        if let Ok(path) = std::env::var("PATH") {
            cmd.env("PATH", path);
        }
    }
    cmd.envs(&spec.env);
    if let Some(dir) = &spec.cwd {
        cmd.current_dir(dir);
    }

    let started = Instant::now();
    let mut child = cmd
        .spawn()
        .with_context(|| format!("failed to spawn `{}`", spec.program))?;

    if let (Some(input), Some(mut stdin)) = (spec.stdin.clone(), child.stdin.take()) {
        tokio::spawn(async move {
            // A child that exits early closes the pipe; that is not our error.
            let _ = stdin.write_all(input.as_bytes()).await;
            let _ = stdin.shutdown().await;
        });
    }

    let cap = spec.max_output_bytes;
    let stdout = child
        .stdout
        .take()
        .map(|s| tokio::spawn(read_capped(s, cap)));
    let stderr = child
        .stderr
        .take()
        .map(|s| tokio::spawn(read_capped(s, cap)));

    let (status, timed_out) =
        match tokio::time::timeout(Duration::from_secs(spec.timeout_secs.max(1)), child.wait())
            .await
        {
            Ok(status) => (status.context("waiting for command")?.code(), false),
            Err(_) => {
                let _ = child.kill().await;
                (None, true)
            }
        };

    async fn join(h: Option<ReadHandle>) -> (Vec<u8>, bool) {
        match h {
            // Grandchildren may keep the pipe open after a kill; don't hang on them.
            Some(h) => match tokio::time::timeout(Duration::from_secs(2), h).await {
                Ok(Ok(Ok(v))) => v,
                _ => (Vec::new(), false),
            },
            None => (Vec::new(), false),
        }
    }
    let (out, t1) = join(stdout).await;
    let (err, t2) = join(stderr).await;

    Ok(CommandOutput {
        status,
        stdout: String::from_utf8_lossy(&out).into_owned(),
        stderr: String::from_utf8_lossy(&err).into_owned(),
        timed_out,
        truncated: t1 || t2,
        duration_ms: started.elapsed().as_millis() as u64,
    })
}

type ReadHandle = tokio::task::JoinHandle<std::io::Result<(Vec<u8>, bool)>>;

async fn read_capped<R: AsyncRead + Unpin>(
    mut r: R,
    cap: usize,
) -> std::io::Result<(Vec<u8>, bool)> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let mut truncated = false;
    loop {
        let n = r.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        let room = cap.saturating_sub(buf.len());
        if room >= n {
            buf.extend_from_slice(&chunk[..n]);
        } else {
            buf.extend_from_slice(&chunk[..room]);
            truncated = true; // keep draining so the child never blocks on a full pipe
        }
    }
    Ok((buf, truncated))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn runs_with_env_cwd_and_stdin() {
        let dir = tempfile::tempdir().unwrap();
        let spec = CommandSpec::new("sh")
            .args(["-c", "pwd; echo \"$FOO\"; cat"])
            .env("FOO", "bar")
            .cwd(dir.path())
            .stdin("from-stdin");
        let out = run(&spec).await.unwrap();
        assert!(out.success(), "{out:?}");
        let canon = dir.path().canonicalize().unwrap();
        assert!(
            out.stdout
                .contains(canon.file_name().unwrap().to_str().unwrap())
        );
        assert!(out.stdout.contains("bar"));
        assert!(out.stdout.contains("from-stdin"));
    }

    #[tokio::test]
    async fn times_out_and_kills() {
        let out = run(&CommandSpec::new("sleep").arg("5").timeout_secs(1))
            .await
            .unwrap();
        assert!(out.timed_out);
        assert!(!out.success());
        assert!(out.duration_ms < 4000);
    }

    #[tokio::test]
    async fn caps_output() {
        let out = run(&CommandSpec::new("sh")
            .args(["-c", "yes x | head -c 100000"])
            .max_output_bytes(1000))
        .await
        .unwrap();
        assert_eq!(out.stdout.len(), 1000);
        assert!(out.truncated);
        assert!(out.success());
    }

    #[tokio::test]
    async fn reports_exit_codes_and_spawn_errors() {
        let out = run(&CommandSpec::new("sh").args(["-c", "echo oops >&2; exit 3"]))
            .await
            .unwrap();
        assert_eq!(out.status, Some(3));
        assert!(out.stderr.contains("oops"));
        assert!(
            run(&CommandSpec::new("definitely-not-a-binary-xyz"))
                .await
                .is_err()
        );
    }
}
