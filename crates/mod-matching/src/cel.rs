//! Values between the record port, CEL and JSON: what scoring rules and field mappings read, and the typed field
//! values a mapping writes (by the target blueprint's field type).
use std::collections::HashMap;
use std::sync::Arc;

use cel_interpreter::{Context, Program, Value as Cel};
use kernel_api::{DateTime, NaiveDate, PortError, PortResult, Record, Utc, Uuid, Value};
use manifest::FieldType;
use serde_json::Value as J;

pub(crate) fn of_value(v: &Value) -> Cel {
    match v {
        Value::Null => Cel::Null,
        Value::Uuid(u) => Cel::String(Arc::new(u.to_string())),
        Value::Text(s) => Cel::String(Arc::new(s.clone())),
        Value::Int(i) => Cel::Int(*i),
        // A decimal compares as a double in rules (x-decimal-field); its canonical text parses.
        Value::Decimal(d) => Cel::Float(d.parse().unwrap_or_default()),
        Value::Bool(b) => Cel::Bool(*b),
        Value::Time(t) => Cel::Timestamp(t.fixed_offset()),
        Value::Date(d) => Cel::String(Arc::new(d.to_string())),
        Value::Json(j) => of_json(j),
    }
}

pub(crate) fn of_json(j: &J) -> Cel {
    match j {
        J::Null => Cel::Null,
        J::Bool(b) => Cel::Bool(*b),
        J::Number(n) => n
            .as_i64()
            .map(Cel::Int)
            .unwrap_or_else(|| Cel::Float(n.as_f64().unwrap_or(0.0))),
        J::String(s) => Cel::String(Arc::new(s.clone())),
        J::Array(a) => Cel::List(Arc::new(a.iter().map(of_json).collect())),
        J::Object(o) => {
            let m: HashMap<String, Cel> = o.iter().map(|(k, v)| (k.clone(), of_json(v))).collect();
            m.into()
        }
    }
}

pub(crate) fn of_record(r: &Record) -> Cel {
    let m: HashMap<String, Cel> = r.iter().map(|(k, v)| (k.clone(), of_value(v))).collect();
    m.into()
}

fn to_json(c: &Cel) -> J {
    match c {
        Cel::Null => J::Null,
        Cel::Bool(b) => (*b).into(),
        Cel::Int(i) => (*i).into(),
        Cel::UInt(u) => (*u).into(),
        Cel::Float(f) => serde_json::Number::from_f64(*f).map_or(J::Null, Into::into),
        Cel::String(s) => s.as_str().into(),
        Cel::List(l) => l.iter().map(to_json).collect(),
        Cel::Map(m) => m
            .map
            .iter()
            .map(|(k, v)| (k.to_string(), to_json(v)))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        Cel::Timestamp(t) => t.to_rfc3339().into(),
        other => format!("{other:?}").into(),
    }
}

/// Evaluates `src` with `vars`. Expressions were type-checked at load; an error here is a defect, never a silent
/// default.
pub(crate) fn eval(src: &str, vars: &[(&str, Cel)]) -> PortResult<Cel> {
    let p = Program::compile(src).map_err(|e| PortError::Internal(format!("cel {src}: {e}")))?;
    let mut c = Context::default();
    for (k, v) in vars {
        c.add_variable_from_value(k.to_string(), v.clone());
    }
    p.execute(&c)
        .map_err(|e| PortError::Internal(format!("cel {src}: {e}")))
}

pub(crate) fn holds(src: &str, vars: &[(&str, Cel)]) -> PortResult<bool> {
    match eval(src, vars)? {
        Cel::Bool(b) => Ok(b),
        other => Err(PortError::Internal(format!(
            "cel {src}: not a boolean: {other:?}"
        ))),
    }
}

fn bad(field: &str) -> PortError {
    PortError::Internal(format!("mapping of {field} gives a value of another type"))
}

/// A mapping's result as the value of a field of type `ty`.
pub(crate) fn field_value(field: &str, ty: FieldType, c: &Cel) -> PortResult<Value> {
    if matches!(c, Cel::Null) {
        return Ok(Value::Null);
    }
    Ok(match (ty, c) {
        (FieldType::Uuid, Cel::String(s)) => {
            Value::Uuid(Uuid::parse_str(s).map_err(|_| bad(field))?)
        }
        (FieldType::Text, Cel::String(s)) => Value::Text(s.to_string()),
        (FieldType::Date, Cel::String(s)) => {
            Value::Date(NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|_| bad(field))?)
        }
        (FieldType::Int, Cel::Int(i)) => Value::Int(*i),
        (FieldType::Bool, Cel::Bool(b)) => Value::Bool(*b),
        (FieldType::Timestamp, Cel::Timestamp(t)) => Value::Time(t.with_timezone(&Utc)),
        (FieldType::Json, other) => Value::Json(to_json(other)),
        _ => return Err(bad(field)),
    })
}

pub(crate) fn timestamp(t: DateTime<Utc>) -> Cel {
    Cel::Timestamp(t.fixed_offset())
}
