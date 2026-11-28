//! Target resolution: `--target <input>` + the profile's resolvers → [`TargetContext`].
//!
//! Resolvers run in order on top of `TargetContext::from_input`:
//!
//! * `pattern` — regex over the input (or the first host/url); `set` assigns dotted paths.
//! * `command` — runs a program that prints a JSON patch of the target.
//! * `mcp` — calls an MCP tool through a [`ResolverBackend`] (the CLI adapts its MCP manager).
//! * `http` — calls an HTTP endpoint and merges the JSON it returns.
//!
//! A failing resolver is logged and skipped; resolution never fails because of one.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use async_trait::async_trait;
use discovery_core::target::TargetContext;
use minijinja::value::{Enumerator, Object, ObjectRepr};
use regex::Regex;
use serde_json::{Map, Value, json};

use crate::envx::{expand_env, render_json, render_value_ctx, to_mj};
use crate::manifest::{
    CommandResolver, HttpResolver, MatchOn, McpResolver, PatternResolver, ResolverDecl,
};
use crate::profile::Profile;

/// How MCP target resolvers reach their servers. Implemented by the CLI.
#[async_trait]
pub trait ResolverBackend: Send + Sync {
    async fn call_mcp(&self, server: &str, tool: &str, args: Value) -> anyhow::Result<Value>;
}

/// Resolve `input` with the profile's resolvers (base profiles first).
pub async fn resolve_target(
    input: &str,
    profile: &Profile,
    backend: Option<&dyn ResolverBackend>,
) -> anyhow::Result<TargetContext> {
    resolve_with(input, &profile.manifest.target.resolvers, backend).await
}

/// Resolve `input` with an explicit resolver list.
pub async fn resolve_with(
    input: &str,
    resolvers: &[ResolverDecl],
    backend: Option<&dyn ResolverBackend>,
) -> anyhow::Result<TargetContext> {
    if input.trim().is_empty() {
        bail!("target input is empty");
    }
    let mut ctx = TargetContext::from_input(input);
    for (i, r) in resolvers.iter().enumerate() {
        let name = r
            .name()
            .map(str::to_string)
            .unwrap_or_else(|| format!("{}#{i}", r.kind()));
        match apply_one(r, &ctx, backend).await {
            Ok(Some(patch)) => ctx.merge(patch, &name),
            Ok(None) => tracing::debug!(resolver = %name, "target resolver did not apply"),
            Err(e) => tracing::warn!(resolver = %name, "target resolver failed: {e:#}"),
        }
    }
    Ok(ctx)
}

async fn apply_one(
    r: &ResolverDecl,
    ctx: &TargetContext,
    backend: Option<&dyn ResolverBackend>,
) -> anyhow::Result<Option<TargetContext>> {
    match r {
        ResolverDecl::Pattern(p) => apply_pattern(p, ctx),
        ResolverDecl::Command(c) => {
            let v = run_command(c, ctx).await?;
            Ok(Some(patch_from_value(&v, ctx)?))
        }
        ResolverDecl::Mcp(m) => {
            let backend = backend
                .ok_or_else(|| anyhow!("no MCP backend available for server `{}`", m.server))?;
            let v = call_mcp(m, ctx, backend).await?;
            Ok(Some(patch_from_value(&v, ctx)?))
        }
        ResolverDecl::Http(h) => {
            let v = call_http(h, ctx).await?;
            Ok(Some(patch_from_value(&v, ctx)?))
        }
    }
}

// -- templating context --------------------------------------------------------------------

/// `captures[0]`, `captures[1]` and `captures.name` in templates.
#[derive(Debug, Default)]
struct Captures {
    positional: Vec<String>,
    named: BTreeMap<String, String>,
}

impl Object for Captures {
    fn repr(self: &Arc<Self>) -> ObjectRepr {
        ObjectRepr::Map
    }

    fn get_value(self: &Arc<Self>, key: &minijinja::Value) -> Option<minijinja::Value> {
        if let Some(i) = key.as_usize() {
            return self
                .positional
                .get(i)
                .map(|s| minijinja::Value::from(s.as_str()));
        }
        key.as_str()
            .and_then(|k| self.named.get(k))
            .map(|s| minijinja::Value::from(s.as_str()))
    }

    fn enumerate(self: &Arc<Self>) -> Enumerator {
        Enumerator::Values(
            self.named
                .keys()
                .map(|k| minijinja::Value::from(k.as_str()))
                .collect(),
        )
    }
}

fn template_ctx(ctx: &TargetContext, captures: Captures) -> minijinja::Value {
    minijinja::context! {
        input => ctx.input.clone(),
        captures => minijinja::Value::from_object(captures),
        target => to_mj(ctx),
    }
}

// -- pattern -------------------------------------------------------------------------------

const SET_ROOTS: &[&str] = &[
    "ids",
    "attributes",
    "urls",
    "hosts",
    "display_name",
    "environment",
];

fn apply_pattern(
    p: &PatternResolver,
    ctx: &TargetContext,
) -> anyhow::Result<Option<TargetContext>> {
    let re = Regex::new(&p.regex).with_context(|| format!("invalid regex {:?}", p.regex))?;
    let subject: &str = match p.on {
        MatchOn::Input => ctx.input.as_str(),
        MatchOn::Host => match ctx.hosts.first() {
            Some(h) => h.as_str(),
            None => return Ok(None),
        },
        MatchOn::Url => match ctx.urls.first() {
            Some(u) => u.as_str(),
            None => return Ok(None),
        },
    };
    let Some(caps) = re.captures(subject) else {
        return Ok(None);
    };
    let mut c = Captures::default();
    for i in 0..caps.len() {
        c.positional.push(
            caps.get(i)
                .map(|m| m.as_str().to_string())
                .unwrap_or_default(),
        );
    }
    for name in re.capture_names().flatten() {
        c.named.insert(
            name.to_string(),
            caps.name(name)
                .map(|m| m.as_str().to_string())
                .unwrap_or_default(),
        );
    }
    let tctx = template_ctx(ctx, c);
    let mut patch = Map::new();
    for (path, tpl) in &p.set {
        let rendered =
            render_json(tpl, tctx.clone()).with_context(|| format!("rendering `set.{path}`"))?;
        set_path(&mut patch, path, rendered)?;
    }
    Ok(Some(patch_from_value(&Value::Object(patch), ctx)?))
}

fn set_path(root: &mut Map<String, Value>, path: &str, value: Value) -> anyhow::Result<()> {
    let segs: Vec<&str> = path.split('.').collect();
    if segs.iter().any(|s| s.is_empty()) || !SET_ROOTS.contains(&segs[0]) {
        bail!(
            "cannot set `{path}` (allowed roots: {})",
            SET_ROOTS.join(", ")
        );
    }
    if segs[0] == "ids" && segs.len() != 2 {
        bail!("`{path}`: ids are flat (use `ids.<key>`)");
    }
    if matches!(segs[0], "urls" | "hosts" | "display_name" | "environment") && segs.len() != 1 {
        bail!("`{path}`: `{}` is not a table", segs[0]);
    }
    let mut cur = root;
    for seg in &segs[..segs.len() - 1] {
        let entry = cur
            .entry((*seg).to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        cur = entry
            .as_object_mut()
            .ok_or_else(|| anyhow!("`{path}` conflicts with another `set` key"))?;
    }
    cur.insert(segs[segs.len() - 1].to_string(), value);
    Ok(())
}

/// Turn a JSON patch (`display_name`, `urls`, `hosts`, `ids`, `attributes`, `environment`) into
/// a partial [`TargetContext`] ready for [`TargetContext::merge`].
pub fn patch_from_value(v: &Value, base: &TargetContext) -> anyhow::Result<TargetContext> {
    let obj = v
        .as_object()
        .ok_or_else(|| anyhow!("target patch must be a JSON object, got {}", type_name(v)))?;
    let strings = |key: &str| -> anyhow::Result<Vec<String>> {
        Ok(match obj.get(key) {
            None | Some(Value::Null) => vec![],
            Some(Value::String(s)) => vec![s.clone()],
            Some(Value::Array(a)) => a
                .iter()
                .map(|x| {
                    x.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| anyhow!("`{key}` must contain strings"))
                })
                .collect::<anyhow::Result<_>>()?,
            Some(other) => bail!(
                "`{key}` must be a string or a list of strings, got {}",
                type_name(other)
            ),
        }
        .into_iter()
        .filter(|s: &String| !s.trim().is_empty())
        .collect())
    };
    let mut ids = BTreeMap::new();
    if let Some(m) = obj.get("ids").and_then(Value::as_object) {
        for (k, val) in m {
            match val {
                Value::Null => {}
                Value::String(s) => {
                    ids.insert(k.clone(), s.clone());
                }
                other => {
                    ids.insert(k.clone(), other.to_string());
                }
            }
        }
    }
    let attributes: BTreeMap<String, Value> = obj
        .get("attributes")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter(|(_, v)| !v.is_null())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        })
        .unwrap_or_default();
    Ok(TargetContext {
        input: base.input.clone(),
        kind: base.kind,
        display_name: obj
            .get("display_name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        urls: strings("urls")?,
        hosts: strings("hosts")?,
        ids,
        attributes,
        environment: obj
            .get("environment")
            .and_then(Value::as_str)
            .map(str::to_string),
        resolved_by: vec![],
    })
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

// -- command -------------------------------------------------------------------------------

async fn run_command(c: &CommandResolver, ctx: &TargetContext) -> anyhow::Result<Value> {
    use tokio::io::AsyncWriteExt;
    if c.command.is_empty() {
        bail!("empty command");
    }
    let tctx = template_ctx(ctx, Captures::default());
    let argv: Vec<String> = c
        .command
        .iter()
        .map(|a| render_value_ctx(a, tctx.clone()))
        .collect::<anyhow::Result<_>>()?;
    let stdin_json = json!({ "input": ctx.input, "target": ctx }).to_string();
    let mut cmd = tokio::process::Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .env("DISCOVERY_TARGET_INPUT", &ctx.input)
        .env("DISCOVERY_TARGET", serde_json::to_string(ctx)?)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if let Some(cwd) = &c.cwd {
        cmd.current_dir(cwd);
    }
    for (k, v) in &c.env {
        cmd.env(k, expand_env(v).with_context(|| format!("env {k}"))?);
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("spawning `{}`", argv[0]))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(stdin_json.as_bytes()).await;
    }
    let timeout = Duration::from_secs(c.timeout_secs.unwrap_or(30));
    let out = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .map_err(|_| anyhow!("command timed out after {}s", timeout.as_secs()))??;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!(
            "command exited with {}: {}",
            out.status,
            err.chars().take(300).collect::<String>().trim()
        );
    }
    parse_json_output(&String::from_utf8_lossy(&out.stdout))
}

/// Parse stdout as JSON; tolerate leading log noise by falling back to the last non-empty line.
fn parse_json_output(stdout: &str) -> anyhow::Result<Value> {
    let t = stdout.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Ok(v);
    }
    let last = t.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
    serde_json::from_str::<Value>(last).map_err(|e| anyhow!("command output is not JSON: {e}"))
}

// -- mcp -----------------------------------------------------------------------------------

async fn call_mcp(
    m: &McpResolver,
    ctx: &TargetContext,
    backend: &dyn ResolverBackend,
) -> anyhow::Result<Value> {
    let tctx = template_ctx(ctx, Captures::default());
    let args = if m.args.is_null() {
        json!({})
    } else {
        render_json(&m.args, tctx)?
    };
    let result = backend.call_mcp(&m.server, &m.tool, args).await?;
    let v = unwrap_mcp_result(result);
    select_pointer(v, m.pointer.as_deref())
}

/// MCP tool results may wrap the payload (`structuredContent`, `content[].text` JSON).
fn unwrap_mcp_result(v: Value) -> Value {
    if let Some(obj) = v.as_object() {
        for key in ["structured", "structuredContent"] {
            if let Some(s) = obj.get(key).filter(|s| !s.is_null()) {
                return s.clone();
            }
        }
        if let Some(arr) = obj.get("content").and_then(Value::as_array) {
            for item in arr {
                if let Some(text) = item.get("text").and_then(Value::as_str)
                    && let Ok(parsed) = serde_json::from_str::<Value>(text.trim())
                {
                    return parsed;
                }
            }
        }
    }
    v
}

fn select_pointer(v: Value, pointer: Option<&str>) -> anyhow::Result<Value> {
    match pointer.filter(|p| !p.is_empty()) {
        None => Ok(v),
        Some(p) => v
            .pointer(p)
            .cloned()
            .ok_or_else(|| anyhow!("JSON pointer `{p}` not found in the response")),
    }
}

// -- http ----------------------------------------------------------------------------------

async fn call_http(h: &HttpResolver, ctx: &TargetContext) -> anyhow::Result<Value> {
    let tctx = template_ctx(ctx, Captures::default());
    let url = expand_env(&render_value_ctx(&h.url, tctx.clone())?)?;
    let method = h.method.as_deref().unwrap_or("GET").to_ascii_uppercase();
    let method = reqwest::Method::from_bytes(method.as_bytes()).context("invalid HTTP method")?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(h.timeout_secs.unwrap_or(20)))
        .user_agent(concat!("discovery-profile/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let mut req = client.request(method, &url);
    for (k, v) in &h.headers {
        req = req.header(
            k,
            expand_env(&render_value_ctx(v, tctx.clone())?)
                .with_context(|| format!("header {k}"))?,
        );
    }
    if let Some(body) = &h.body {
        req = req.json(&render_json(body, tctx)?);
    }
    // Errors never include the URL: it may carry credentials after expansion.
    let resp = req
        .send()
        .await
        .map_err(|e| anyhow!("request failed: {}", e.without_url()))?;
    let status = resp.status();
    if !status.is_success() {
        bail!("HTTP {status}");
    }
    let v: Value = resp
        .json()
        .await
        .map_err(|e| anyhow!("response is not JSON: {}", e.without_url()))?;
    select_pointer(v, h.pointer.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(regex: &str, set: Value) -> ResolverDecl {
        ResolverDecl::Pattern(PatternResolver {
            name: None,
            regex: regex.into(),
            on: MatchOn::Input,
            set: set
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        })
    }

    #[tokio::test]
    async fn uuid_resolves_ids_and_urls() {
        let r = pattern(
            r"^(?P<id>[0-9a-fA-F]{8}-[0-9a-fA-F-]{27})$",
            json!({
                "ids.store_id": "{{ captures.id }}",
                "display_name": "store {{ captures[1][:8] }}",
                "attributes.platform": "custom",
                "urls": ["https://shop.example.com/{{ input }}"],
                "hosts": "shop.example.com"
            }),
        );
        let ctx = resolve_with("6f1c2a9e-1d2b-4c3d-9e8f-0123456789ab", &[r], None)
            .await
            .unwrap();
        assert_eq!(
            ctx.ids.get("store_id").unwrap(),
            "6f1c2a9e-1d2b-4c3d-9e8f-0123456789ab"
        );
        assert_eq!(ctx.attributes.get("platform").unwrap(), "custom");
        assert_eq!(ctx.display_name, "store 6f1c2a9e");
        assert_eq!(ctx.hosts, vec!["shop.example.com"]);
        assert!(ctx.urls[0].starts_with("https://shop.example.com/6f1c"));
        assert_eq!(ctx.resolved_by, vec!["builtin", "pattern#0"]);
    }

    #[tokio::test]
    async fn host_pattern_adds_urls_and_attributes_and_skips_non_matches() {
        let on_host = ResolverDecl::Pattern(PatternResolver {
            name: Some("myshop".into()),
            regex: r"^(?P<shop>[a-z0-9-]+)\.myshopify\.com$".into(),
            on: MatchOn::Host,
            set: [
                ("ids.shop".to_string(), json!("{{ captures.shop }}")),
                ("attributes.platform".to_string(), json!("shopify")),
                (
                    "urls".to_string(),
                    json!(["https://{{ target.hosts[0] }}/cart"]),
                ),
            ]
            .into_iter()
            .collect(),
        });
        let ctx = resolve_with("acme.myshopify.com", std::slice::from_ref(&on_host), None)
            .await
            .unwrap();
        assert_eq!(ctx.ids["shop"], "acme");
        assert!(
            ctx.urls
                .contains(&"https://acme.myshopify.com/cart".to_string())
        );
        assert_eq!(ctx.resolved_by.last().unwrap(), "myshop");
        let other = resolve_with("www.other.com", &[on_host], None)
            .await
            .unwrap();
        assert!(other.ids.is_empty() && other.attributes.is_empty());
    }

    #[tokio::test]
    async fn failing_resolvers_are_skipped() {
        let bad_tpl = pattern(r"^x$", json!({"ids.a": "{{ nope.nothing }}"}));
        let bad_re = pattern(r"(", json!({}));
        let bad_path = pattern(r"^x$", json!({"secrets.a": "1"}));
        let good = pattern(r"^x$", json!({"ids.ok": "yes"}));
        let ctx = resolve_with("x", &[bad_tpl, bad_re, bad_path, good], None)
            .await
            .unwrap();
        assert_eq!(ctx.ids.get("ok").map(String::as_str), Some("yes"));
        assert!(!ctx.ids.contains_key("a"));
    }

    #[tokio::test]
    async fn empty_input_is_an_error() {
        assert!(resolve_with("  ", &[], None).await.is_err());
    }

    struct Fake;
    #[async_trait]
    impl ResolverBackend for Fake {
        async fn call_mcp(&self, server: &str, tool: &str, args: Value) -> anyhow::Result<Value> {
            assert_eq!((server, tool), ("reg", "lookup"));
            assert_eq!(args["q"], "acme.com");
            Ok(
                json!({"content": [{"type": "text", "text": "{\"store\": {\"ids\": {\"store_id\": \"s-1\"}, \"display_name\": \"Acme\"}}"}]}),
            )
        }
    }

    #[tokio::test]
    async fn mcp_resolver_uses_backend_and_pointer() {
        let r = ResolverDecl::Mcp(McpResolver {
            name: None,
            server: "reg".into(),
            tool: "lookup".into(),
            args: json!({"q": "{{ target.hosts[0] }}"}),
            pointer: Some("/store".into()),
        });
        let ctx = resolve_with("acme.com", std::slice::from_ref(&r), Some(&Fake))
            .await
            .unwrap();
        assert_eq!(ctx.ids["store_id"], "s-1");
        assert_eq!(ctx.display_name, "Acme");
        // no backend: skipped, not fatal
        let ctx = resolve_with("acme.com", &[r], None).await.unwrap();
        assert!(ctx.ids.is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn command_resolver_merges_json_patch() {
        let r = ResolverDecl::Command(CommandResolver {
            name: Some("cmd".into()),
            command: vec![
                "sh".into(),
                "-c".into(),
                r#"echo "noise"; echo '{"ids": {"account": "'"$1"'"}, "attributes": {"platform": "vtex"}}'"#.into(),
                "sh".into(),
                "{{ input }}".into(),
            ],
            cwd: None,
            env: BTreeMap::new(),
            timeout_secs: Some(10),
        });
        let ctx = resolve_with("acme", &[r], None).await.unwrap();
        assert_eq!(ctx.ids["account"], "acme");
        assert_eq!(ctx.attributes["platform"], "vtex");
    }

    #[tokio::test]
    async fn http_resolver_merges_json_patch() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = listener.accept().await {
                let mut buf = vec![0u8; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                assert!(req.contains("get /stores/acme"), "{req}");
                assert!(req.contains("x-token: secret-1"), "{req}");
                let body = r#"{"data": {"ids": {"store_id": "h-1"}, "hosts": ["acme.com"]}}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            }
        });
        // SAFETY of env use: unique variable name for this test only.
        let var = "DISCOVERY_PROFILE_TEST_TOKEN";
        unsafe { std::env::set_var(var, "secret-1") };
        let r = ResolverDecl::Http(HttpResolver {
            name: None,
            url: format!("http://127.0.0.1:{port}/stores/{{{{ input }}}}"),
            method: None,
            headers: [("X-Token".to_string(), format!("${{{var}}}"))]
                .into_iter()
                .collect(),
            body: None,
            pointer: Some("/data".into()),
            timeout_secs: Some(5),
        });
        let ctx = resolve_with("acme", &[r], None).await.unwrap();
        assert_eq!(ctx.ids["store_id"], "h-1");
        assert!(ctx.hosts.contains(&"acme.com".to_string()));
    }
}
