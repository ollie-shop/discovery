//! One long-lived `claude` process per agent (`--input-format stream-json`): the first call sends
//! the conversation so far, every later call only the new user turn. Without it the model rebuilt
//! its state from a pasted transcript on every call (issue #9).

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};

use super::{ClaudeCodeProvider, add_call_details, parse_cli_output};
use crate::http_util::truncate;
use crate::text_tools;
use crate::types::{ContentBlock, LlmError, LlmRequest, LlmResponse, Message, Role, StopReason};

/// Processes kept alive at once; the least recently used idle one is closed first.
const MAX_LIVE: usize = 8;
/// Bytes of a process's stderr kept for error messages.
const STDERR_CAP: usize = 16 * 1024;

type Slot = Arc<tokio::sync::Mutex<Option<Session>>>;

/// Sessions by agent id. Clones share them; dropping the last clone closes every process.
#[derive(Clone, Default)]
pub(super) struct Sessions(Arc<Mutex<HashMap<String, Slot>>>);

impl std::fmt::Debug for Sessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let live = self.0.lock().map(|m| m.len()).unwrap_or(0);
        write!(f, "Sessions({live})")
    }
}

impl Sessions {
    /// The agent's slot, created on first use. At [`MAX_LIVE`] an idle slot is closed to make
    /// room; with every slot busy there is none, and the call runs as a one-shot process.
    fn slot(&self, agent_id: &str) -> Option<Slot> {
        let mut map = self.0.lock().ok()?;
        if !map.contains_key(agent_id) && map.len() >= MAX_LIVE {
            let idle = map
                .iter()
                .filter_map(|(k, s)| {
                    let used = s.try_lock().ok()?.as_ref().map(|s| s.last_used);
                    Some((k.clone(), used))
                })
                .min_by_key(|(_, used)| *used)
                .map(|(k, _)| k);
            map.remove(&idle?);
        }
        Some(map.entry(agent_id.to_string()).or_default().clone())
    }
}

/// A running `claude` process and the conversation it already holds.
struct Session {
    _child: Child,
    stdin: ChildStdin,
    stdout: Lines<BufReader<ChildStdout>>,
    stderr: Arc<Mutex<String>>,
    stderr_task: Option<tokio::task::JoinHandle<()>>,
    /// Hash of the system prompt, model and effort the process started with.
    setup: u64,
    /// Messages already in the session (the last reply included) and their hash.
    len: usize,
    prefix: u64,
    /// The CLI's `total_cost_usd` so far: in a session it adds up every turn.
    cost: f64,
    last_used: Instant,
    _dir: tempfile::TempDir,
}

impl Session {
    /// Is `req` this session's conversation followed by new user turns, with the same setup?
    fn continues(&self, req: &LlmRequest, setup: u64) -> bool {
        self.len > 0
            && self.setup == setup
            && req.messages.len() > self.len
            && req.messages[self.len..]
                .iter()
                .all(|m| m.role == Role::User)
            && hash(&req.messages[..self.len]) == self.prefix
    }

    /// Send one user turn; the line of its `result` event, or `None` if the process ended first.
    async fn turn(&mut self, prompt: &str) -> std::io::Result<Option<String>> {
        let msg = json!({
            "type": "user",
            "message": {"role": "user", "content": [{"type": "text", "text": prompt}]},
        });
        self.stdin.write_all(format!("{msg}\n").as_bytes()).await?;
        self.stdin.flush().await?;
        while let Some(line) = self.stdout.next_line().await? {
            if line.contains("\"result\"")
                && serde_json::from_str::<Value>(line.trim())
                    .is_ok_and(|v| v.get("type").and_then(Value::as_str) == Some("result"))
            {
                return Ok(Some(line));
            }
        }
        Ok(None)
    }

    fn stderr_text(&self) -> String {
        self.stderr.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Stderr once the process has ended: waits briefly for the reader to drain the pipe.
    async fn final_stderr(&mut self) -> String {
        if let Some(task) = self.stderr_task.take() {
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), task).await;
        }
        self.stderr_text()
    }
}

fn hash<T: Serialize + ?Sized>(v: &T) -> u64 {
    let mut h = DefaultHasher::new();
    serde_json::to_string(v).unwrap_or_default().hash(&mut h);
    h.finish()
}

/// What a call sends: the whole conversation to a new session (`from` 0), else only the new user
/// turns, with tool names looked up in the whole conversation (their calls came earlier).
fn new_turns(messages: &[Message], from: usize) -> String {
    if from == 0 {
        return text_tools::render_transcript(messages);
    }
    messages[from..]
        .iter()
        .map(|m| text_tools::render_message(m, messages))
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The one-shot arguments switched to streaming JSON in and out (`-p` with `stream-json`
/// output needs `--verbose`).
pub(super) fn stream_args(mut args: Vec<String>) -> Vec<String> {
    if let Some(i) = args.iter().position(|a| a == "--output-format")
        && let Some(v) = args.get_mut(i + 1)
    {
        *v = "stream-json".into();
    }
    let at = usize::from(args.first().is_some_and(|a| a == "-p"));
    args.splice(
        at..at,
        ["--input-format", "stream-json", "--verbose"].map(String::from),
    );
    args
}

impl ClaudeCodeProvider {
    /// One call in the agent's session, or `None` when every session is busy (the caller then
    /// runs a one-shot process).
    pub(super) async fn complete_in_session(
        &self,
        req: &LlmRequest,
    ) -> Option<Result<LlmResponse, LlmError>> {
        let slot = self.sessions.slot(&req.agent_id)?;
        Some(self.session_call(req, &slot).await)
    }

    /// One turn in `slot`'s session, starting one when there is none or it cannot continue.
    async fn session_call(&self, req: &LlmRequest, slot: &Slot) -> Result<LlmResponse, LlmError> {
        let system = Self::build_system_prompt(req);
        let setup = hash(&(&system, &req.model, req.effort.map(|e| e.as_str())));
        let mut guard = slot.lock().await;
        // Counted from here, so a call that starts a session includes the process start, as a
        // one-shot call does.
        let started = Instant::now();
        // The session leaves its slot for the call: a call dropped mid-turn (a cancelled run)
        // drops the session too, which kills its process.
        let mut session = match guard.take() {
            Some(s) if s.continues(req, setup) => s,
            stale => {
                drop(stale);
                self.start_session(req, &system, setup).await?
            }
        };
        let next_id = text_tools::count_tool_uses(&req.messages) + 1;
        let prompt = new_turns(&req.messages, session.len);
        let run = async {
            let out = session.turn(&prompt).await;
            (out, started.elapsed())
        };
        // As in a one-shot call, the version lookup runs beside the turn, within its timeout.
        let (cli_version, finished) =
            tokio::join!(self.cli_version(), tokio::time::timeout(self.timeout, run));
        let res = match finished {
            Ok((Ok(Some(line)), elapsed)) => {
                let mut r =
                    parse_cli_output(&line, &session.stderr_text(), true, &req.model, next_id);
                // Turn the session's running total into this call's cost (tokens are per turn).
                let total = serde_json::from_str::<Value>(&line)
                    .ok()
                    .and_then(|v| v.get("total_cost_usd")?.as_f64());
                if let Ok(resp) = r.as_mut() {
                    if let Some(total) = total {
                        resp.usage.cost_usd = Some((total - session.cost).max(0.0));
                        session.cost = total;
                    }
                    add_call_details(resp, elapsed, cli_version);
                }
                r
            }
            Ok((Ok(None), _)) => {
                let stderr = session.final_stderr().await;
                parse_cli_output("", &stderr, false, &req.model, next_id)
            }
            Ok((Err(e), _)) => Err(LlmError::Transport(format!(
                "claude CLI session failed: {e} {}",
                truncate(session.stderr_text().trim(), 300)
            ))),
            Err(_) => Err(LlmError::Unavailable(format!(
                "claude CLI timed out after {}s",
                self.timeout.as_secs()
            ))),
        };
        // Only a good turn goes back to the slot; otherwise the session is dropped and its process
        // closed. After a refusal the CLI asks for a new session, and the agent stops anyway.
        if let Ok(r) = &res
            && r.stop_reason != StopReason::Refusal
        {
            // What the agent loop appends, so the next call can be checked against it.
            let mut content = r.content.clone();
            if content.is_empty() {
                content.push(ContentBlock::text("(empty response)"));
            }
            let mut held = req.messages.clone();
            held.push(Message {
                role: Role::Assistant,
                content,
            });
            session.len = held.len();
            session.prefix = hash(&held);
            session.last_used = Instant::now();
            *guard = Some(session);
        }
        res
    }

    async fn start_session(
        &self,
        req: &LlmRequest,
        system: &str,
        setup: u64,
    ) -> Result<Session, LlmError> {
        let dir = tempfile::Builder::new()
            .prefix("discovery-claude-code-")
            .tempdir()
            .map_err(|e| LlmError::Config(format!("cannot create temp dir: {e}")))?;
        let system_file = dir.path().join("system-prompt.md");
        tokio::fs::write(&system_file, system)
            .await
            .map_err(|e| LlmError::Config(format!("cannot write system prompt file: {e}")))?;
        let mut child = tokio::process::Command::new(&self.bin)
            .args(stream_args(self.build_args(req, &system_file)))
            .current_dir(dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| self.spawn_error(e))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(LlmError::Transport(
                "claude CLI started without pipes".into(),
            ));
        };
        let stderr = Arc::new(Mutex::new(String::new()));
        let stderr_task = child.stderr.take().map(|mut pipe| {
            let buf = stderr.clone();
            tokio::spawn(async move {
                let mut chunk = [0u8; 4096];
                while let Ok(n) = pipe.read(&mut chunk).await {
                    if n == 0 {
                        break;
                    }
                    if let Ok(mut b) = buf.lock()
                        && b.len() < STDERR_CAP
                    {
                        b.push_str(&String::from_utf8_lossy(&chunk[..n]));
                    }
                }
            })
        });
        Ok(Session {
            _child: child,
            stdin,
            stdout: BufReader::new(stdout).lines(),
            stderr,
            stderr_task,
            setup,
            len: 0,
            prefix: 0,
            cost: 0.0,
            last_used: Instant::now(),
            _dir: dir,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::config::LlmConfig;
    use crate::types::LlmProvider;
    #[cfg(unix)]
    use crate::types::ToolDef;
    use crate::types::ToolResultContent;
    #[cfg(unix)]
    use std::path::{Path, PathBuf};
    #[cfg(unix)]
    use std::time::Duration;

    #[test]
    fn stream_args_switch_both_formats() {
        let base: Vec<String> = [
            "-p",
            "--output-format",
            "json",
            "--model",
            "m",
            "--max-turns",
            "1",
        ]
        .map(String::from)
        .to_vec();
        let args = stream_args(base);
        assert_eq!(
            args.join(" "),
            "-p --input-format stream-json --verbose --output-format stream-json --model m --max-turns 1"
        );
    }

    #[test]
    fn a_new_turn_names_the_tools_called_in_earlier_turns() {
        let messages = vec![
            Message::user_text("Find the gap"),
            Message {
                role: Role::Assistant,
                content: vec![ContentBlock::ToolUse {
                    id: "call_1".into(),
                    name: "data_query".into(),
                    input: json!({}),
                }],
            },
            Message {
                role: Role::User,
                content: vec![ContentBlock::ToolResult {
                    tool_use_id: "call_1".into(),
                    content: vec![ToolResultContent::Text {
                        text: "1 row".into(),
                    }],
                    is_error: false,
                }],
            },
        ];
        let turn = new_turns(&messages, 2);
        assert!(
            turn.contains(r#"<tool_result id="call_1" name="data_query">"#),
            "{turn}"
        );
        assert!(!turn.contains("Find the gap") && !turn.contains("<conversation>"));
        assert!(new_turns(&messages, 0).contains("Find the gap"));
    }

    #[tokio::test]
    async fn busy_sessions_are_not_closed_to_make_room() {
        let sessions = Sessions::default();
        let slots: Vec<Slot> = (0..MAX_LIVE)
            .map(|i| sessions.slot(&format!("agent-{i}")).unwrap())
            .collect();
        let mut busy = Vec::new();
        for s in &slots {
            busy.push(s.lock().await);
        }
        assert!(sessions.slot("one-more").is_none(), "every slot is busy");
        drop(busy);
        assert!(
            sessions.slot("one-more").is_some(),
            "an idle slot made room"
        );
        assert_eq!(sessions.0.lock().unwrap().len(), MAX_LIVE);
    }

    #[cfg(unix)]
    const OK: &str = r#"{"type":"result","subtype":"success","is_error":false,"stop_reason":"end_turn","result":"<tool_call>{\"name\": \"data_query\", \"input\": {}}</tool_call>","total_cost_usd":0.001,"usage":{"input_tokens":2,"output_tokens":5},"session_id":"s"}"#;

    #[cfg(unix)]
    fn req(agent: &str, first: &str) -> LlmRequest {
        LlmRequest {
            model: "claude-haiku-5-5".into(),
            system: "You are terse.".into(),
            messages: vec![Message::user_text(first)],
            tools: vec![ToolDef {
                name: "data_query".into(),
                description: "SQL".into(),
                input_schema: json!({"type":"object"}),
            }],
            max_tokens: 0,
            effort: None,
            agent_id: agent.into(),
        }
    }

    /// A fake CLI that logs each start under `dir` and runs `body`, where `@DIR@` is `dir` and
    /// `@OUT@` a file holding one result line.
    #[cfg(unix)]
    fn fake_stream_cli(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let out = dir.join("out.json");
        std::fs::write(&out, format!("{OK}\n")).unwrap();
        let body = body
            .replace("@OUT@", &out.display().to_string())
            .replace("@DIR@", &dir.display().to_string());
        let script = format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && {{ echo '9.9.9 (Claude Code)'; exit 0; }}\necho start >> '{d}/starts.txt'\n{body}\n",
            d = dir.display()
        );
        let path = dir.join("fake-claude");
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// `|| [ -n "$line" ]` also answers a last line without a newline (a one-shot call's stdin).
    #[cfg(unix)]
    const ANSWER_EACH_LINE: &str = "while IFS= read -r line || [ -n \"$line\" ]; do\n  printf '%s\\n' \"$line\" >> '@DIR@/stdin.txt'\n  echo '{\"type\":\"system\",\"subtype\":\"init\"}'\n  cat '@OUT@'\ndone";

    #[cfg(unix)]
    fn lines(dir: &Path, file: &str) -> Vec<String> {
        std::fs::read_to_string(dir.join(file))
            .unwrap_or_default()
            .lines()
            .map(String::from)
            .collect()
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn later_calls_send_only_the_new_turn() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_stream_cli(dir.path(), ANSWER_EACH_LINE);
        let p = ClaudeCodeProvider::new(&LlmConfig::default()).with_binary(&bin);
        let mut r = req("data_analyst-1", "Find the gap");
        let first = p.complete(r.clone(), None).await.unwrap();
        r.messages.push(first.message());
        r.messages.push(Message {
            role: Role::User,
            content: vec![ContentBlock::ToolResult {
                tool_use_id: "call_1".into(),
                content: vec![ToolResultContent::Text {
                    text: "1 row".into(),
                }],
                is_error: false,
            }],
        });
        let second = p.complete(r.clone(), None).await.unwrap();
        assert_eq!(second.message().tool_uses()[0].0, "call_2");
        // The fake reports the same running total twice: the second turn cost nothing new.
        assert_eq!(first.usage.cost_usd, Some(0.001));
        assert_eq!(second.usage.cost_usd, Some(0.0));
        assert_eq!(lines(dir.path(), "starts.txt").len(), 1, "one process");
        let sent = lines(dir.path(), "stdin.txt");
        assert_eq!(sent.len(), 2);
        assert!(sent[0].contains("Find the gap"));
        assert!(sent[1].contains("1 row") && !sent[1].contains("Find the gap"));
        assert!(
            sent[1].contains("data_query") && !sent[1].contains("unknown"),
            "the result names its tool: {}",
            sent[1]
        );
        assert!(!sent[1].contains("conversation"), "no pasted transcript");

        // A history that does not continue the session starts a new process with all of it.
        let other = req("data_analyst-1", "Another task");
        p.complete(other, None).await.unwrap();
        assert_eq!(lines(dir.path(), "starts.txt").len(), 2);
        // Without an agent id the call is stateless (`cat` reads stdin to its end).
        let stateless = p.complete(req("", "No agent"), None).await;
        assert!(stateless.is_ok());
        assert_eq!(lines(dir.path(), "starts.txt").len(), 3);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_failed_turn_closes_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let script = "read -r line\necho 'Not logged in · Please run /login' >&2\nexit 1";
        let bin = fake_stream_cli(dir.path(), script);
        let p = ClaudeCodeProvider::new(&LlmConfig::default()).with_binary(&bin);
        let r = req("taster-1", "Open the cart");
        assert!(matches!(
            p.complete(r.clone(), None).await,
            Err(LlmError::Auth(_))
        ));
        assert!(p.complete(r, None).await.is_err());
        assert_eq!(lines(dir.path(), "starts.txt").len(), 2, "restarted");

        let slow = fake_stream_cli(dir.path(), "read -r line\nsleep 5");
        let p = ClaudeCodeProvider::new(&LlmConfig::default())
            .with_binary(&slow)
            .with_timeout(Duration::from_millis(200));
        assert!(matches!(
            p.complete(req("judge-1", "Judge"), None).await,
            Err(LlmError::Unavailable(_))
        ));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_cancelled_call_closes_the_session() {
        let dir = tempfile::tempdir().unwrap();
        // Answers the first turn and never the second.
        let script = "read -r line\ncat '@OUT@'\nread -r line\nexec sleep 30";
        let bin = fake_stream_cli(dir.path(), script);
        let p = ClaudeCodeProvider::new(&LlmConfig::default()).with_binary(&bin);
        let mut r = req("judge-1", "Judge H-001");
        let first = p.complete(r.clone(), None).await.unwrap();
        r.messages.push(first.message());
        r.messages.push(Message::user_text("Go on"));
        // The agent cancels a call by dropping it.
        let call = p.complete(r, None);
        assert!(
            tokio::time::timeout(Duration::from_millis(300), call)
                .await
                .is_err()
        );
        let map = p.sessions.0.lock().unwrap();
        let slot = map.get("judge-1").unwrap();
        assert!(
            slot.try_lock().unwrap().is_none(),
            "the session left with the cancelled call"
        );
    }

    /// A session turn carries the same call details as a one-shot call: the time measured here
    /// and the CLI version.
    #[cfg(unix)]
    #[tokio::test]
    async fn session_calls_keep_wall_time_and_cli_version() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_stream_cli(dir.path(), ANSWER_EACH_LINE);
        let p = ClaudeCodeProvider::new(&LlmConfig::default()).with_binary(&bin);
        let mut r = req("tester-1", "Walk the home page");
        let first = p.complete(r.clone(), None).await.unwrap();
        r.messages.push(first.message());
        r.messages.push(Message::user_text("next"));
        let second = p.complete(r, None).await.unwrap();
        assert_eq!(lines(dir.path(), "starts.txt").len(), 1, "one session");
        for resp in [&first, &second] {
            let raw = resp.raw.as_ref().expect("raw CLI metadata kept");
            assert_eq!(raw["cli_version"], "9.9.9 (Claude Code)");
            assert!(raw["wall_ms"].is_u64(), "wall_ms: {raw}");
            assert_eq!(raw["cli_result"]["subtype"], "success");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn sessions_can_be_turned_off() {
        let dir = tempfile::tempdir().unwrap();
        let bin = fake_stream_cli(dir.path(), "cat > '@DIR@/stdin.txt'\ncat '@OUT@'");
        let p = ClaudeCodeProvider::new(&LlmConfig::default())
            .with_binary(&bin)
            .with_sessions(false);
        p.complete(req("recon-1", "Map the site"), None)
            .await
            .unwrap();
        assert!(lines(dir.path(), "stdin.txt")[0].contains("Map the site"));
    }

    /// Two turns through the installed CLI in one session. Run with
    /// `DISCOVERY_LIVE_TESTS=1 cargo test -p discovery-ai-llm -- --ignored live_session`.
    #[tokio::test]
    #[ignore]
    async fn live_session_remembers_the_first_turn() {
        if std::env::var("DISCOVERY_LIVE_TESTS").ok().as_deref() != Some("1") {
            eprintln!("skipped: set DISCOVERY_LIVE_TESTS=1");
            return;
        }
        let p = ClaudeCodeProvider::new(&crate::config::LlmConfig::from_env("claude-code"));
        let mut r = LlmRequest {
            model: "claude-haiku-5-5".into(),
            system: "You are a test harness assistant. Answer in one short line.".into(),
            messages: vec![Message::user_text(
                "Remember the code word heron-41 and reply OK.",
            )],
            tools: vec![],
            max_tokens: 0,
            effort: None,
            agent_id: "live-1".into(),
        };
        let first = p.complete(r.clone(), None).await.expect("live call");
        r.messages.push(first.message());
        r.messages.push(Message::user_text(
            "What was the code word? Reply with it only.",
        ));
        let second = p.complete(r, None).await.expect("live call 2");
        eprintln!("second: {second:?}");
        assert!(second.message().text().contains("heron-41"));
    }
}
