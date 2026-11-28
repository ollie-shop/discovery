//! Deterministic synthetic commerce dataset with planted issues (the demo-shop oracle).
//!
//! Funnel: `cart → identification → shipping → payment → confirmation`, ~65% mobile.
//! Planted issues (see `examples/datasets/demo-shop/README.md`):
//!
//! 1. **Login wall** — returning visitors on mobile get a login modal covering the email
//!    field at identification → identification pass rate ≈ 0.42 vs ≈ 0.88 on desktop.
//! 2. **Hidden pickup** — shipping defaults to delivery; "Pick up in store" sits behind a
//!    collapsed "Other options" link. Pickup-intent sessions rarely expand it
//!    (`shipping_options_expanded`), and those that do (`pickup_selected`) still drop more
//!    at shipping than delivery sessions; those that never find it are invisible losses.
//! 3. **Coupon** — the coupon field hides behind "Have a coupon?"; an invalid coupon
//!    (`coupon_error`) clears the payment form → coupon users drop at payment.
//! 4. **Safari bug** — `errors.kind='js'`, `code='TypeError_continue_btn'` on Safari breaks
//!    "Continue to payment" at shipping for ~60% of Safari sessions reaching shipping.
//! 5. **High-ticket antifraud copy** — carts > 1500 see an antifraud verification message
//!    (`antifraud_verification_shown`) with poor copy at payment → drop at payment.

use std::path::{Path, PathBuf};

use anyhow::Context;
use chrono::{Duration, NaiveDate, NaiveDateTime};
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha8Rng;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SynthSpec {
    pub sessions: usize,
    pub days: u32,
    pub seed: u64,
    pub start_date: NaiveDate,
}

impl Default for SynthSpec {
    fn default() -> Self {
        SynthSpec {
            sessions: 20_000,
            days: 30,
            seed: 42,
            start_date: NaiveDate::from_ymd_opt(2026, 10, 1).unwrap_or_default(),
        }
    }
}

/// Counts written plus planted-issue exposure counters.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SynthSummary {
    pub sessions: usize,
    pub events: usize,
    pub conversions: usize,
    pub conversion_items: usize,
    pub errors: usize,
    pub login_wall_sessions: usize,
    pub pickup_intent_sessions: usize,
    pub coupon_error_sessions: usize,
    pub safari_bug_sessions: usize,
    pub high_ticket_sessions: usize,
    pub files: Vec<PathBuf>,
}

const CURRENCY: &str = "USD";

/// (sku, name, category, brand, price, weight)
const PRODUCTS: &[(&str, &str, &str, &str, f64, f64)] = &[
    ("AP-001", "Basic Tee", "apparel", "Lumen", 19.0, 10.0),
    ("AP-002", "Hoodie", "apparel", "Lumen", 59.0, 7.0),
    ("AP-003", "Denim Jacket", "apparel", "Nordal", 89.0, 5.0),
    ("AP-004", "Linen Shirt", "apparel", "Nordal", 45.0, 6.0),
    ("AP-005", "Chino Pants", "apparel", "Lumen", 55.0, 6.0),
    ("AP-006", "Wool Coat", "apparel", "Nordal", 189.0, 3.0),
    ("FW-001", "Running Shoes", "footwear", "Vexa", 120.0, 5.0),
    ("FW-002", "Leather Boots", "footwear", "Vexa", 179.0, 3.0),
    ("FW-003", "Sneakers", "footwear", "Orbit", 85.0, 6.0),
    ("FW-004", "Sandals", "footwear", "Orbit", 39.0, 5.0),
    ("BT-001", "Face Serum", "beauty", "Kiro", 34.0, 7.0),
    ("BT-002", "Lipstick", "beauty", "Kiro", 18.0, 7.0),
    ("BT-003", "Perfume", "beauty", "Kiro", 79.0, 4.0),
    ("BT-004", "Shampoo", "beauty", "Kiro", 12.0, 8.0),
    ("HM-001", "Ceramic Mug", "home", "Acme", 14.0, 8.0),
    ("HM-002", "Throw Blanket", "home", "Acme", 49.0, 5.0),
    ("HM-003", "Desk Lamp", "home", "Acme", 69.0, 4.0),
    ("HM-004", "Coffee Maker", "home", "Acme", 129.0, 3.0),
    ("HM-005", "Air Purifier", "home", "Acme", 249.0, 2.0),
    ("HM-006", "Espresso Machine", "home", "Acme", 649.0, 1.2),
    ("AC-001", "Backpack", "accessories", "Orbit", 75.0, 4.0),
    ("AC-002", "Sunglasses", "accessories", "Vexa", 129.0, 3.0),
    ("AC-003", "Watch", "accessories", "Vexa", 299.0, 1.5),
    ("AC-004", "Wallet", "accessories", "Orbit", 49.0, 4.0),
    (
        "EL-001",
        "Wireless Earbuds",
        "electronics",
        "Orbit",
        149.0,
        3.0,
    ),
    ("EL-002", "Smart Speaker", "electronics", "Orbit", 99.0, 3.0),
    ("EL-003", "Tablet", "electronics", "Orbit", 499.0, 1.2),
    ("EL-004", "Smartwatch", "electronics", "Orbit", 349.0, 1.2),
    ("EL-005", "Laptop", "electronics", "Orbit", 1599.0, 1.4),
    ("EL-006", "Smartphone", "electronics", "Orbit", 1199.0, 1.4),
    ("EL-007", "4K TV", "electronics", "Orbit", 1899.0, 1.0),
    ("EL-008", "Camera", "electronics", "Orbit", 2199.0, 0.6),
    (
        "EL-009",
        "Gaming Console",
        "electronics",
        "Orbit",
        549.0,
        1.2,
    ),
];

fn pick<'a, T>(rng: &mut ChaCha8Rng, items: &'a [(T, f64)]) -> &'a T {
    let total: f64 = items.iter().map(|(_, w)| w).sum();
    let mut x = rng.random::<f64>() * total;
    for (v, w) in items {
        x -= w;
        if x <= 0.0 {
            return v;
        }
    }
    &items[items.len() - 1].0
}

fn chance(rng: &mut ChaCha8Rng, p: f64) -> bool {
    rng.random::<f64>() < p.clamp(0.0, 1.0)
}

fn ts(t: NaiveDateTime) -> String {
    t.format("%Y-%m-%d %H:%M:%S").to_string()
}

fn money(x: f64) -> String {
    format!("{:.2}", (x * 100.0).round() / 100.0)
}

struct Writers {
    sessions: csv::Writer<std::fs::File>,
    events: csv::Writer<std::fs::File>,
    conversions: csv::Writer<std::fs::File>,
    items: csv::Writer<std::fs::File>,
    errors: csv::Writer<std::fs::File>,
}

struct EventSink<'a> {
    w: &'a mut csv::Writer<std::fs::File>,
    counter: &'a mut usize,
    session_id: String,
    n_session: usize,
    pageviews: usize,
}

impl EventSink<'_> {
    #[allow(clippy::too_many_arguments)]
    fn emit(
        &mut self,
        t: NaiveDateTime,
        name: &str,
        category: &str,
        step: &str,
        path: &str,
        value: Option<f64>,
        props: &str,
    ) -> anyhow::Result<()> {
        *self.counter += 1;
        self.n_session += 1;
        if category == "pageview" {
            self.pageviews += 1;
        }
        // compact: event_id / visitor_id are omitted (the session carries the visitor) and
        // `path` is only set on arrival (pageview) events
        self.w.write_record([
            self.session_id.as_str(),
            &ts(t),
            name,
            category,
            step,
            if category == "pageview" { path } else { "" },
            &value.map(money).unwrap_or_default(),
            props,
        ])?;
        Ok(())
    }
}

/// Generate CSVs (`sessions`, `events`, `conversions`, `conversion_items`, `errors`) into
/// `out_dir`. Deterministic for a given spec.
pub fn generate(spec: SynthSpec, out_dir: &Path) -> anyhow::Result<SynthSummary> {
    std::fs::create_dir_all(out_dir).with_context(|| format!("creating {}", out_dir.display()))?;
    let open = |name: &str| -> anyhow::Result<csv::Writer<std::fs::File>> {
        let p = out_dir.join(format!("{name}.csv"));
        csv::Writer::from_path(&p).with_context(|| format!("creating {}", p.display()))
    };
    let mut w = Writers {
        sessions: open("sessions")?,
        events: open("events")?,
        conversions: open("conversions")?,
        items: open("conversion_items")?,
        errors: open("errors")?,
    };
    w.sessions.write_record([
        "session_id",
        "visitor_id",
        "started_at",
        "ended_at",
        "device",
        "os",
        "browser",
        "country",
        "referrer",
        "utm_source",
        "utm_medium",
        "utm_campaign",
        "channel",
        "landing_path",
        "exit_path",
        "visitor_type",
        "user_type",
        "pageviews",
        "events",
        "converted",
        "revenue",
    ])?;
    w.events.write_record([
        "session_id",
        "ts",
        "name",
        "category",
        "step",
        "path",
        "value",
        "props",
    ])?;
    w.conversions.write_record([
        "conversion_id",
        "session_id",
        "visitor_id",
        "ts",
        "type",
        "status",
        "value",
        "currency",
        "items",
        "discount",
        "coupon",
        "shipping_type",
        "shipping_value",
        "payment_method",
    ])?;
    w.items.write_record([
        "conversion_id",
        "sku",
        "product_id",
        "name",
        "category",
        "brand",
        "unit_price",
        "quantity",
        "discount",
    ])?;
    w.errors.write_record([
        "error_id",
        "session_id",
        "ts",
        "kind",
        "code",
        "message",
        "step",
        "path",
    ])?;

    let mut rng = ChaCha8Rng::seed_from_u64(spec.seed);
    let mut summary = SynthSummary::default();
    let mut event_counter = 0usize;
    let mut visitors = 0usize;
    let days = spec.days.max(1);
    let hour_w: Vec<(u32, f64)> = (0..24)
        .map(|h| {
            let w = match h {
                0..=6 => 0.3,
                7..=10 => 0.9,
                11..=14 => 1.4,
                15..=18 => 1.1,
                19..=22 => 1.6,
                _ => 0.7,
            };
            (h, w)
        })
        .collect();
    let day_w: Vec<(u32, f64)> = (0..days)
        .map(|d| {
            let date = spec.start_date + Duration::days(d as i64);
            let wd = chrono::Datelike::weekday(&date).num_days_from_monday();
            (d, if wd >= 5 { 0.85 } else { 1.0 })
        })
        .collect();
    let product_w: Vec<(usize, f64)> = PRODUCTS.iter().enumerate().map(|(i, p)| (i, p.5)).collect();

    for s in 0..spec.sessions {
        let session_id = format!("s{:06}", s + 1);
        // ---------------------------------------------------------------- who
        let device = *pick(
            &mut rng,
            &[("mobile", 0.65), ("desktop", 0.30), ("tablet", 0.05)],
        );
        let os = match device {
            "mobile" => *pick(&mut rng, &[("iOS", 0.45), ("Android", 0.55)]),
            "desktop" => *pick(
                &mut rng,
                &[("Windows", 0.68), ("macOS", 0.30), ("Linux", 0.02)],
            ),
            _ => *pick(&mut rng, &[("iPadOS", 0.7), ("Android", 0.3)]),
        };
        let browser = match os {
            "iOS" => *pick(&mut rng, &[("Safari", 0.85), ("Chrome", 0.15)]),
            "iPadOS" => *pick(&mut rng, &[("Safari", 0.9), ("Chrome", 0.1)]),
            "Android" => *pick(&mut rng, &[("Chrome", 0.85), ("Samsung Internet", 0.15)]),
            "macOS" => *pick(
                &mut rng,
                &[("Safari", 0.45), ("Chrome", 0.5), ("Firefox", 0.05)],
            ),
            "Windows" => *pick(
                &mut rng,
                &[("Chrome", 0.75), ("Edge", 0.2), ("Firefox", 0.05)],
            ),
            _ => *pick(&mut rng, &[("Firefox", 0.6), ("Chrome", 0.4)]),
        };
        let returning = chance(&mut rng, 0.35);
        let visitor_id = if returning && visitors > 50 && chance(&mut rng, 0.7) {
            format!("v{:06}", rng.random_range(1..=visitors))
        } else {
            visitors += 1;
            format!("v{visitors:06}")
        };
        let user_type = if returning {
            *pick(
                &mut rng,
                &[("logged_in", 0.5), ("identified", 0.4), ("guest", 0.1)],
            )
        } else {
            *pick(&mut rng, &[("guest", 0.7), ("identified", 0.3)])
        };
        let country = *pick(
            &mut rng,
            &[
                ("US", 0.70),
                ("CA", 0.10),
                ("GB", 0.08),
                ("DE", 0.05),
                ("BR", 0.04),
                ("MX", 0.03),
            ],
        );
        let channel = if returning {
            *pick(
                &mut rng,
                &[
                    ("direct", 0.30),
                    ("email", 0.25),
                    ("organic", 0.25),
                    ("paid_search", 0.12),
                    ("social", 0.08),
                ],
            )
        } else {
            *pick(
                &mut rng,
                &[
                    ("organic", 0.35),
                    ("paid_search", 0.28),
                    ("social", 0.20),
                    ("direct", 0.12),
                    ("email", 0.05),
                ],
            )
        };
        let (utm_source, utm_medium, utm_campaign, referrer) = match channel {
            "paid_search" => ("google", "cpc", "brand_search", "google.com"),
            "social" => (
                *pick(&mut rng, &[("instagram", 0.6), ("facebook", 0.4)]),
                "social",
                "fall_sale",
                "instagram.com",
            ),
            "email" => ("newsletter", "email", "weekly_digest", ""),
            "organic" => ("", "", "", "google.com"),
            _ => ("", "", "", ""),
        };
        let referrer = if channel == "social" && utm_source == "facebook" {
            "facebook.com"
        } else {
            referrer
        };
        // ---------------------------------------------------------------- when
        let day = *pick(&mut rng, &day_w);
        let hour = *pick(&mut rng, &hour_w);
        let mut t = (spec.start_date + Duration::days(day as i64))
            .and_hms_opt(hour, 0, 0)
            .unwrap_or_default()
            + Duration::seconds(rng.random_range(0..3600));
        let started = t;
        // ---------------------------------------------------------------- cart
        let n_items = *pick(
            &mut rng,
            &[(1usize, 0.55), (2, 0.25), (3, 0.12), (4, 0.05), (5, 0.03)],
        );
        let mut cart: Vec<(usize, u32)> = Vec::new();
        for _ in 0..n_items {
            let p = *pick(&mut rng, &product_w);
            if let Some(line) = cart.iter_mut().find(|(i, _)| *i == p) {
                line.1 += 1;
            } else {
                cart.push((p, 1));
            }
        }
        let cart_value: f64 = cart.iter().map(|(i, q)| PRODUCTS[*i].4 * *q as f64).sum();
        let items_count: u32 = cart.iter().map(|(_, q)| q).sum();
        let max_price = cart.iter().map(|(i, _)| PRODUCTS[*i].4).fold(0.0, f64::max);
        let high_ticket = cart_value > 1500.0;
        if high_ticket {
            summary.high_ticket_sessions += 1;
        }
        let coupon_intent = chance(
            &mut rng,
            if matches!(channel, "email" | "social") {
                0.32
            } else {
                0.14
            },
        );
        let pickup_intent = chance(&mut rng, 0.12);
        let apple = matches!(os, "iOS" | "iPadOS" | "macOS");
        let payment_method = *pick(
            &mut rng,
            &[
                ("credit_card", 0.52),
                ("paypal", 0.15),
                (
                    if apple { "apple_pay" } else { "google_pay" },
                    if device == "desktop" { 0.05 } else { 0.14 },
                ),
                ("debit_card", 0.10),
                ("bnpl", if high_ticket { 0.25 } else { 0.06 }),
            ],
        );
        let dev_mult = match device {
            "mobile" => 0.96,
            "desktop" => 1.03,
            _ => 1.0,
        };

        let mut sink = EventSink {
            w: &mut w.events,
            counter: &mut event_counter,
            session_id: session_id.clone(),
            n_session: 0,
            pageviews: 0,
        };
        let mut exit_path = "/cart";
        let mut converted = false;
        let mut revenue = 0.0;
        let mut error_rows: Vec<[String; 7]> = Vec::new();
        let mut err =
            |t: NaiveDateTime, kind: &str, code: &str, msg: &str, step: &str, path: &str| {
                error_rows.push([
                    ts(t),
                    kind.into(),
                    code.into(),
                    msg.into(),
                    step.into(),
                    path.into(),
                    String::new(),
                ]);
            };
        let tick = |t: &mut NaiveDateTime, rng: &mut ChaCha8Rng, lo: i64, hi: i64| {
            *t += Duration::seconds(rng.random_range(lo..hi));
        };

        // cart
        sink.emit(
            t,
            "checkout_step_viewed",
            "pageview",
            "cart",
            "/cart",
            None,
            // cart value travels on `view_cart.value` (commerce) right after
            &format!(
                r#"{{"items_count":{items_count},"max_item_price":{}}}"#,
                money(max_price)
            ),
        )?;
        sink.emit(
            t,
            "view_cart",
            "commerce",
            "cart",
            "/cart",
            Some(cart_value),
            "",
        )?;
        let mut shipping_type = "delivery";
        let mut coupon_code = String::new();
        let mut discount = 0.0;
        'funnel: {
            if !chance(
                &mut rng,
                0.68 * dev_mult * if high_ticket { 0.95 } else { 1.0 },
            ) {
                break 'funnel;
            }
            tick(&mut t, &mut rng, 15, 120);
            sink.emit(
                t,
                "begin_checkout",
                "commerce",
                "cart",
                "/cart",
                Some(cart_value),
                "",
            )?;
            // ------------------------------------------------------------ identification
            tick(&mut t, &mut rng, 2, 10);
            exit_path = "/checkout/identification";
            sink.emit(
                t,
                "checkout_step_viewed",
                "pageview",
                "identification",
                exit_path,
                None,
                "",
            )?;
            let pass_id = if returning {
                tick(&mut t, &mut rng, 1, 5);
                sink.emit(
                    t,
                    "login_prompt_shown",
                    "interaction",
                    "identification",
                    exit_path,
                    None,
                    "",
                )?;
                if device == "mobile" {
                    // planted #1: modal covers the email field on small screens
                    summary.login_wall_sessions += 1;
                    0.42
                } else {
                    0.88
                }
            } else {
                0.85 * dev_mult
            };
            if !chance(&mut rng, pass_id) {
                if returning && device == "mobile" && chance(&mut rng, 0.5) {
                    tick(&mut t, &mut rng, 5, 40);
                    sink.emit(
                        t,
                        "login_modal_dismissed",
                        "interaction",
                        "identification",
                        exit_path,
                        None,
                        "",
                    )?;
                }
                break 'funnel;
            }
            tick(&mut t, &mut rng, 10, 90);
            sink.emit(
                t,
                "email_submitted",
                "form",
                "identification",
                exit_path,
                None,
                "",
            )?;
            // ------------------------------------------------------------ shipping
            tick(&mut t, &mut rng, 2, 10);
            exit_path = "/checkout/shipping";
            sink.emit(
                t,
                "checkout_step_viewed",
                "pageview",
                "shipping",
                exit_path,
                None,
                "",
            )?;
            let mut pass_ship = 0.86;
            if pickup_intent {
                // planted #2: pickup hidden behind "Other options"
                summary.pickup_intent_sessions += 1;
                if chance(&mut rng, 0.35) {
                    // found the collapsed link late: some pick a store (with friction),
                    // others give up on the store picker
                    tick(&mut t, &mut rng, 5, 60);
                    sink.emit(
                        t,
                        "shipping_options_expanded",
                        "interaction",
                        "shipping",
                        exit_path,
                        None,
                        "",
                    )?;
                    if chance(&mut rng, 0.6) {
                        tick(&mut t, &mut rng, 2, 20);
                        sink.emit(
                            t,
                            "pickup_selected",
                            "interaction",
                            "shipping",
                            exit_path,
                            None,
                            "",
                        )?;
                        shipping_type = "pickup";
                        pass_ship = 0.62;
                    } else {
                        pass_ship = 0.30;
                    }
                } else {
                    // never saw the pickup option
                    pass_ship = 0.36;
                }
            } else if chance(&mut rng, 0.03) {
                tick(&mut t, &mut rng, 5, 60);
                sink.emit(
                    t,
                    "shipping_options_expanded",
                    "interaction",
                    "shipping",
                    exit_path,
                    None,
                    "",
                )?;
            }
            if chance(&mut rng, 0.06) {
                tick(&mut t, &mut rng, 5, 40);
                err(
                    t,
                    "validation",
                    "ZIP_INVALID",
                    "Postal code not found",
                    "shipping",
                    exit_path,
                );
                sink.emit(
                    t,
                    "form_error",
                    "error",
                    "shipping",
                    exit_path,
                    None,
                    r#"{"code":"ZIP_INVALID"}"#,
                )?;
                pass_ship *= 0.9;
            }
            if browser == "Safari" && chance(&mut rng, 0.6) {
                // planted #4: Continue to payment broken on Safari
                summary.safari_bug_sessions += 1;
                tick(&mut t, &mut rng, 10, 90);
                sink.emit(
                    t,
                    "continue_to_payment_clicked",
                    "interaction",
                    "shipping",
                    exit_path,
                    None,
                    "",
                )?;
                err(
                    t,
                    "js",
                    "TypeError_continue_btn",
                    "TypeError: undefined is not an object (evaluating 'btn.dataset.next')",
                    "shipping",
                    exit_path,
                );
                sink.emit(
                    t,
                    "js_error",
                    "error",
                    "shipping",
                    exit_path,
                    None,
                    r#"{"code":"TypeError_continue_btn"}"#,
                )?;
                pass_ship *= 0.15;
            }
            if chance(&mut rng, 0.015) {
                err(
                    t,
                    "network",
                    "ERR_TIMEOUT",
                    "Shipping quote request timed out",
                    "shipping",
                    exit_path,
                );
            }
            if !chance(&mut rng, pass_ship) {
                break 'funnel;
            }
            tick(&mut t, &mut rng, 10, 120);
            sink.emit(
                t,
                "add_shipping_info",
                "commerce",
                "shipping",
                exit_path,
                None,
                &format!(r#"{{"shipping_type":"{shipping_type}"}}"#),
            )?;
            // ------------------------------------------------------------ payment
            tick(&mut t, &mut rng, 2, 10);
            exit_path = "/checkout/payment";
            sink.emit(
                t,
                "checkout_step_viewed",
                "pageview",
                "payment",
                exit_path,
                None,
                "",
            )?;
            let mut pass_pay = 0.82 * if device == "mobile" { 0.97 } else { 1.0 };
            if coupon_intent {
                // planted #3: coupon hidden + error clears the payment form
                tick(&mut t, &mut rng, 5, 40);
                sink.emit(
                    t,
                    "coupon_field_opened",
                    "interaction",
                    "payment",
                    exit_path,
                    None,
                    "",
                )?;
                tick(&mut t, &mut rng, 5, 30);
                if chance(&mut rng, 0.55) {
                    coupon_code =
                        (*pick(&mut rng, &[("SAVE10", 0.6), ("WELCOME15", 0.4)])).to_string();
                    let pct = if coupon_code == "SAVE10" { 0.10 } else { 0.15 };
                    discount = (cart_value * pct * 100.0).round() / 100.0;
                    sink.emit(
                        t,
                        "coupon_applied",
                        "interaction",
                        "payment",
                        exit_path,
                        Some(discount),
                        "",
                    )?;
                } else {
                    summary.coupon_error_sessions += 1;
                    err(
                        t,
                        "validation",
                        "COUPON_INVALID",
                        "Coupon code is not valid",
                        "payment",
                        exit_path,
                    );
                    sink.emit(
                        t,
                        "coupon_error",
                        "error",
                        "payment",
                        exit_path,
                        None,
                        r#"{"code":"COUPON_INVALID"}"#,
                    )?;
                    tick(&mut t, &mut rng, 1, 3);
                    sink.emit(
                        t,
                        "payment_form_cleared",
                        "interaction",
                        "payment",
                        exit_path,
                        None,
                        "",
                    )?;
                    pass_pay *= 0.45;
                }
            }
            if high_ticket {
                // planted #5: antifraud verification with poor copy
                tick(&mut t, &mut rng, 5, 30);
                sink.emit(
                    t,
                    "antifraud_verification_shown",
                    "interaction",
                    "payment",
                    exit_path,
                    Some(cart_value),
                    "",
                )?;
                pass_pay *= 0.55;
            }
            tick(&mut t, &mut rng, 20, 150);
            sink.emit(
                t,
                "add_payment_info",
                "commerce",
                "payment",
                exit_path,
                None,
                &format!(r#"{{"payment_method":"{payment_method}"}}"#),
            )?;
            if matches!(payment_method, "credit_card" | "debit_card") && chance(&mut rng, 0.05) {
                tick(&mut t, &mut rng, 3, 15);
                err(
                    t,
                    "payment",
                    "card_declined",
                    "Card declined by issuer",
                    "payment",
                    exit_path,
                );
                pass_pay *= 0.6;
            }
            if !chance(&mut rng, pass_pay) {
                break 'funnel;
            }
            // ------------------------------------------------------------ confirmation
            tick(&mut t, &mut rng, 3, 20);
            exit_path = "/checkout/confirmation";
            let shipping_value = if shipping_type == "pickup" || cart_value >= 99.0 {
                0.0
            } else {
                7.9
            };
            revenue = ((cart_value - discount + shipping_value) * 100.0).round() / 100.0;
            converted = true;
            sink.emit(
                t,
                "checkout_step_viewed",
                "pageview",
                "confirmation",
                exit_path,
                None,
                "",
            )?;
            sink.emit(
                t,
                "purchase",
                "commerce",
                "confirmation",
                exit_path,
                Some(revenue),
                "",
            )?;
            summary.conversions += 1;
            let conversion_id = format!("o{:06}", summary.conversions);
            w.conversions.write_record([
                conversion_id.as_str(),
                &session_id,
                &visitor_id,
                &ts(t),
                "order",
                "paid",
                &money(revenue),
                CURRENCY,
                &items_count.to_string(),
                &money(discount),
                &coupon_code,
                shipping_type,
                &money(shipping_value),
                payment_method,
            ])?;
            for (i, q) in &cart {
                let p = PRODUCTS[*i];
                let line_discount = if cart_value > 0.0 {
                    discount * p.4 * *q as f64 / cart_value
                } else {
                    0.0
                };
                w.items.write_record([
                    conversion_id.as_str(),
                    p.0,
                    &p.0.replace('-', ""),
                    p.1,
                    p.2,
                    p.3,
                    &money(p.4),
                    &q.to_string(),
                    &money(line_discount),
                ])?;
                summary.conversion_items += 1;
            }
        }
        let n_events = sink.n_session;
        let pageviews = sink.pageviews;
        for e in error_rows {
            summary.errors += 1;
            w.errors.write_record([
                format!("x{:06}", summary.errors).as_str(),
                &session_id,
                &e[0],
                &e[1],
                &e[2],
                &e[3],
                &e[4],
                &e[5],
            ])?;
        }
        w.sessions.write_record([
            session_id.as_str(),
            &visitor_id,
            &ts(started),
            &ts(t),
            device,
            os,
            browser,
            country,
            referrer,
            utm_source,
            utm_medium,
            utm_campaign,
            channel,
            "/cart",
            exit_path,
            if returning { "returning" } else { "new" },
            user_type,
            &pageviews.to_string(),
            &n_events.to_string(),
            if converted { "true" } else { "false" },
            &money(revenue),
        ])?;
        summary.sessions += 1;
    }
    summary.events = event_counter;
    for wr in [
        &mut w.sessions,
        &mut w.events,
        &mut w.conversions,
        &mut w.items,
        &mut w.errors,
    ] {
        wr.flush()?;
    }
    summary.files = [
        "sessions",
        "events",
        "conversions",
        "conversion_items",
        "errors",
    ]
    .iter()
    .map(|n| out_dir.join(format!("{n}.csv")))
    .collect();
    Ok(summary)
}
