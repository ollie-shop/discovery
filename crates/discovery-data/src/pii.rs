//! Ingestion-time PII scrubber.
//!
//! * Columns (and JSON keys) whose name looks like PII are **dropped**: email, cpf, cnpj,
//!   document, phone/telefone, first/last/full name, address, street, zip/postal/cep, ip…
//!   The bare `name` rule only applies to `sessions`, `events` and `conversions` (a person's
//!   name there), never to the canonical `events.name` (event name) or
//!   `conversion_items.name` (product name).
//! * Emails, phone numbers and CPF/CNPJ patterns are **masked** in free text
//!   (`message`, `text`, `props`…) and emails in every text column.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

pub const EMAIL_RE: &str = r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}";
pub const PHONE_RES: &[&str] = &[
    r"\+\d{1,3}[\s.\-]?\(?\d{1,4}\)?[\s.\-]?\d{3,5}[\s.\-]?\d{3,5}",
    r"\(\d{2,3}\)\s?\d{4,5}[\-\s]?\d{4}",
    r"\b\d{3}[\-.\s]\d{3}[\-.\s]\d{4}\b",
];
pub const DOC_RES: &[&str] = &[
    r"\b\d{3}\.\d{3}\.\d{3}-\d{2}\b",
    r"\b\d{2}\.\d{3}\.\d{3}/\d{4}-\d{2}\b",
];

static EMAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(EMAIL_RE).expect("email regex"));
static OTHERS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    PHONE_RES
        .iter()
        .chain(DOC_RES.iter())
        .map(|r| Regex::new(r).expect("pii regex"))
        .collect()
});

/// Substrings (on the lowercase alphanumeric-only name) that mark a PII column.
const PII_SUBSTRINGS: &[&str] = &[
    "email",
    "cpf",
    "cnpj",
    "phone",
    "telefone",
    "firstname",
    "lastname",
    "fullname",
    "address",
    "street",
    "postal",
    "postcode",
    "zipcode",
    "passport",
    "birthdate",
    "dateofbirth",
    "creditcard",
    "cardnumber",
];
/// Whole tokens that mark a PII column.
const PII_TOKENS: &[&str] = &[
    "document",
    "documents",
    "zip",
    "cep",
    "ip",
    "ssn",
    "celular",
    "tel",
    "dob",
    "cvv",
];
/// `*name*` columns that are not a person's name.
const SAFE_NAMES: &[&str] = &[
    "eventname",
    "productname",
    "pagename",
    "stepname",
    "browsername",
    "osname",
    "devicename",
    "campaignname",
    "categoryname",
    "brandname",
    "experimentname",
    "variantname",
    "metricname",
    "hostname",
    "pathname",
    "filename",
    "storename",
    "sitename",
    "goalname",
    "flagname",
    "featurename",
    "itemname",
    "skuname",
    "planname",
    "shippingmethodname",
    "paymentmethodname",
    "carriername",
    "sellername",
    "screenname_",
];

/// Tables where the bare `name`-like rule applies.
const NAME_RULE_TABLES: &[&str] = &["sessions", "events", "conversions"];

fn tokens(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            if c.is_ascii_uppercase() && prev_lower && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
            cur.push(c.to_ascii_lowercase());
        } else {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// True when a column (or JSON key) named `column` must be dropped from `table`.
pub fn is_pii_column(table: &str, column: &str) -> bool {
    let joined: String = column
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    if joined.is_empty() {
        return false;
    }
    if PII_SUBSTRINGS.iter().any(|s| joined.contains(s)) {
        return true;
    }
    let toks = tokens(column);
    if toks.iter().any(|t| PII_TOKENS.contains(&t.as_str())) {
        return true;
    }
    if NAME_RULE_TABLES.contains(&table) {
        let has_name = toks
            .iter()
            .any(|t| t == "name" || t == "nome" || t == "username" || t == "surname");
        if has_name {
            if SAFE_NAMES.contains(&joined.as_str()) {
                return false;
            }
            if table == "events" && joined == "name" {
                return false;
            }
            return true;
        }
    }
    false
}

/// Mask emails, phones and CPF/CNPJ patterns in free text.
pub fn mask_text(s: &str) -> String {
    let mut out = EMAIL.replace_all(s, "<email>").into_owned();
    for re in OTHERS.iter() {
        out = re.replace_all(&out, "<redacted>").into_owned();
    }
    out
}

/// Recursively scrub a JSON value: drop PII keys, mask strings.
pub fn scrub_json(v: &mut Value, table: &str) {
    match v {
        Value::Object(map) => {
            map.retain(|k, _| !is_pii_column(table, k));
            for (_, child) in map.iter_mut() {
                scrub_json(child, table);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|c| scrub_json(c, table)),
        Value::String(s)
            if s.contains('@') || s.chars().filter(|c| c.is_ascii_digit()).count() >= 8 =>
        {
            *s = mask_text(s);
        }
        _ => {}
    }
}

/// SQL expression masking emails in `expr` (any text column).
pub fn sql_mask_email(expr: &str) -> String {
    format!(
        "regexp_replace({expr}, '{}', '<email>', 'g')",
        EMAIL_RE.replace('\'', "''")
    )
}

/// SQL expression masking emails, phones and documents in free text `expr`.
pub fn sql_mask_free_text(expr: &str) -> String {
    let mut out = sql_mask_email(expr);
    for re in PHONE_RES.iter().chain(DOC_RES.iter()) {
        out = format!(
            "regexp_replace({out}, '{}', '<redacted>', 'g')",
            re.replace('\'', "''")
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_rules() {
        for (t, c) in [
            ("sessions", "email"),
            ("sessions", "customerEmail"),
            ("events", "e_mail"),
            ("conversions", "cpf"),
            ("conversions", "buyer_document"),
            ("sessions", "phone_number"),
            ("sessions", "telefone"),
            ("conversions", "first_name"),
            ("conversions", "customer_name"),
            ("sessions", "name"),
            ("conversions", "shipping_address"),
            ("conversions", "zip"),
            ("conversions", "cep"),
            ("sessions", "ip"),
            ("sessions", "$ip"),
            ("feedback", "email"),
            ("conversion_items", "full_name"),
        ] {
            assert!(is_pii_column(t, c), "{t}.{c} should be PII");
        }
        for (t, c) in [
            ("events", "name"),
            ("conversion_items", "name"),
            ("events", "event_name"),
            ("events", "$pathname"),
            ("sessions", "session_id"),
            ("sessions", "description"),
            ("sessions", "shipping_type"),
            ("events", "ship_zone"),
            ("experiments", "name"),
            ("events", "classname"),
            ("sessions", "utm_campaign"),
        ] {
            assert!(!is_pii_column(t, c), "{t}.{c} should not be PII");
        }
    }

    #[test]
    fn masks() {
        let s = mask_text(
            "contact jane.doe@example.com or +1 415 555 0100, cpf 123.456.789-09 on 2026-10-01",
        );
        assert!(!s.contains("jane"));
        assert!(!s.contains("555"));
        assert!(!s.contains("123.456"));
        assert!(s.contains("2026-10-01"), "{s}");
        let mut v = serde_json::json!({"email": "a@b.co", "note": "mail me at a@b.co", "cart_total": 10, "nested": {"phone": "1"}});
        scrub_json(&mut v, "events");
        assert_eq!(
            v,
            serde_json::json!({"note": "mail me at <email>", "cart_total": 10, "nested": {}})
        );
    }
}
