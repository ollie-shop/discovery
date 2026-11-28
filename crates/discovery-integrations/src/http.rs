//! Minimal HTTP client for profile integrations (REST data sources, webhooks, health checks).
//!
//! `${VAR}` / `${VAR:-default}` are expanded in the URL, query values and header values
//! (so profiles can say `Authorization: Bearer ${POSTHOG_API_KEY}` without storing secrets).
//! Header values are never logged.

use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::{Context, bail};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::template::expand_env;

fn default_method() -> String {
    "GET".into()
}
fn default_timeout() -> u64 {
    60
}
fn default_max_bytes() -> usize {
    8 * 1024 * 1024
}
fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HttpSpec {
    #[serde(default = "default_method")]
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub query: BTreeMap<String, String>,
    /// JSON body (sets `content-type: application/json`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub json: Option<Value>,
    /// Raw text body (ignored when `json` is set).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
    /// Response bodies larger than this are truncated (`HttpResponse::truncated`).
    #[serde(default = "default_max_bytes")]
    pub max_bytes: usize,
    /// Expand `${VAR}` in url, query and header values (default true).
    #[serde(default = "default_true")]
    pub expand_env: bool,
}

impl HttpSpec {
    pub fn get(url: impl Into<String>) -> Self {
        HttpSpec {
            method: default_method(),
            url: url.into(),
            headers: BTreeMap::new(),
            query: BTreeMap::new(),
            json: None,
            body: None,
            timeout_secs: default_timeout(),
            max_bytes: default_max_bytes(),
            expand_env: true,
        }
    }
    pub fn header(mut self, k: impl Into<String>, v: impl Into<String>) -> Self {
        self.headers.insert(k.into(), v.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
    pub truncated: bool,
}

impl HttpResponse {
    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }
    pub fn json(&self) -> anyhow::Result<Value> {
        serde_json::from_str(&self.body).context("response body is not valid JSON")
    }
}

/// Perform one request. Non-2xx statuses are returned (not errors); transport failures,
/// timeouts and invalid specs are errors.
pub async fn request(spec: &HttpSpec) -> anyhow::Result<HttpResponse> {
    let x = |s: &str| -> anyhow::Result<String> {
        if spec.expand_env {
            expand_env(s)
        } else {
            Ok(s.to_string())
        }
    };

    let mut url = reqwest::Url::parse(&x(&spec.url)?).context("invalid url")?;
    if !matches!(url.scheme(), "http" | "https") {
        bail!("unsupported url scheme `{}`", url.scheme());
    }
    if !spec.query.is_empty() {
        let mut pairs = url.query_pairs_mut();
        for (k, v) in &spec.query {
            pairs.append_pair(k, &x(v)?);
        }
    }

    let mut headers = HeaderMap::new();
    for (k, v) in &spec.headers {
        let name = HeaderName::from_bytes(k.as_bytes())
            .with_context(|| format!("invalid header name `{k}`"))?;
        let mut value = HeaderValue::from_str(&x(v)?)
            .with_context(|| format!("invalid value for header `{k}`"))?;
        value.set_sensitive(true);
        headers.insert(name, value);
    }

    let method = reqwest::Method::from_bytes(spec.method.to_ascii_uppercase().as_bytes())
        .with_context(|| format!("invalid method `{}`", spec.method))?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(spec.timeout_secs.max(1)))
        .user_agent(concat!("discovery/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let mut req = client.request(method, url).headers(headers);
    if let Some(json) = &spec.json {
        req = req.json(json);
    } else if let Some(body) = &spec.body {
        req = req.body(body.clone());
    }

    let mut resp = req.send().await.context("http request failed")?;
    let status = resp.status().as_u16();
    let headers = resp
        .headers()
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    let mut buf: Vec<u8> = Vec::new();
    let mut truncated = false;
    while let Some(chunk) = resp.chunk().await.context("reading response body")? {
        let room = spec.max_bytes.saturating_sub(buf.len());
        if chunk.len() > room {
            buf.extend_from_slice(&chunk[..room]);
            truncated = true;
            break;
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(HttpResponse {
        status,
        headers,
        body: String::from_utf8_lossy(&buf).into_owned(),
        truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// One-shot HTTP server that echoes the raw request back as the body.
    async fn echo_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 16 * 1024];
            let mut n = 0;
            loop {
                let r = sock.read(&mut buf[n..]).await.unwrap();
                n += r;
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                if let Some(h) = text.find("\r\n\r\n") {
                    let len = text
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if n >= h + 4 + len || r == 0 {
                        break;
                    }
                }
                if r == 0 {
                    break;
                }
            }
            let body = String::from_utf8_lossy(&buf[..n]).to_string();
            let resp = format!(
                "HTTP/1.1 201 Created\r\ncontent-type: text/plain\r\nx-test: yes\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn sends_expanded_headers_query_and_json() {
        let base = echo_server().await;
        let mut spec = HttpSpec::get(format!("{base}/path"));
        spec.method = "post".into();
        spec.headers.insert(
            "Authorization".into(),
            "Bearer ${DISCOVERY_TEST_SURELY_UNSET:-tok123}".into(),
        );
        spec.query.insert("q".into(), "a b".into());
        spec.json = Some(serde_json::json!({"hello": "world"}));
        let resp = request(&spec).await.unwrap();
        assert_eq!(resp.status, 201);
        assert!(resp.is_success());
        assert_eq!(resp.headers.get("x-test").map(String::as_str), Some("yes"));
        let raw = resp.body.to_ascii_lowercase();
        assert!(raw.starts_with("post /path?q=a+b"), "{raw}");
        assert!(raw.contains("authorization: bearer tok123"));
        assert!(raw.contains("{\"hello\":\"world\"}"));
    }

    #[tokio::test]
    async fn truncates_and_validates() {
        let base = echo_server().await;
        let mut spec = HttpSpec::get(format!("{base}/x")).header("X-Long", "v".repeat(500));
        spec.max_bytes = 50;
        let resp = request(&spec).await.unwrap();
        assert!(resp.truncated);
        assert_eq!(resp.body.len(), 50);

        assert!(request(&HttpSpec::get("file:///etc/passwd")).await.is_err());
        assert!(
            request(&HttpSpec::get("http://x/${DISCOVERY_TEST_SURELY_UNSET}"))
                .await
                .is_err()
        );
    }
}
