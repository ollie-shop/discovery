//! Transaction guard: the taster never places orders or enters payment data unless the
//! operator explicitly allows it (`allow_transactions`). It also refuses typing into fields the
//! configuration forbids (`forbidden_field_patterns`, e.g. a profile's tax-id field).
//!
//! Texts are normalized (lowercase, accents stripped, punctuation → spaces) and plain
//! patterns match on word boundaries, so `"Finalizar Compra"`, `"FINALIZAR-COMPRA"` and
//! `"finalizar compra →"` all match `finalizar compra`, while `"PayPal"` does not match `pay`.
//!
//! `re:` patterns are case-insensitive regexes. The pattern as written runs against the text in
//! three forms (lowercased, accents folded, normalized), and a copy with its accented letters
//! folded outside `[...]` runs against the folded forms, so `re:gerar (código|qr)` matches
//! "Gerar codigo" and `re:pagar r\$` matches "Pagar R$ 10". The pattern as written is what
//! must compile; the folded copy only adds matches, and is skipped if folding breaks it.

use regex::Regex;

use crate::config::BrowserConfig;

enum Matcher {
    Words {
        raw: String,
        norm: String,
    },
    Regex {
        raw: String,
        re: Regex,
        folded: Option<Regex>,
    },
}

impl Matcher {
    fn parse(p: &str) -> Option<Matcher> {
        if let Some(re) = p.strip_prefix("re:") {
            match compile_pattern(re) {
                Ok(compiled) => Some(Matcher::Regex {
                    raw: p.to_string(),
                    re: compiled,
                    folded: Regex::new(&format!("(?i){}", fold_pattern(re))).ok(),
                }),
                Err(e) => {
                    tracing::warn!("ignoring invalid guard pattern `{p}`: {e}");
                    None
                }
            }
        } else {
            let norm = normalize(p);
            (!norm.is_empty()).then(|| Matcher::Words {
                raw: p.to_string(),
                norm,
            })
        }
    }

    fn matches(&self, text: &Haystack) -> bool {
        match self {
            Matcher::Words { norm, .. } => {
                format!(" {} ", text.normalized).contains(&format!(" {norm} "))
            }
            Matcher::Regex { re, folded, .. } => {
                [&text.lower, &text.folded, &text.normalized]
                    .iter()
                    .any(|t| re.is_match(t))
                    || folded
                        .as_ref()
                        .is_some_and(|f| f.is_match(&text.folded) || f.is_match(&text.normalized))
            }
        }
    }

    fn raw(&self) -> &str {
        match self {
            Matcher::Words { raw, .. } | Matcher::Regex { raw, .. } => raw,
        }
    }
}

/// Explains *why* an action was blocked (becomes a `ToolError::Denied`).
pub const STOP_ADVICE: &str = "discovery never completes purchases or enters payment data. Stop at the \
payment step: take a browser_screenshot, note what a shopper would see (fields, copy, banners, errors) \
and record it as an observation instead. (Operators can lift this with --allow-transactions on test stores.)";

pub struct TransactionGuard {
    allow: bool,
    forbidden: Vec<Matcher>,
    payment_fields: Vec<Matcher>,
    forbidden_fields: Vec<Matcher>,
    /// `forbidden_field_patterns` entries that didn't parse. Any of them blocks all typing:
    /// the field the entry was meant to protect can't be told apart from the others.
    broken_fields: Vec<String>,
}

impl TransactionGuard {
    pub fn new(cfg: &BrowserConfig) -> Self {
        let mut forbidden_fields = Vec::new();
        let mut broken_fields = Vec::new();
        for p in &cfg.forbidden_field_patterns {
            match Matcher::parse(p) {
                Some(m) => forbidden_fields.push(m),
                None => broken_fields.push(p.clone()),
            }
        }
        TransactionGuard {
            allow: cfg.allow_transactions,
            forbidden: cfg
                .forbidden_patterns
                .iter()
                .filter_map(|p| Matcher::parse(p))
                .collect(),
            payment_fields: cfg
                .payment_field_patterns
                .iter()
                .filter_map(|p| Matcher::parse(p))
                .collect(),
            forbidden_fields,
            broken_fields,
        }
    }

    pub fn allows_transactions(&self) -> bool {
        self.allow
    }

    /// First forbidden pattern found in any of `texts` → `(pattern, offending text)`.
    pub fn forbidden_match<'a>(&self, texts: &[&'a str]) -> Option<(String, &'a str)> {
        first_match(&self.forbidden, texts)
    }

    /// First payment-field pattern found in any of `texts`.
    pub fn payment_field_match<'a>(&self, texts: &[&'a str]) -> Option<(String, &'a str)> {
        first_match(&self.payment_fields, texts)
    }

    /// Check a click (or Enter/Space on a focused element). `texts`: the model's element
    /// description, the element's visible text / aria-label / value, its snapshot line…
    pub fn check_click(&self, texts: &[&str]) -> Result<(), String> {
        if self.allow {
            return Ok(());
        }
        match self.forbidden_match(texts) {
            Some((pattern, text)) => Err(format!(
                "transaction guard: this click looks like it would place an order or submit a payment \
                 (matched \"{pattern}\" in \"{}\"). {STOP_ADVICE}",
                clip(text, 120)
            )),
            None => Ok(()),
        }
    }

    /// Check typing. `field_texts`: description + field name/id/label/autocomplete/placeholder;
    /// `submit_texts`: texts of the form's submit buttons when `submit` (Enter) is requested.
    /// The field texts are checked against the payment-field list and the forbidden-field list
    /// (`forbidden_field_patterns`, from a profile's `forbidden_fields`); the typed text only
    /// against the card-number check.
    pub fn check_type(
        &self,
        field_texts: &[&str],
        typed: &str,
        submit_texts: &[&str],
    ) -> Result<(), String> {
        if self.allow {
            return Ok(());
        }
        if let Some((pattern, text)) = self.payment_field_match(field_texts) {
            return Err(format!(
                "transaction guard: typing into payment fields (card number, CVV/security code, expiry, \
                 card holder) is blocked (matched \"{pattern}\" in \"{}\"). {STOP_ADVICE}",
                clip(text, 120)
            ));
        }
        // Fail closed: profile loading rejects such entries, so this only fires when a
        // `BrowserConfig` is built some other way.
        if let Some(p) = self.broken_fields.first() {
            return Err(format!(
                "transaction guard: the forbidden-field pattern \"{p}\" is invalid, so typing is \
                 blocked in this run. Don't type: take a browser_screenshot, note what the field \
                 asks for and record it as an observation instead."
            ));
        }
        // Only the pattern goes in the refusal: the matched text can be the field's current
        // value (a prefilled e-mail, a document number), which must not reach the transcript.
        if let Some((pattern, _)) = first_match(&self.forbidden_fields, field_texts) {
            return Err(format!(
                "transaction guard: this run forbids typing into this field (matched \"{pattern}\"). \
                 Leave it empty: take a browser_screenshot, note what the field asks for and record \
                 it as an observation instead."
            ));
        }
        if looks_like_card_number(typed) {
            return Err(format!(
                "transaction guard: the text looks like a payment card number. {STOP_ADVICE}"
            ));
        }
        if let Some((pattern, text)) = self.forbidden_match(submit_texts) {
            return Err(format!(
                "transaction guard: submitting this form would trigger \"{}\" (matched \"{pattern}\"). \
                 Type without `submit`. {STOP_ADVICE}",
                clip(text, 80)
            ));
        }
        Ok(())
    }
}

/// One text in the three forms the matchers read.
struct Haystack {
    /// Lowercased and trimmed; accents and punctuation kept ("código", `r$`).
    lower: String,
    /// Lowercased, accents stripped, trimmed, punctuation kept (`r$`, `create_order`).
    folded: String,
    /// [`normalize`]d: punctuation runs become one space.
    normalized: String,
}

impl Haystack {
    fn new(text: &str) -> Self {
        Haystack {
            lower: text.trim().to_lowercase(),
            folded: fold(text.trim()),
            normalized: normalize(text),
        }
    }
}

fn first_match<'a>(matchers: &[Matcher], texts: &[&'a str]) -> Option<(String, &'a str)> {
    for text in texts {
        if text.trim().is_empty() {
            continue;
        }
        let hay = Haystack::new(text);
        if let Some(m) = matchers.iter().find(|m| m.matches(&hay)) {
            return Some((m.raw().to_string(), *text));
        }
    }
    None
}

/// Compile a guard regex (the part after `re:`) as written, case-insensitive. This is the regex
/// that must compile: profile loading checks the same string (`discovery-profile`,
/// `check_forbidden`).
pub fn compile_pattern(pattern: &str) -> Result<Regex, regex::Error> {
    Regex::new(&format!("(?i){pattern}"))
}

/// Fold the accented letters of a regex outside character classes, so `código` also matches
/// "codigo". Classes are left alone: folding a range's ends can break it (`[Ü-ç]` → `[u-c]`),
/// and a class like `[oó]` already lists the plain letter. Escapes are copied untouched.
fn fold_pattern(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    let mut depth = 0usize;
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                out.push(c);
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            }
            '[' => {
                depth += 1;
                out.push(c);
            }
            ']' if depth > 0 => {
                depth -= 1;
                out.push(c);
            }
            _ if depth == 0 => out.push(fold_accent(c)),
            _ => out.push(c),
        }
    }
    out
}

/// Lowercase and strip common Latin accents, keeping everything else.
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(|c| c.to_lowercase())
        .map(fold_accent)
        .collect()
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() > max {
        format!("{}…", s.chars().take(max).collect::<String>())
    } else {
        s.to_string()
    }
}

/// Lowercase, strip common Latin accents, map every non-alphanumeric run to one space.
pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for c in fold(s).chars() {
        if c.is_alphanumeric() {
            out.push(c);
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim_end().to_string()
}

/// Strip common Latin accents. Uppercase letters fold too, to lowercase: texts are lowercased
/// first anyway, and patterns are case-insensitive.
fn fold_accent(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' | 'Å' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ç' | 'Ç' => 'c',
        'ñ' | 'Ñ' => 'n',
        other => other,
    }
}

/// 13–19 digits (spaces/dashes allowed) passing the Luhn check.
pub fn looks_like_card_number(s: &str) -> bool {
    if s.chars()
        .any(|c| !(c.is_ascii_digit() || c == ' ' || c == '-'))
    {
        return false;
    }
    let digits: Vec<u32> = s.chars().filter_map(|c| c.to_digit(10)).collect();
    if !(13..=19).contains(&digits.len()) {
        return false;
    }
    let sum: u32 = digits
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &d)| {
            if i % 2 == 1 {
                if d * 2 > 9 { d * 2 - 9 } else { d * 2 }
            } else {
                d
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn guard() -> TransactionGuard {
        TransactionGuard::new(&BrowserConfig::default())
    }

    #[test]
    fn normalizes() {
        assert_eq!(normalize("  Finalizar   Compra → "), "finalizar compra");
        assert_eq!(normalize("Número do Cartão"), "numero do cartao");
        assert_eq!(normalize("cc-number"), "cc number");
        assert_eq!(normalize("MM/YY"), "mm yy");
    }

    #[test]
    fn blocks_multilingual_order_buttons() {
        let g = guard();
        for t in [
            "Place order",
            "PLACE ORDER",
            "Place your order",
            "Finalizar compra",
            "finalizar-pedido",
            "Confirmar Pedido",
            "Pagar agora",
            "Concluir compra",
            "Realizar pedido",
            "Finalizar e pagar",
            "Complete purchase",
            "Pay $1,690.00",
            "Pagar R$ 99,90",
            "pay now",
        ] {
            assert!(g.check_click(&[t]).is_err(), "should block {t}");
        }
        for t in [
            "Continue to payment",
            "PayPal",
            "Pay in store",
            "Add to cart",
            "Apply coupon",
            "Order summary",
            "",
        ] {
            assert!(g.check_click(&[t]).is_ok(), "should allow {t}");
        }
        let err = g
            .check_click(&["Primary button", "Place order"])
            .unwrap_err();
        assert!(err.contains("place order") && err.contains("browser_screenshot"));
    }

    #[test]
    fn blocks_payment_fields_and_card_numbers() {
        let g = guard();
        assert!(g.check_type(&["Card number textbox"], "x", &[]).is_err());
        assert!(g.check_type(&["field", "cc-csc"], "123", &[]).is_err());
        assert!(g.check_type(&["Número do cartão"], "1", &[]).is_err());
        assert!(g.check_type(&["Validade (MM/AA)"], "12/30", &[]).is_err());
        assert!(g.check_type(&["CVV"], "1", &[]).is_err());
        assert!(
            g.check_type(&["Email"], "4111 1111 1111 1111", &[])
                .is_err()
        );
        assert!(g.check_type(&["Email"], "shopper@example.com", &[]).is_ok());
        assert!(g.check_type(&["Coupon code"], "WELCOME10", &[]).is_ok());
        assert!(
            g.check_type(&["Search"], "shoes", &["Place order"])
                .is_err()
        );
        assert!(g.check_type(&["Search"], "shoes", &["Search"]).is_ok());
    }

    #[test]
    fn allow_transactions_lifts_everything() {
        let g = TransactionGuard::new(&BrowserConfig {
            allow_transactions: true,
            ..Default::default()
        });
        assert!(g.check_click(&["Place order"]).is_ok());
        assert!(
            g.check_type(&["Card number"], "4111111111111111", &[])
                .is_ok()
        );
    }

    #[test]
    fn luhn() {
        assert!(looks_like_card_number("4111 1111 1111 1111"));
        assert!(looks_like_card_number("5555-5555-5555-4444"));
        assert!(!looks_like_card_number("4111 1111 1111 1112"));
        assert!(!looks_like_card_number("12345"));
        assert!(!looks_like_card_number("4111x1111y1111z1111"));
    }

    #[test]
    fn custom_regex_patterns() {
        let cfg = BrowserConfig {
            forbidden_patterns: vec!["re:^buy\\b".into(), "re:(".into()],
            ..Default::default()
        };
        let g = TransactionGuard::new(&cfg);
        assert!(g.check_click(&["Buy it now"]).is_err());
        assert!(g.check_click(&["Place order"]).is_ok());
    }

    #[test]
    fn regex_patterns_ignore_case_and_accents_and_see_punctuation() {
        let cfg = BrowserConfig {
            forbidden_patterns: vec![
                r"re:\bpagar r\$".into(),
                "re:gerar código".into(),
                "re:N[UÚ]MERO".into(),
            ],
            ..Default::default()
        };
        let g = TransactionGuard::new(&cfg);
        for t in ["Pagar R$ 10,00", "Gerar codigo", "GERAR CÓDIGO", "número"] {
            assert!(g.check_click(&[t]).is_err(), "should block {t:?}");
        }
        for t in ["Pagar 10,00", "Gerar QR"] {
            assert!(g.check_click(&[t]).is_ok(), "should allow {t:?}");
        }
    }

    #[test]
    fn profile_entries_become_regexes() {
        let mut cfg = BrowserConfig {
            forbidden_patterns: vec![],
            ..Default::default()
        };
        cfg.add_profile_forbidden(&["finalizar (a )?compra".into(), "re:x".into(), "re:x".into()]);
        assert_eq!(cfg.forbidden_patterns, ["re:finalizar (a )?compra", "re:x"]);
        assert!(
            TransactionGuard::new(&cfg)
                .check_click(&["Finalizar a compra"])
                .is_err()
        );
    }

    #[test]
    fn profile_field_entries_block_typing_into_matching_fields_only() {
        let mut cfg = BrowserConfig::default();
        cfg.add_profile_forbidden_fields(&[r"\bcpf\b".into(), "re:documento".into()]);
        assert_eq!(
            cfg.forbidden_field_patterns,
            [r"re:\bcpf\b", "re:documento"]
        );
        let g = TransactionGuard::new(&cfg);
        // label, name attribute, placeholder, the agent's description
        for field in [
            &["textbox", "CPF"][..],
            &["field", "cpf"],
            &["000.000.000-00", "CPF / CNPJ"],
            &["Documento (CPF) textbox"],
        ] {
            let err = g.check_type(field, "123", &[]).unwrap_err();
            assert!(
                err.contains("forbids typing into this field") && !err.contains("card"),
                "{field:?}: {err}"
            );
        }
        for field in [&["E-mail"][..], &["field", "cpfx"], &["Nome completo"]] {
            assert!(g.check_type(field, "x", &[]).is_ok(), "{field:?}");
        }
        // the list is for fields: a click on a "CPF" label is not blocked by it
        assert!(g.check_click(&["CPF"]).is_ok());
        // empty by default
        assert!(guard().check_type(&["CPF"], "123", &[]).is_ok());
    }

    #[test]
    fn an_invalid_forbidden_field_pattern_blocks_all_typing() {
        let mut cfg = BrowserConfig::default();
        cfg.add_profile_forbidden_fields(&[r"\bcpf\b".into(), "documento (".into()]);
        let g = TransactionGuard::new(&cfg);
        // the entry meant to protect some field didn't compile: no field is safe to type into
        let err = g.check_type(&["Nome completo"], "Maria", &[]).unwrap_err();
        assert!(
            err.contains(r#""re:documento (" is invalid"#) && err.contains("typing is blocked"),
            "{err}"
        );
        // clicks are not affected by the field list
        assert!(g.check_click(&["Continuar"]).is_ok());
    }

    #[test]
    fn forbidden_field_refusal_does_not_echo_the_field_value() {
        let mut cfg = BrowserConfig::default();
        cfg.add_profile_forbidden_fields(&["e-?mail|@".into()]);
        // the field's current value is among the texts, and it is what matches "@"
        let err = TransactionGuard::new(&cfg)
            .check_type(&["textbox", "maria.silva@example.com"], "x", &[])
            .unwrap_err();
        assert!(
            err.contains("forbids typing into this field") && !err.contains("maria"),
            "{err}"
        );
    }

    #[test]
    fn allow_transactions_lifts_forbidden_fields() {
        let mut cfg = BrowserConfig {
            allow_transactions: true,
            ..Default::default()
        };
        cfg.add_profile_forbidden_fields(&[r"\bcpf\b".into()]);
        assert!(
            TransactionGuard::new(&cfg)
                .check_type(&["CPF"], "1", &[])
                .is_ok()
        );
    }

    fn only(patterns: &[&str]) -> TransactionGuard {
        TransactionGuard::new(&BrowserConfig {
            forbidden_patterns: patterns.iter().map(|p| p.to_string()).collect(),
            ..Default::default()
        })
    }

    #[test]
    fn uppercase_accents_in_a_pattern_match_with_or_without_accents() {
        let g = only(&["re:GERAR CÓDIGO PIX"]);
        for t in ["Gerar código Pix", "Gerar codigo Pix", "GERAR CÓDIGO PIX"] {
            assert!(g.check_click(&[t]).is_err(), "should block {t:?}");
        }
    }

    #[test]
    fn a_class_that_folding_would_break_is_kept() {
        // `[Ü-ç]` is a valid range (U+00DC..U+00E7); folding its ends naively gives `[u-c]`.
        let g = only(&[r"re:\bx[Ü-ç]"]);
        assert!(g.check_click(&["xä"]).is_err());
        assert!(g.check_click(&["xb"]).is_ok());
    }
}
