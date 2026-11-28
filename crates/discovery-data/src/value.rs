//! DuckDB values → JSON.

use chrono::{DateTime, NaiveDate, NaiveTime};
use duckdb::types::{TimeUnit, Value as DValue, ValueRef};
use serde_json::{Number, Value};

pub(crate) fn to_json(v: ValueRef<'_>) -> Value {
    owned_to_json(DValue::from(v))
}

fn num(f: f64) -> Value {
    Number::from_f64(f)
        .map(Value::Number)
        .unwrap_or(Value::Null)
}

fn micros(unit: TimeUnit, v: i64) -> i64 {
    match unit {
        TimeUnit::Second => v.saturating_mul(1_000_000),
        TimeUnit::Millisecond => v.saturating_mul(1_000),
        TimeUnit::Microsecond => v,
        TimeUnit::Nanosecond => v / 1_000,
    }
}

pub(crate) fn owned_to_json(v: DValue) -> Value {
    match v {
        DValue::Null => Value::Null,
        DValue::Boolean(b) => Value::Bool(b),
        DValue::TinyInt(i) => i.into(),
        DValue::SmallInt(i) => i.into(),
        DValue::Int(i) => i.into(),
        DValue::BigInt(i) => i.into(),
        DValue::HugeInt(i) => i64::try_from(i)
            .map(Value::from)
            .unwrap_or_else(|_| Value::String(i.to_string())),
        DValue::UHugeInt(i) => u64::try_from(i)
            .map(Value::from)
            .unwrap_or_else(|_| Value::String(i.to_string())),
        DValue::UTinyInt(i) => i.into(),
        DValue::USmallInt(i) => i.into(),
        DValue::UInt(i) => i.into(),
        DValue::UBigInt(i) => i.into(),
        DValue::Float(f) => num(f as f64),
        DValue::Double(f) => num(f),
        DValue::Decimal(d) => d.to_string().parse::<f64>().map(num).unwrap_or(Value::Null),
        DValue::Timestamp(unit, t) => {
            let us = micros(unit, t);
            match DateTime::from_timestamp_micros(us) {
                Some(dt) => Value::String(dt.naive_utc().format("%Y-%m-%d %H:%M:%S").to_string()),
                None => Value::Null,
            }
        }
        DValue::Text(s) => Value::String(s),
        DValue::Blob(b) | DValue::Geometry(b) => Value::String(format!("<blob {} bytes>", b.len())),
        DValue::Date32(d) => NaiveDate::from_ymd_opt(1970, 1, 1)
            .and_then(|e| e.checked_add_signed(chrono::Duration::days(d as i64)))
            .map(|d| Value::String(d.to_string()))
            .unwrap_or(Value::Null),
        DValue::Time64(unit, t) => {
            let us = micros(unit, t);
            let secs = (us / 1_000_000) as u32;
            NaiveTime::from_num_seconds_from_midnight_opt(secs, 0)
                .map(|t| Value::String(t.to_string()))
                .unwrap_or(Value::Null)
        }
        DValue::Interval {
            months,
            days,
            nanos,
        } => Value::String(format!(
            "{months} months {days} days {:.0}s",
            nanos as f64 / 1e9
        )),
        DValue::List(items) | DValue::Array(items) => {
            Value::Array(items.into_iter().map(owned_to_json).collect())
        }
        DValue::Enum(s) => Value::String(s),
        DValue::Struct(map) => {
            let mut o = serde_json::Map::new();
            for (k, v) in map.iter() {
                o.insert(k.clone(), owned_to_json(v.clone()));
            }
            Value::Object(o)
        }
        DValue::Map(map) => {
            let mut o = serde_json::Map::new();
            for (k, v) in map.iter() {
                let key = match owned_to_json(k.clone()) {
                    Value::String(s) => s,
                    other => other.to_string(),
                };
                o.insert(key, owned_to_json(v.clone()));
            }
            Value::Object(o)
        }
        DValue::Union(b) => owned_to_json(*b),
        _ => Value::Null,
    }
}

/// Best-effort f64 from a JSON cell.
pub(crate) fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        _ => None,
    }
}

pub(crate) fn as_str(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}
