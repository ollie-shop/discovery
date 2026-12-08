//! Canonical tables. All tables are optional: they are always created (empty) so derived
//! views compile, and coverage reports which ones carry data. Extra source columns land in
//! `props` (JSON). See `docs/data-model.md`.

/// One canonical table.
#[derive(Debug, Clone, Copy)]
pub struct TableDef {
    pub name: &'static str,
    /// `(column, DuckDB type)`.
    pub columns: &'static [(&'static str, &'static str)],
    /// Timestamp column used for coverage time ranges.
    pub ts_column: Option<&'static str>,
    /// JSON column that receives unmapped source columns.
    pub props_column: Option<&'static str>,
    /// Human description (docs / catalog).
    pub description: &'static str,
}

impl TableDef {
    pub fn has_column(&self, c: &str) -> bool {
        self.columns.iter().any(|(n, _)| *n == c)
    }
    pub fn column_type(&self, c: &str) -> Option<&'static str> {
        self.columns.iter().find(|(n, _)| *n == c).map(|(_, t)| *t)
    }
    pub fn ddl(&self) -> String {
        let cols: Vec<String> = self
            .columns
            .iter()
            .map(|(n, t)| format!("\"{n}\" {t}"))
            .collect();
        format!(
            "CREATE TABLE IF NOT EXISTS {} ({})",
            self.name,
            cols.join(", ")
        )
    }
}

pub const SESSIONS: TableDef = TableDef {
    name: "sessions",
    columns: &[
        ("session_id", "VARCHAR"),
        ("visitor_id", "VARCHAR"),
        ("started_at", "TIMESTAMP"),
        ("ended_at", "TIMESTAMP"),
        ("device", "VARCHAR"),
        ("os", "VARCHAR"),
        ("browser", "VARCHAR"),
        ("country", "VARCHAR"),
        ("region", "VARCHAR"),
        ("referrer", "VARCHAR"),
        ("utm_source", "VARCHAR"),
        ("utm_medium", "VARCHAR"),
        ("utm_campaign", "VARCHAR"),
        ("channel", "VARCHAR"),
        ("landing_path", "VARCHAR"),
        ("exit_path", "VARCHAR"),
        ("visitor_type", "VARCHAR"),
        ("user_type", "VARCHAR"),
        ("pageviews", "INTEGER"),
        ("events", "INTEGER"),
        ("converted", "BOOLEAN"),
        ("revenue", "DOUBLE"),
        ("props", "JSON"),
    ],
    ts_column: Some("started_at"),
    props_column: Some("props"),
    description: "One row per browser session (the default counting unit).",
};

pub const EVENTS: TableDef = TableDef {
    name: "events",
    columns: &[
        ("event_id", "VARCHAR"),
        ("session_id", "VARCHAR"),
        ("visitor_id", "VARCHAR"),
        ("ts", "TIMESTAMP"),
        ("name", "VARCHAR"),
        ("category", "VARCHAR"),
        ("step", "VARCHAR"),
        ("path", "VARCHAR"),
        ("url", "VARCHAR"),
        ("element", "VARCHAR"),
        ("value", "DOUBLE"),
        ("props", "JSON"),
    ],
    ts_column: Some("ts"),
    props_column: Some("props"),
    description: "Behavioral events (pageviews, interactions, form, commerce, errors, custom).",
};

pub const CONVERSIONS: TableDef = TableDef {
    name: "conversions",
    columns: &[
        ("conversion_id", "VARCHAR"),
        ("session_id", "VARCHAR"),
        ("visitor_id", "VARCHAR"),
        ("ts", "TIMESTAMP"),
        ("type", "VARCHAR"),
        ("status", "VARCHAR"),
        ("value", "DOUBLE"),
        ("currency", "VARCHAR"),
        ("items", "INTEGER"),
        ("discount", "DOUBLE"),
        ("coupon", "VARCHAR"),
        ("shipping_type", "VARCHAR"),
        ("shipping_value", "DOUBLE"),
        ("payment_method", "VARCHAR"),
        ("props", "JSON"),
    ],
    ts_column: Some("ts"),
    props_column: Some("props"),
    description: "Orders / signups / leads / subscriptions.",
};

pub const CONVERSION_ITEMS: TableDef = TableDef {
    name: "conversion_items",
    columns: &[
        ("conversion_id", "VARCHAR"),
        ("sku", "VARCHAR"),
        ("product_id", "VARCHAR"),
        ("name", "VARCHAR"),
        ("category", "VARCHAR"),
        ("brand", "VARCHAR"),
        ("unit_price", "DOUBLE"),
        ("quantity", "INTEGER"),
        ("discount", "DOUBLE"),
        ("props", "JSON"),
    ],
    ts_column: None,
    props_column: Some("props"),
    description: "Line items of conversions.",
};

pub const ERRORS: TableDef = TableDef {
    name: "errors",
    columns: &[
        ("error_id", "VARCHAR"),
        ("session_id", "VARCHAR"),
        ("ts", "TIMESTAMP"),
        ("kind", "VARCHAR"),
        ("code", "VARCHAR"),
        ("message", "VARCHAR"),
        ("step", "VARCHAR"),
        ("path", "VARCHAR"),
        ("props", "JSON"),
    ],
    ts_column: Some("ts"),
    props_column: Some("props"),
    description: "Client / network / validation / payment / server errors.",
};

pub const METRICS: TableDef = TableDef {
    name: "metrics",
    columns: &[
        ("ts", "TIMESTAMP"),
        ("metric", "VARCHAR"),
        ("value", "DOUBLE"),
        ("granularity", "VARCHAR"),
        ("dims", "JSON"),
        ("source", "VARCHAR"),
    ],
    ts_column: Some("ts"),
    props_column: None,
    description: "Aggregated timeseries (Grafana-like).",
};

pub const BREAKDOWNS: TableDef = TableDef {
    name: "breakdowns",
    columns: &[
        ("period_start", "TIMESTAMP"),
        ("period_end", "TIMESTAMP"),
        ("metric", "VARCHAR"),
        ("dimension", "VARCHAR"),
        ("dimension_value", "VARCHAR"),
        ("value", "DOUBLE"),
        ("source", "VARCHAR"),
    ],
    ts_column: Some("period_start"),
    props_column: None,
    description: "Aggregated metric × dimension breakdowns (Plausible-like).",
};

pub const EXPERIMENTS: TableDef = TableDef {
    name: "experiments",
    columns: &[
        ("experiment_id", "VARCHAR"),
        ("name", "VARCHAR"),
        ("status", "VARCHAR"),
        ("started_at", "TIMESTAMP"),
        ("ended_at", "TIMESTAMP"),
        ("traffic_pct", "DOUBLE"),
        ("variants", "JSON"),
        ("props", "JSON"),
    ],
    ts_column: Some("started_at"),
    props_column: Some("props"),
    description: "A/B tests and feature flags.",
};

pub const EXPOSURES: TableDef = TableDef {
    name: "exposures",
    columns: &[
        ("experiment_id", "VARCHAR"),
        ("variant", "VARCHAR"),
        ("visitor_id", "VARCHAR"),
        ("session_id", "VARCHAR"),
        ("ts", "TIMESTAMP"),
    ],
    ts_column: Some("ts"),
    props_column: None,
    description: "Experiment exposures (unit → variant).",
};

pub const FEEDBACK: TableDef = TableDef {
    name: "feedback",
    columns: &[
        ("feedback_id", "VARCHAR"),
        ("ts", "TIMESTAMP"),
        ("source", "VARCHAR"),
        ("score", "DOUBLE"),
        ("text", "VARCHAR"),
        ("session_id", "VARCHAR"),
        ("visitor_id", "VARCHAR"),
        ("tags", "JSON"),
    ],
    ts_column: Some("ts"),
    props_column: None,
    description: "Surveys, NPS/CSAT, reviews, support verbatims (PII-masked).",
};

pub const SESSION_LABELS: TableDef = TableDef {
    name: "session_labels",
    columns: &[("session_id", "VARCHAR"), ("segment_id", "VARCHAR")],
    ts_column: None,
    props_column: None,
    description: "Derived: segment membership written by taxonomy rules and clusters.",
};

/// Ingestible canonical tables, in documentation order.
pub const TABLES: &[TableDef] = &[
    SESSIONS,
    EVENTS,
    CONVERSIONS,
    CONVERSION_ITEMS,
    ERRORS,
    METRICS,
    BREAKDOWNS,
    EXPERIMENTS,
    EXPOSURES,
    FEEDBACK,
];

pub fn table(name: &str) -> Option<&'static TableDef> {
    TABLES.iter().find(|t| t.name == name)
}

/// Problems with a source's `columns` mapping for `def`. Keys are canonical columns and values
/// are source columns or SQL expressions; a key that isn't a column of the table fails the source.
/// When its value is a column of the table, the mapping was probably written backwards.
pub fn mapping_problems(
    def: &TableDef,
    columns: &std::collections::BTreeMap<String, String>,
) -> Vec<String> {
    columns
        .iter()
        .filter(|(k, _)| !def.has_column(k))
        .map(|(k, v)| {
            let hint = if def.has_column(v.trim()) {
                format!(" Written backwards? Use `{} = \"{k}\"`.", v.trim())
            } else {
                String::new()
            };
            format!(
                "`columns` key `{k}` is not a column of `{}`: keys are canonical columns, values \
                 are source columns or SQL expressions.{hint}",
                def.name
            )
        })
        .collect()
}

/// Internal bookkeeping: which source fed which table.
pub const SOURCES_DDL: &str = "CREATE TABLE IF NOT EXISTS _sources (table_name VARCHAR, source_id VARCHAR, rows BIGINT, ingested_at TIMESTAMP)";

/// Default commerce step order used when nothing is configured and events carry these steps.
pub const DEFAULT_STEP_ORDER: &[&str] = &[
    "cart",
    "identification",
    "shipping",
    "payment",
    "confirmation",
];

/// Free-text columns where emails/phones are masked at ingestion.
pub const FREE_TEXT_COLUMNS: &[&str] = &[
    "message", "text", "props", "dims", "tags", "variants", "url", "element",
];

fn sql_str(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

/// SQL for the `session_features` view.
pub fn session_features_sql(step_order: &[String], ticket_edges: &[f64]) -> String {
    let steps_case = if step_order.is_empty() {
        "NULL::INTEGER".to_string()
    } else {
        let whens: Vec<String> = step_order
            .iter()
            .enumerate()
            .map(|(i, s)| format!("WHEN {} THEN {}", sql_str(s), i + 1))
            .collect();
        format!("CASE e.step {} ELSE NULL END", whens.join(" "))
    };
    let reached_case = if step_order.is_empty() {
        "NULL::VARCHAR".to_string()
    } else {
        let whens: Vec<String> = step_order
            .iter()
            .enumerate()
            .map(|(i, s)| format!("WHEN {} THEN {}", i + 1, sql_str(s)))
            .collect();
        format!(
            "CASE coalesce(ev.max_step_index, 0) {} ELSE NULL END",
            whens.join(" ")
        )
    };
    let band = ticket_band_case("cart_value", ticket_edges);
    format!(
        r#"CREATE OR REPLACE VIEW session_features AS
WITH ev AS (
    SELECT e.session_id,
           max({steps_case}) AS max_step_index,
           max(coalesce(TRY_CAST(json_extract_string(e.props, '$.cart_value') AS DOUBLE),
                        TRY_CAST(json_extract_string(e.props, '$.cart_total') AS DOUBLE),
                        CASE WHEN e.category = 'commerce' THEN e.value END)) AS ev_cart_value,
           max(TRY_CAST(json_extract_string(e.props, '$.items_count') AS INTEGER)) AS ev_items_count,
           arg_max(json_extract_string(e.props, '$.shipping_type'), e.ts) FILTER (WHERE json_extract_string(e.props, '$.shipping_type') IS NOT NULL) AS ev_shipping_type,
           arg_max(json_extract_string(e.props, '$.payment_method'), e.ts) FILTER (WHERE json_extract_string(e.props, '$.payment_method') IS NOT NULL) AS ev_payment_method,
           max(TRY_CAST(json_extract_string(e.props, '$.max_item_price') AS DOUBLE)) AS ev_max_item_price,
           bool_or(lower(e.name) LIKE '%coupon%') AS ev_coupon,
           count(*) FILTER (WHERE e.category = 'error') AS error_events,
           list(DISTINCT e.name ORDER BY e.name) FILTER (WHERE e.name IS NOT NULL) AS event_names,
           count(*) AS n_events
    FROM events e
    WHERE e.session_id IS NOT NULL
    GROUP BY e.session_id
),
cv AS (
    SELECT c.session_id,
           count(*) AS conversions,
           sum(c.value) AS conv_value,
           sum(c.items) AS conv_items,
           bool_or((c.coupon IS NOT NULL AND c.coupon <> '') OR coalesce(c.discount, 0) > 0) AS conv_coupon,
           any_value(c.shipping_type) AS conv_shipping_type,
           any_value(c.payment_method) AS conv_payment_method,
           max(ci.max_price) AS conv_max_item_price
    FROM conversions c
    LEFT JOIN (SELECT conversion_id, max(unit_price) AS max_price FROM conversion_items GROUP BY conversion_id) ci
           ON ci.conversion_id = c.conversion_id
    WHERE c.session_id IS NOT NULL AND (c.status IS NULL OR c.status <> 'cancelled')
    GROUP BY c.session_id
),
-- props of the session's latest conversion, whatever its status (an order source writes the sales
-- channel or installments there, not on sessions)
cp AS (
    SELECT session_id, coalesce(arg_max(props, ts), any_value(props)) AS conv_props
    FROM conversions
    WHERE session_id IS NOT NULL AND props IS NOT NULL
    GROUP BY session_id
),
er AS (
    SELECT session_id, count(*) AS n_errors, string_agg(DISTINCT kind, ',' ORDER BY kind) AS error_kinds,
           list(DISTINCT code ORDER BY code) FILTER (WHERE code IS NOT NULL) AS error_codes
    FROM errors WHERE session_id IS NOT NULL GROUP BY session_id
),
base AS (
    SELECT s.session_id, s.visitor_id, s.started_at, s.ended_at, s.device, s.os, s.browser, s.country,
           s.region, s.referrer, s.utm_source, s.utm_medium, s.utm_campaign, s.channel, s.landing_path,
           s.exit_path, s.visitor_type, s.user_type,
           coalesce(s.pageviews, 0) AS pageviews,
           coalesce(s.events, ev.n_events, 0) AS events,
           CAST(s.started_at AS DATE) AS day,
           hour(s.started_at) AS hour,
           dayofweek(s.started_at) AS dow,
           date_diff('second', s.started_at, s.ended_at) AS duration_s,
           coalesce(cv.conv_value, ev.ev_cart_value) AS cart_value,
           coalesce(cv.conv_items, ev.ev_items_count) AS items_count,
           coalesce(cv.conv_coupon, false) OR coalesce(ev.ev_coupon, false) AS has_coupon,
           coalesce(cv.conv_shipping_type, ev.ev_shipping_type) AS shipping_type,
           coalesce(cv.conv_payment_method, ev.ev_payment_method) AS payment_method,
           coalesce(cv.conv_max_item_price, ev.ev_max_item_price) AS max_item_price,
           coalesce(ev.max_step_index, 0) AS max_step_index,
           {reached_case} AS reached_step,
           greatest(coalesce(er.n_errors, 0), coalesce(ev.error_events, 0)) AS errors_count,
           er.error_kinds,
           coalesce(er.error_codes, []::VARCHAR[]) AS error_codes,
           coalesce(ev.event_names, []::VARCHAR[]) AS event_names,
           coalesce(s.converted, coalesce(cv.conversions, 0) > 0) AS converted,
           coalesce(cv.conversions, CASE WHEN s.converted THEN 1 ELSE 0 END) AS conversions,
           coalesce(s.revenue, cv.conv_value, 0.0) AS revenue,
           -- the session's own keys win over its conversion's; its null keys (ingest writes the
           -- keys other rows have as null) are dropped first, or the patch would delete them.
           -- Entries are copied through a MAP, never as paths, so any key name works.
           CASE WHEN cp.conv_props IS NULL THEN s.props
                WHEN s.props IS NULL OR json_type(s.props) <> 'OBJECT'
                     OR json_type(cp.conv_props) <> 'OBJECT' THEN coalesce(s.props, cp.conv_props)
                ELSE json_merge_patch(cp.conv_props, to_json(map_from_entries(list_filter(
                    map_entries(CAST(s.props AS MAP(VARCHAR, JSON))),
                    lambda e: coalesce(json_type(e.value), 'NULL') <> 'NULL'))))
           END AS props
    FROM sessions s
    LEFT JOIN ev ON ev.session_id = s.session_id
    LEFT JOIN cv ON cv.session_id = s.session_id
    LEFT JOIN cp ON cp.session_id = s.session_id
    LEFT JOIN er ON er.session_id = s.session_id
)
SELECT *, {band} AS ticket_band FROM base"#
    )
}

fn fmt_edge(x: f64) -> String {
    if x.fract() == 0.0 {
        format!("{x:.0}")
    } else {
        format!("{x}")
    }
}

/// `CASE` expression assigning ordered ticket bands (`<100`, `100-300`, …, `>=1500`).
/// Labels are prefixed with an ordinal so they sort (`1:<100`).
pub fn ticket_band_case(col: &str, edges: &[f64]) -> String {
    if edges.is_empty() {
        return "'unknown'".into();
    }
    let mut parts = vec![format!("WHEN {col} IS NULL THEN 'unknown'")];
    let mut prev: Option<f64> = None;
    for (i, e) in edges.iter().enumerate() {
        let label = match prev {
            None => format!("{}:<{}", i + 1, fmt_edge(*e)),
            Some(p) => format!("{}:{}-{}", i + 1, fmt_edge(p), fmt_edge(*e)),
        };
        parts.push(format!("WHEN {col} < {e} THEN {}", sql_str(&label)));
        prev = Some(*e);
    }
    let last = format!(
        "{}:>={}",
        edges.len() + 1,
        fmt_edge(*edges.last().unwrap_or(&0.0))
    );
    format!("CASE {} ELSE {} END", parts.join(" "), sql_str(&last))
}

/// Round to 2 significant digits ("nice" band edges from quantiles).
pub fn nice_round(x: f64) -> f64 {
    if x <= 0.0 || !x.is_finite() {
        return 0.0;
    }
    let mag = 10f64.powf(x.log10().floor() - 1.0);
    (x / mag).round() * mag
}
