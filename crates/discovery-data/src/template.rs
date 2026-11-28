//! Templating for data-source configs: minijinja (`{{ target.ids.store_id }}`,
//! `{{ range.start }}`) followed by `${ENV}` / `${ENV:-default}` expansion.
//!
//! Environment values are expanded *after* rendering and at use time, so secrets never pass
//! through templates, prompts or logs.

use anyhow::{Context, anyhow};
use minijinja::{Environment, UndefinedBehavior};
use serde_json::Value;

/// Render a minijinja template with strict undefined handling.
pub fn render(tpl: &str, ctx: &Value) -> anyhow::Result<String> {
    if !tpl.contains("{{") && !tpl.contains("{%") {
        return Ok(tpl.to_string());
    }
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    let ctx = minijinja::Value::from(minijinja::value::Serde(ctx));
    env.render_str(tpl, ctx)
        .map_err(|e| anyhow!("template error in {tpl:?}: {e}"))
}

/// Expand `${VAR}` and `${VAR:-default}`. A missing variable without default is an error
/// (the error names the variable, never a value).
pub fn expand_env(s: &str) -> anyhow::Result<String> {
    expand_env_with(s, |k| std::env::var(k).ok())
}

pub(crate) fn expand_env_with(
    s: &str,
    get: impl Fn(&str) -> Option<String>,
) -> anyhow::Result<String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find("${") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 2..];
        let end = after
            .find('}')
            .ok_or_else(|| anyhow!("unterminated ${{ in config value"))?;
        let inner = &after[..end];
        let (name, default) = match inner.find(":-") {
            Some(i) => (&inner[..i], Some(&inner[i + 2..])),
            None => (inner, None),
        };
        let name = name.trim();
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err(anyhow!(
                "invalid environment variable reference ${{{inner}}}"
            ));
        }
        match get(name).filter(|v| !v.is_empty()) {
            Some(v) => out.push_str(&v),
            None => match default {
                Some(d) => out.push_str(d),
                None => return Err(anyhow!("environment variable {name} is not set")),
            },
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Render then expand env.
pub fn resolve(s: &str, ctx: &Value) -> anyhow::Result<String> {
    let rendered = render(s, ctx)?;
    expand_env(&rendered).context("expanding environment variables")
}

/// Recursively render every string in a JSON value (templates only, no env expansion).
pub fn render_value(v: &Value, ctx: &Value) -> anyhow::Result<Value> {
    Ok(match v {
        Value::String(s) => Value::String(render(s, ctx)?),
        Value::Array(a) => Value::Array(
            a.iter()
                .map(|x| render_value(x, ctx))
                .collect::<anyhow::Result<_>>()?,
        ),
        Value::Object(o) => {
            let mut m = serde_json::Map::new();
            for (k, x) in o {
                m.insert(k.clone(), render_value(x, ctx)?);
            }
            Value::Object(m)
        }
        other => other.clone(),
    })
}

/// Recursively render + expand env in every string of a JSON value.
pub fn resolve_value(v: &Value, ctx: &Value) -> anyhow::Result<Value> {
    Ok(match v {
        Value::String(s) => Value::String(resolve(s, ctx)?),
        Value::Array(a) => Value::Array(
            a.iter()
                .map(|x| resolve_value(x, ctx))
                .collect::<anyhow::Result<_>>()?,
        ),
        Value::Object(o) => {
            let mut m = serde_json::Map::new();
            for (k, x) in o {
                m.insert(k.clone(), resolve_value(x, ctx)?);
            }
            Value::Object(m)
        }
        other => other.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn renders_and_expands() {
        let ctx = json!({"target": {"ids": {"store_id": "s-1"}, "hosts": ["shop.test"]}, "range": {"start": "2026-10-01"}});
        assert_eq!(
            render("id={{ target.ids.store_id }} {{ range.start }}", &ctx).unwrap(),
            "id=s-1 2026-10-01"
        );
        assert_eq!(render("{{ target.hosts[0] }}", &ctx).unwrap(), "shop.test");
        assert!(render("{{ target.ids.missing }}", &ctx).is_err());
        let get = |k: &str| {
            if k == "A" {
                Some("1".to_string())
            } else {
                None
            }
        };
        assert_eq!(expand_env_with("x${A}y${B:-z}", get).unwrap(), "x1yz");
        let err = expand_env_with("${SECRET_X}", get).unwrap_err().to_string();
        assert!(err.contains("SECRET_X"));
    }
}
