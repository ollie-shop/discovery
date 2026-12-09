//! Offline demo driver: a deterministic [`LlmProvider`] that drives every role through a few
//! real tool calls of the tools it is given, so `discovery -m mock/demo` produces a complete,
//! valid report without an API key. All numbers it records are illustrative and labelled so.

use std::collections::BTreeSet;

use async_trait::async_trait;
use discovery_core::Usage;
use discovery_llm::{
    ContentBlock, LlmError, LlmProvider, LlmRequest, LlmResponse, ProviderCapabilities, Role,
    StopReason, StreamSink, ToolResultContent,
};
use serde_json::{Value, json};

use crate::util::find_ids;

/// Deterministic offline provider (`native_tools: true`). Role is detected from the agent id
/// (`<role>-<n>`) or the system prompt (`Your role: **<role>**`).
#[derive(Debug, Clone, Default)]
pub struct DemoProvider;

impl DemoProvider {
    pub fn new() -> Self {
        DemoProvider
    }
}

type Turn = Vec<(&'static str, Value)>;

struct Ctx<'a> {
    tools: BTreeSet<String>,
    /// All tool-result text so far (ids are parsed from it).
    history: String,
    task: &'a str,
    url: String,
}

impl Ctx<'_> {
    fn has(&self, name: &str) -> bool {
        self.tools.contains(name)
    }
    fn ids(&self, prefix: char) -> Vec<String> {
        find_ids(&self.history, prefix)
    }
    fn task_field(&self, key: &str) -> Option<String> {
        self.task.lines().find_map(|l| {
            l.trim()
                .strip_prefix("- ")
                .and_then(|l| l.strip_prefix(key))
                .map(|v| v.trim().to_string())
        })
    }
    fn segments_on_board(&self) -> Vec<String> {
        let prefixes = [
            "device:", "visitor:", "browser:", "step:", "persona:", "flow:", "band:", "payment:",
        ];
        let mut out: Vec<String> = vec![];
        for word in self
            .history
            .split(|c: char| c.is_whitespace() || c == ',' || c == '`')
        {
            let w = word.trim_matches(|c: char| {
                !c.is_ascii_alphanumeric() && c != ':' && c != '_' && c != '<' && c != '>'
            });
            if prefixes.iter().any(|p| w.starts_with(p))
                && w.len() > 3
                && !out.iter().any(|x| x == w)
            {
                out.push(w.to_string());
            }
        }
        out
    }
}

fn detect_role(req: &LlmRequest) -> String {
    let known = crate::prompts::ROLES;
    if let Some((prefix, n)) = req.agent_id.rsplit_once('-')
        && n.chars().all(|c| c.is_ascii_digit())
    {
        let p = prefix.replace('-', "_");
        if known.contains(&p.as_str()) {
            return p;
        }
    }
    if let Some(rest) = req.system.split("Your role: **").nth(1)
        && let Some(role) = rest.split("**").next()
    {
        return role.to_string();
    }
    String::new()
}

fn first_url(texts: &[&str]) -> String {
    for t in texts {
        for w in t.split_whitespace() {
            let w = w.trim_matches(|c: char| matches!(c, ',' | ')' | '(' | '`' | '"' | '.'));
            if w.starts_with("http://") || w.starts_with("https://") {
                return w.to_string();
            }
        }
    }
    "about:blank".into()
}

const DEMO: &str = "illustrative numbers from the offline demo provider";

fn sizing(
    low: f64,
    central: f64,
    high: f64,
    label: &str,
    reference: &str,
    arithmetic: &str,
) -> Value {
    json!({
        "unit": "orders",
        "per_month": {"low": low, "central": central, "high": high},
        "value_per_month": {"low": low * 85.0, "central": central * 85.0, "high": high * 85.0},
        "currency": "USD",
        "label": label,
        "reference": reference,
        "arithmetic": arithmetic,
    })
}

fn plan(role: &str, c: &Ctx<'_>) -> (Vec<Turn>, Vec<&'static str>, String) {
    let url = c.url.clone();
    match role {
        "recon" => {
            let shoppers: Turn = if c.has("data_catalog") {
                vec![]
            } else {
                demo_shoppers()
                    .into_iter()
                    .map(|s| ("record_shopper", s))
                    .collect()
            };
            let mut t2 = shoppers;
            t2.push(("add_note", json!({"text": "Plan: walk the fixed segment levels (device → visitor type → browser → step) on the cart → payment path; taste mobile first."})));
            (
                vec![
                    vec![
                        ("browser_navigate", json!({"url": url})),
                        ("data_catalog", json!({})),
                        ("knowledge_search", json!({"query": "checkout heuristics", "limit": 3})),
                    ],
                    vec![
                        ("browser_snapshot", json!({})),
                        ("browser_screenshot", json!({"label": "recon-entry"})),
                        ("add_note", json!({"text": format!("Context check ({DEMO}): guest checkout appears available on the entry path (verified on screen); whether login is mandatory before payment was NOT verified — treat as open.")})),
                        ("record_coverage", json!({"area": "entry page → cart (main path)", "status": "checked", "conclusion": "Main path reachable; no blocking error on entry.", "number": "1 walk"})),
                    ],
                    t2,
                ],
                vec!["Starting the context check.", "Recording what exists and what was verified.", "Writing the plan."],
                "Context check done: main path reachable, guest checkout visible; login rule before payment unverified. Plan: segment walk on cart → payment, mobile first.".into(),
            )
        }
        "data_analyst" => {
            let ev = c.ids('E');
            let e1 = ev.first().cloned();
            let e2 = ev.get(1).cloned().or_else(|| e1.clone());
            let cite = |e: &Option<String>| e.clone().map(|x| vec![x]).unwrap_or_default();
            (
                vec![
                    vec![("data_catalog", json!({})), ("data_funnel", json!({}))],
                    vec![
                        (
                            "record_kpi",
                            json!({"key": "conversion_rate", "label": "Paid conversion", "numerator": "paid orders", "denominator": "unique sessions that viewed the cart", "unit": "session", "window": "last 30 days", "sources": ["demo"], "value": 0.025, "notes": DEMO}),
                        ),
                        (
                            "record_check",
                            json!({"id": "purchase_fires_all_payments", "label": "Purchase event fires for every payment method", "status": "pass", "detail": "orders by payment method match purchase events within 2% (demo)"}),
                        ),
                        (
                            "record_check",
                            json!({"id": "cart_event_not_from_minicart", "label": "Cart views are not fired by the minicart", "status": "warn", "detail": "cart views exceed cart page views by 6% (demo); kept as a caveat"}),
                        ),
                        (
                            "record_segment",
                            json!({"id": "device:mobile", "label": "Mobile", "count": 39000, "share": 0.65, "metrics": {"conversion_rate": 0.021}, "deltas_vs_overall": {"conversion_rate": -0.16}, "z_score": -3.4, "source": "rule"}),
                        ),
                        (
                            "record_segment",
                            json!({"id": "device:desktop", "label": "Desktop", "count": 21000, "share": 0.35, "metrics": {"conversion_rate": 0.032}, "deltas_vs_overall": {"conversion_rate": 0.28}, "z_score": 3.4, "source": "rule"}),
                        ),
                        (
                            "record_segment",
                            json!({"id": "visitor:returning", "label": "Returning visitors", "count": 18000, "share": 0.30, "metrics": {"conversion_rate": 0.027}, "source": "rule"}),
                        ),
                    ],
                    vec![
                        (
                            "record_evidence",
                            json!({"kind": "metric", "summary": format!("Mobile converts 2.1% vs desktop 3.2% of cart sessions (39,000 vs 21,000 sessions/month) — {DEMO}"), "source": "demo", "confidence": "inferred", "window": "last 30 days", "replicated_in": "previous 30 days", "data": {"mobile": 0.021, "desktop": 0.032}}),
                        ),
                        (
                            "record_evidence",
                            json!({"kind": "sql_query", "summary": format!("1,800 sessions/month hit a payment error; they convert 0.9% vs 2.4% without it — {DEMO}"), "source": "demo", "confidence": "inferred", "window": "last 30 days", "query": "select ... from sessions where payment_error"}),
                        ),
                    ],
                    vec![
                        (
                            "record_gap",
                            json!({"kpi": "conversion_rate", "unit": "orders/month", "reference": "desktop conversion within the same funnel", "total": 429.0,
                            "arithmetic": "(3.2% − 2.1%) × 39,000 mobile sessions/month = 429 orders/month",
                            "contributions": [
                                {"label": "bug: payment error", "kind": "bug", "value": 27.0, "evidence": cite(&e2)},
                                {"label": "device:mobile × step:shipping", "kind": "segment", "segment": "device:mobile", "value": 260.0, "evidence": cite(&e1)},
                                {"label": "no cause found", "kind": "unexplained", "value": 142.0}
                            ]}),
                        ),
                        (
                            "record_observation",
                            json!({"kind": "data", "title": "Mobile loses most shoppers at the shipping step", "observed": format!("Shipping→payment completion is 58% on mobile vs 71% on desktop ({DEMO})."), "inferred": "Shipping cost or form friction surfaces late on mobile.", "segments": ["device:mobile"], "journey_step": "shipping", "severity": "high", "confidence": 0.6, "evidence": cite(&e1)}),
                        ),
                        (
                            "record_observation",
                            json!({"kind": "technical", "title": "Payment error affects 1,800 sessions/month", "observed": format!("1,800 sessions/month see a payment error; paid rate 0.9% vs 2.4% ({DEMO})."), "inferred": "A deterministic failure, sized as measured loss.", "segments": ["device:mobile"], "journey_step": "payment", "severity": "high", "confidence": 0.7, "evidence": cite(&e2)}),
                        ),
                        (
                            "record_coverage",
                            json!({"area": "device × step", "status": "checked", "conclusion": "Mobile shipping step concentrates the loss.", "number": "260 orders/month"}),
                        ),
                        (
                            "record_coverage",
                            json!({"area": "browser (top 3)", "status": "ruled_out", "conclusion": "No browser differs beyond |z| ≥ 1 once device is fixed.", "number": "max |z| = 0.6"}),
                        ),
                    ],
                    demo_shoppers()
                        .into_iter()
                        .map(|s| ("record_shopper", s))
                        .collect(),
                ],
                vec![
                    "Looking at the catalog and the funnel.",
                    "Writing the ruler and the segments.",
                    "Recording evidence.",
                    "Recording the gap account and observations.",
                    "Sampling synthetic shoppers.",
                ],
                format!(
                    "Ruler: conversion_rate per cart session, 30 days. Gap N = 429 orders/month (mobile vs desktop): bug 27, mobile shipping 260, unexplained 142 ({DEMO})."
                ),
            )
        }
        "taster" => {
            let device = c.task_field("Device:").unwrap_or_else(|| "mobile".into());
            let segments: Vec<String> = c
                .task_field("Segments (use these ids in findings):")
                .map(|s| {
                    s.split(',')
                        .map(|x| x.trim().to_string())
                        .filter(|x| !x.is_empty() && x != "-")
                        .collect()
                })
                .unwrap_or_default();
            let ev = c.ids('E');
            let t2: Turn = if ev.is_empty() {
                vec![(
                    "record_evidence",
                    json!({"kind": "screenshot", "summary": format!("Shipping step on {device}: shipping cost appears only after the address form"), "source": "browser", "confidence": "verified_firsthand", "url": url}),
                )]
            } else {
                vec![(
                    "record_coverage",
                    json!({"area": format!("cart → shipping ({device})"), "status": "checked", "conclusion": "Walked to the shipping step without paying."}),
                )]
            };
            let shot: Vec<String> = ev.last().cloned().into_iter().collect();
            (
                vec![
                    vec![("browser_set_device", json!({"device": device})), ("browser_navigate", json!({"url": url}))],
                    vec![("browser_snapshot", json!({})), ("browser_screenshot", json!({"label": "shipping-step"}))],
                    t2,
                    vec![
                        ("record_observation", json!({"kind": "experience", "title": "Shipping cost only appears after the full address form", "observed": format!("On {device}, the shipping price is shown only after filling 6 address fields (demo walk)."), "inferred": "Price-sensitive shoppers abandon when the cost surprises them late.", "segments": segments, "journey_step": "shipping", "severity": "medium", "confidence": 0.6, "evidence": shot})),
                        ("record_coverage", json!({"area": format!("payment step ({device})"), "status": "skipped", "conclusion": "Stopped before payment by design."})),
                    ],
                ],
                vec!["Opening the store as this shopper.", "Looking at the shipping step.", "Saving evidence.", "Recording the finding."],
                "Finding (experience): shipping cost appears late on the shipping step. Owner: the experience itself. Payment not reached by design.".into(),
            )
        }
        "strategist" => {
            let segs = c.segments_on_board();
            let pick = |want: &str, fallback: &str| {
                segs.iter()
                    .find(|s| s.as_str() == want)
                    .cloned()
                    .unwrap_or_else(|| fallback.to_string())
            };
            let mobile = pick(
                "device:mobile",
                segs.first().map(|s| s.as_str()).unwrap_or("device:mobile"),
            );
            let desktop = pick("device:desktop", "device:desktop");
            let mut ev: Vec<String> = c.ids('O').into_iter().take(2).collect();
            ev.extend(c.ids('E').into_iter().take(1));
            (
                vec![
                    vec![("read_board", json!({"section": "summary"}))],
                    vec![
                        ("propose_hypothesis", json!({
                            "kind": "experience", "title": "Show the shipping cost before the address form on mobile",
                            "statement": {"if_we": "show an estimated shipping cost in the cart and at the top of the shipping step on mobile", "then": "shipping→payment completion rises for mobile shoppers", "because": "the cost currently surprises shoppers after a long form (see cited observations)", "for_whom": "mobile shoppers"},
                            "falsifier": "Mobile shipping→payment completion moves less than +1 pp after 2 weeks at 50% traffic",
                            "category": "friction_removal", "segments": [mobile.clone()], "segment_path": "mobile > shipping", "journey_step": "shipping",
                            "change": {"summary": "Estimated shipping cost shown early on mobile", "current_state": "Shipping cost appears only after the address form (taster screenshot)", "surfaces": ["cart", "shipping step"], "level": "component", "owner": "platform", "cost": "S"},
                            "sizing": sizing(65.0, 130.0, 260.0, "ceiling", "desktop shipping-step completion within the same funnel", "located loss at mobile × shipping = 260 orders/month; 25/50/100% closed → 65 / 130 / 260 orders/month (demo)"),
                            "validation": {"design": "ab_test", "primary": {"metric": "conversion_rate", "direction": "increase", "segment": mobile}, "guardrails": [{"metric": "aov", "direction": "increase"}], "prediction": "+0.3–0.7 pp conversion for mobile cart sessions", "placebo_segment": desktop, "audience": "mobile cart sessions", "sample_size_per_arm": 18000, "est_duration_days": 28.0},
                            "evidence": ev,
                        })),
                        ("propose_hypothesis", json!({
                            "kind": "bug", "title": "Payment error blocks 1,800 sessions per month",
                            "statement": {"if_we": "fix the payment error", "then": "affected sessions convert like unaffected ones", "because": "sessions with the error convert 0.9% vs 2.4% (cited evidence)", "for_whom": "sessions hitting the error"},
                            "falsifier": "Paid rate of previously affected sessions stays below 1.5% after the fix",
                            "category": "bug_fix", "segments": [mobile], "journey_step": "payment",
                            "change": {"summary": "Fix the payment error", "current_state": "Error observed in 1,800 sessions/month", "cost": "unknown"},
                            "sizing": sizing(20.0, 27.0, 34.0, "measured", "same-period sessions without the error", "1,800 sessions/month × (2.4% − 0.9%) = 27 orders/month (demo)"),
                            "validation": {"design": "ship_and_monitor", "primary": {"metric": "conversion_rate", "direction": "increase"}, "prediction": "affected sessions reach ≥ 2.0% paid rate", "audience": "sessions that hit the payment step"},
                            "evidence": c.ids('E').into_iter().skip(1).take(1).collect::<Vec<_>>(),
                        })),
                        ("propose_hypothesis", json!({
                            "kind": "lever", "title": "Free-shipping threshold message for small carts",
                            "statement": {"if_we": "show how much is left to reach free shipping for carts just below the threshold", "then": "more small carts complete", "because": "shipping cost is the late surprise in the shipping step", "for_whom": "carts within 20 USD of the threshold"},
                            "falsifier": "Completion of carts just below the threshold does not beat the break-even lift",
                            "category": "pricing_promo", "segments": [pick("persona:price_sensitive", "device:mobile")],
                            "change": {"summary": "Remaining-to-free-shipping message", "current_state": "Not verified whether a free-shipping threshold exists", "cost": "M"},
                            "sizing": {"unit": "orders", "per_month": {"low": 30.0, "central": 60.0, "high": 120.0}, "label": "ceiling", "reference": "carts just above the threshold", "arithmetic": "4,000 small carts/month × 3% × 25/50/100% (demo)", "break_even_lift": 0.08},
                            "validation": {"design": "ab_test", "primary": {"metric": "conversion_rate", "direction": "increase"}, "prediction": "+8% completion for carts below the threshold", "audience": "carts within 20 USD of the threshold"},
                        })),
                    ],
                ],
                vec!["Reading the board.", "Proposing typed, sized hypotheses."],
                "Proposed 3 items: an experience change (mobile shipping cost), a bug (payment error) and a lever (free-shipping message, threshold unverified).".into(),
            )
        }
        "judge" => {
            let mut judgements: Turn = vec![];
            for line in c.history.lines() {
                let line = line.trim().trim_start_matches("- ");
                let Some(id) = find_ids(line, 'H').into_iter().next() else {
                    continue;
                };
                if !line.starts_with(&id) || judgements.iter().any(|(_, v)| v["id"] == json!(id)) {
                    continue;
                }
                let kind = line.split_whitespace().nth(2).unwrap_or("");
                let unsized_ = line.contains("unsized");
                let accept = kind != "lever" && !unsized_;
                let checks = json!({"evidence_backed": true, "segment_specific": true, "sized": !unsized_, "falsifiable": true, "replicated": accept, "not_already_present": true, "no_unverified_rules": accept, "correctly_typed": true, "measurement_sound": true, "non_duplicate": true});
                judgements.push((
                    "judge_hypothesis",
                    json!({
                        "id": id,
                        "verdict": if accept { "accept" } else { "revise" },
                        "checks": checks,
                        "critique": if accept { "Sized from a located loss, falsifiable, segment-specific; the key number repeats in a second window (demo)." } else { "Relies on a business rule nobody verified (does a free-shipping threshold exist?) and on margin not provided; verify both, then re-size." },
                        "alternative_explanations": ["minicart-fired cart events inflating the denominator (check passed with a warning)", "mix shift between mobile and desktop traffic"],
                    }),
                ));
            }
            (
                vec![vec![("read_board", json!({"section": "hypotheses"}))], judgements],
                vec!["Reading the hypotheses.", "Trying alternative explanations and giving verdicts."],
                "Judged every candidate; levers relying on unverified rules sent back for revision.".into(),
            )
        }
        "prototyper" => {
            let hid = find_ids(c.task, 'H')
                .into_iter()
                .next()
                .unwrap_or_else(|| "H-001".into());
            (
                vec![vec![
                    (
                        "write_prototype_file",
                        json!({"hypothesis_id": hid, "filename": "change.css", "kind": "css", "content": "@media (max-width: 768px) {\n  /* demo: surface the shipping estimate early */\n  .shipping-estimate { display: block !important; order: -1; }\n}\n"}),
                    ),
                    (
                        "write_prototype_file",
                        json!({"hypothesis_id": hid, "filename": "recipe.md", "kind": "recipe", "content": format!("# Recipe for {hid} (demo)\n\n1. Surface: cart and shipping step (mobile only).\n2. Show an estimated shipping cost above the address form.\n3. Target: `max-width: 768px`.\n4. Verify: estimate visible before typing an address; totals unchanged.\n5. Guardrails: AOV, payment approval. Rollback: remove the CSS.\n")}),
                    ),
                    (
                        "write_prototype_file",
                        json!({"hypothesis_id": hid, "filename": "sketch.html", "kind": "html_sketch", "content": "<!doctype html><html><body style=\"font-family:sans-serif;max-width:380px\"><h3>Shipping</h3><p><b>Estimated shipping: 7.90 USD</b> · free above 99 USD</p><form><input placeholder=\"Postal code\"></form></body></html>\n"}),
                    ),
                ]],
                vec!["Writing the prototype files."],
                format!("Prototype for {hid}: change.css, recipe.md, sketch.html (demo)."),
            )
        }
        "drafter" => {
            let hid = find_ids(c.task, 'H')
                .into_iter()
                .next()
                .unwrap_or_else(|| "H-001".into());
            let ev = c.ids('E');
            let draft = json!({"applied": true, "method": "browser-inject", "before": ev.first().cloned().into_iter().collect::<Vec<_>>(), "after": ev.last().cloned().into_iter().collect::<Vec<_>>(), "notes": "CSS injected; layout intact (demo)"});
            (
                vec![
                    vec![
                        ("browser_navigate", json!({"url": url})),
                        ("browser_screenshot", json!({"label": "before"})),
                    ],
                    vec![
                        (
                            "draft_apply",
                            json!({"hypothesis_id": hid, "description": "Show the shipping estimate above the address form (demo)", "css": ".shipping-estimate{display:block}"}),
                        ),
                        ("browser_screenshot", json!({"label": "after"})),
                    ],
                    vec![("update_hypothesis", json!({"id": hid, "draft": draft}))],
                ],
                vec![
                    "Capturing the before state.",
                    "Applying the draft.",
                    "Recording the draft result.",
                ],
                format!("Draft for {hid} applied with before/after screenshots (demo)."),
            )
        }
        "reporter" => {
            let rec = c
                .task
                .lines()
                .find_map(|l| l.strip_prefix("Recommended (computed by the harness): "))
                .unwrap_or("none")
                .to_string();
            (
                vec![vec![("read_board", json!({"section": "summary"}))]],
                vec!["Reading the board."],
                format!(
                    "Offline demo run ({DEMO}). Ruler: paid conversion per cart session over 30 days. Gap: N = 429 orders/month \
                     (mobile vs desktop); 27 from a payment bug (fix first, not an experiment), 260 located at mobile × shipping, \
                     142 unexplained. ★ Recommended: {rec}."
                ),
            )
        }
        _ => (
            vec![],
            vec![],
            "Nothing to do for this role in the demo.".into(),
        ),
    }
}

fn demo_shoppers() -> Vec<Value> {
    vec![
        json!({"id": "mobile-small-cart-hurried", "label": "Mobile · small cart · hurried", "device": "mobile", "traits": ["hurried"], "segments": ["device:mobile"], "mission": "Add one item and reach the last step before payment quickly.", "context": {"cart_band": "<50", "payment": "instant"}, "share": 0.4}),
        json!({"id": "desktop-returning-detail-checker", "label": "Desktop · returning · detail checker", "device": "desktop", "traits": ["detail_checker"], "segments": ["device:desktop", "visitor:returning"], "mission": "Buy two items and verify totals, fees and delivery dates at each step (no payment).", "context": {"cart_band": "100-200"}, "share": 0.25}),
        json!({"id": "mobile-price-sensitive", "label": "Mobile · price sensitive · coupon", "device": "mobile", "traits": ["price_sensitive", "distrustful"], "segments": ["device:mobile"], "mission": "Look for a coupon and compare shipping options before entering data; stop before payment.", "context": {"coupon": "yes"}, "share": 0.2}),
    ]
}

#[async_trait]
impl LlmProvider for DemoProvider {
    fn id(&self) -> &str {
        "mock"
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities {
            native_tools: true,
            images: true,
            streaming: false,
        }
    }

    async fn complete(
        &self,
        req: LlmRequest,
        _on_event: Option<StreamSink<'_>>,
    ) -> Result<LlmResponse, LlmError> {
        let role = detect_role(&req);
        let step = req
            .messages
            .iter()
            .filter(|m| m.role == Role::Assistant)
            .count();
        let mut history = String::new();
        for m in &req.messages {
            for b in &m.content {
                if let ContentBlock::ToolResult { content, .. } = b {
                    for c in content {
                        if let ToolResultContent::Text { text } = c {
                            history.push_str(text);
                            history.push('\n');
                        }
                    }
                }
            }
        }
        let task = req.messages.first().map(|m| m.text()).unwrap_or_default();
        let ctx = Ctx {
            tools: req.tools.iter().map(|t| t.name.clone()).collect(),
            history,
            task: &task,
            url: first_url(&[&task, &req.system]),
        };
        let (turns, narration, summary) = plan(&role, &ctx);
        let turns: Vec<Turn> = turns
            .into_iter()
            .map(|t| {
                t.into_iter()
                    .filter(|(name, _)| ctx.has(name))
                    .collect::<Turn>()
            })
            .map(|t| {
                if t.is_empty() && ctx.has("read_board") {
                    vec![("read_board", json!({"section": "summary"}))]
                } else {
                    t
                }
            })
            .filter(|t| !t.is_empty())
            .collect();

        let mut content = vec![];
        if step < turns.len() {
            content.push(ContentBlock::text(
                narration.get(step).copied().unwrap_or("Working."),
            ));
            for (i, (name, input)) in turns[step].iter().enumerate() {
                content.push(ContentBlock::ToolUse {
                    id: format!("demo-{step}-{i}"),
                    name: name.to_string(),
                    input: input.clone(),
                });
            }
        } else if ctx.has("finish") {
            content.push(ContentBlock::text("Done."));
            content.push(ContentBlock::ToolUse {
                id: format!("demo-{step}-finish"),
                name: "finish".into(),
                input: json!({"summary": summary, "open_items": ["Replace demo numbers with a real run (connect a data source and a model)."]}),
            });
        } else {
            content.push(ContentBlock::text(summary));
        }
        let input_chars = req.system.len()
            + serde_json::to_string(&req.messages)
                .map(|s| s.len())
                .unwrap_or(0);
        let stop_reason = if content
            .iter()
            .any(|b| matches!(b, ContentBlock::ToolUse { .. }))
        {
            StopReason::ToolUse
        } else {
            StopReason::EndTurn
        };
        Ok(LlmResponse {
            content,
            stop_reason,
            usage: Usage {
                llm_calls: 1,
                input_tokens: (input_chars / 4) as u64,
                output_tokens: 180,
                ..Default::default()
            },
            model: if req.model.is_empty() {
                "demo".into()
            } else {
                req.model
            },
            raw: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_roles() {
        let mut req = LlmRequest {
            model: "demo".into(),
            system: "x".into(),
            messages: vec![],
            tools: vec![],
            max_tokens: 100,
            effort: None,
            agent_id: "data-analyst-1".into(),
        };
        assert_eq!(detect_role(&req), "data_analyst");
        req.agent_id = "custom".into();
        req.system = "... Your role: **judge**.".into();
        assert_eq!(detect_role(&req), "judge");
    }
}
