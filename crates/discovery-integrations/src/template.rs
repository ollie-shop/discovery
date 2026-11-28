//! Templating for profile integrations.
//!
//! * [`render`] — minijinja with **strict undefined** (a typo in `{{ target.ids.store_id }}`
//!   is an error, never an empty string silently sent to an API).
//! * [`expand_env`] — `${VAR}` and `${VAR:-default}` expansion from the process environment.
//!   `$${` produces a literal `${`. A bare `$` is left untouched.
//! * [`render_value`] — recursively renders every string inside a JSON value (keys untouched).

use anyhow::{Context, anyhow, bail};
use minijinja::{Environment, UndefinedBehavior};
use serde_json::Value;

fn environment() -> Environment<'static> {
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    env
}

/// Render a minijinja template string against a JSON context (strict undefined).
pub fn render(tpl: &str, ctx: &Value) -> anyhow::Result<String> {
    // Fast path: nothing to render.
    if !tpl.contains("{{") && !tpl.contains("{%") && !tpl.contains("{#") {
        return Ok(tpl.to_string());
    }
    environment()
        .render_str(tpl, minijinja::value::Serde(ctx))
        .map_err(|e| anyhow!("template error: {e:#}"))
        .with_context(|| format!("rendering template `{}`", preview(tpl)))
}

/// Recursively render every string in `v` (object keys are left as-is).
pub fn render_value(v: &Value, ctx: &Value) -> anyhow::Result<Value> {
    Ok(match v {
        Value::String(s) => Value::String(render(s, ctx)?),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|i| render_value(i, ctx))
                .collect::<anyhow::Result<_>>()?,
        ),
        Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, item) in map {
                out.insert(k.clone(), render_value(item, ctx)?);
            }
            Value::Object(out)
        }
        other => other.clone(),
    })
}

/// Expand `${VAR}` / `${VAR:-default}` from the process environment.
/// A missing variable without a default is an error naming the variable (never its value).
pub fn expand_env(s: &str) -> anyhow::Result<String> {
    expand_env_with(s, |k| std::env::var(k).ok())
}

/// Like [`expand_env`] with a custom lookup (testable without mutating the environment).
pub fn expand_env_with(s: &str, lookup: impl Fn(&str) -> Option<String>) -> anyhow::Result<String> {
    if !s.contains('$') {
        return Ok(s.to_string());
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('$') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(stripped) = after.strip_prefix("${") {
            // `$${` → literal `${`
            out.push_str("${");
            rest = stripped;
            continue;
        }
        let Some(body_start) = after.strip_prefix('{') else {
            out.push('$');
            rest = after;
            continue;
        };
        let Some(end) = body_start.find('}') else {
            bail!("unterminated `${{` in `{}`", preview(s));
        };
        let body = &body_start[..end];
        let (name, default) = match body.find(":-") {
            Some(i) => (&body[..i], Some(&body[i + 2..])),
            None => (body, None),
        };
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            bail!("invalid environment variable name `{name}`");
        }
        match (
            lookup(name).filter(|v| !v.is_empty() || default.is_none()),
            default,
        ) {
            (Some(v), _) => out.push_str(&v),
            (None, Some(d)) => out.push_str(d),
            (None, None) => bail!("environment variable `{name}` is not set"),
        }
        rest = &body_start[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

fn preview(s: &str) -> String {
    let cut: String = s.chars().take(80).collect();
    if cut.len() < s.len() {
        format!("{cut}…")
    } else {
        cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn lookup(k: &str) -> Option<String> {
        match k {
            "TOKEN" => Some("abc".into()),
            "EMPTY" => Some(String::new()),
            _ => None,
        }
    }

    #[test]
    fn expands_vars_and_defaults() {
        assert_eq!(
            expand_env_with("Bearer ${TOKEN}", lookup).unwrap(),
            "Bearer abc"
        );
        assert_eq!(
            expand_env_with("${MISSING:-x}-${TOKEN}", lookup).unwrap(),
            "x-abc"
        );
        assert_eq!(
            expand_env_with("${EMPTY:-fallback}", lookup).unwrap(),
            "fallback"
        );
        assert_eq!(expand_env_with("${EMPTY}", lookup).unwrap(), "");
        assert_eq!(
            expand_env_with("cost $5 and $${LITERAL}", lookup).unwrap(),
            "cost $5 and ${LITERAL}"
        );
        assert_eq!(expand_env_with("${MISSING:-}", lookup).unwrap(), "");
    }

    #[test]
    fn missing_var_is_an_error_without_leaking_values() {
        let err = expand_env_with("${MISSING}", lookup)
            .unwrap_err()
            .to_string();
        assert!(err.contains("MISSING"));
        assert!(expand_env_with("${UNTERMINATED", lookup).is_err());
        assert!(expand_env_with("${bad-name}", lookup).is_err());
    }

    #[test]
    fn real_env_lookup_works() {
        assert_eq!(
            expand_env("${DISCOVERY_SURELY_UNSET_VAR_42:-d}").unwrap(),
            "d"
        );
    }

    #[test]
    fn renders_strict() {
        let ctx = json!({"target": {"ids": {"store_id": "s1"}}, "n": 3});
        assert_eq!(
            render("id={{ target.ids.store_id }} n={{ n + 1 }}", &ctx).unwrap(),
            "id=s1 n=4"
        );
        assert!(render("{{ target.ids.missing }}", &ctx).is_err());
        assert_eq!(render("plain", &ctx).unwrap(), "plain");
    }

    #[test]
    fn renders_values_recursively() {
        let ctx = json!({"a": "x"});
        let v = json!({"k": "{{ a }}", "list": ["{{ a }}{{ a }}", 1, null], "{{ a }}": true});
        let out = render_value(&v, &ctx).unwrap();
        assert_eq!(
            out,
            json!({"k": "x", "list": ["xx", 1, null], "{{ a }}": true})
        );
    }
}
