//! Browser tools (category `browser`) wrapping Playwright MCP tools.

use std::sync::Arc;

use async_trait::async_trait;
use discovery_core::tool::parse_input;
use discovery_core::{Tool, ToolCtx, ToolError, ToolOutput, ToolSpec};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::session::{
    BrowserSession, SessionState, clean_response, drop_blocked_requests, mask_emails, section,
    truncate_chars,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Navigate,
    Snapshot,
    Click,
    Type,
    Select,
    PressKey,
    Back,
    Wait,
    SetDevice,
    Screenshot,
    Console,
    Network,
    Measure,
}

pub(crate) const ALL_OPS: [Op; 13] = [
    Op::Navigate,
    Op::Snapshot,
    Op::Click,
    Op::Type,
    Op::Select,
    Op::PressKey,
    Op::Back,
    Op::Wait,
    Op::SetDevice,
    Op::Screenshot,
    Op::Console,
    Op::Network,
    Op::Measure,
];

pub(crate) struct BrowserTool {
    pub op: Op,
    pub session: Arc<BrowserSession>,
}

pub(crate) fn browser_tools(session: &Arc<BrowserSession>) -> Vec<Arc<dyn Tool>> {
    ALL_OPS
        .iter()
        .map(|&op| {
            Arc::new(BrowserTool {
                op,
                session: session.clone(),
            }) as Arc<dyn Tool>
        })
        .collect()
}

fn element_ref_props() -> Value {
    json!({
        "element": {"type": "string", "description": "Human-readable description of the element, e.g. \"'Continue to payment' button\"."},
        "ref": {"type": "string", "description": "Exact element ref from the latest browser_snapshot (e.g. \"e42\"), or a unique CSS selector."}
    })
}

fn spec(op: Op) -> ToolSpec {
    let (name, description, schema, read_only) = match op {
        Op::Navigate => (
            "browser_navigate",
            "Open a URL in this session's browser (absolute, or relative to the current page). Returns the \
             page's accessibility snapshot with element refs for browser_click/browser_type. Start every \
             journey here.",
            json!({"type": "object", "properties": {
                "url": {"type": "string", "description": "URL to open."},
                "include_snapshot": {"type": "boolean", "description": "Return the snapshot (default true)."}
            }, "required": ["url"]}),
            false,
        ),
        Op::Snapshot => (
            "browser_snapshot",
            "Read the current page as an accessibility snapshot (roles, names, [ref=…] ids). Call it to see \
             what a shopper sees before acting, and after anything changes. Truncated at ~15k chars; pass \
             `ref` to scope to one region.",
            json!({"type": "object", "properties": {
                "ref": {"type": "string", "description": "Scope to this element ref / selector."},
                "boxes": {"type": "boolean", "description": "Include each element's bounding box [box=x,y,w,h]."},
                "max_chars": {"type": "integer", "minimum": 500, "description": "Truncation limit (default 15000)."}
            }}),
            true,
        ),
        Op::Click => (
            "browser_click",
            "Click an element (by ref from the latest snapshot). Returns the updated snapshot. A transaction \
             guard refuses clicks that would place an order or pay (e.g. \"Place order\", \"Finalizar compra\").",
            {
                let mut p = element_ref_props();
                p["double_click"] = json!({"type": "boolean"});
                p["include_snapshot"] = json!({"type": "boolean", "description": "Return the snapshot (default true)."});
                json!({"type": "object", "properties": p, "required": ["element", "ref"]})
            },
            false,
        ),
        Op::Type => (
            "browser_type",
            "Type into an input (by ref). Use synthetic test data only (e.g. shopper@example.com). Typing into \
             card number / CVV / expiry fields is refused by the transaction guard.",
            {
                let mut p = element_ref_props();
                p["text"] = json!({"type": "string"});
                p["submit"] =
                    json!({"type": "boolean", "description": "Press Enter after typing."});
                p["slowly"] = json!({"type": "boolean", "description": "Type one character at a time (triggers key handlers)."});
                p["include_snapshot"] = json!({"type": "boolean"});
                json!({"type": "object", "properties": p, "required": ["element", "ref", "text"]})
            },
            false,
        ),
        Op::Select => (
            "browser_select",
            "Select option(s) in a <select> dropdown (by ref).",
            {
                let mut p = element_ref_props();
                p["values"] = json!({"type": "array", "items": {"type": "string"}, "description": "Option values or labels."});
                p["include_snapshot"] = json!({"type": "boolean"});
                json!({"type": "object", "properties": p, "required": ["element", "ref", "values"]})
            },
            false,
        ),
        Op::PressKey => (
            "browser_press_key",
            "Press a keyboard key (e.g. `Enter`, `Escape`, `Tab`, `ArrowDown`) on the focused element. \
             Enter/Space on an order button is refused by the transaction guard.",
            json!({"type": "object", "properties": {
                "key": {"type": "string"},
                "include_snapshot": {"type": "boolean"}
            }, "required": ["key"]}),
            false,
        ),
        Op::Back => (
            "browser_back",
            "Go back to the previous page in history. Returns the snapshot.",
            json!({"type": "object", "properties": {"include_snapshot": {"type": "boolean"}}}),
            false,
        ),
        Op::Wait => (
            "browser_wait",
            "Wait for text to appear/disappear or for a number of seconds (max 30), e.g. after an async \
             update. Returns the snapshot.",
            json!({"type": "object", "properties": {
                "seconds": {"type": "number", "description": "Seconds to wait (or the timeout for text/text_gone)."},
                "text": {"type": "string"},
                "text_gone": {"type": "string"},
                "include_snapshot": {"type": "boolean"}
            }}),
            true,
        ),
        Op::SetDevice => (
            "browser_set_device",
            "Switch device emulation: `desktop`, `mobile`, `tablet` or a Playwright device name (\"iPhone 15\", \
             \"Pixel 7\"). Restarts the browser (fresh cookies/storage) and reopens the current URL. Also \
             recovers a crashed browser.",
            json!({"type": "object", "properties": {
                "device": {"type": "string"},
                "user_agent": {"type": "string", "description": "Optional user agent override (e.g. desktop Safari)."}
            }, "required": ["device"]}),
            false,
        ),
        Op::Screenshot => (
            "browser_screenshot",
            "Capture the viewport (or the full page / one element) as evidence: saves a PNG under evidence/, \
             records a verified-firsthand Evidence on the board and returns its id (cite it in observations) \
             plus the image.",
            json!({"type": "object", "properties": {
                "summary": {"type": "string", "description": "What this screenshot proves, one sentence (stored on the evidence)."},
                "full_page": {"type": "boolean"},
                "ref": {"type": "string", "description": "Screenshot only this element."},
                "element": {"type": "string", "description": "Description of that element."},
                "include_image": {"type": "boolean", "description": "Return the image to you (default true)."}
            }}),
            true,
        ),
        Op::Console => (
            "browser_console",
            "Read the page's console messages (JS errors, warnings). Use it when a button seems to do nothing.",
            json!({"type": "object", "properties": {
                "level": {"type": "string", "enum": ["error", "warning", "info", "debug"], "description": "Minimum level (default warning)."},
                "all": {"type": "boolean", "description": "Since the session started, not just since the last navigation."}
            }}),
            true,
        ),
        Op::Network => (
            "browser_network",
            "List network requests since the page loaded (method, URL, status, failures; no bodies). Use it to \
             spot failing API calls or slow endpoints.",
            json!({"type": "object", "properties": {
                "filter": {"type": "string", "description": "Only URLs matching this regexp."},
                "include_static": {"type": "boolean", "description": "Include successful images/fonts/scripts."},
                "all": {"type": "boolean"}
            }}),
            true,
        ),
        Op::Measure => (
            "browser_measure",
            "Read-only measurements. `timings`: navigation/paint/LCP/CLS timings and heaviest resources. \
             `element`: bounding box, visibility, in-viewport and *covered_by* (what overlays it) for a \
             selector or ref — use it to prove an element is hidden or covered on this device.",
            json!({"type": "object", "properties": {
                "what": {"type": "string", "enum": ["timings", "element"]},
                "selector": {"type": "string", "description": "Plain CSS selector, as for document.querySelectorAll (for `element`; up to 10 matches). Playwright syntax such as `:has-text()`, `text=` or `>>` fails: to target an element by its text, pass its `ref` from the snapshot."},
                "ref": {"type": "string", "description": "Element ref from the snapshot (for `element`)."},
                "element": {"type": "string", "description": "Description of the element (with `ref`)."}
            }, "required": ["what"]}),
            true,
        ),
    };
    ToolSpec {
        name: name.into(),
        description: description.into(),
        input_schema: schema,
        read_only,
        category: "browser".into(),
    }
}

/// Playwright-only selector syntax that `document.querySelectorAll` rejects. Models reach for
/// it when they know an element by its text.
fn playwright_only_syntax(selector: &str) -> Option<&'static str> {
    let engine = ["text=", "xpath=", "internal:", "//"]
        .into_iter()
        .find(|prefix| selector.trim_start().starts_with(prefix));
    let code = outside_strings(selector);
    engine.or_else(|| {
        [
            ":has-text(",
            ":text(",
            ":text-is(",
            ":text-matches(",
            ":visible",
            ":nth-match(",
            ">>",
        ]
        .into_iter()
        .find(|syntax| code.contains(syntax))
    })
}

/// `selector` without its quoted strings and escaped characters, which are data in CSS
/// (`[aria-label="Next >>"]`, `.a\:visible`), not syntax.
fn outside_strings(selector: &str) -> String {
    let mut code = String::with_capacity(selector.len());
    let mut quote = None;
    let mut chars = selector.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (_, '\\') => {
                chars.next();
            }
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if c == q => quote = None,
            (None, _) => code.push(c),
            (Some(_), _) => {}
        }
    }
    code
}

#[derive(Deserialize)]
struct NavigateIn {
    url: String,
    #[serde(default = "yes")]
    include_snapshot: bool,
}
#[derive(Deserialize)]
struct SnapshotIn {
    #[serde(default, rename = "ref")]
    target: Option<String>,
    #[serde(default)]
    boxes: bool,
    #[serde(default)]
    max_chars: Option<usize>,
}
#[derive(Deserialize)]
struct ClickIn {
    element: String,
    #[serde(rename = "ref")]
    target: String,
    #[serde(default)]
    double_click: bool,
    #[serde(default = "yes")]
    include_snapshot: bool,
}
#[derive(Deserialize)]
struct TypeIn {
    element: String,
    #[serde(rename = "ref")]
    target: String,
    text: String,
    #[serde(default)]
    submit: bool,
    #[serde(default)]
    slowly: bool,
    #[serde(default = "yes")]
    include_snapshot: bool,
}
#[derive(Deserialize)]
struct SelectIn {
    element: String,
    #[serde(rename = "ref")]
    target: String,
    values: Vec<String>,
    #[serde(default = "yes")]
    include_snapshot: bool,
}
#[derive(Deserialize)]
struct KeyIn {
    key: String,
    #[serde(default = "yes")]
    include_snapshot: bool,
}
#[derive(Deserialize)]
struct SnapOnly {
    #[serde(default = "yes")]
    include_snapshot: bool,
}
#[derive(Deserialize)]
struct WaitIn {
    #[serde(default)]
    seconds: Option<f64>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    text_gone: Option<String>,
    #[serde(default = "yes")]
    include_snapshot: bool,
}
#[derive(Deserialize)]
struct DeviceIn {
    device: String,
    #[serde(default)]
    user_agent: Option<String>,
}
#[derive(Deserialize)]
pub(crate) struct ScreenshotIn {
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub full_page: bool,
    #[serde(default, rename = "ref")]
    pub target: Option<String>,
    #[serde(default)]
    pub element: Option<String>,
    #[serde(default = "yes")]
    pub include_image: bool,
}
#[derive(Deserialize)]
struct ConsoleIn {
    #[serde(default)]
    level: Option<String>,
    #[serde(default)]
    all: bool,
}
#[derive(Deserialize)]
struct NetworkIn {
    #[serde(default)]
    filter: Option<String>,
    #[serde(default)]
    include_static: bool,
    #[serde(default)]
    all: bool,
}
#[derive(Deserialize)]
struct MeasureIn {
    what: String,
    #[serde(default)]
    selector: Option<String>,
    #[serde(default, rename = "ref")]
    target: Option<String>,
    #[serde(default)]
    element: Option<String>,
}

fn yes() -> bool {
    true
}

#[async_trait]
impl Tool for BrowserTool {
    fn spec(&self) -> ToolSpec {
        spec(self.op)
    }

    async fn call(&self, ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
        let input = if input.is_null() { json!({}) } else { input };
        let s = &self.session;
        let mut st = s.lock().await?;
        let st = &mut *st;
        match self.op {
            Op::Navigate => {
                let i: NavigateIn = parse_input(input)?;
                let url = resolve_url(st.url.as_deref(), &i.url)?;
                s.check_navigation(&url)?;
                let nav = s.navigate(st, url.as_str()).await?;
                finish(s, st, &nav, i.include_snapshot).await
            }
            Op::Snapshot => {
                let i: SnapshotIn = parse_input(input)?;
                let max = i.max_chars.unwrap_or(s.cfg.snapshot_max_chars).max(500);
                let text = s
                    .snapshot_text(st, i.target.as_deref(), i.boxes, max)
                    .await?;
                Ok(ToolOutput::text(text).with_summary(page_summary(st)))
            }
            Op::Click => {
                let i: ClickIn = parse_input(input)?;
                guard_click(s, st, &i.element, &i.target).await?;
                let before = st.url.clone();
                let mut args = json!({"element": i.element, "target": i.target});
                if i.double_click {
                    args["doubleClick"] = json!(true);
                }
                let res = s.call(st, "browser_click", args).await?;
                let mut text = clean_response(&res.text());
                if st.url != before
                    && let Some(note) = s.reapply_draft(st).await
                {
                    text.push_str(&format!("\n{note}"));
                }
                finish(s, st, &text, i.include_snapshot).await
            }
            Op::Type => {
                let i: TypeIn = parse_input(input)?;
                guard_type(s, st, &i.element, &i.target, &i.text, i.submit).await?;
                let mut args = json!({"element": i.element, "target": i.target, "text": i.text});
                if i.submit {
                    args["submit"] = json!(true);
                }
                if i.slowly {
                    args["slowly"] = json!(true);
                }
                let res = s.call(st, "browser_type", args).await?;
                finish(s, st, &clean_response(&res.text()), i.include_snapshot).await
            }
            Op::Select => {
                let i: SelectIn = parse_input(input)?;
                if i.values.is_empty() {
                    return Err(ToolError::invalid("`values` must not be empty"));
                }
                let res = s
                    .call(
                        st,
                        "browser_select_option",
                        json!({"element": i.element, "target": i.target, "values": i.values}),
                    )
                    .await?;
                finish(s, st, &clean_response(&res.text()), i.include_snapshot).await
            }
            Op::PressKey => {
                let i: KeyIn = parse_input(input)?;
                if matches!(i.key.as_str(), "Enter" | "NumpadEnter" | " " | "Space")
                    && !s.guard.allows_transactions()
                {
                    let info = s
                        .evaluate(st, &element_info_js(None), None)
                        .await
                        .unwrap_or(Value::Null);
                    let texts = info_texts(&info, &[]);
                    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
                    s.guard.check_click(&refs).map_err(ToolError::Denied)?;
                    let submit = info
                        .get("form_submit")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if info.get("tag").and_then(Value::as_str) == Some("input") {
                        s.guard.check_click(&[submit]).map_err(ToolError::Denied)?;
                    }
                }
                let before = st.url.clone();
                let res = s
                    .call(st, "browser_press_key", json!({"key": i.key}))
                    .await?;
                let mut text = clean_response(&res.text());
                if st.url != before
                    && let Some(note) = s.reapply_draft(st).await
                {
                    text.push_str(&format!("\n{note}"));
                }
                finish(s, st, &text, i.include_snapshot).await
            }
            Op::Back => {
                let i: SnapOnly = parse_input(input)?;
                let res = s.call(st, "browser_navigate_back", json!({})).await?;
                let mut text = clean_response(&res.text());
                if let Some(note) = s.reapply_draft(st).await {
                    text.push_str(&format!("\n{note}"));
                }
                finish(s, st, &text, i.include_snapshot).await
            }
            Op::Wait => {
                let i: WaitIn = parse_input(input)?;
                let mut args = json!({});
                if let Some(t) = &i.text {
                    args["text"] = json!(t);
                }
                if let Some(t) = &i.text_gone {
                    args["textGone"] = json!(t);
                }
                match i.seconds {
                    Some(sec) => args["time"] = json!(sec.clamp(0.0, 30.0)),
                    None if i.text.is_none() && i.text_gone.is_none() => args["time"] = json!(1),
                    None => {}
                }
                let res = s.call(st, "browser_wait_for", args).await?;
                finish(s, st, &clean_response(&res.text()), i.include_snapshot).await
            }
            Op::SetDevice => {
                let i: DeviceIn = parse_input(input)?;
                let device = s.cfg.resolve_device(&i.device);
                s.restart(st, device.clone(), i.user_agent.clone()).await?;
                let head = format!(
                    "Browser restarted as {}{}; {}",
                    device.as_deref().unwrap_or("desktop"),
                    i.user_agent
                        .as_deref()
                        .map(|u| format!(" (UA: {u})"))
                        .unwrap_or_default(),
                    st.url
                        .as_deref()
                        .map(|u| format!("reopened {u}"))
                        .unwrap_or_else(|| "no page open yet".into())
                );
                if st.url.is_some() {
                    finish(s, st, &head, true).await
                } else {
                    Ok(ToolOutput::text(head))
                }
            }
            Op::Screenshot => {
                let i: ScreenshotIn = parse_input(input)?;
                let target = i
                    .target
                    .as_deref()
                    .map(|t| (i.element.as_deref().unwrap_or("element"), t));
                let (id, rel, data) = s
                    .screenshot_evidence(st, ctx, i.summary.clone(), i.full_page, target)
                    .await?;
                let text = format!(
                    "Saved screenshot as evidence {id} → {rel}\nPage: {} ({})\nCite {id} in record_observation.",
                    st.url.as_deref().unwrap_or("about:blank"),
                    st.device.as_deref().unwrap_or("desktop")
                );
                let mut out = ToolOutput::text(text).with_summary(format!("{id} {rel}"));
                if i.include_image {
                    out = out.with_image("image/png", data);
                }
                Ok(out)
            }
            Op::Console => {
                let i: ConsoleIn = parse_input(input)?;
                let level = i.level.unwrap_or_else(|| "warning".into());
                if !matches!(level.as_str(), "error" | "warning" | "info" | "debug") {
                    return Err(ToolError::invalid(
                        "level must be one of error, warning, info, debug",
                    ));
                }
                let mut args = json!({"level": level});
                if i.all {
                    args["all"] = json!(true);
                }
                let res = s.call(st, "browser_console_messages", args).await?;
                let body =
                    section(&res.text(), "Result").unwrap_or_else(|| clean_response(&res.text()));
                let (body, blocked) = drop_blocked_requests(&body);
                let body = truncate_chars(&mask_emails(&body), 8000, "filter by level");
                let mut text = if body.trim().is_empty() {
                    "No console messages.".to_string()
                } else {
                    body
                };
                if blocked > 0 {
                    text.push_str(&format!(
                        "\n({blocked} failed request(s) to hosts the harness blocks, such as analytics \
                         and trackers, left out: they are not page errors.)"
                    ));
                }
                Ok(ToolOutput::text(text))
            }
            Op::Network => {
                let i: NetworkIn = parse_input(input)?;
                let mut args = json!({"static": i.include_static});
                if let Some(f) = &i.filter {
                    args["filter"] = json!(f);
                }
                if i.all {
                    args["all"] = json!(true);
                }
                let res = s.call(st, "browser_network_requests", args).await?;
                let body =
                    section(&res.text(), "Result").unwrap_or_else(|| clean_response(&res.text()));
                let body = truncate_chars(&mask_emails(&body), 8000, "use `filter`");
                Ok(ToolOutput::text(if body.trim().is_empty() {
                    "No network requests.".into()
                } else {
                    body
                }))
            }
            Op::Measure => {
                let i: MeasureIn = parse_input(input)?;
                let value = match i.what.as_str() {
                    "timings" => s.evaluate(st, TIMINGS_JS, None).await?,
                    "element" => match (&i.target, &i.selector) {
                        (Some(t), _) => {
                            let element = i.element.as_deref().unwrap_or("element to measure");
                            s.evaluate(
                                st,
                                &format!("(el) => {{ {DESCRIBE_JS} return describe(el); }}"),
                                Some((element, t)),
                            )
                            .await?
                        }
                        (None, Some(sel)) => {
                            if let Some(syntax) = playwright_only_syntax(sel) {
                                return Err(ToolError::invalid(format!(
                                    "`{syntax}` is Playwright selector syntax, but `selector` takes plain CSS \
                                     (document.querySelectorAll). To target an element by its text, pass its \
                                     `ref` from the snapshot instead."
                                )));
                            }
                            let sel = serde_json::to_string(sel).unwrap_or_default();
                            let js = format!(
                                "() => {{ {DESCRIBE_JS} const all = Array.from(document.querySelectorAll({sel})); \
                                 return {{ selector: {sel}, count: all.length, viewport: {{ width: innerWidth, height: innerHeight }}, \
                                 elements: all.slice(0, 10).map(describe) }}; }}"
                            );
                            s.evaluate(st, &js, None).await?
                        }
                        (None, None) => {
                            return Err(ToolError::invalid(
                                "`element` measurements need `selector` or `ref`",
                            ));
                        }
                    },
                    other => {
                        return Err(ToolError::invalid(format!(
                            "unknown measurement `{other}` (timings | element)"
                        )));
                    }
                };
                let text = serde_json::to_string_pretty(&value).unwrap_or_default();
                Ok(ToolOutput::text(truncate_chars(
                    &mask_emails(&text),
                    8000,
                    "narrow the selector",
                )))
            }
        }
    }
}

/// Action result + (optionally) a fresh snapshot.
async fn finish(
    s: &BrowserSession,
    st: &mut SessionState,
    action_text: &str,
    include_snapshot: bool,
) -> Result<ToolOutput, ToolError> {
    // Drop the action's own Page section (superseded by the fresh snapshot).
    let head: String = strip_section(action_text, "Page");
    let mut text = head.trim().to_string();
    if include_snapshot {
        let snap = s
            .snapshot_text(st, None, false, s.cfg.snapshot_max_chars)
            .await?;
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&snap);
    } else if let Some(url) = &st.url {
        text.push_str(&format!(
            "\nPage: {url} — \"{}\"",
            st.title.clone().unwrap_or_default()
        ));
    }
    Ok(ToolOutput::text(text).with_summary(page_summary(st)))
}

fn page_summary(st: &SessionState) -> String {
    let title = st.title.clone().unwrap_or_default();
    let url = st.url.clone().unwrap_or_else(|| "about:blank".into());
    let t: String = title.chars().take(60).collect();
    format!("{t} — {url}")
}

fn strip_section(text: &str, name: &str) -> String {
    let header = format!("### {name}");
    let mut out = Vec::new();
    let mut skipping = false;
    for line in text.lines() {
        if line.starts_with("### ") {
            skipping = line.trim() == header;
        }
        if !skipping {
            out.push(line);
        }
    }
    out.join("\n")
}

fn resolve_url(current: Option<&str>, input: &str) -> Result<url::Url, ToolError> {
    let input = input.trim();
    match url::Url::parse(input) {
        Ok(u) => Ok(u),
        Err(url::ParseError::RelativeUrlWithoutBase) => {
            let base = current
                .and_then(|c| url::Url::parse(c).ok())
                .ok_or_else(|| {
                    ToolError::invalid(format!(
                        "`{input}` is relative but no page is open; pass an absolute URL"
                    ))
                })?;
            base.join(input)
                .map_err(|e| ToolError::invalid(format!("invalid url `{input}`: {e}")))
        }
        Err(e) => Err(ToolError::invalid(format!("invalid url `{input}`: {e}"))),
    }
}

/// JS returning descriptors of an element (or of `document.activeElement` when `target` is None).
pub(crate) fn element_info_js(target: Option<()>) -> String {
    let head = if target.is_some() {
        "(el) => {"
    } else {
        "() => { const el = document.activeElement;"
    };
    format!(
        r#"{head}
  if (!el || !el.tagName) return null;
  const t = (s) => (s == null ? '' : String(s)).replace(/\s+/g, ' ').trim().slice(0, 300);
  const clickable = (el.closest && el.closest('button,a,[role=button],input[type=submit],input[type=button]')) || el;
  const labels = el.labels ? Array.from(el.labels).map((l) => l.innerText).join(' ') : '';
  const form = el.form || (el.closest ? el.closest('form') : null);
  const submits = form ? Array.from(form.querySelectorAll('button:not([type=button]):not([type=reset]),input[type=submit]')).map((b) => b.innerText || b.value).join(' | ') : '';
  const attr = (n) => t(el.getAttribute(n) || (clickable.getAttribute && clickable.getAttribute(n)));
  return {{ tag: el.tagName.toLowerCase(), text: t(clickable.innerText || clickable.value || ''), aria: attr('aria-label'), title: attr('title'),
    name: t(el.getAttribute('name')), id: t(el.id), placeholder: t(el.getAttribute('placeholder')), autocomplete: t(el.getAttribute('autocomplete')),
    type: t(el.getAttribute('type')), labels: t(labels), data_testid: attr('data-testid'), form_submit: t(submits) }};
}}"#
    )
}

fn info_texts(info: &Value, extra: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = extra.iter().map(|s| s.to_string()).collect();
    if let Value::Object(map) = info {
        for k in [
            "text",
            "aria",
            "title",
            "name",
            "id",
            "placeholder",
            "autocomplete",
            "labels",
            "data_testid",
        ] {
            if let Some(s) = map.get(k).and_then(Value::as_str)
                && !s.is_empty()
            {
                v.push(s.to_string());
            }
        }
    }
    v
}

/// The snapshot line holding `[ref=<target>]` (fallback when evaluate cannot resolve the ref).
async fn snapshot_line(s: &BrowserSession, st: &mut SessionState, target: &str) -> Option<String> {
    let text = s.snapshot_text(st, None, false, usize::MAX).await.ok()?;
    let needle = format!("[ref={target}]");
    text.lines()
        .find(|l| l.contains(&needle))
        .map(|l| l.trim().to_string())
}

async fn guard_click(
    s: &BrowserSession,
    st: &mut SessionState,
    element: &str,
    target: &str,
) -> Result<(), ToolError> {
    if s.guard.allows_transactions() {
        return Ok(());
    }
    s.guard.check_click(&[element]).map_err(ToolError::Denied)?;
    let mut texts = match s
        .evaluate(st, &element_info_js(Some(())), Some((element, target)))
        .await
    {
        Ok(info) if !info.is_null() => info_texts(&info, &[]),
        _ => vec![],
    };
    if let Some(line) = snapshot_line(s, st, target).await {
        texts.push(line);
    }
    let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
    s.guard.check_click(&refs).map_err(ToolError::Denied)
}

async fn guard_type(
    s: &BrowserSession,
    st: &mut SessionState,
    element: &str,
    target: &str,
    text: &str,
    submit: bool,
) -> Result<(), ToolError> {
    if s.guard.allows_transactions() {
        return Ok(());
    }
    s.guard
        .check_type(&[element], text, &[])
        .map_err(ToolError::Denied)?;
    let info = s
        .evaluate(st, &element_info_js(Some(())), Some((element, target)))
        .await
        .unwrap_or(Value::Null);
    let mut texts = info_texts(&info, &[]);
    if info.is_null()
        && let Some(line) = snapshot_line(s, st, target).await
    {
        texts.push(line);
    }
    let field: Vec<&str> = texts.iter().map(String::as_str).collect();
    let submit_text = if submit {
        info.get("form_submit")
            .and_then(Value::as_str)
            .unwrap_or_default()
    } else {
        ""
    };
    s.guard
        .check_type(&field, text, &[submit_text])
        .map_err(ToolError::Denied)
}

const DESCRIBE_JS: &str = r#"
const label = (e) => e.tagName.toLowerCase() + (e.id ? '#' + e.id : '') + (e.classList && e.classList.length ? '.' + Array.from(e.classList).slice(0, 2).join('.') : '');
const describe = (el) => {
  const r = el.getBoundingClientRect(); const cs = getComputedStyle(el);
  const visible = r.width > 0 && r.height > 0 && cs.visibility !== 'hidden' && cs.display !== 'none' && Number(cs.opacity) > 0;
  const inViewport = r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth;
  let coveredBy = null;
  if (visible && inViewport) {
    const cx = Math.min(Math.max(r.left + r.width / 2, 0), innerWidth - 1), cy = Math.min(Math.max(r.top + r.height / 2, 0), innerHeight - 1);
    const top = document.elementFromPoint(cx, cy);
    if (top && top !== el && !el.contains(top) && !top.contains(el)) {
      // Report the overlay (dialog / fixed layer) that owns the topmost element, not just the leaf.
      let overlay = top.closest('dialog,[role=dialog],[role=alertdialog],[aria-modal=true]');
      for (let n = top; !overlay && n && n !== document.body; n = n.parentElement) {
        const pos = getComputedStyle(n).position;
        if (pos === 'fixed' || pos === 'sticky') overlay = n;
      }
      const o = overlay || top;
      coveredBy = label(o) + ' "' + (o.innerText || '').trim().replace(/\s+/g, ' ').slice(0, 60) + '"' + (o !== top ? ' (top element: ' + label(top) + ')' : '');
    }
  }
  return { element: label(el), text: (el.innerText || el.value || el.getAttribute('aria-label') || '').trim().slice(0, 80),
    box: { x: Math.round(r.left), y: Math.round(r.top), width: Math.round(r.width), height: Math.round(r.height) },
    visible, in_viewport: inViewport, covered_by: coveredBy, font_size: cs.fontSize,
    tap_target_ok: r.width >= 24 && r.height >= 24 };
};
"#;

const TIMINGS_JS: &str = r#"async () => {
  const nav = performance.getEntriesByType('navigation')[0];
  const paint = Object.fromEntries(performance.getEntriesByType('paint').map((p) => [p.name, Math.round(p.startTime)]));
  const observe = (type) => new Promise((resolve) => {
    const seen = [];
    try {
      const o = new PerformanceObserver((l) => seen.push(...l.getEntries()));
      o.observe({ type, buffered: true });
      setTimeout(() => { o.disconnect(); resolve(seen); }, 150);
    } catch (e) { resolve(seen); }
  });
  const [lcpEntries, shifts] = await Promise.all([observe('largest-contentful-paint'), observe('layout-shift')]);
  const lcp = lcpEntries.length ? lcpEntries[lcpEntries.length - 1] : null;
  const res = performance.getEntriesByType('resource');
  return {
    url: location.href.split('?')[0],
    navigation: nav ? { ttfb_ms: Math.round(nav.responseStart), dom_content_loaded_ms: Math.round(nav.domContentLoadedEventEnd),
      load_ms: Math.round(nav.loadEventEnd), transfer_kb: Math.round((nav.transferSize || 0) / 1024), type: nav.type } : null,
    paint,
    lcp: lcp ? { ms: Math.round(lcp.startTime), element: lcp.element ? lcp.element.tagName.toLowerCase() + (lcp.element.id ? '#' + lcp.element.id : '') : null } : null,
    cls: Math.round(shifts.filter((s) => !s.hadRecentInput).reduce((a, s) => a + s.value, 0) * 1000) / 1000,
    resources: { count: res.length, transfer_kb: Math.round(res.reduce((a, r) => a + (r.transferSize || 0), 0) / 1024),
      slowest: res.slice().sort((a, b) => b.duration - a.duration).slice(0, 5).map((r) => ({ url: r.name.split('?')[0].slice(0, 120), ms: Math.round(r.duration), type: r.initiatorType })) },
    viewport: { width: innerWidth, height: innerHeight, dpr: devicePixelRatio },
    user_agent: navigator.userAgent,
  };
}"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spots_playwright_only_selectors() {
        for sel in [
            "button:has-text(\"Comprar\")",
            "text=Finalizar",
            "#cart >> .total",
            "div:visible",
            "//button",
        ] {
            assert!(playwright_only_syntax(sel).is_some(), "{sel}");
        }
        for sel in [
            "#place-order",
            "input[type=text]",
            "a[href*=\"text=\"]",
            ".cart > .total",
            "button:not(:disabled)",
            "[aria-label=\"Next >>\"]",
            "[title='shown when :visible']",
            "[data-x=\"a\\\" >> b\"]",
            ".a\\:visible",
        ] {
            assert_eq!(playwright_only_syntax(sel), None, "{sel}");
        }
    }

    #[test]
    fn specs_are_well_formed() {
        let names: Vec<String> = ALL_OPS.iter().map(|&op| spec(op).name).collect();
        assert_eq!(names.len(), 13);
        for op in ALL_OPS {
            let s = spec(op);
            assert_eq!(s.category, "browser");
            assert_eq!(s.input_schema["type"], "object", "{}", s.name);
            assert!(s.name.starts_with("browser_"));
        }
        assert!(
            spec(Op::Snapshot).read_only
                && spec(Op::Screenshot).read_only
                && !spec(Op::Click).read_only
        );
    }

    #[test]
    fn resolves_urls() {
        assert_eq!(
            resolve_url(Some("http://a.com/x/y"), "../z")
                .unwrap()
                .as_str(),
            "http://a.com/z"
        );
        assert_eq!(
            resolve_url(None, "https://b.com").unwrap().as_str(),
            "https://b.com/"
        );
        assert!(resolve_url(None, "/cart").is_err());
    }

    #[test]
    fn strips_sections() {
        let t = "### Result\nok\n### Page\n- Page URL: x\n### Modal state\n- dialog";
        assert_eq!(
            strip_section(t, "Page"),
            "### Result\nok\n### Modal state\n- dialog"
        );
    }

    #[test]
    fn info_js_variants() {
        assert!(element_info_js(Some(())).starts_with("(el) => {"));
        assert!(element_info_js(None).contains("document.activeElement"));
        let texts = info_texts(
            &json!({"text": "Place order", "aria": "", "id": "place-order"}),
            &["desc"],
        );
        assert_eq!(texts, vec!["desc", "Place order", "place-order"]);
    }
}
