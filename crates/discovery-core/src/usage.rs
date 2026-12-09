use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Token / cost accounting. Additive.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Usage {
    pub llm_calls: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// Estimated cost in USD when the provider/model price is known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost_usd: Option<f64>,
}

impl Usage {
    pub fn add(&mut self, other: &Usage) {
        self.llm_calls += other.llm_calls;
        self.input_tokens += other.input_tokens;
        self.output_tokens += other.output_tokens;
        self.cache_read_tokens += other.cache_read_tokens;
        self.cache_write_tokens += other.cache_write_tokens;
        self.cost_usd = match (self.cost_usd, other.cost_usd) {
            (Some(a), Some(b)) => Some(a + b),
            (a, b) => a.or(b),
        };
    }

    pub fn total_tokens(&self) -> u64 {
        self.input_tokens + self.output_tokens + self.cache_read_tokens + self.cache_write_tokens
    }

    /// What was added since `earlier`, a snapshot of the same running total.
    pub fn since(&self, earlier: &Usage) -> Usage {
        Usage {
            llm_calls: self.llm_calls.saturating_sub(earlier.llm_calls),
            input_tokens: self.input_tokens.saturating_sub(earlier.input_tokens),
            output_tokens: self.output_tokens.saturating_sub(earlier.output_tokens),
            cache_read_tokens: self
                .cache_read_tokens
                .saturating_sub(earlier.cache_read_tokens),
            cache_write_tokens: self
                .cache_write_tokens
                .saturating_sub(earlier.cache_write_tokens),
            cost_usd: self
                .cost_usd
                .map(|c| (c - earlier.cost_usd.unwrap_or(0.0)).max(0.0)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(calls: u64, out: u64, cost: Option<f64>) -> Usage {
        Usage {
            llm_calls: calls,
            output_tokens: out,
            cost_usd: cost,
            ..Usage::default()
        }
    }

    #[test]
    fn since_subtracts_an_earlier_snapshot() {
        let d = u(5, 900, Some(0.75)).since(&u(2, 400, Some(0.25)));
        assert_eq!((d.llm_calls, d.output_tokens), (3, 500));
        assert!((d.cost_usd.unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(u(2, 0, None).since(&u(0, 0, None)).cost_usd, None);
        assert_eq!(u(1, 0, Some(0.1)).since(&u(0, 0, None)).cost_usd, Some(0.1));
    }
}
