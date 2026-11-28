//! Model-friendly JSON Schemas generated from input structs.

use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde_json::Value;

/// Inline JSON Schema (no `$ref`/`$defs`, no `$schema`/`title` at the top) for tool inputs.
pub(crate) fn input_schema<T: JsonSchema>() -> Value {
    let schema = SchemaSettings::draft2020_12()
        .with(|s| {
            s.inline_subschemas = true;
        })
        .into_generator()
        .into_root_schema_for::<T>();
    let mut v =
        serde_json::to_value(schema).unwrap_or_else(|_| serde_json::json!({"type": "object"}));
    if let Some(obj) = v.as_object_mut() {
        obj.remove("$schema");
        obj.remove("title");
        obj.remove("$defs");
        if !obj.contains_key("type") {
            obj.insert("type".into(), Value::String("object".into()));
        }
    }
    v
}
