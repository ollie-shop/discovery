//! Text tool-call protocol for providers without native tool use.
//!
//! Contract: an [`LlmRequest`](crate::LlmRequest) always carries `tools` and the runtime
//! always sees [`ContentBlock::ToolUse`] / [`ContentBlock::ToolResult`] blocks. Providers
//! without native tools (e.g. `claude-code`) use this module internally:
//!
//! 1. [`render_tools_prompt`] appends a tool catalogue + exact call format to the system prompt.
//! 2. The model replies with one or more
//!    `<tool_call>{"name": "...", "input": {...}}</tool_call>` blocks.
//! 3. [`parse_tool_calls`] turns the reply into `Text` + `ToolUse` blocks (ids `call_<n>`).
//! 4. Earlier turns are replayed as text: tool calls via [`render_tool_call`], results via
//!    [`render_tool_result`] (`<tool_result id=".." name="..">…</tool_result>`), whole
//!    conversations via [`render_transcript`].
//!
//! Malformed calls never disappear silently: a call whose JSON cannot be parsed becomes a
//! `ToolUse` with input `{"INVALID_JSON": "<raw>"}` (name recovered when possible, else
//! [`INVALID_TOOL_NAME`]), so the runtime returns an error result the model can react to.

use std::collections::HashMap;

use serde_json::{Map, Value, json};

use crate::types::{ContentBlock, Message, Role, ToolDef, ToolResultContent};

/// Opening tag of a text tool call.
pub const TOOL_CALL_OPEN: &str = "<tool_call>";
/// Closing tag of a text tool call.
pub const TOOL_CALL_CLOSE: &str = "</tool_call>";
/// Key used for tool inputs whose JSON could not be parsed: `{"INVALID_JSON": "<raw>"}`.
pub const INVALID_JSON_KEY: &str = "INVALID_JSON";
/// Tool name used when a malformed call does not even reveal its name.
pub const INVALID_TOOL_NAME: &str = "INVALID_TOOL_CALL";

/// `{"INVALID_JSON": raw}` — the input given to tool calls whose arguments are not valid JSON.
pub fn invalid_json_input(raw: &str) -> Value {
    json!({ INVALID_JSON_KEY: raw })
}

/// Render the tool catalogue and the exact call format as a system-prompt section.
///
/// Returns an empty string when `tools` is empty. Output is deterministic for a given
/// tool list (stable prompt prefix → prompt caching keeps working).
pub fn render_tools_prompt(tools: &[ToolDef]) -> String {
    if tools.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "# Tools\n\n\
You have no built-in tools. You can only act through the tools listed below, by writing tool calls in your reply.\n\n\
To call a tool, write a block in exactly this format (the content is one JSON object with the keys \"name\" and \"input\"):\n\n\
<tool_call>{\"name\": \"TOOL_NAME\", \"input\": {\"arg\": \"value\"}}</tool_call>\n\n\
Rules:\n\
- \"input\" must be a JSON object that matches the tool's input schema. Use valid JSON (double quotes, no comments, no trailing commas).\n\
- You may write several <tool_call> blocks in one reply; they run in the order written.\n\
- You may write short text before your tool calls. After your last tool call, stop and wait.\n\
- Results arrive in the next user turn as <tool_result id=\"call_N\" name=\"TOOL_NAME\">...</tool_result> blocks (status=\"error\" when the call failed). Never write <tool_result> blocks yourself and never guess results.\n\
- When no tool is needed, reply with plain text only.\n\n\
## Available tools\n",
    );
    for t in tools {
        let schema = serde_json::to_string_pretty(&t.input_schema)
            .unwrap_or_else(|_| t.input_schema.to_string());
        out.push_str(&format!(
            "\n### {}\n\n{}\n\nInput schema:\n```json\n{}\n```\n",
            t.name,
            t.description.trim(),
            schema
        ));
    }
    out
}

/// Render one call the way the model is asked to write it (used to replay assistant turns).
pub fn render_tool_call(name: &str, input: &Value) -> String {
    let body = json!({ "name": name, "input": input });
    format!("{TOOL_CALL_OPEN}{body}{TOOL_CALL_CLOSE}")
}

/// Render a tool result as `<tool_result id=".." name="..">…</tool_result>`.
///
/// Images cannot travel through a text protocol and become `[image omitted]`.
pub fn render_tool_result(
    id: &str,
    name: &str,
    content: &[ToolResultContent],
    is_error: bool,
) -> String {
    let status = if is_error { " status=\"error\"" } else { "" };
    let body = content
        .iter()
        .map(|c| match c {
            ToolResultContent::Text { text } => escape_result(text),
            ToolResultContent::Image { media_type, .. } => {
                format!("[image omitted ({media_type})]")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "<tool_result id=\"{}\" name=\"{}\"{status}>\n{body}\n</tool_result>",
        escape_attr(id),
        escape_attr(name)
    )
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
}

/// Keep tool output from closing the result block early.
fn escape_result(s: &str) -> String {
    s.replace("</tool_result>", "<\\/tool_result>")
}

/// Number of `ToolUse` blocks in `messages` (use `count + 1` as the next `call_<n>` id).
pub fn count_tool_uses(messages: &[Message]) -> usize {
    messages
        .iter()
        .flat_map(|m| m.content.iter())
        .filter(|b| matches!(b, ContentBlock::ToolUse { .. }))
        .count()
}

/// Parse a model reply into `Text` and `ToolUse` blocks, in order.
///
/// * Multiple `<tool_call>` blocks are supported; ids are `call_<next_id>`, `call_<next_id+1>`…
/// * Tolerates whitespace, ```` ```json ```` fences inside or around the tags, a missing closing
///   tag at the very end, trailing text inside the tag after the JSON object, `arguments` /
///   `parameters` / `args` instead of `input`, and `input` given as a JSON string.
/// * Anything from the first `<tool_result` on is dropped: the model must never invent results.
/// * Unparseable JSON → `ToolUse` with input `{"INVALID_JSON": raw}`.
pub fn parse_tool_calls(text: &str, next_id: usize) -> Vec<ContentBlock> {
    let text = match text.find("<tool_result") {
        Some(pos) => &text[..pos],
        None => text,
    };
    let mut blocks = Vec::new();
    let mut rest = text;
    let mut n = next_id;
    loop {
        match rest.find(TOOL_CALL_OPEN) {
            None => {
                push_text(&mut blocks, rest);
                break;
            }
            Some(start) => {
                push_text(&mut blocks, &rest[..start]);
                let after = &rest[start + TOOL_CALL_OPEN.len()..];
                let (inner, remaining) = match after.find(TOOL_CALL_CLOSE) {
                    Some(end) => (&after[..end], &after[end + TOOL_CALL_CLOSE.len()..]),
                    None => (after, ""),
                };
                blocks.push(parse_one(inner, n));
                n += 1;
                rest = remaining;
            }
        }
    }
    blocks
}

fn push_text(blocks: &mut Vec<ContentBlock>, s: &str) {
    // Models sometimes echo the transcript's turn headers (`### USER` / `### ASSISTANT`).
    let cleaned: String;
    let s = if s.lines().any(is_turn_header) {
        cleaned = s
            .lines()
            .filter(|l| !is_turn_header(l))
            .collect::<Vec<_>>()
            .join("\n");
        cleaned.as_str()
    } else {
        s
    };
    let t = s.trim();
    if t.is_empty() || is_only_fences(t) {
        return;
    }
    // Drop a dangling fence opener/closer that only wrapped the tool call.
    let t = strip_edge_fences(t);
    if !t.is_empty() {
        blocks.push(ContentBlock::text(t));
    }
}

fn is_turn_header(line: &str) -> bool {
    matches!(line.trim(), "### USER" | "### ASSISTANT")
}

fn is_only_fences(s: &str) -> bool {
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .all(|l| l.starts_with("```"))
}

fn strip_edge_fences(s: &str) -> &str {
    let mut t = s;
    if let Some(last_nl) = t.rfind('\n')
        && t[last_nl + 1..].trim().starts_with("```")
    {
        t = t[..last_nl].trim_end();
    }
    if t.starts_with("```")
        && let Some(nl) = t.find('\n')
    {
        t = t[nl + 1..].trim_start();
    }
    t
}

/// Remove a surrounding ```` ```json ```` fence from a call body.
fn strip_fences(s: &str) -> &str {
    let mut t = s.trim();
    if t.starts_with("```") {
        t = match t.find('\n') {
            Some(nl) => &t[nl + 1..],
            None => t.trim_start_matches('`'),
        };
    }
    let t = t.trim_end();
    t.strip_suffix("```").unwrap_or(t).trim()
}

fn parse_one(inner: &str, n: usize) -> ContentBlock {
    let id = format!("call_{n}");
    let raw = strip_fences(inner);
    // First JSON value wins; trailing junk inside the tag is ignored.
    let mut first = serde_json::Deserializer::from_str(raw)
        .into_iter::<Value>()
        .next();
    if !matches!(first, Some(Ok(Value::Object(_)))) {
        // Models sometimes drop a closing brace/bracket or quote at the end: repair and retry.
        let repaired = repair_json(raw);
        if let Ok(v @ Value::Object(_)) = serde_json::from_str::<Value>(&repaired) {
            first = Some(Ok(v));
        }
    }
    if let Some(Ok(Value::Object(map))) = first
        && let Some(name) = pick_str(&map, &["name", "tool", "tool_name"])
    {
        let input = match pick(&map, &["input", "arguments", "parameters", "args"]) {
            // Arguments written at the top level next to `name`: use them as the input.
            None | Some(Value::Null) => Value::Object(
                map.iter()
                    .filter(|(k, _)| {
                        !matches!(
                            k.as_str(),
                            "name"
                                | "tool"
                                | "tool_name"
                                | "id"
                                | "input"
                                | "arguments"
                                | "parameters"
                                | "args"
                        )
                    })
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            ),
            Some(Value::String(s)) => match serde_json::from_str::<Value>(s) {
                Ok(v @ Value::Object(_)) => v,
                _ => invalid_json_input(s),
            },
            Some(v) => v.clone(),
        };
        return ContentBlock::ToolUse {
            id,
            name: name.to_string(),
            input,
        };
    }
    let name = sniff_name(raw).unwrap_or_else(|| INVALID_TOOL_NAME.to_string());
    ContentBlock::ToolUse {
        id,
        name,
        input: invalid_json_input(raw),
    }
}

/// Close an unterminated string and unbalanced `{`/`[` at the end of a JSON text.
fn repair_json(raw: &str) -> String {
    let mut stack: Vec<char> = Vec::new();
    let (mut in_str, mut esc) = (false, false);
    for c in raw.chars() {
        if in_str {
            match (esc, c) {
                (true, _) => esc = false,
                (false, '\\') => esc = true,
                (false, '"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => stack.push('}'),
            '[' => stack.push(']'),
            '}' | ']' if stack.last() == Some(&c) => {
                stack.pop();
            }
            _ => {}
        }
    }
    let mut out = raw.trim_end().trim_end_matches(',').to_string();
    if in_str {
        out.push('"');
    }
    while let Some(c) = stack.pop() {
        out.push(c);
    }
    out
}

fn pick<'a>(map: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a Value> {
    keys.iter().find_map(|k| map.get(*k))
}

fn pick_str<'a>(map: &'a Map<String, Value>, keys: &[&str]) -> Option<&'a str> {
    pick(map, keys)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
}

/// Best-effort `"name": "x"` extraction from broken JSON.
fn sniff_name(raw: &str) -> Option<String> {
    let idx = raw.find("\"name\"")?;
    let rest = raw[idx + 6..]
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    let end = rest.find('"')?;
    let name = &rest[..end];
    (!name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
    .then(|| name.to_string())
}

/// Render content blocks as text (tool calls/results via the protocol, images as placeholders,
/// opaque provider blocks dropped). `names` maps tool_use ids → tool names.
fn render_blocks(blocks: &[ContentBlock], names: &HashMap<String, String>) -> String {
    blocks
        .iter()
        .filter_map(|b| match b {
            ContentBlock::Text { text } => Some(text.clone()),
            ContentBlock::Image { media_type, .. } => {
                Some(format!("[image omitted ({media_type})]"))
            }
            ContentBlock::ToolUse { name, input, .. } => Some(render_tool_call(name, input)),
            ContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } => {
                let name = names
                    .get(tool_use_id)
                    .map(String::as_str)
                    .unwrap_or("unknown");
                Some(render_tool_result(tool_use_id, name, content, *is_error))
            }
            ContentBlock::Opaque { .. } => None,
        })
        .filter(|s| !s.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Render a message as protocol text (useful for providers that take plain-text turns).
pub fn render_message(message: &Message, all: &[Message]) -> String {
    render_blocks(&message.content, &tool_names(all))
}

fn tool_names(messages: &[Message]) -> HashMap<String, String> {
    messages
        .iter()
        .flat_map(|m| m.content.iter())
        .filter_map(|b| match b {
            ContentBlock::ToolUse { id, name, .. } => Some((id.clone(), name.clone())),
            _ => None,
        })
        .collect()
}

/// Serialize a whole conversation into one prompt for stateless, text-only backends.
///
/// A conversation consisting of a single user message is rendered as-is. Longer
/// conversations are wrapped in `<conversation>` with `### USER` / `### ASSISTANT` turn
/// headers and an instruction to write only the next assistant reply.
pub fn render_transcript(messages: &[Message]) -> String {
    let names = tool_names(messages);
    if let [only] = messages
        && only.role == Role::User
    {
        return render_blocks(&only.content, &names);
    }
    let mut out = String::from(
        "The conversation so far is inside <conversation> below, oldest turn first. Turns start with \
`### USER` or `### ASSISTANT`; the ASSISTANT turns are your own earlier replies (their tool calls \
were executed and the results are in the following USER turn). Continue the conversation: write \
ONLY your next ASSISTANT reply. Do not repeat the transcript, do not write turn headers, and never \
write <tool_result> blocks yourself.\n\n<conversation>\n",
    );
    for m in messages {
        let header = match m.role {
            Role::User => "### USER",
            Role::Assistant => "### ASSISTANT",
        };
        let body = render_blocks(&m.content, &names);
        out.push_str(header);
        out.push('\n');
        out.push_str(if body.is_empty() { "(empty)" } else { &body });
        out.push_str("\n\n");
    }
    out.push_str("</conversation>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool_use(b: &ContentBlock) -> (&str, &str, &Value) {
        match b {
            ContentBlock::ToolUse { id, name, input } => (id, name, input),
            other => panic!("expected tool use, got {other:?}"),
        }
    }

    #[test]
    fn renders_tool_prompt() {
        assert_eq!(render_tools_prompt(&[]), "");
        let tools = vec![ToolDef {
            name: "data_query".into(),
            description: "Run SQL. Call when you need numbers.".into(),
            input_schema: json!({"type":"object","properties":{"sql":{"type":"string"}},"required":["sql"]}),
        }];
        let p = render_tools_prompt(&tools);
        assert!(p.contains("### data_query"));
        assert!(p.contains("Call when you need numbers."));
        assert!(p.contains("\"sql\""));
        assert!(p.contains("<tool_call>{\"name\": \"TOOL_NAME\""));
        assert_eq!(p, render_tools_prompt(&tools), "deterministic");
    }

    #[test]
    fn parses_multiple_calls_with_text() {
        let reply = "Let me check two things.\n<tool_call>{\"name\": \"a\", \"input\": {\"x\": 1}}</tool_call>\n\n<tool_call>\n```json\n{\"name\":\"b\",\"input\":{}}\n```\n</tool_call>\nDone.";
        let blocks = parse_tool_calls(reply, 3);
        assert_eq!(blocks.len(), 4);
        assert_eq!(blocks[0], ContentBlock::text("Let me check two things."));
        assert_eq!(tool_use(&blocks[1]), ("call_3", "a", &json!({"x": 1})));
        assert_eq!(tool_use(&blocks[2]), ("call_4", "b", &json!({})));
        assert_eq!(blocks[3], ContentBlock::text("Done."));
    }

    #[test]
    fn tolerates_variants() {
        // fences around the tags, `arguments` as a JSON string, trailing junk, missing close tag
        let reply = "```xml\n<tool_call>{\"name\":\"a\",\"arguments\":\"{\\\"q\\\": 2}\"}</tool_call>\n```\n<tool_call> {\"tool\":\"b\",\"parameters\":{\"k\":\"v\"}} oops</tool_call><tool_call>{\"name\":\"c\",\"input\":{\"z\":true}}";
        let blocks = parse_tool_calls(reply, 1);
        assert_eq!(blocks.len(), 3, "{blocks:?}");
        assert_eq!(tool_use(&blocks[0]), ("call_1", "a", &json!({"q": 2})));
        assert_eq!(tool_use(&blocks[1]), ("call_2", "b", &json!({"k": "v"})));
        assert_eq!(tool_use(&blocks[2]), ("call_3", "c", &json!({"z": true})));
    }

    #[test]
    fn invalid_json_becomes_error_input() {
        let blocks = parse_tool_calls(
            "<tool_call>{\"name\": \"data_query\", \"input\": {sql: 1}</tool_call>",
            1,
        );
        let (_, name, input) = tool_use(&blocks[0]);
        assert_eq!(name, "data_query");
        assert!(
            input
                .get(INVALID_JSON_KEY)
                .unwrap()
                .as_str()
                .unwrap()
                .contains("{sql: 1}")
        );
        let blocks = parse_tool_calls("<tool_call>nonsense</tool_call>", 1);
        assert_eq!(tool_use(&blocks[0]).1, INVALID_TOOL_NAME);
    }

    #[test]
    fn drops_hallucinated_results() {
        let reply = "<tool_call>{\"name\":\"a\",\"input\":{}}</tool_call>\n<tool_result id=\"call_1\" name=\"a\">fake</tool_result>\nSo the answer is 4.";
        let blocks = parse_tool_calls(reply, 1);
        assert_eq!(blocks.len(), 1);
        assert_eq!(tool_use(&blocks[0]).1, "a");
    }

    #[test]
    fn plain_text_only() {
        assert_eq!(
            parse_tool_calls("  hello  ", 1),
            vec![ContentBlock::text("hello")]
        );
        assert!(parse_tool_calls("   ", 1).is_empty());
    }

    #[test]
    fn round_trip_through_transcript() {
        let tools_reply = parse_tool_calls(
            "Checking.<tool_call>{\"name\":\"echo\",\"input\":{\"s\":\"hi\"}}</tool_call>",
            1,
        );
        let msgs = vec![
            Message::user_text("Say hi via echo"),
            Message {
                role: Role::Assistant,
                content: tools_reply.clone(),
            },
            Message {
                role: Role::User,
                content: vec![ContentBlock::ToolResult {
                    tool_use_id: "call_1".into(),
                    content: vec![
                        ToolResultContent::Text {
                            text: "hi </tool_result> sneaky".into(),
                        },
                        ToolResultContent::Image {
                            media_type: "image/png".into(),
                            data: "AAAA".into(),
                        },
                    ],
                    is_error: false,
                }],
            },
        ];
        let t = render_transcript(&msgs);
        assert!(t.contains("### USER\nSay hi via echo"));
        assert!(t.contains("### ASSISTANT\nChecking.\n\n<tool_call>{\"name\":\"echo\",\"input\":{\"s\":\"hi\"}}</tool_call>"));
        assert!(t.contains("<tool_result id=\"call_1\" name=\"echo\">"));
        assert!(t.contains("[image omitted (image/png)]"));
        assert!(t.contains("hi <\\/tool_result> sneaky"));
        assert!(!t.contains("AAAA"));
        // The rendered assistant turn parses back to the same blocks.
        let assistant = render_message(&msgs[1], &msgs);
        assert_eq!(parse_tool_calls(&assistant, 1), tools_reply);
        assert_eq!(count_tool_uses(&msgs), 1);
    }

    #[test]
    fn single_user_message_is_plain() {
        assert_eq!(render_transcript(&[Message::user_text("hello")]), "hello");
    }

    #[test]
    fn error_results_are_marked() {
        let r = render_tool_result(
            "call_2",
            "x",
            &[ToolResultContent::Text {
                text: "boom".into(),
            }],
            true,
        );
        assert_eq!(
            r,
            "<tool_result id=\"call_2\" name=\"x\" status=\"error\">\nboom\n</tool_result>"
        );
    }
}

#[cfg(test)]
mod repair_tests {
    use super::*;

    #[test]
    fn echoed_turn_headers_are_dropped() {
        let text = "Next I'll query.\n### USER\n\n<tool_call>{\"name\":\"q\",\"input\":{}}</tool_call>\n### USER";
        let blocks = parse_tool_calls(text, 0);
        assert_eq!(blocks.len(), 2, "{blocks:?}");
        match &blocks[0] {
            ContentBlock::Text { text, .. } => assert_eq!(text, "Next I'll query."),
            other => panic!("unexpected {other:?}"),
        }
        assert!(matches!(&blocks[1], ContentBlock::ToolUse { name, .. } if name == "q"));
    }

    #[test]
    fn repairs_missing_closing_brace() {
        let text = r#"<tool_call>{"name":"record_observation","input":{"kind":"data","metrics":{"a":1}}</tool_call>"#;
        let blocks = parse_tool_calls(text, 0);
        match &blocks[0] {
            ContentBlock::ToolUse { name, input, .. } => {
                assert_eq!(name, "record_observation");
                assert_eq!(input["kind"], "data");
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn top_level_arguments_become_input() {
        let text = r#"<tool_call>{"name":"record_shopper","label":"Hurried mobile","device":"mobile"}</tool_call>"#;
        match &parse_tool_calls(text, 0)[0] {
            ContentBlock::ToolUse { input, .. } => assert_eq!(input["label"], "Hurried mobile"),
            other => panic!("unexpected {other:?}"),
        }
    }
}
