//! `http_fetch`: read what the target's site serves (a file, a public JSON endpoint, a page's
//! response headers) with a plain HTTP request instead of the browser.
//!
//! Read-only by construction: GET and HEAD only, no cookies, no JavaScript. Every URL, and every
//! redirect hop, goes through the browser's navigation policy ([`check_url`]): the target's hosts
//! only, blocked hosts refused. The profile's `[browser.headers]` reach the same hosts they reach
//! in the browser. Bodies are saved under the session's evidence directory and handed to the
//! model in parts (`offset`) or as the text around matches (`find`), so a multi-megabyte file
//! never lands in a prompt whole.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use discovery_core::run::RunPaths;
use discovery_core::tool::parse_input;
use discovery_core::{RunContext, Tool, ToolCtx, ToolError, ToolOutput, ToolSpec};
use regex::{Regex, RegexBuilder};
use reqwest::Method;
use reqwest::header::{
    CONTENT_TYPE, COOKIE, HeaderMap, HeaderName, HeaderValue, LOCATION, SET_COOKIE,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::config::BrowserConfig;
use crate::session::{check_url, env_ref, host_matches, mask_emails, slug};

const USER_AGENT: &str = concat!(
    "discovery/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/ollie-shop/discovery)"
);
/// Bodies past this are cut (and say so).
const MAX_BODY_BYTES: usize = 20 * 1024 * 1024;
const MAX_REDIRECTS: usize = 10;
const DEFAULT_CHARS: usize = 8_000;
const MIN_CHARS: usize = 500;
const MAX_CHARS: usize = 40_000;
/// Characters shown on each side of a `find` match.
const FIND_CONTEXT: usize = 160;
/// Characters shown of one match: a greedy regex can match a whole minified file.
const FIND_MATCH_CHARS: usize = 300;
const FIND_SHOWN: usize = 20;
const FIND_COUNTED: usize = 1_000;
/// Responses kept per session, so paging through a file doesn't fetch it again.
const CACHED: usize = 8;
const HEADER_VALUE_CHARS: usize = 300;
const HEADERS_SHOWN: usize = 50;

/// The `http_fetch` tool of one browser session, or `None` (logged) if no HTTP client can be
/// built.
pub(crate) fn fetch_tool(
    cfg: &BrowserConfig,
    run: &RunContext,
    out_dir: PathBuf,
) -> Option<Arc<dyn Tool>> {
    match FetchTool::new(cfg, run, out_dir) {
        Ok(tool) => Some(Arc::new(tool)),
        Err(e) => {
            tracing::warn!("http_fetch unavailable: {e}");
            None
        }
    }
}

pub(crate) struct FetchTool {
    cfg: BrowserConfig,
    target_hosts: Vec<String>,
    /// What a path such as `/api/…` is resolved against: the target's first URL.
    base: Option<url::Url>,
    out_dir: PathBuf,
    client: reqwest::Client,
    cache: Mutex<VecDeque<Arc<Fetched>>>,
    count: AtomicU32,
}

/// One response, ready to render in parts.
struct Fetched {
    method: Method,
    requested: String,
    /// Every response, first to last: (status, URL).
    hops: Vec<(u16, String)>,
    /// Why the last redirect was not followed.
    stopped: Option<String>,
    /// Final response headers, cookie values hidden.
    headers: Vec<(String, String)>,
    content_type: String,
    bytes: usize,
    cut: bool,
    /// The body as text (JSON pretty-printed); `None` for HEAD and binary bodies.
    text: Option<String>,
    chars: usize,
    pretty: bool,
    saved: Option<PathBuf>,
}

#[derive(Deserialize)]
struct FetchIn {
    url: String,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    find: Option<String>,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    max_chars: Option<usize>,
    #[serde(default)]
    refresh: bool,
}

impl FetchTool {
    fn new(cfg: &BrowserConfig, run: &RunContext, out_dir: PathBuf) -> anyhow::Result<Self> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(cfg.call_timeout_secs.max(5)))
            .user_agent(USER_AGENT)
            .build()?;
        let base = run
            .target
            .urls
            .iter()
            .find_map(|u| url::Url::parse(u).ok())
            .or_else(|| {
                let host = run.target.hosts.first()?;
                url::Url::parse(&format!("https://{host}/")).ok()
            });
        Ok(FetchTool {
            cfg: cfg.clone(),
            target_hosts: run.target.hosts.clone(),
            base,
            out_dir,
            client,
            cache: Mutex::new(VecDeque::new()),
            count: AtomicU32::new(0),
        })
    }

    fn resolve(&self, input: &str) -> Result<url::Url, ToolError> {
        let input = input.trim();
        let mut url = match url::Url::parse(input) {
            Ok(u) => u,
            Err(url::ParseError::RelativeUrlWithoutBase) => {
                let base = self.base.as_ref().ok_or_else(|| {
                    ToolError::invalid(format!(
                        "`{input}` is a path but the target has no URL; pass an absolute URL"
                    ))
                })?;
                base.join(input)
                    .map_err(|e| ToolError::invalid(format!("invalid url `{input}`: {e}")))?
            }
            Err(e) => return Err(ToolError::invalid(format!("invalid url `{input}`: {e}"))),
        };
        // The fragment (`#/cart`) is never sent: only the page's own script reads it.
        url.set_fragment(None);
        Ok(url)
    }

    /// The browser's policy ([`check_url`]), plus one rule of its own: the host must be one of the
    /// target's hosts or `allowed_hosts`, even when `allowed_hosts` is empty (a session built
    /// without the CLI's settings), so `http_fetch` never reaches past the target.
    fn check(&self, url: &url::Url) -> Result<(), ToolError> {
        check_url(&self.cfg, &self.target_hosts, url)?;
        let host = url.host_str().unwrap_or_default();
        let known: Vec<&String> = self
            .cfg
            .allowed_hosts
            .iter()
            .chain(self.target_hosts.iter())
            .collect();
        if known.iter().any(|h| host_matches(host, h)) {
            return Ok(());
        }
        let known = if known.is_empty() {
            "none known".to_string()
        } else {
            known
                .iter()
                .map(|h| h.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        Err(ToolError::Denied(format!(
            "`{host}` is not one of the target's hosts ({known}); http_fetch only reads the target"
        )))
    }

    fn cached(&self, method: &Method, url: &str) -> Option<Arc<Fetched>> {
        let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache
            .iter()
            .find(|f| f.method == *method && f.requested == url)
            .cloned()
    }

    fn remember(&self, fetched: Arc<Fetched>) {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.retain(|f| !(f.method == fetched.method && f.requested == fetched.requested));
        cache.push_front(fetched);
        cache.truncate(CACHED);
    }

    async fn fetch(&self, method: Method, start: url::Url) -> Result<Fetched, ToolError> {
        let requested = start.to_string();
        let mut url = start;
        let mut hops = Vec::new();
        let mut stopped = None;
        let mut resp = loop {
            let resp = self
                .client
                .request(method.clone(), url.as_str())
                .headers(request_headers(&self.cfg, &url, |k| std::env::var(k).ok()))
                .send()
                .await
                .map_err(|e| {
                    ToolError::failed(format!("request to {url} failed: {}", chain(&e)))
                })?;
            let status = resp.status();
            hops.push((status.as_u16(), url.to_string()));
            let location = if status.is_redirection() {
                resp.headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string)
            } else {
                None
            };
            let Some(location) = location else {
                break resp;
            };
            let next = match url.join(&location) {
                Ok(next) => next,
                Err(_) => {
                    stopped = Some(format!("unreadable redirect `{location}`, not followed"));
                    break resp;
                }
            };
            if hops.len() > MAX_REDIRECTS {
                stopped = Some(format!(
                    "{next} not followed: more than {MAX_REDIRECTS} redirects"
                ));
                break resp;
            }
            if let Err(e) = self.check(&next) {
                let why = match e {
                    ToolError::Denied(m) => m,
                    other => other.to_string(),
                };
                stopped = Some(format!("{next} not followed: {why}"));
                break resp;
            }
            url = next;
        };

        let headers = shown_headers(resp.headers());
        let content_type = resp
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let mut body = Vec::new();
        let mut cut = false;
        if method != Method::HEAD {
            while let Some(chunk) = resp
                .chunk()
                .await
                .map_err(|e| ToolError::failed(format!("reading {url} failed: {}", chain(&e))))?
            {
                let room = MAX_BODY_BYTES.saturating_sub(body.len());
                if chunk.len() > room {
                    body.extend_from_slice(&chunk[..room]);
                    cut = true;
                    break;
                }
                body.extend_from_slice(&chunk);
            }
        }

        let saved = if body.is_empty() {
            None
        } else {
            self.save(&url, &content_type, &body).await
        };
        let bytes = body.len();
        // Decoding and pretty-printing up to MAX_BODY_BYTES is CPU work: keep it off the runtime.
        let head = method == Method::HEAD;
        let ct = content_type.clone();
        let (text, pretty, chars) = tokio::task::spawn_blocking(move || decode(head, &ct, &body))
            .await
            .map_err(|e| ToolError::failed(format!("decoding {url} failed: {e}")))?;
        Ok(Fetched {
            method,
            requested,
            hops,
            stopped,
            headers,
            content_type,
            bytes,
            cut,
            text,
            chars,
            pretty,
            saved,
        })
    }

    /// Keep the raw body under the run directory, so a person can open what the model read.
    async fn save(&self, url: &url::Url, content_type: &str, body: &[u8]) -> Option<PathBuf> {
        let n = self.count.fetch_add(1, Ordering::SeqCst) + 1;
        let name = format!(
            "{n:02}-{}.{}",
            slug(&format!("{}{}", url.host_str().unwrap_or(""), url.path())),
            extension(content_type)
        );
        let path = self.out_dir.join(name);
        let written = match tokio::fs::create_dir_all(&self.out_dir).await {
            Ok(()) => tokio::fs::write(&path, body).await,
            Err(e) => Err(e),
        };
        match written {
            Ok(()) => Some(path),
            Err(e) => {
                tracing::warn!("http_fetch: cannot save {}: {e}", path.display());
                None
            }
        }
    }
}

#[async_trait]
impl Tool for FetchTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "http_fetch".into(),
            description: "Read what the target's site serves with a plain HTTP GET (or HEAD), without the \
                browser: a file such as a script or stylesheet, a public JSON endpoint, robots.txt, or a page's \
                status, redirects and response headers. No cookies and no JavaScript: it gets what a new \
                visitor's first request gets, never the shopper's cart or session (use the browser for those). \
                Large bodies come in parts (`offset`), or pass `find` (a regex) to get only the text around \
                each match. Target hosts only; a redirect elsewhere is reported, not followed. If the site \
                refuses it (403, 429, a challenge page), use the browser instead."
                .into(),
            input_schema: json!({"type": "object", "properties": {
                "url": {"type": "string", "description": "Absolute URL on the target's hosts, or a path such as `/robots.txt` (resolved against the target's first URL)."},
                "method": {"type": "string", "enum": ["GET", "HEAD"], "description": "HEAD for the status and headers only (default GET)."},
                "find": {"type": "string", "description": "Regex (Rust syntax; prefix `(?i)` to ignore case). Returns each match with the text around it and its offset, instead of the body."},
                "offset": {"type": "integer", "minimum": 0, "description": "First character of the body to return (default 0). Each reply says where the next part starts."},
                "max_chars": {"type": "integer", "minimum": MIN_CHARS, "maximum": MAX_CHARS, "description": "Body characters to return (default 8000)."},
                "refresh": {"type": "boolean", "description": "Fetch again instead of reusing this session's copy of the URL."}
            }, "required": ["url"]}),
            read_only: true,
            category: "browser".into(),
        }
    }

    async fn call(&self, ctx: &ToolCtx, input: Value) -> Result<ToolOutput, ToolError> {
        let i: FetchIn = parse_input(input)?;
        let method = match i.method.as_deref().map(|m| m.trim().to_ascii_uppercase()) {
            None => Method::GET,
            Some(m) if m.is_empty() || m == "GET" => Method::GET,
            Some(m) if m == "HEAD" => Method::HEAD,
            Some(m) => {
                return Err(ToolError::invalid(format!(
                    "method `{m}` is not allowed: http_fetch only reads (GET or HEAD)"
                )));
            }
        };
        let url = self.resolve(&i.url)?;
        self.check(&url)?;
        let find = match i.find.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
            Some(f) => Some(
                RegexBuilder::new(f)
                    .size_limit(1 << 20)
                    .build()
                    .map_err(|e| ToolError::invalid(format!("invalid `find` regex: {e}")))?,
            ),
            None => None,
        };
        let cached = if i.refresh {
            None
        } else {
            self.cached(&method, url.as_str())
        };
        let reused = cached.is_some();
        let fetched = match cached {
            Some(f) => f,
            None => {
                let f = Arc::new(self.fetch(method, url).await?);
                self.remember(f.clone());
                f
            }
        };
        let max = i
            .max_chars
            .unwrap_or(DEFAULT_CHARS)
            .clamp(MIN_CHARS, MAX_CHARS);
        // A `find` scans up to MAX_BODY_BYTES: keep it off the runtime too.
        let (f, paths, offset) = (fetched.clone(), ctx.run.paths.clone(), i.offset);
        let text = tokio::task::spawn_blocking(move || {
            render(&f, &paths, reused, offset, max, find.as_ref())
        })
        .await
        .map_err(|e| ToolError::failed(format!("rendering the reply failed: {e}")))?;
        let (status, last) = fetched.hops.last().cloned().unwrap_or_default();
        Ok(ToolOutput::text(mask_emails(&text))
            .with_summary(format!("{} {last} → {status}", fetched.method)))
    }
}

/// The profile's `[browser.headers]` for a request to `url`, applied as the browser applies
/// them: only on `allowed_hosts`; a value that is exactly `${VAR}` is read at request time and
/// dropped when unset or empty. A `Cookie` is never sent: `http_fetch` reads what a new visitor
/// gets, never a session.
fn request_headers(
    cfg: &BrowserConfig,
    url: &url::Url,
    lookup: impl Fn(&str) -> Option<String>,
) -> HeaderMap {
    let mut out = HeaderMap::new();
    let host = url.host_str().unwrap_or_default();
    if !cfg.allowed_hosts.iter().any(|p| host_matches(host, p)) {
        return out;
    }
    for (name, value) in &cfg.request_headers {
        if name.trim().eq_ignore_ascii_case(COOKIE.as_str()) {
            continue;
        }
        let value = match env_ref(value) {
            Some(var) => match lookup(var) {
                Some(v) if !v.is_empty() => v,
                _ => continue,
            },
            None => value.clone(),
        };
        if let (Ok(name), Ok(mut value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(&value),
        ) {
            value.set_sensitive(true);
            out.insert(name, value);
        }
    }
    out
}

/// Response headers as shown to the model: cookie values hidden, long values cut.
fn shown_headers(headers: &HeaderMap) -> Vec<(String, String)> {
    headers
        .iter()
        .map(|(name, value)| {
            let value = value.to_str().unwrap_or("<binary>");
            let value = if *name == SET_COOKIE {
                let cookie = value.split('=').next().unwrap_or("").trim();
                format!("{cookie}=… (value hidden)")
            } else if value.chars().count() > HEADER_VALUE_CHARS {
                let cut: String = value.chars().take(HEADER_VALUE_CHARS).collect();
                format!("{cut}…")
            } else {
                value.to_string()
            };
            (name.as_str().to_string(), value)
        })
        .collect()
}

fn is_binary(content_type: &str, body: &[u8]) -> bool {
    let ct = content_type.to_ascii_lowercase();
    let binary_type = ["image/", "audio/", "video/", "font/"]
        .iter()
        .any(|p| ct.starts_with(p))
        || [
            "application/octet-stream",
            "application/pdf",
            "application/zip",
            "application/gzip",
            "application/wasm",
            "application/font",
        ]
        .iter()
        .any(|p| ct.starts_with(p));
    binary_type || body.iter().take(1024).any(|b| *b == 0)
}

/// The body as text for the model: (text, pretty-printed JSON, chars). No text for HEAD and
/// binary bodies.
fn decode(head: bool, content_type: &str, body: &[u8]) -> (Option<String>, bool, usize) {
    if head || is_binary(content_type, body) {
        return (None, false, 0);
    }
    let raw = String::from_utf8_lossy(body).into_owned();
    let (text, pretty) = match pretty_json(content_type, &raw) {
        Some(p) => (p, true),
        None => (raw, false),
    };
    let chars = text.chars().count();
    (Some(text), pretty, chars)
}

/// JSON bodies, pretty-printed so they can be read in parts.
fn pretty_json(content_type: &str, raw: &str) -> Option<String> {
    let trimmed = raw.trim_start();
    let looks_json = content_type.to_ascii_lowercase().contains("json")
        || trimmed.starts_with('{')
        || trimmed.starts_with('[');
    if !looks_json {
        return None;
    }
    let value: Value = serde_json::from_str(raw).ok()?;
    serde_json::to_string_pretty(&value).ok()
}

fn extension(content_type: &str) -> &'static str {
    let ct = content_type.to_ascii_lowercase();
    if ct.contains("json") {
        "json"
    } else if ct.contains("javascript") || ct.contains("ecmascript") {
        "js"
    } else if ct.contains("css") {
        "css"
    } else if ct.contains("html") {
        "html"
    } else if ct.contains("xml") {
        "xml"
    } else if ct.starts_with("text/") {
        "txt"
    } else {
        "bin"
    }
}

/// A path under the run directory, relative to it (the session directory is absolute).
fn shown_path(paths: &RunPaths, p: &Path) -> String {
    let root = std::path::absolute(&paths.root).unwrap_or_else(|_| paths.root.clone());
    RunPaths::new(root).relative(p)
}

fn chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut source = e.source();
    while let Some(s) = source {
        out.push_str(": ");
        out.push_str(&s.to_string());
        source = s.source();
    }
    out
}

/// `reused`: the response was fetched by an earlier call, which already showed its headers.
fn render(
    f: &Fetched,
    paths: &RunPaths,
    reused: bool,
    offset: usize,
    max: usize,
    find: Option<&Regex>,
) -> String {
    let mut out = String::new();
    let (status, last) = f.hops.last().cloned().unwrap_or_default();
    out.push_str(&format!("{} {} → {status}\n", f.method, f.requested));
    if f.hops.len() > 1 {
        let chain: Vec<String> = f.hops.iter().map(|(s, u)| format!("{s} {u}")).collect();
        out.push_str(&format!("Redirects: {}\n", chain.join(" → ")));
    }
    if let Some(why) = &f.stopped {
        out.push_str(&format!("Stopped at the redirect: {why}\n"));
    }
    if f.hops.len() > 1 && f.stopped.is_none() {
        out.push_str(&format!("Final URL: {last}\n"));
    }
    let mut facts = vec![];
    if !f.content_type.is_empty() {
        facts.push(format!("content-type: {}", f.content_type));
    }
    if f.method != Method::HEAD {
        facts.push(format!(
            "{} bytes{}",
            thousands(f.bytes),
            if f.cut {
                format!(" (cut at {} MB)", MAX_BODY_BYTES / (1024 * 1024))
            } else {
                String::new()
            }
        ));
    }
    if let Some(p) = &f.saved {
        facts.push(format!("saved to {}", shown_path(paths, p)));
    }
    if !facts.is_empty() {
        out.push_str(&facts.join(" · "));
        out.push('\n');
    }
    if reused {
        out.push_str(
            "Same response as this URL's earlier reply, which listed its headers (`refresh` to fetch again).\n",
        );
    } else {
        out.push_str("\nResponse headers:\n");
        for (k, v) in f.headers.iter().take(HEADERS_SHOWN) {
            out.push_str(&format!("  {k}: {v}\n"));
        }
        if f.headers.len() > HEADERS_SHOWN {
            out.push_str(&format!(
                "  … {} more not shown\n",
                f.headers.len() - HEADERS_SHOWN
            ));
        }
    }

    let Some(text) = &f.text else {
        if f.method != Method::HEAD && f.bytes > 0 {
            out.push_str("\nBinary body: not shown.\n");
        }
        return out;
    };
    if text.is_empty() {
        out.push_str("\nEmpty body.\n");
        return out;
    }
    let pretty = if f.pretty {
        "; JSON pretty-printed"
    } else {
        ""
    };
    match find {
        Some(re) => out.push_str(&render_find(text, f.chars, re, max, pretty)),
        None => out.push_str(&render_part(text, f.chars, offset, max, pretty)),
    }
    out
}

fn render_part(text: &str, chars: usize, offset: usize, max: usize, pretty: &str) -> String {
    if offset >= chars {
        return format!(
            "\nBody: offset {} is past the end ({} chars{pretty}).\n",
            thousands(offset),
            thousands(chars)
        );
    }
    let end = (offset + max).min(chars);
    let part: String = text.chars().skip(offset).take(end - offset).collect();
    let next = if end < chars {
        format!("; next part: offset {end}, or search it with `find`")
    } else {
        String::new()
    };
    format!(
        "\nBody, chars {}–{} of {}{pretty}{next}:\n{part}\n",
        thousands(offset),
        thousands(end),
        thousands(chars)
    )
}

/// Matches with the text around them. Each match is cut at FIND_MATCH_CHARS and the snippets
/// stop once they pass `max` chars, so one greedy regex can't return a whole file.
fn render_find(text: &str, chars: usize, re: &Regex, max: usize, pretty: &str) -> String {
    let matches: Vec<(usize, usize)> = re
        .find_iter(text)
        .take(FIND_COUNTED)
        .map(|m| (m.start(), m.end()))
        .collect();
    if matches.is_empty() {
        return format!(
            "\nfind /{}/: no match in {} chars{pretty}.\n",
            re.as_str(),
            thousands(chars)
        );
    }
    let total = if matches.len() == FIND_COUNTED {
        format!("{FIND_COUNTED}+")
    } else {
        matches.len().to_string()
    };
    let mut snippets = String::new();
    let mut snippet_chars = 0;
    let mut shown = 0;
    // Byte positions → char offsets, walking the text once.
    let mut walked_bytes = 0;
    let mut walked_chars = 0;
    for &(start, end) in matches.iter().take(FIND_SHOWN) {
        if shown > 0 && snippet_chars >= max {
            break;
        }
        walked_chars += text[walked_bytes..start].chars().count();
        walked_bytes = start;
        let before: String = {
            // At most 4 bytes a char: this window holds the last FIND_CONTEXT chars.
            let from = start.saturating_sub(FIND_CONTEXT * 4);
            let from = (from..=start)
                .find(|i| text.is_char_boundary(*i))
                .unwrap_or(start);
            let head = &text[from..start];
            let n = head.chars().count();
            head.chars().skip(n.saturating_sub(FIND_CONTEXT)).collect()
        };
        let mut matched: String = text[start..end]
            .chars()
            .take(FIND_MATCH_CHARS + 1)
            .collect();
        let after: String = if matched.chars().count() > FIND_MATCH_CHARS {
            matched = matched.chars().take(FIND_MATCH_CHARS).collect();
            format!(
                "… [the match runs {} chars]",
                thousands(text[start..end].chars().count())
            )
        } else {
            text[end..].chars().take(FIND_CONTEXT).collect()
        };
        let inner = format!("{before}{matched}{after}").replace('\n', "⏎");
        let snippet = format!("[offset {walked_chars}] …{inner}…\n");
        snippet_chars += snippet.chars().count();
        snippets.push_str(&snippet);
        shown += 1;
    }
    let mut out = format!(
        "\nfind /{}/: {total} match(es) in {} chars{pretty}; showing {shown}:\n{snippets}",
        re.as_str(),
        thousands(chars),
    );
    if shown < matches.len() {
        out.push_str("Narrow the regex to see the others, or ");
        out.push_str("read around a match with `offset`.\n");
    } else {
        out.push_str("Read around a match with `offset`.\n");
    }
    out
}

fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::atomic::AtomicUsize;

    use discovery_core::blackboard::Blackboard;
    use discovery_core::event::EventBus;
    use discovery_core::run::Phase;
    use discovery_core::target::TargetContext;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    type Route = fn(&str) -> (u16, Vec<(&'static str, String)>, String);

    /// HTTP/1.1 server on 127.0.0.1 answering every connection with `route(path)`; counts hits.
    async fn serve(route: Route) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let counter = counter.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 16 * 1024];
                    let mut n = 0;
                    while n < buf.len() {
                        let r = sock.read(&mut buf[n..]).await.unwrap_or(0);
                        n += r;
                        if r == 0 || buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    counter.fetch_add(1, Ordering::SeqCst);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let mut first = req.lines().next().unwrap_or("").split(' ');
                    let method = first.next().unwrap_or("").to_string();
                    let path = first.next().unwrap_or("/").to_string();
                    let (status, headers, body) = route(&path);
                    let mut resp = format!("HTTP/1.1 {status} X\r\n");
                    for (k, v) in headers {
                        resp.push_str(&format!("{k}: {v}\r\n"));
                    }
                    resp.push_str(&format!(
                        "content-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    ));
                    if method != "HEAD" {
                        resp.push_str(&body);
                    }
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (format!("http://127.0.0.1:{port}"), hits)
    }

    fn big_js() -> String {
        let mut s = "a".repeat(20_000);
        s.push_str("/* source: <acme.checkout-ui-settings@1.2.0> */ window.rule = 1;");
        s.push_str(&"b".repeat(10_000));
        s
    }

    fn route(path: &str) -> (u16, Vec<(&'static str, String)>, String) {
        match path {
            "/files/big.js" => (
                200,
                vec![("content-type", "application/javascript".into())],
                big_js(),
            ),
            "/api/form" => (
                200,
                vec![
                    ("content-type", "application/json".into()),
                    ("set-cookie", "checkout.session=s3cr3t; Path=/".into()),
                    ("x-router-backend", "native-checkout-v6".into()),
                ],
                r#"{"email":"shopper@example.com","paymentSystems":[{"name":"Card"}]}"#.into(),
            ),
            "/old" => (301, vec![("location", "/new".into())], String::new()),
            "/new" => (
                200,
                vec![("content-type", "text/plain".into())],
                "moved here".into(),
            ),
            // Same server, another host name: outside the target's hosts.
            "/away" => (
                302,
                vec![("location", "http://localhost:1/checkout/".into())],
                String::new(),
            ),
            "/logo.png" => (
                200,
                vec![("content-type", "image/png".into())],
                "\u{0}PNG".into(),
            ),
            _ => (404, vec![], "not found".into()),
        }
    }

    fn ctx(dir: &Path, base: &str) -> ToolCtx {
        let events = EventBus::new(16);
        let mut target = TargetContext::from_input(base);
        target.hosts = vec!["127.0.0.1".into()];
        target.urls = vec![format!("{base}/")];
        ToolCtx {
            run: RunContext {
                run_id: "t".into(),
                paths: RunPaths::new(dir),
                target,
                profile: "test".into(),
                events: events.clone(),
                blackboard: Arc::new(Blackboard::new(events)),
                cancel: tokio_util::sync::CancellationToken::new(),
                settings: Arc::new(json!({})),
            },
            agent_id: "a".into(),
            phase: Phase::Recon,
        }
    }

    fn tool(ctx: &ToolCtx) -> FetchTool {
        let cfg = BrowserConfig {
            allowed_hosts: vec!["127.0.0.1".into()],
            ..BrowserConfig::default()
        };
        FetchTool::new(&cfg, &ctx.run, ctx.run.paths.evidence_dir().join("fetch")).unwrap()
    }

    async fn call(t: &FetchTool, ctx: &ToolCtx, input: Value) -> Result<String, ToolError> {
        t.call(ctx, input).await.map(|o| o.text_content())
    }

    #[tokio::test]
    async fn reads_a_large_file_in_parts_and_finds_matches() {
        let dir = tempfile::tempdir().unwrap();
        let (base, hits) = serve(route).await;
        let ctx = ctx(dir.path(), &base);
        let t = tool(&ctx);

        let first = call(&t, &ctx, json!({"url": "/files/big.js"}))
            .await
            .unwrap();
        assert!(first.contains("→ 200"), "{first}");
        assert!(first.contains("chars 0–8,000 of 30,064"), "{first}");
        assert!(first.contains("next part: offset 8000"), "{first}");
        assert!(!first.contains("source:"), "only the first part: {first}");
        assert!(
            first.contains("saved to evidence/fetch/01-127-0-0-1-files-big-js.js"),
            "{first}"
        );
        let saved = std::fs::read_to_string(
            dir.path()
                .join("evidence/fetch/01-127-0-0-1-files-big-js.js"),
        )
        .unwrap();
        assert_eq!(saved, big_js());

        let found = call(
            &t,
            &ctx,
            json!({"url": "/files/big.js", "find": r"source: <([^>]+)>"}),
        )
        .await
        .unwrap();
        assert!(found.contains("1 match(es)"), "{found}");
        assert!(found.contains("[offset 20003]"), "{found}");
        assert!(found.contains("acme.checkout-ui-settings@1.2.0"), "{found}");
        assert!(first.contains("Response headers:"), "{first}");
        assert!(!found.contains("Response headers:"), "reused: {found}");
        assert!(
            found.contains("Same response as this URL's earlier reply"),
            "{found}"
        );

        let part = call(
            &t,
            &ctx,
            json!({"url": "/files/big.js", "offset": 20000, "max_chars": 500}),
        )
        .await
        .unwrap();
        assert!(part.contains("chars 20,000–20,500 of 30,064"), "{part}");
        assert!(part.contains("window.rule = 1;"), "{part}");

        // Paging and searching reuse the first response; `refresh` fetches again.
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        call(&t, &ctx, json!({"url": "/files/big.js", "refresh": true}))
            .await
            .unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn pretty_prints_json_and_hides_cookies_and_emails() {
        let dir = tempfile::tempdir().unwrap();
        let (base, _) = serve(route).await;
        let ctx = ctx(dir.path(), &base);
        let out = call(
            &tool(&ctx),
            &ctx,
            json!({"url": format!("{base}/api/form#/cart")}),
        )
        .await
        .unwrap();
        assert!(out.contains("JSON pretty-printed"), "{out}");
        assert!(out.contains("\"name\": \"Card\""), "{out}");
        assert!(
            out.contains("x-router-backend: native-checkout-v6"),
            "{out}"
        );
        assert!(
            out.contains("set-cookie: checkout.session=… (value hidden)"),
            "{out}"
        );
        assert!(!out.contains("s3cr3t"), "{out}");
        assert!(!out.contains("shopper@example.com"), "{out}");
        assert!(!out.contains("#/cart"), "fragment is not sent: {out}");
    }

    #[tokio::test]
    async fn follows_redirects_on_the_target_and_reports_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let (base, _) = serve(route).await;
        let ctx = ctx(dir.path(), &base);
        let t = tool(&ctx);

        let moved = call(&t, &ctx, json!({"url": "/old"})).await.unwrap();
        assert!(
            moved.contains(&format!("Redirects: 301 {base}/old → 200 {base}/new")),
            "{moved}"
        );
        assert!(moved.contains("moved here"), "{moved}");

        let away = call(&t, &ctx, json!({"url": "/away"})).await.unwrap();
        assert!(away.contains("→ 302"), "{away}");
        assert!(
            away.contains("Stopped at the redirect: http://localhost:1/checkout/ not followed"),
            "{away}"
        );
        assert!(away.contains("outside the allowed hosts"), "{away}");
    }

    #[tokio::test]
    async fn reads_only_and_stays_on_the_target() {
        let dir = tempfile::tempdir().unwrap();
        let (base, _) = serve(route).await;
        let ctx = ctx(dir.path(), &base);
        let t = tool(&ctx);

        for method in ["POST", "put", "DELETE"] {
            let err = call(&t, &ctx, json!({"url": "/api/form", "method": method}))
                .await
                .unwrap_err();
            assert!(matches!(err, ToolError::InvalidInput(_)), "{method}: {err}");
        }
        let err = call(&t, &ctx, json!({"url": "https://example.com/"}))
            .await
            .unwrap_err();
        assert!(matches!(err, ToolError::Denied(_)), "{err}");
        let err = call(
            &t,
            &ctx,
            json!({"url": "https://www.google-analytics.com/collect"}),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, ToolError::Denied(_)), "{err}");
        let err = call(&t, &ctx, json!({"url": "file:///etc/passwd"}))
            .await
            .unwrap_err();
        assert!(matches!(err, ToolError::Denied(_)), "{err}");
        let err = call(&t, &ctx, json!({"url": "/files/big.js", "find": "("}))
            .await
            .unwrap_err();
        assert!(matches!(err, ToolError::InvalidInput(_)), "{err}");
    }

    #[tokio::test]
    async fn head_returns_headers_and_binary_bodies_are_not_shown() {
        let dir = tempfile::tempdir().unwrap();
        let (base, _) = serve(route).await;
        let ctx = ctx(dir.path(), &base);
        let t = tool(&ctx);

        let head = call(&t, &ctx, json!({"url": "/api/form", "method": "head"}))
            .await
            .unwrap();
        assert!(head.starts_with("HEAD "), "{head}");
        assert!(
            head.contains("x-router-backend: native-checkout-v6"),
            "{head}"
        );
        assert!(!head.contains("paymentSystems"), "{head}");
        assert!(!head.contains("saved to"), "{head}");

        let png = call(&t, &ctx, json!({"url": "/logo.png"})).await.unwrap();
        assert!(png.contains("Binary body: not shown."), "{png}");
    }

    #[test]
    fn profile_headers_reach_allowed_hosts_only() {
        let cfg = BrowserConfig {
            allowed_hosts: vec!["store.com".into()],
            request_headers: BTreeMap::from([
                ("x-bypass".to_string(), "${BYPASS}".to_string()),
                ("x-unset".to_string(), "${NOT_SET:-}".to_string()),
                ("x-literal".to_string(), "on".to_string()),
                ("Cookie".to_string(), "session=abc".to_string()),
                ("cookie".to_string(), "${BYPASS}".to_string()),
            ]),
            ..BrowserConfig::default()
        };
        let lookup = |k: &str| (k == "BYPASS").then(|| "secret".to_string());
        let on = url::Url::parse("https://www.store.com/checkout/").unwrap();
        let h = request_headers(&cfg, &on, lookup);
        assert_eq!(h.get("x-bypass").unwrap(), "secret");
        assert_eq!(h.get("x-literal").unwrap(), "on");
        assert!(h.get("x-unset").is_none());
        assert!(h.get(COOKIE).is_none(), "never a session cookie");
        assert_eq!(h.len(), 2);
        let off = url::Url::parse("https://cdn.other.com/x.js").unwrap();
        assert!(request_headers(&cfg, &off, lookup).is_empty());
    }

    #[tokio::test]
    async fn a_greedy_find_stays_small() {
        let dir = tempfile::tempdir().unwrap();
        let (base, _) = serve(route).await;
        let ctx = ctx(dir.path(), &base);
        let t = tool(&ctx);

        // One match spanning the whole 30,064-char file.
        let whole = call(
            &t,
            &ctx,
            json!({"url": "/files/big.js", "find": ".*rule.*"}),
        )
        .await
        .unwrap();
        assert!(whole.contains("1 match(es)"), "{whole}");
        assert!(whole.contains("[the match runs 30,064 chars]"), "{whole}");
        assert!(
            whole.chars().count() < 2_000,
            "{} chars",
            whole.chars().count()
        );

        // Many matches: the snippets stop at `max_chars`.
        let many = call(
            &t,
            &ctx,
            json!({"url": "/files/big.js", "find": "a{100}", "max_chars": 500}),
        )
        .await
        .unwrap();
        assert!(many.contains("200 match(es)"), "{many}");
        assert!(many.contains("showing 2:"), "{many}");
        assert!(
            many.contains("Narrow the regex to see the others"),
            "{many}"
        );
    }

    #[tokio::test]
    async fn stays_on_the_target_without_allowed_hosts() {
        let dir = tempfile::tempdir().unwrap();
        let (base, _) = serve(route).await;
        let ctx = ctx(dir.path(), &base);
        // A session built without the CLI's settings: no `allowed_hosts`.
        let t = FetchTool::new(
            &BrowserConfig::default(),
            &ctx.run,
            dir.path().join("fetch"),
        )
        .unwrap();
        let err = call(
            &t,
            &ctx,
            json!({"url": "http://169.254.169.254/latest/meta-data/"}),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, ToolError::Denied(_)), "{err}");
        assert!(
            err.to_string().contains("not one of the target's hosts"),
            "{err}"
        );
        let away = call(&t, &ctx, json!({"url": "/away"})).await.unwrap();
        assert!(away.contains("not followed"), "{away}");
        let ok = call(&t, &ctx, json!({"url": "/new"})).await.unwrap();
        assert!(ok.contains("moved here"), "{ok}");

        // A target with no known host reads nothing.
        let mut run = ctx.run.clone();
        run.target.hosts.clear();
        let t = FetchTool::new(&BrowserConfig::default(), &run, dir.path().join("fetch")).unwrap();
        let err = call(&t, &ctx, json!({"url": format!("{base}/new")}))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("none known"), "{err}");
    }

    #[test]
    fn groups_thousands() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(4_712_334), "4,712,334");
    }
}
