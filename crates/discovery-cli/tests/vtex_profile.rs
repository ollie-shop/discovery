//! The open `vtex` profile works on VTEX-shaped data and checkouts (#24): its primary funnel
//! counts hash-step page views, its flow rules and dimensions run on `session_features`, and its
//! forbidden labels reach the transaction guard.

use discovery_browser::{BrowserConfig, TransactionGuard};
use discovery_core::model::Taxonomy;
use discovery_data::{DataWorkspace, FeatureSpec, run_funnel};
use discovery_profile::{Profile, ProfileSearch};
use serde_json::{Value, json};

fn vtex() -> Profile {
    Profile::load("vtex", &ProfileSearch::builtin_only()).unwrap()
}

/// Sessions walking the VTEX checkout, with page views whose path keeps the `#/` fragment the
/// way a mapping from GA4 `page_location` or PostHog `$current_url` leaves it.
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
        // s1: the whole journey, with a trailing slash, a query string and a repeated step
        pv("s1", "/checkout/#/cart", 1),
        pv("s1", "/checkout/?utm_source=x#/email", 2),
        pv("s1", "/checkout/#/profile", 3),
        pv("s1", "/checkout#/shipping", 4),
        pv("s1", "/checkout/#/shipping", 5),
        pv("s1", "/checkout/#/payment", 6),
        // s2: stops at shipping
        pv("s2", "/checkout/#/cart", 1),
        pv("s2", "/checkout/#/email", 2),
        pv("s2", "/checkout/#/profile", 3),
        pv("s2", "/checkout/#/shipping", 4),
        // s3: stops at email
        pv("s3", "/checkout/#/cart", 1),
        pv("s3", "/checkout/#/email", 2),
        // s4: a fragment-less path (the source dropped it): never matches
        pv("s4", "/checkout/", 1),
        // s5: the order-placed page and a product page are not steps
        pv("s5", "/checkout/orderPlaced/", 1),
        pv("s5", "/product/p", 2),
    ];
    ws.ingest_rows("events", &events, "fx").unwrap();
    ws.ingest_rows(
        "conversions",
        &[
            json!({"conversion_id": "og1", "session_id": "s1", "ts": "2026-10-01 10:07:00",
                 "value": 300, "status": "paid", "payment_method": "Pix"}),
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
    assert_eq!(count(&rule("split_order")), 1);
    assert_eq!(count(&rule("non_storefront")), 1);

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
