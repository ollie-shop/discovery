//! Small helpers.

/// Filesystem / id safe slug: lowercase ascii alphanumerics, `-` and `_`.
pub(crate) fn slug(s: &str) -> String {
    let out: String = s
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "x".into()
    } else {
        out.chars().take(64).collect()
    }
}

/// Truncate to `max` chars (on a char boundary), adding `…`.
pub(crate) fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max).collect();
        format!("{cut}…")
    }
}

/// Byte index of the `n`-th char (or the string length).
pub(crate) fn char_boundary(s: &str, n: usize) -> usize {
    s.char_indices().nth(n).map(|(i, _)| i).unwrap_or(s.len())
}

/// Human number: thousands separators, 0–1 decimals depending on magnitude.
pub fn fmt_num(x: f64) -> String {
    if !x.is_finite() {
        return x.to_string();
    }
    let neg = x < 0.0;
    let a = x.abs();
    let s = if a >= 100.0 || (a - a.round()).abs() < 1e-9 {
        group(format!("{:.0}", a.round()))
    } else if a >= 1.0 {
        let s = format!("{a:.1}");
        let (i, f) = s.split_once('.').unwrap_or((&s, "0"));
        format!("{}.{f}", group(i.to_string()))
    } else {
        let s = format!("{a:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    if neg { format!("-{s}") } else { s }
}

fn group(int: String) -> String {
    let bytes: Vec<char> = int.chars().collect();
    let mut out = String::new();
    for (i, c) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(*c);
    }
    out
}

/// A metric value with its natural unit: rate-like keys (`conversion_rate`, `dropoff:shipping`,
/// `share`…) with values in 0..1 render as percentages, everything else as a number.
pub fn fmt_metric(key: &str, v: f64) -> String {
    let k = key.to_ascii_lowercase();
    let ratio = [
        "rate",
        "conversion",
        "completion",
        "share",
        "dropoff",
        "drop_off",
        "abandon",
    ]
    .iter()
    .any(|w| k.contains(w));
    if ratio && v.abs() <= 1.0 {
        fmt_pct(v)
    } else {
        fmt_num(v)
    }
}

/// Percent with one decimal: 0.1234 → `12.3%`.
pub fn fmt_pct(x: f64) -> String {
    format!("{:.1}%", x * 100.0)
}

/// Collect ids like `E-001`, `H-12` with the given prefix letter from free text (deduped, in order).
pub(crate) fn find_ids(text: &str, prefix: char) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i + 2 < chars.len() {
        let boundary = i == 0 || !chars[i - 1].is_ascii_alphanumeric();
        if boundary && chars[i] == prefix && chars[i + 1] == '-' && chars[i + 2].is_ascii_digit() {
            let mut j = i + 2;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            let id: String = chars[i..j].iter().collect();
            if !out.contains(&id) {
                out.push(id);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_numbers() {
        assert_eq!(fmt_num(1640.0), "1,640");
        assert_eq!(fmt_num(1234567.4), "1,234,567");
        assert_eq!(fmt_num(12.34), "12.3");
        assert_eq!(fmt_num(0.0456), "0.046");
        assert_eq!(fmt_num(5.0), "5");
        assert_eq!(fmt_num(-2500.0), "-2,500");
    }

    #[test]
    fn finds_ids() {
        assert_eq!(
            find_ids("Recorded E-001 and E-002; see H-003 (E-001)", 'E'),
            vec!["E-001", "E-002"]
        );
        assert!(find_ids("XE-001", 'E').is_empty());
    }

    #[test]
    fn slugs() {
        assert_eq!(slug("Data Analyst"), "data-analyst");
        assert_eq!(slug("toolu_01/../x"), "toolu_01----x");
    }
}
