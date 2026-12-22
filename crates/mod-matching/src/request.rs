//! A matching request checked against the matcher's declared request fields (types, required, bounds, options):
//! unknown fields are refused, every value is typed before it reaches a filter or a mapping.
use chrono::NaiveDate;
use kernel_api::{PortError, PortResult, Reason, Uuid};
use manifest::{FieldType, InputDecl};
use serde_json::{Map, Value as J};

/// The code of every refusal here; `detail` says what is wrong.
const INVALID: &str = "matching.request_invalid";

fn refuse(field: &str, detail: &str) -> PortError {
    PortError::Invalid(
        Reason::new(INVALID)
            .with("field", field)
            .with("detail", detail),
    )
}

/// Checks `body` against `decls`. Absent optional fields stay absent.
pub fn check(decls: &[InputDecl], body: &J) -> PortResult<Map<String, J>> {
    let o = body.as_object().ok_or_else(|| refuse("", "object"))?;
    if let Some(k) = o.keys().find(|k| !decls.iter().any(|d| d.name == **k)) {
        return Err(refuse(k, "unknown"));
    }
    let mut out = Map::new();
    for d in decls {
        let v = o.get(&d.name).filter(|v| !v.is_null());
        let Some(v) = v else {
            if d.required {
                return Err(refuse(&d.name, "required"));
            }
            continue;
        };
        typed(d, v)?;
        out.insert(d.name.clone(), v.clone());
    }
    Ok(out)
}

fn typed(d: &InputDecl, v: &J) -> PortResult<()> {
    let n = d.name.as_str();
    match d.ty {
        FieldType::Uuid => {
            v.as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
                .ok_or_else(|| refuse(n, "uuid"))?;
        }
        FieldType::Date => {
            v.as_str()
                .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
                .ok_or_else(|| refuse(n, "date"))?;
        }
        FieldType::Text => {
            let s = v.as_str().ok_or_else(|| refuse(n, "text"))?;
            let len = s.chars().count() as i64;
            if d.min.is_some_and(|m| len < m) || d.max.is_some_and(|m| len > m) {
                return Err(refuse(n, "length"));
            }
            if !d.options.is_empty() && !d.options.iter().any(|o| o == s) {
                return Err(refuse(n, "option"));
            }
        }
        FieldType::Int => {
            let i = v.as_i64().ok_or_else(|| refuse(n, "int"))?;
            if d.min.is_some_and(|m| i < m) || d.max.is_some_and(|m| i > m) {
                return Err(refuse(n, "range"));
            }
        }
        FieldType::Bool => {
            v.as_bool().ok_or_else(|| refuse(n, "bool"))?;
        }
        FieldType::Timestamp | FieldType::Json | FieldType::Decimal | FieldType::File => {
            return Err(refuse(n, "type"));
        }
    }
    Ok(())
}
