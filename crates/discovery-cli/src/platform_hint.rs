//! Platform hint for runs on plain `commerce`: one GET of the target's first URL, looking for VTEX
//! and Shopify signals in the response headers and HTML. When it finds them, the CLI suggests the
//! platform profile. Best effort: any failure (offline, timeout, non-HTML) gives no hint.

use std::time::Duration;

/// How long the probe may take, connection and body included.
const TIMEOUT: Duration = Duration::from_secs(4);
/// Bytes of the response body read at most.
const MAX_BODY: usize = 1 << 20;

/// A platform recognised from a page, with the signals that matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformMatch {
    /// The profile to suggest (`vtex`, `shopify`).
    pub profile: &'static str,
    /// Display name (`VTEX`, `Shopify`).
    pub name: &'static str,
    pub signals: Vec<&'static str>,
}

impl PlatformMatch {
    /// The line the CLI prints.
    pub fn hint(&self) -> String {
        format!(
            "platform: looks like {} ({}): rerun with -p {} for its target resolution and knowledge packs",
            self.name,
            self.signals.join(", "),
            self.profile
        )
    }
}

struct Platform {
    profile: &'static str,
    name: &'static str,
    /// Header-name prefixes (lower case).
    headers: &'static [&'static str],
    /// Substrings of the lower-cased body.
    body: &'static [&'static str],
}

/// Signals per platform. The packs `platform/vtex` and `platform/shopify` say which are documented
/// and which are only observed; two distinct signals are required, so one stray link doesn't match.
const PLATFORMS: &[Platform] = &[
    Platform {
        profile: "vtex",
        name: "VTEX",
        headers: &["x-vtex-"],
        body: &[
            "/api/checkout/pub/orderform",
            "vtexassets.com",
            "vtexcommercestable",
            "window.vtex",
            "vtexjs",
        ],
    },
    Platform {
        profile: "shopify",
        name: "Shopify",
        headers: &["x-shopid", "x-shopify-"],
        body: &[
            "cdn.shopify.com",
            "window.shopify",
            "shopify.theme",
            "myshopify.com",
        ],
    },
];

/// Match response header names and a body against the known platforms. Returns the platform
/// with the most signals, if it has at least two.
pub fn detect<'a>(
    header_names: impl IntoIterator<Item = &'a str>,
    body: &str,
) -> Option<PlatformMatch> {
    let names: Vec<String> = header_names
        .into_iter()
        .map(str::to_ascii_lowercase)
        .collect();
    let body = body.to_ascii_lowercase();
    PLATFORMS
        .iter()
        .map(|p| {
            let mut signals: Vec<&'static str> = vec![];
            for h in p.headers {
                if names.iter().any(|n| n.starts_with(h)) {
                    signals.push(h.trim_end_matches('-'));
                }
            }
            for s in p.body {
                if body.contains(s) {
                    signals.push(s);
                }
            }
            PlatformMatch {
                profile: p.profile,
                name: p.name,
                signals,
            }
        })
        .filter(|m| m.signals.len() >= 2)
        .max_by_key(|m| m.signals.len())
}

/// GET `url` and run [`detect`] on what comes back. `None` on any error.
pub async fn probe(url: &str) -> Option<PlatformMatch> {
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .user_agent(concat!("discovery/", env!("CARGO_PKG_VERSION")))
        .build()
        .ok()?;
    let mut resp = client.get(url).send().await.ok()?;
    let names: Vec<String> = resp
        .headers()
        .keys()
        .map(|k| k.as_str().to_string())
        .collect();
    let mut body: Vec<u8> = vec![];
    while body.len() < MAX_BODY {
        match resp.chunk().await {
            Ok(Some(c)) => body.extend_from_slice(&c),
            Ok(None) => break,
            Err(_) => break,
        }
    }
    body.truncate(MAX_BODY);
    detect(
        names.iter().map(String::as_str),
        &String::from_utf8_lossy(&body),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vtex_and_shopify_pages_are_recognised() {
        let vtex = detect(
            ["content-type", "X-VTEX-Cache-Status"],
            r#"<script src="https://store.vtexassets.com/app.js"></script><script>window.vtex = {}</script>"#,
        )
        .unwrap();
        assert_eq!(vtex.profile, "vtex");
        assert_eq!(vtex.signals, ["x-vtex", "vtexassets.com", "window.vtex"]);
        assert!(
            vtex.hint().contains("rerun with -p vtex"),
            "{}",
            vtex.hint()
        );

        let shopify = detect(
            ["content-type"],
            r#"<link href="//cdn.shopify.com/s/files/theme.css"><script>Shopify.theme = {"name":"Dawn"}</script>"#,
        )
        .unwrap();
        assert_eq!(shopify.profile, "shopify");
        assert_eq!(shopify.signals, ["cdn.shopify.com", "shopify.theme"]);
    }

    #[test]
    fn one_signal_or_an_unrelated_page_gives_no_hint() {
        // a blog post linking one Shopify asset
        assert_eq!(
            detect(
                ["content-type"],
                r#"<img src="https://cdn.shopify.com/x.png">"#
            ),
            None
        );
        assert_eq!(detect(["server"], "<html><body>Hello</body></html>"), None);
    }

    /// Serve one canned HTTP response on a local port; returns its URL.
    async fn serve_once(response: &'static str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let _ = sock.write_all(response.as_bytes()).await;
                let _ = sock.shutdown().await;
            }
        });
        format!("http://{addr}/")
    }

    #[tokio::test]
    async fn probe_reads_headers_and_body_and_stays_quiet_on_errors() {
        let url = serve_once(
            "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\nx-vtex-router-elapsed-time: 3\r\nconnection: close\r\n\r\n\
             <script>fetch('/api/checkout/pub/orderForm')</script>",
        )
        .await;
        let m = probe(&url).await.unwrap();
        assert_eq!(m.profile, "vtex");
        assert_eq!(m.signals, ["x-vtex", "/api/checkout/pub/orderform"]);

        let plain = serve_once(
            "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\nconnection: close\r\n\r\n<p>hello</p>",
        )
        .await;
        assert_eq!(probe(&plain).await, None);

        // nothing listens there
        let closed = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            format!("http://{}/", l.local_addr().unwrap())
        };
        assert_eq!(probe(&closed).await, None);
    }
}
