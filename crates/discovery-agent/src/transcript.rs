//! Per-agent JSONL transcripts (`transcripts/<agent>.jsonl`). Best effort: I/O errors are
//! logged, never fatal.

use std::io::Write;
use std::path::PathBuf;

use chrono::Utc;
use discovery_llm::{ContentBlock, Message, ToolResultContent};
use serde_json::{Value, json};

pub(crate) struct Transcript {
    path: PathBuf,
}

impl Transcript {
    pub fn new(dir: PathBuf, agent_id: &str) -> Self {
        let _ = std::fs::create_dir_all(&dir);
        Transcript {
            path: dir.join(format!("{agent_id}.jsonl")),
        }
    }

    pub fn write(&self, kind: &str, mut payload: Value) {
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("ts".into(), json!(Utc::now()));
            obj.insert("kind".into(), json!(kind));
        }
        let line = match serde_json::to_string(&payload) {
            Ok(l) => l,
            Err(_) => return,
        };
        let res = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .and_then(|mut f| writeln!(f, "{line}"));
        if let Err(e) = res {
            tracing::warn!("transcript write failed ({}): {e}", self.path.display());
        }
    }

    pub fn message(&self, turn: u32, msg: &Message) {
        self.write(
            "message",
            json!({ "turn": turn, "message": strip_images(msg) }),
        );
    }
}

/// Copy of a message with base64 image payloads replaced by their size (transcripts stay small).
fn strip_images(msg: &Message) -> Value {
    let mut m = msg.clone();
    for block in &mut m.content {
        match block {
            ContentBlock::Image { data, .. } => {
                *data = format!("<{} bytes base64 omitted>", data.len())
            }
            ContentBlock::ToolResult { content, .. } => {
                for c in content {
                    if let ToolResultContent::Image { data, .. } = c {
                        *data = format!("<{} bytes base64 omitted>", data.len());
                    }
                }
            }
            _ => {}
        }
    }
    serde_json::to_value(&m).unwrap_or(Value::Null)
}
