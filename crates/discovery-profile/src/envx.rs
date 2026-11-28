//! Local helpers for `${VAR}` / `${VAR:-default}` expansion and minijinja rendering.
//!
//! Secrets are **never** expanded when a profile is loaded; consumers call [`expand_env`] at
//! the moment a value is used (starting an MCP server, calling an HTTP resolver...).

use anyhow::anyhow;
use minijinja::{Environment, UndefinedBehavior};
use serde_json::Value;

/// Render a minijinja template with strict undefined handling. Strings without template
/// syntax are returned as is.
pub fn render(tpl: &str, ctx: &Value) -> anyhow::Result<String> {
    render_value_ctx(tpl, to_mj(ctx))
}

/// Any serializable value as a minijinja value (minijinja 3: `Value::from(Serde(x))`).
pub(crate) fn to_mj<T: serde::Serialize>(v: &T) -> minijinja::Value {
    minijinja::Value::from(minijinja::value::Serde(v))
}

pub(crate) fn render_value_ctx(tpl: &str, ctx: minijinja::Value) -> anyhow::Result<String> {
    if !tpl.contains("{{") && !tpl.contains("{%") && !tpl.contains("{#") {
        return Ok(tpl.to_string());
    }
    let mut env = Environment::new();
    env.set_undefined_behavior(UndefinedBehavior::Strict);
    env.render_str(tpl, ctx)
        .map_err(|e| anyhow!("template error in {tpl:?}: {e}"))
}

/// Check that a template compiles (used by validation).
pub fn check_template(tpl: &str) -> Result<(), String> {
    let env = Environment::new();
    env.template_from_str(tpl)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Recursively render every string in a JSON value.
pub fn render_json(v: &Value, ctx: minijinja::Value) -> anyhow::Result<Value> {
    Ok(match v {
        Value::String(s) => Value::String(render_value_ctx(s, ctx)?),
        Value::Array(a) => Value::Array(
            a.iter()
                .map(|x| render_json(x, ctx.clone()))
                .collect::<anyhow::Result<_>>()?,
        ),
        Value::Object(o) => {
            let mut m = serde_json::Map::new();
            for (k, x) in o {
                m.insert(k.clone(), render_json(x, ctx.clone())?);
            }
            Value::Object(m)
        }
        other => other.clone(),
    })
}

/// Expand `${VAR}` and `${VAR:-default}`. A missing variable without default is an error that
/// names the variable (never a value).
pub fn expand_env(s: &str) -> anyhow::Result<String> {
    expand_env_with(s, |k| std::env::var(k).ok())
}

/// [`expand_env`] with a custom lookup (tests).
pub fn expand_env_with(s: &str, get: impl Fn(&str) -> Option<String>) -> anyhow::Result<String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find("${") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 2..];
        let end = after
            .find('}')
            .ok_or_else(|| anyhow!("unterminated ${{ in value"))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_vars_and_defaults() {
        let get = |k: &str| (k == "A").then(|| "1".to_string());
        assert_eq!(expand_env_with("x-${A}-${B:-two}", get).unwrap(), "x-1-two");
        assert!(
            expand_env_with("${MISSING}", |_| None)
                .unwrap_err()
                .to_string()
                .contains("MISSING")
        );
        assert!(expand_env_with("${A", |_| None).is_err());
    }

    #[test]
    fn renders_strict() {
        let ctx = serde_json::json!({"a": {"b": "c"}});
        assert_eq!(render("{{ a.b }}!", &ctx).unwrap(), "c!");
        assert!(render("{{ nope }}", &ctx).is_err());
        assert_eq!(render("plain", &ctx).unwrap(), "plain");
        assert!(check_template("{{ a ").is_err());
    }
}
