//! Shared HTTP plumbing for the API providers: error classification, `retry-after`
//! parsing and exponential backoff.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::HeaderMap;
use serde_json::Value;

use crate::LlmError;

/// Retry behaviour for transient failures (429, 5xx, 529, connection errors).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    /// Retries after the first attempt (so `max_retries + 1` attempts in total).
    pub max_retries: u32,
    /// First backoff step; doubles on every retry.
    pub base: Duration,
    /// Upper bound for a computed (not server-provided) backoff.
    pub max_backoff: Duration,
    /// Upper bound for a server-provided `retry-after`.
    pub max_retry_after: Duration,
}

impl RetryPolicy {
    /// Default policy with `max_retries` retries: 1s, 2s, 4s… (capped at 30s, +≤25% jitter).
    pub fn new(max_retries: u32) -> Self {
        RetryPolicy {
            max_retries,
            base: Duration::from_millis(1000),
            max_backoff: Duration::from_secs(30),
            max_retry_after: Duration::from_secs(120),
        }
    }

    /// How long to wait before retry number `attempt + 1` (`attempt` is 0-based).
    pub fn delay(&self, attempt: u32, retry_after: Option<Duration>) -> Duration {
        if let Some(ra) = retry_after {
            return ra.min(self.max_retry_after);
        }
        let exp = self.base.saturating_mul(1u32 << attempt.min(16));
        let capped = exp.min(self.max_backoff);
        capped + jitter(capped)
    }
}

impl Default for RetryPolicy {
    fn default() -> Self {
        RetryPolicy::new(3)
    }
}

/// Up to 25% of `d`, derived from the clock (no RNG dependency needed for jitter).
fn jitter(d: Duration) -> Duration {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|t| t.subsec_nanos())
        .unwrap_or(0);
    let frac = f64::from(nanos % 1000) / 4000.0;
    d.mul_f64(frac)
}

/// A failed attempt plus the server's `retry-after` hint, if any.
#[derive(Debug)]
pub(crate) struct Failure {
    pub err: LlmError,
    pub retry_after: Option<Duration>,
}

impl Failure {
    pub fn new(err: LlmError) -> Self {
        Failure {
            err,
            retry_after: None,
        }
    }
}

impl From<LlmError> for Failure {
    fn from(err: LlmError) -> Self {
        Failure::new(err)
    }
}

/// Parse `retry-after-ms` / `retry-after` (seconds; HTTP-date form is ignored).
pub(crate) fn parse_retry_after(headers: &HeaderMap) -> Option<Duration> {
    let num = |name: &str| -> Option<f64> {
        headers
            .get(name)?
            .to_str()
            .ok()?
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0)
    };
    if let Some(ms) = num("retry-after-ms") {
        return Some(Duration::from_secs_f64(ms / 1000.0));
    }
    num("retry-after").map(Duration::from_secs_f64)
}

/// Pull `(message, error_type, error_code)` out of a provider error body.
///
/// Handles Anthropic (`{"type":"error","error":{"type","message","details":{"error_code"}}}`)
/// and OpenAI-style (`{"error":{"message","type","code"}}`) shapes, falling back to the raw
/// (truncated) body.
pub(crate) fn extract_error(body: &str) -> (String, Option<String>, Option<String>) {
    let fallback = || truncate(body.trim(), 500);
    let Ok(v) = serde_json::from_str::<Value>(body) else {
        return (fallback(), None, None);
    };
    let err = v.get("error").unwrap_or(&v);
    if let Some(s) = err.as_str() {
        return (s.to_string(), None, None);
    }
    let msg = err
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| v.get("message").and_then(Value::as_str))
        .map(str::to_string)
        .unwrap_or_else(fallback);
    let ty = err.get("type").and_then(Value::as_str).map(str::to_string);
    let code = err
        .pointer("/details/error_code")
        .and_then(Value::as_str)
        .or_else(|| err.get("code").and_then(Value::as_str))
        .map(str::to_string);
    (msg, ty, code)
}

/// Map a non-success HTTP status (+ body) to an [`LlmError`].
///
/// 401/403 → `Auth`; 429 → `RateLimited` (except a monthly spend cap, which retrying cannot
/// fix → `BadRequest`); 408 → `Transport`; 5xx and 529 → `Unavailable`; others → `BadRequest`.
pub(crate) fn error_from_status(status: u16, body: &str) -> LlmError {
    let (msg, _ty, code) = extract_error(body);
    match status {
        401 | 403 => LlmError::Auth(format!("HTTP {status}: {msg}")),
        429 if code.as_deref() == Some("enforced_spend_limit_reached") => {
            LlmError::BadRequest(format!("spend limit reached: {msg}"))
        }
        429 => LlmError::RateLimited(msg),
        408 => LlmError::Transport(format!("HTTP 408: {msg}")),
        500..=599 => LlmError::Unavailable(format!("HTTP {status}: {msg}")),
        _ => LlmError::BadRequest(format!("HTTP {status}: {msg}")),
    }
}

/// Map an Anthropic error `type` (from an SSE `error` event or an error body) to an [`LlmError`].
pub(crate) fn error_from_api_type(ty: &str, msg: &str) -> LlmError {
    let msg = format!("{ty}: {msg}");
    match ty {
        "overloaded_error" | "api_error" | "timeout_error" => LlmError::Unavailable(msg),
        "rate_limit_error" => LlmError::RateLimited(msg),
        "authentication_error" | "permission_error" | "billing_error" => LlmError::Auth(msg),
        "invalid_request_error" | "not_found_error" | "request_too_large" => {
            LlmError::BadRequest(msg)
        }
        _ => LlmError::Unavailable(msg),
    }
}

/// Map a reqwest error (connect, timeout, body read…) to `Transport` (retryable).
pub(crate) fn transport_error(e: &reqwest::Error) -> LlmError {
    use std::error::Error as _;
    let mut msg = e.to_string();
    let mut src = e.source();
    while let Some(s) = src {
        msg.push_str(": ");
        msg.push_str(&s.to_string());
        src = s.source();
    }
    LlmError::Transport(msg)
}

/// Truncate to at most `max` chars, appending `…` when cut.
pub(crate) fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push('…');
    out
}

/// Join a base URL and a path without doubling slashes.
pub(crate) fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        path.trim_start_matches('/')
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use reqwest::header::HeaderValue;

    #[test]
    fn status_classification() {
        assert!(matches!(error_from_status(401, "{}"), LlmError::Auth(_)));
        assert!(matches!(error_from_status(403, "{}"), LlmError::Auth(_)));
        assert!(matches!(
            error_from_status(400, "{}"),
            LlmError::BadRequest(_)
        ));
        assert!(matches!(
            error_from_status(404, "{}"),
            LlmError::BadRequest(_)
        ));
        assert!(matches!(
            error_from_status(413, "{}"),
            LlmError::BadRequest(_)
        ));
        assert!(matches!(
            error_from_status(429, "{}"),
            LlmError::RateLimited(_)
        ));
        assert!(matches!(
            error_from_status(500, "{}"),
            LlmError::Unavailable(_)
        ));
        assert!(matches!(
            error_from_status(503, "{}"),
            LlmError::Unavailable(_)
        ));
        assert!(matches!(
            error_from_status(529, "{}"),
            LlmError::Unavailable(_)
        ));
        assert!(error_from_status(529, "").is_retryable());
        assert!(error_from_status(429, "").is_retryable());
        assert!(!error_from_status(400, "").is_retryable());
        assert!(!error_from_status(401, "").is_retryable());
    }

    #[test]
    fn spend_cap_is_not_retryable() {
        let body = r#"{"type":"error","error":{"type":"rate_limit_error","message":"cap","details":{"error_code":"enforced_spend_limit_reached"}}}"#;
        let e = error_from_status(429, body);
        assert!(matches!(e, LlmError::BadRequest(_)));
        assert!(!e.is_retryable());
    }

    #[test]
    fn extracts_messages() {
        let body = r#"{"type":"error","error":{"type":"invalid_request_error","message":"max_tokens: too big"}}"#;
        let (m, t, _) = extract_error(body);
        assert_eq!(m, "max_tokens: too big");
        assert_eq!(t.as_deref(), Some("invalid_request_error"));
        let (m, _, c) =
            extract_error(r#"{"error":{"message":"bad key","code":"invalid_api_key"}}"#);
        assert_eq!(m, "bad key");
        assert_eq!(c.as_deref(), Some("invalid_api_key"));
        let (m, _, _) = extract_error("<html>gateway</html>");
        assert_eq!(m, "<html>gateway</html>");
    }

    #[test]
    fn api_types() {
        assert!(error_from_api_type("overloaded_error", "x").is_retryable());
        assert!(error_from_api_type("rate_limit_error", "x").is_retryable());
        assert!(!error_from_api_type("invalid_request_error", "x").is_retryable());
        assert!(matches!(
            error_from_api_type("authentication_error", "x"),
            LlmError::Auth(_)
        ));
    }

    #[test]
    fn retry_after_and_backoff() {
        let mut h = HeaderMap::new();
        assert_eq!(parse_retry_after(&h), None);
        h.insert("retry-after", HeaderValue::from_static("7"));
        assert_eq!(parse_retry_after(&h), Some(Duration::from_secs(7)));
        h.insert("retry-after-ms", HeaderValue::from_static("1500"));
        assert_eq!(parse_retry_after(&h), Some(Duration::from_millis(1500)));

        let p = RetryPolicy::new(3);
        assert_eq!(
            p.delay(0, Some(Duration::from_secs(5))),
            Duration::from_secs(5)
        );
        assert_eq!(
            p.delay(0, Some(Duration::from_secs(9999))),
            p.max_retry_after
        );
        let d0 = p.delay(0, None);
        assert!(d0 >= Duration::from_secs(1) && d0 <= Duration::from_millis(1250));
        let d2 = p.delay(2, None);
        assert!(d2 >= Duration::from_secs(4) && d2 <= Duration::from_secs(5));
        let d10 = p.delay(10, None);
        assert!(d10 <= p.max_backoff + p.max_backoff / 4);
    }

    #[test]
    fn urls() {
        assert_eq!(
            join_url("https://a.b/v1/", "/chat/completions"),
            "https://a.b/v1/chat/completions"
        );
        assert_eq!(
            join_url("https://a.b", "v1/messages"),
            "https://a.b/v1/messages"
        );
    }
}
