//! Per-model price table (USD per million tokens) → [`Usage::cost_usd`] estimates.
//!
//! Prices are list prices for the Claude API. Assumptions:
//! * Cache **writes** are priced at 1.25× input (the 5-minute TTL rate). Requests from this
//!   crate only use the 5-minute TTL; a 1-hour write (2× input) would be under-estimated.
//! * Cache **reads** use the model's published rate (0.05× input on Claude Opus 5.5 and
//!   Claude Sonnet 5.5, 0.025× on Claude Fable 5.x, 0.1× elsewhere).
//! * Unknown models return `None` (no invented numbers).
//!
//! Model ids may carry a provider prefix (`anthropic/…`, `openrouter`'s `anthropic/…`) or a
//! date suffix (`claude-opus-5-20260101`); both are normalised away.

use discovery_core::Usage;

/// Prices in USD per million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelPrice {
    /// Uncached input tokens.
    pub input: f64,
    /// Output tokens (thinking included).
    pub output: f64,
    /// Cache-read input tokens.
    pub cache_read: f64,
    /// Cache-write input tokens (5-minute TTL).
    pub cache_write: f64,
}

impl ModelPrice {
    const fn new(input: f64, output: f64, cache_read: f64) -> Self {
        ModelPrice {
            input,
            output,
            cache_read,
            cache_write: input * 1.25,
        }
    }

    /// Cost in USD of `usage` at these prices.
    pub fn cost(&self, usage: &Usage) -> f64 {
        let per = |tokens: u64, price: f64| tokens as f64 * price / 1_000_000.0;
        per(usage.input_tokens, self.input)
            + per(usage.output_tokens, self.output)
            + per(usage.cache_read_tokens, self.cache_read)
            + per(usage.cache_write_tokens, self.cache_write)
    }
}

/// `(model id, price)`. Matched longest-id-first, so `claude-opus-5-5` wins over `claude-opus-5`.
const TABLE: &[(&str, ModelPrice)] = &[
    ("claude-opus-5-5", ModelPrice::new(4.0, 20.0, 0.20)),
    ("claude-sonnet-5-5", ModelPrice::new(2.0, 10.0, 0.10)),
    ("claude-haiku-5-5", ModelPrice::new(0.10, 0.50, 0.01)),
    ("claude-fable-5-2", ModelPrice::new(8.0, 40.0, 0.20)),
    ("claude-fable-5-1", ModelPrice::new(10.0, 50.0, 0.25)),
    ("claude-opus-5", ModelPrice::new(5.0, 25.0, 0.50)),
    ("claude-sonnet-5", ModelPrice::new(2.0, 10.0, 0.20)),
];

/// Strip a provider prefix (anything up to the last `/`) and an `[1m]`-style suffix.
fn normalize(model: &str) -> &str {
    let m = model.rsplit('/').next().unwrap_or(model);
    m.split('[').next().unwrap_or(m).trim()
}

/// Price for `model`, or `None` when unknown.
pub fn price_for(model: &str) -> Option<ModelPrice> {
    let m = normalize(model);
    let mut entries: Vec<&(&str, ModelPrice)> = TABLE.iter().collect();
    entries.sort_by_key(|(id, _)| std::cmp::Reverse(id.len()));
    entries
        .into_iter()
        .find(|(id, _)| {
            m == *id
                || (m.starts_with(id)
                    && m[id.len()..].starts_with('-')
                    && is_date_suffix(&m[id.len() + 1..]))
        })
        .map(|(_, p)| *p)
}

/// `20260101`-style suffixes (all digits) count as the same model; `5` in `opus-5-5` does not.
fn is_date_suffix(s: &str) -> bool {
    s.len() >= 6 && s.chars().all(|c| c.is_ascii_digit())
}

/// Estimated cost of `usage` on `model`, or `None` when the model is unknown.
pub fn estimate_cost(model: &str, usage: &Usage) -> Option<f64> {
    price_for(model).map(|p| p.cost(usage))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(i: u64, o: u64, cr: u64, cw: u64) -> Usage {
        Usage {
            llm_calls: 1,
            input_tokens: i,
            output_tokens: o,
            cache_read_tokens: cr,
            cache_write_tokens: cw,
            cost_usd: None,
        }
    }

    #[test]
    fn known_models() {
        let p = price_for("claude-opus-5-5").unwrap();
        assert_eq!((p.input, p.output, p.cache_read), (4.0, 20.0, 0.20));
        assert!((p.cache_write - 5.0).abs() < 1e-9);
        assert_eq!(price_for("claude-opus-5").unwrap().input, 5.0);
        assert_eq!(price_for("claude-sonnet-5-5").unwrap().cache_read, 0.10);
        assert_eq!(price_for("claude-sonnet-5").unwrap().input, 2.0);
        assert_eq!(price_for("claude-haiku-5-5").unwrap().output, 0.50);
        assert_eq!(price_for("claude-fable-5-2").unwrap().output, 40.0);
    }

    #[test]
    fn normalisation() {
        assert_eq!(
            price_for("anthropic/claude-opus-5-5"),
            price_for("claude-opus-5-5")
        );
        assert_eq!(price_for("claude-opus-5-20260101").unwrap().input, 5.0);
        assert_eq!(price_for("claude-opus-5-5[1m]").unwrap().input, 4.0);
        assert!(price_for("gpt-5").is_none());
        assert!(price_for("claude-opus-5-7").is_none());
        assert!(price_for("").is_none());
    }

    #[test]
    fn cost_math() {
        // 1M in, 1M out, 1M cache read, 1M cache write on Opus 5.5 = 4 + 20 + 0.2 + 5.
        let c = estimate_cost(
            "claude-opus-5-5",
            &usage(1_000_000, 1_000_000, 1_000_000, 1_000_000),
        )
        .unwrap();
        assert!((c - 29.2).abs() < 1e-9);
        let c = estimate_cost("claude-haiku-5-5", &usage(2, 5, 0, 658)).unwrap();
        assert!(c > 0.0 && c < 0.001);
        assert!(estimate_cost("llama3", &usage(1, 1, 0, 0)).is_none());
    }
}
