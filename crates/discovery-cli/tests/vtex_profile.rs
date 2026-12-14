//! The open `vtex` profile works on VTEX-shaped data and checkouts (#24): its primary funnel
//! counts hash-step page views, its flow rules and dimensions run on `session_features`, its
//! forbidden labels reach the transaction guard, and the `examples/profiles/vtex-orders` recipe
//! loads an All Orders export as one paid/pending/cancelled conversion per order group.

use std::path::Path;

use chrono::NaiveDate;
use discovery_browser::{BrowserConfig, TransactionGuard};
use discovery_core::TargetContext;
use discovery_core::model::Taxonomy;
use discovery_data::{DataWorkspace, DateRange, FeatureSpec, SourceContext, run_funnel};
use discovery_profile::{Profile, ProfileSearch};
use serde_json::{Value, json};

fn vtex() -> Profile {
    Profile::load("vtex", &ProfileSearch::builtin_only()).unwrap()
}

/// Sessions walking the VTEX checkout, with page views whose path keeps the `#/` fragment the
/// way a mapping from GA4 `page_location` or an exported PostHog `$current_url` leaves it: full
/// URLs or bare paths.
fn checkout_ws(p: &Profile) -> DataWorkspace {
    let ws = DataWorkspace::in_memory().unwrap();
    let sessions: Vec<Value> = [
        (
            "s1",
            json!({"sc": "1", "installments": "6", "packages_count": "2"}),
        ),
        ("s2", json!({"sc": "1"})),
        ("s3", json!({"sales_channel": "2"})),
        ("s4", json!({})),
        ("s5", json!({})),
        // s6: no keys of its own; its order carries them, as the vtex-orders recipe writes them
        ("s6", json!({})),
    ]
    .into_iter()
    .map(|(s, props)| {
        json!({"session_id": s, "visitor_id": format!("v-{s}"), "started_at": "2026-10-01 10:00:00",
               "device": "mobile", "props": props})
    })
    .collect();
    ws.ingest_rows("sessions", &sessions, "fx").unwrap();
    let pv = |s: &str, path: &str, min: u32| {
        json!({"event_id": format!("{s}-{min}"), "session_id": s, "ts": format!("2026-10-01 10:{min:02}:00"),
               "name": "page_view", "path": path})
    };
    let events = vec![
        // s1: the whole journey as bare paths, with a query string, a repeated step and one step
        // without the slash before the fragment (its only shipping view, so it must match)
        pv("s1", "/checkout/#/cart", 1),
        pv("s1", "/checkout/?utm_source=x#/email", 2),
        pv("s1", "/checkout/#/profile", 3),
        pv("s1", "/checkout/#/profile", 4),
        pv("s1", "/checkout#/shipping", 5),
        pv("s1", "/checkout/#/payment", 6),
        // s2: full URLs, as GA4 `page_location` gives them; stops at shipping
        pv("s2", "https://www.mystore.example/checkout/#/cart", 1),
        pv("s2", "https://www.mystore.example/checkout/#/email", 2),
        pv(
            "s2",
            "https://secure.mystore.example/checkout/?sc=1#/profile",
            3,
        ),
        pv(
            "s2",
            "https://secure.mystore.example/checkout/#/shipping",
            4,
        ),
        // s3: stops at email
        pv("s3", "/checkout/#/cart", 1),
        pv("s3", "/checkout/#/email", 2),
        // s4: a fragment-less path (the source dropped it): never matches
        pv("s4", "/checkout/", 1),
        // s5: the order-placed page, a product page and a `#/cart` outside the checkout are not steps
        pv("s5", "/checkout/orderPlaced/", 1),
        pv("s5", "/product/p", 2),
        pv("s5", "https://www.mystore.example/blog/#/cart", 3),
    ];
    ws.ingest_rows("events", &events, "fx").unwrap();
    ws.ingest_rows(
        "conversions",
        &[
            // the session's own installments win over the order's
            json!({"conversion_id": "og1", "session_id": "s1", "ts": "2026-10-01 10:07:00",
                 "value": 300, "status": "paid", "payment_method": "Pix",
                 "props": {"installments": "1"}}),
            json!({"conversion_id": "og6", "session_id": "s6", "ts": "2026-10-01 10:07:00",
                 "value": 90, "status": "cancelled",
                 "props": {"sales_channel": "2", "installments": "10", "packages_count": 2}}),
        ],
        "fx",
    )
    .unwrap();
    ws.finalize(&FeatureSpec {
        step_order: p.methodology.journey_steps.clone(),
        ..Default::default()
    })
    .unwrap();
    ws
}

#[test]
fn primary_funnel_counts_hash_step_page_views() {
    let p = vtex();
    let def = &p.funnels[0];
    assert_eq!(def.id, "vtex_checkout_pageviews");
    let ws = checkout_ws(&p);
    let r = run_funnel(&ws, def, None).unwrap();
    let counts: Vec<(&str, u64)> = r.steps.iter().map(|s| (s.key.as_str(), s.count)).collect();
    assert_eq!(
        counts,
        [
            ("cart", 3),
            ("email", 3),
            ("profile", 2),
            ("shipping", 2),
            ("payment", 1),
            ("orderPlaced", 1),
        ]
    );
}

#[test]
fn flow_rules_and_dimensions_run_on_session_features() {
    let p = vtex();
    let ws = checkout_ws(&p);
    let count = |pred: &str| -> i64 {
        ws.query(
            &format!("SELECT count(*) FROM session_features WHERE {pred}"),
            1,
        )
        .unwrap_or_else(|e| panic!("{pred}: {e}"))
        .rows[0][0]
            .as_i64()
            .unwrap()
    };
    let flows: Vec<_> = p
        .taxonomies
        .iter()
        .filter(|t| t.taxonomy == Taxonomy::Flow)
        .collect();
    for id in ["pix", "boleto", "split_order", "non_storefront"] {
        assert!(flows.iter().any(|f| f.id == id), "missing flow {id}");
    }
    for f in &flows {
        if let Some(rule) = &f.rule {
            count(rule);
        }
    }
    let rule = |id: &str| {
        flows
            .iter()
            .find(|f| f.id == id)
            .and_then(|f| f.rule.clone())
            .unwrap()
    };
    assert_eq!(count(&rule("pix")), 1);
    assert_eq!(count(&rule("boleto")), 0);
    // s1 and s3 from their session props, s6 from its order's
    assert_eq!(count(&rule("split_order")), 2);
    assert_eq!(count(&rule("non_storefront")), 2);

    let value = |key: &str, sid: &str| -> String {
        let d = p.dimensions.iter().find(|d| d.key == key).unwrap();
        ws.query(
            &format!(
                "SELECT {} FROM session_features WHERE session_id = '{sid}'",
                d.expr
            ),
            1,
        )
        .unwrap()
        .rows[0][0]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(value("sales_channel", "s1"), "1");
    assert_eq!(value("sales_channel", "s3"), "2");
    assert_eq!(value("sales_channel", "s4"), "unknown");
    assert_eq!(value("installments", "s1"), "4-6x");
    assert_eq!(value("installments", "s2"), "unknown");
    assert_eq!(value("split_order", "s1"), "split");
    assert_eq!(value("sales_channel", "s6"), "2");
    assert_eq!(value("installments", "s6"), "7x+");
    assert_eq!(value("split_order", "s6"), "split");
}

/// `journey_steps` is also the step order of `events.step`: data mapped to the commerce stage
/// names keeps every step under the vtex profile.
#[test]
fn journey_steps_order_commerce_stage_names() {
    let p = vtex();
    let ws = DataWorkspace::in_memory().unwrap();
    let ev = |s: &str, step: &str, min: u32| {
        json!({"event_id": format!("{s}-{min}"), "session_id": s, "ts": format!("2026-10-01 10:{min:02}:00"),
               "name": "checkout_step", "step": step})
    };
    let mut events = Vec::new();
    for (s, steps) in [
        (
            "a",
            &[
                "cart",
                "identification",
                "shipping",
                "payment",
                "confirmation",
            ][..],
        ),
        ("b", &["cart", "identification"][..]),
        ("c", &["cart", "identification", "shipping"][..]),
    ] {
        for (i, step) in steps.iter().enumerate() {
            events.push(ev(s, step, i as u32 + 1));
        }
    }
    ws.ingest_rows("events", &events, "fx").unwrap();
    ws.finalize(&FeatureSpec {
        step_order: p.methodology.journey_steps.clone(),
        ..Default::default()
    })
    .unwrap();
    let r = ws
        .query(
            "SELECT string_agg(session_id || '=' || reached_step, ',' ORDER BY session_id) FROM session_features",
            1,
        )
        .unwrap();
    assert_eq!(
        r.rows[0][0],
        json!("a=confirmation,b=identification,c=shipping")
    );
}

/// The export layout of the VTEX All Orders admin (one line per SKU, `;`-separated, a quoted
/// multi-line field), with fictional rows.
#[tokio::test]
async fn orders_export_recipe_loads_one_conversion_per_order_group() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let recipe = root.join("examples/profiles/vtex-orders");
    let p = Profile::load(recipe.to_str().unwrap(), &ProfileSearch::builtin_only()).unwrap();
    assert_eq!(p.chain, vec!["generic", "commerce", "vtex", "vtex-orders"]);
    // the recipe reads ${VTEX_ORDERS_EXPORT}; point the same source at the fixture
    let mut source = p.data_sources[0].clone();
    source["path"] = json!(
        root.join("crates/discovery-cli/tests/fixtures/vtex-orders-export.csv")
            .display()
            .to_string()
    );

    let ws = DataWorkspace::in_memory().unwrap();
    let target = TargetContext::from_input("www.store-a.example");
    let day = |d| NaiveDate::from_ymd_opt(2026, 11, d).unwrap();
    let ctx = SourceContext {
        target: &target,
        range: DateRange::new(day(1), day(30)),
        mcp: None,
        cache_dir: std::env::temp_dir().join("discovery-vtex-orders-test"),
        settings: json!({ "base_dir": recipe }),
    };
    let outcomes = discovery_data::ingest_all(&[source], &ctx, &ws).await;
    assert!(outcomes[0].error.is_none(), "{:?}", outcomes[0]);
    let warnings = outcomes[0].warnings.join("\n");
    assert!(
        // 8 lines: a second SKU of one order and the -02 of a split group fold into their group
        warnings.contains("2 row(s) with a repeated `conversion_id` collapsed"),
        "{warnings}"
    );
    ws.finalize(&FeatureSpec::default()).unwrap();

    let rows = ws
        .query(
            "SELECT conversion_id, CAST(ts AS VARCHAR), status, value, payment_method, shipping_type, \
             json_extract_string(props, '$.sales_channel') \
             FROM conversions ORDER BY conversion_id",
            20,
        )
        .unwrap()
        .rows;
    let got: Vec<String> = rows
        .iter()
        .map(|r| {
            r.iter()
                .map(|v| match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect();
    assert_eq!(
        got,
        [
            "1000000000001 | 2026-11-02 10:00:00 | paid | 182.0 | Mastercard | delivery | 1",
            "1000000000002 | 2026-11-03 12:00:00 | paid | 242.3 | Visa | delivery | 1",
            "1000000000003 | 2026-11-05 16:39:58 | pending | 32.0 | Pix | delivery | 1",
            "1000000000006 | 2026-11-06 11:08:03 | cancelled | 73.79 | Boleto Bancário | delivery | 1",
            "1000000000007 | 2026-11-07 15:17:08 | paid | 16.0 | Pix | pickup | 1",
            "TLP-1000000000008 | 2026-11-08 01:03:15 | cancelled | 202.0 | Assumed value by affiliate Marketplace B(TLP) | delivery | 2",
        ],
        "{got:#?}"
    );
    // nothing but the mapped keys reaches props: no card digits, TID, NSU or address parts
    let keys = ws
        .query(
            "SELECT string_agg(DISTINCT k, ',' ORDER BY k) FROM (SELECT unnest(json_keys(props)) AS k FROM conversions)",
            1,
        )
        .unwrap()
        .rows[0][0]
        .clone();
    assert_eq!(
        keys,
        json!("installments,origin,packages_count,sales_channel,sla_type")
    );
    // 1000000000003 split into -01 and -02; 1000000000002 has two SKUs in one order
    let packages = ws
        .query(
            "SELECT string_agg(conversion_id || '=' || json_extract_string(props, '$.packages_count'), ',' ORDER BY conversion_id) \
             FROM conversions WHERE conversion_id IN ('1000000000002', '1000000000003')",
            1,
        )
        .unwrap()
        .rows[0][0]
        .clone();
    assert_eq!(packages, json!("1000000000002=1,1000000000003=2"));
}

#[test]
fn forbidden_labels_block_vtex_final_actions() {
    let mut cfg = BrowserConfig::default();
    cfg.add_profile_forbidden(&vtex().browser.forbidden);
    let g = TransactionGuard::new(&cfg);
    for label in [
        "Finalizar compra",
        "Concluir compra",
        "Fechar pedido",
        "Pagar com Pix",
        "Gerar boleto",
        "Gerar QR Code do Pix",
        "Gerar código Pix",
    ] {
        assert!(g.check_click(&[label]).is_err(), "allowed {label:?}");
    }
    // choosing a payment option or moving between steps stays allowed
    for label in [
        "Pix",
        "Boleto Bancário",
        "Ir para o pagamento",
        "Ir para o carrinho",
        "Calcular",
        "Continuar",
    ] {
        assert!(g.check_click(&[label]).is_ok(), "blocked {label:?}");
    }
}
