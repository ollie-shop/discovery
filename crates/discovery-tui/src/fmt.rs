//! Text and number formatting helpers shared by the TUI, the headless printer and the
//! summary. Everything that renders external text (LLM output, tool summaries, page text)
//! goes through [`clean_inline`] / [`wrap`] / [`truncate`] so control characters and ANSI
//! escapes can never reach the terminal.

use std::time::Duration;

use discovery_core::Range3;
use serde_json::Value;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Replace line breaks / tabs by spaces, drop every other control character and collapse
/// runs of whitespace. Safe for single-line rendering.
pub fn clean_inline(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for c in s.chars() {
        let c = if c == '\n' || c == '\r' || c == '\t' {
            ' '
        } else {
            c
        };
        if c.is_control() {
            continue;
        }
        if c == ' ' {
            if last_space {
                continue;
            }
            last_space = true;
        } else {
            last_space = false;
        }
        out.push(c);
    }
    while out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Display width of a string in terminal cells.
pub fn width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// Truncate to at most `max` terminal cells, appending `…` when something was cut.
/// The input is cleaned first (single line).
pub fn truncate(s: &str, max: usize) -> String {
    let s = clean_inline(s);
    truncate_clean(&s, max)
}

/// Like [`truncate`] but keeps whitespace as is (for pre-formatted, already clean text).
pub fn clip(s: &str, max: usize) -> String {
    truncate_clean(s, max)
}

/// `1 error`, `2 errors`.
pub fn plural(n: usize, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

fn truncate_clean(s: &str, max: usize) -> String {
    if max == 0 {
        return String::new();
    }
    if width(s) <= max {
        return s.to_string();
    }
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = UnicodeWidthChar::width(c).unwrap_or(0);
        if w + cw > max.saturating_sub(1) {
            break;
        }
        out.push(c);
        w += cw;
    }
    out.push('…');
    out
}

/// Pad with spaces on the right up to `w` cells (no truncation).
pub fn pad_right(s: &str, w: usize) -> String {
    let cur = width(s);
    let mut out = s.to_string();
    out.extend(std::iter::repeat_n(' ', w.saturating_sub(cur)));
    out
}

/// Word-wrap text to `w` cells, preserving explicit line breaks. Control characters are
/// removed. Always returns at least one line for non-empty input.
pub fn wrap(s: &str, w: usize) -> Vec<String> {
    if w == 0 {
        return vec![];
    }
    let mut out = Vec::new();
    for raw in s.split('\n') {
        let line: String = raw
            .chars()
            .map(|c| if c == '\t' { ' ' } else { c })
            .filter(|c| !c.is_control())
            .collect();
        let line = line.trim_end();
        if line.is_empty() {
            out.push(String::new());
            continue;
        }
        let opts = textwrap::Options::new(w).break_words(true);
        for l in textwrap::wrap(line, opts) {
            out.push(l.into_owned());
        }
    }
    while out.last().is_some_and(String::is_empty) {
        out.pop();
    }
    out
}

/// `HH:MM:SS`.
pub fn fmt_elapsed(d: Duration) -> String {
    let s = d.as_secs();
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

/// Compact tool duration: `340ms`, `1.2s`, `2m05s`.
pub fn fmt_duration_ms(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        format!("{}m{:02}s", ms / 60_000, (ms % 60_000) / 1000)
    }
}

/// `412`, `12.4k`, `1.2M`.
pub fn fmt_tokens(n: u64) -> String {
    if n < 1_000 {
        n.to_string()
    } else if n < 1_000_000 {
        trim_zero(n as f64 / 1_000.0, if n < 100_000 { 1 } else { 0 }) + "k"
    } else {
        trim_zero(n as f64 / 1_000_000.0, 1) + "M"
    }
}

/// `$1.84`, `$0.03`, `$—` when unknown.
pub fn fmt_cost(c: Option<f64>) -> String {
    match c {
        Some(v) if v >= 100.0 => format!("${v:.0}"),
        Some(v) => format!("${v:.2}"),
        None => "$—".to_string(),
    }
}

fn trim_zero(v: f64, decimals: usize) -> String {
    let s = format!("{v:.decimals$}");
    if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        s
    }
}

/// Compact number for sizes: `0.4`, `12`, `410`, `1.2k`, `18k`, `2.5M`.
pub fn fmt_num(v: f64) -> String {
    let a = v.abs();
    let sign = if v < 0.0 { "-" } else { "" };
    let body = if a >= 1_000_000.0 {
        trim_zero(a / 1_000_000.0, 1) + "M"
    } else if a >= 10_000.0 {
        trim_zero(a / 1_000.0, 0) + "k"
    } else if a >= 1_000.0 {
        trim_zero(a / 1_000.0, 1) + "k"
    } else if a >= 100.0 {
        format!("{a:.0}")
    } else if a >= 10.0 {
        trim_zero(a, 1)
    } else {
        trim_zero(a, 2)
    };
    format!("{sign}{body}")
}

/// `410–880–1.2k` (low–central–high).
pub fn fmt_range(r: &Range3) -> String {
    format!(
        "{}–{}–{}",
        fmt_num(r.low),
        fmt_num(r.central),
        fmt_num(r.high)
    )
}

/// `31%` from a 0..1 share.
pub fn fmt_pct(share: f64) -> String {
    let p = share * 100.0;
    if p.abs() < 10.0 && p.abs() > 0.0 && (p - p.round()).abs() > 0.05 {
        format!("{p:.1}%")
    } else {
        format!("{p:.0}%")
    }
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !clean_inline(s).is_empty() => Some(clean_inline(s)),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// The most informative argument of a tool call, for compact cards.
pub fn tool_key_arg(input: &Value) -> String {
    const KEYS: &[&str] = &[
        "url",
        "path",
        "file",
        "selector",
        "ref",
        "element",
        "query",
        "sql",
        "command",
        "text",
        "name",
        "title",
        "id",
        "kpi",
        "segment",
        "hypothesis_id",
        "question",
        "goal",
        "key",
        "area",
    ];
    match input {
        Value::Object(obj) => {
            for k in KEYS {
                if let Some(s) = obj.get(*k).and_then(scalar) {
                    return s;
                }
            }
            for (k, v) in obj {
                if let Some(s) = scalar(v) {
                    return format!("{k}={s}");
                }
            }
            String::new()
        }
        other => scalar(other).unwrap_or_default(),
    }
}

/// Display name of an agent inside its phase group: drops a leading segment that merely
/// repeats the role (`Taster · promo hunter` → `promo hunter`).
pub fn agent_short_name(role: &str, name: &str) -> String {
    let role_n = role.replace(['_', '-'], " ").to_lowercase();
    let parts: Vec<&str> = name.split('·').map(str::trim).collect();
    if parts.len() > 1 && parts[0].to_lowercase() == role_n {
        return parts[1..].join(" · ");
    }
    clean_inline(name)
}

// ------------------------------------------------------------------ domain labels

use discovery_core::{
    ChangeCategory, Effort, Hypothesis, HypothesisKind, HypothesisStatus, Sizing, SizingLabel,
    Verdict,
    model::{ContributionKind, CoverageStatus, Severity},
};

pub fn kind_str(k: HypothesisKind) -> &'static str {
    match k {
        HypothesisKind::Bug => "bug",
        HypothesisKind::Measurement => "measurement",
        HypothesisKind::Loss => "loss",
        HypothesisKind::Experience => "experience",
        HypothesisKind::Strategy => "strategy",
        HypothesisKind::Lever => "lever",
    }
}

pub fn category_str(c: &ChangeCategory) -> &'static str {
    match c {
        ChangeCategory::FrictionRemoval => "friction removal",
        ChangeCategory::UiChange => "ui change",
        ChangeCategory::Copy => "copy",
        ChangeCategory::Trust => "trust",
        ChangeCategory::Performance => "performance",
        ChangeCategory::BugFix => "bug fix",
        ChangeCategory::NewFeature => "new feature",
        ChangeCategory::Personalization => "personalization",
        ChangeCategory::PricingPromo => "pricing / promo",
        ChangeCategory::Navigation => "navigation",
        ChangeCategory::FormOptimization => "form optimization",
        ChangeCategory::Instrumentation => "instrumentation",
        ChangeCategory::Other => "other",
    }
}

pub fn label_str(l: SizingLabel) -> &'static str {
    match l {
        SizingLabel::Measured => "measured",
        SizingLabel::Estimate => "estimate",
        SizingLabel::Ceiling => "ceiling",
        SizingLabel::Transferred => "transferred",
    }
}

pub fn effort_str(e: Effort) -> &'static str {
    match e {
        Effort::S => "S",
        Effort::M => "M",
        Effort::L => "L",
        Effort::Unknown => "?",
    }
}

pub fn severity_str(s: Severity) -> &'static str {
    match s {
        Severity::Low => "low",
        Severity::Medium => "medium",
        Severity::High => "high",
        Severity::Critical => "critical",
    }
}

pub fn contribution_kind_str(k: ContributionKind) -> &'static str {
    match k {
        ContributionKind::Bug => "bug",
        ContributionKind::Segment => "segment",
        ContributionKind::Step => "step",
        ContributionKind::Measurement => "measurement",
        ContributionKind::Unexplained => "no cause",
    }
}

pub fn coverage_status_str(s: CoverageStatus) -> &'static str {
    match s {
        CoverageStatus::Checked => "checked",
        CoverageStatus::NoIssue => "no issue",
        CoverageStatus::RuledOut => "ruled out",
        CoverageStatus::Skipped => "skipped",
        CoverageStatus::NeedsFollowUp => "follow up",
    }
}

/// The judge's word, or the lifecycle status when there is no verdict.
pub fn verdict_str(h: &Hypothesis) -> &'static str {
    match h.status {
        HypothesisStatus::Candidate => match h.judgement.as_ref().map(|j| j.verdict) {
            Some(Verdict::Accept) => "accept",
            Some(Verdict::Revise) => "revise",
            Some(Verdict::Reject) => "reject",
            None => "candidate",
        },
        HypothesisStatus::Accepted => "accept",
        HypothesisStatus::NeedsRevision => "revise",
        HypothesisStatus::Rejected => "reject",
        HypothesisStatus::Picked => "picked",
        HypothesisStatus::Testing => "testing",
        HypothesisStatus::Won => "won",
        HypothesisStatus::Lost => "lost",
        HypothesisStatus::Dropped => "dropped",
    }
}

/// `410–880–1.2k orders/mo` (unit as recorded).
pub fn size_text(s: &Sizing) -> String {
    format!("{} {}/mo", fmt_range(&s.per_month), s.unit)
}

/// Segment path or the first segment id.
pub fn segment_text(h: &Hypothesis) -> String {
    h.segment_path
        .clone()
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| h.segments.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cleans_control_chars_and_escapes() {
        assert_eq!(
            clean_inline("a\x1b[31mred\x1b[0m\n  b\tc"),
            "a[31mred[0m b c"
        );
        assert!(!clean_inline("x\x07y\x08z").chars().any(char::is_control));
    }

    #[test]
    fn truncates_by_display_width() {
        assert_eq!(truncate("hello world", 8), "hello w…");
        assert_eq!(truncate("hi", 8), "hi");
        assert_eq!(truncate("日本語のテキスト", 7), "日本語…");
        assert_eq!(truncate("abc", 0), "");
        assert_eq!(width(&truncate("日本語のテキスト", 7)), 7);
    }

    #[test]
    fn wraps_and_keeps_paragraphs() {
        let w = wrap("one two three four\n\nfive", 9);
        assert_eq!(w, vec!["one two", "three", "four", "", "five"]);
        assert!(wrap("", 10).is_empty());
        assert!(wrap("x\x1b[2Jy", 10).iter().all(|l| !l.contains('\x1b')));
    }

    #[test]
    fn number_formats() {
        assert_eq!(fmt_num(0.4), "0.4");
        assert_eq!(fmt_num(12.0), "12");
        assert_eq!(fmt_num(412.4), "412");
        assert_eq!(fmt_num(1200.0), "1.2k");
        assert_eq!(fmt_num(18_000.0), "18k");
        assert_eq!(fmt_num(2_500_000.0), "2.5M");
        assert_eq!(fmt_num(-120.0), "-120");
        assert_eq!(fmt_tokens(412_345), "412k");
        assert_eq!(fmt_tokens(12_400), "12.4k");
        assert_eq!(fmt_tokens(1_200_000), "1.2M");
        assert_eq!(fmt_tokens(950), "950");
        assert_eq!(fmt_cost(Some(1.839)), "$1.84");
        assert_eq!(fmt_cost(None), "$—");
        assert_eq!(fmt_elapsed(Duration::from_secs(751)), "00:12:31");
        assert_eq!(fmt_duration_ms(1234), "1.2s");
        assert_eq!(fmt_duration_ms(340), "340ms");
        assert_eq!(fmt_duration_ms(125_000), "2m05s");
        assert_eq!(
            fmt_range(&Range3 {
                low: 410.0,
                central: 880.0,
                high: 1200.0
            }),
            "410–880–1.2k"
        );
        assert_eq!(fmt_pct(0.31), "31%");
    }

    #[test]
    fn key_arg_prefers_known_keys() {
        assert_eq!(
            tool_key_arg(&json!({"x": 1, "url": "https://a.b/cart"})),
            "https://a.b/cart"
        );
        assert_eq!(tool_key_arg(&json!({"sql": "SELECT\n  1"})), "SELECT 1");
        assert_eq!(tool_key_arg(&json!({"limit": 5})), "limit=5");
        assert_eq!(tool_key_arg(&json!({})), "");
        assert_eq!(tool_key_arg(&Value::Null), "");
    }

    #[test]
    fn short_agent_names() {
        assert_eq!(
            agent_short_name("taster", "Taster · promo hunter · mobile"),
            "promo hunter · mobile"
        );
        assert_eq!(
            agent_short_name("data_analyst", "Data analyst"),
            "Data analyst"
        );
        assert_eq!(agent_short_name("judge", "Judge"), "Judge");
    }
}
