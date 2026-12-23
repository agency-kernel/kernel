//! Database layer. `pub(crate)` only: no type from here appears in the kernel's public API.
pub(crate) mod numeric;
pub(crate) mod tx;

use std::error::Error as StdError;

use bytes::BytesMut;
use chrono::{DateTime, NaiveDate, Utc};
use deadpool_postgres::{Manager, ManagerConfig, Pool, RecyclingMethod};
use kernel_api::{Reason, Value};
use tokio_postgres::types::{IsNull, ToSql, Type, to_sql_checked};
use tokio_postgres::{NoTls, Row};
use uuid::Uuid;

use crate::catalog::{SqlType, Table};
use crate::{DbResult, KernelError};

/// A bound parameter. Every value reaches Postgres as a parameter, never spliced into SQL text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Param {
    Null,
    Uuid(Uuid),
    Text(String),
    Int8(i64),
    /// A decimal's canonical text, sent as NUMERIC (x-decimal-field).
    Numeric(String),
    Bool(bool),
    Time(DateTime<Utc>),
    Date(NaiveDate),
    Json(serde_json::Value),
    UuidArray(Vec<Uuid>),
    TextArray(Vec<String>),
    /// A file's bytes (kernel `files`).
    Bytes(Vec<u8>),
}

impl ToSql for Param {
    fn to_sql(
        &self,
        ty: &Type,
        out: &mut BytesMut,
    ) -> Result<IsNull, Box<dyn StdError + Sync + Send>> {
        // Inner `to_sql_checked` verifies the Postgres type, so a mismatch is an error, not garbage bytes.
        match self {
            Param::Null => Ok(IsNull::Yes),
            Param::Uuid(v) => v.to_sql_checked(ty, out),
            Param::Text(v) => v.to_sql_checked(ty, out),
            Param::Int8(v) => v.to_sql_checked(ty, out),
            Param::Numeric(v) => numeric::Numeric(v.clone()).to_sql_checked(ty, out),
            Param::Bool(v) => v.to_sql_checked(ty, out),
            Param::Time(v) => v.to_sql_checked(ty, out),
            Param::Date(v) => v.to_sql_checked(ty, out),
            Param::Json(v) => v.to_sql_checked(ty, out),
            Param::UuidArray(v) => v.to_sql_checked(ty, out),
            Param::TextArray(v) => v.to_sql_checked(ty, out),
            Param::Bytes(v) => v.to_sql_checked(ty, out),
        }
    }
    fn accepts(_: &Type) -> bool {
        true
    }
    to_sql_checked!();
}

/// Converts a module value to a parameter for a column, checking the type.
pub(crate) fn param_for(table: &Table, column: &str, v: &Value) -> Result<Param, KernelError> {
    let col = table
        .column(column)
        .ok_or_else(|| KernelError::Invalid(Reason::new("field.unknown").with("field", column)))?;
    Ok(match (col.ty, v) {
        (_, Value::Null) if col.nullable => Param::Null,
        (_, Value::Null) => {
            return Err(KernelError::Invalid(
                Reason::new("field.null_not_allowed").with("field", column),
            ));
        }
        (SqlType::Uuid, Value::Uuid(u)) => Param::Uuid(*u),
        (SqlType::Text, Value::Text(s)) => Param::Text(s.clone()),
        (SqlType::Int8, Value::Int(i)) => Param::Int8(*i),
        // Every writer (records, bulk, automations, modules) binds the canonical text: more decimals than the scale
        // are refused here, never rounded by the column (x-decimal-field).
        (SqlType::Numeric(scale), Value::Decimal(d)) => Param::Numeric(
            numeric::canonical(d, scale)
                .map_err(|e| KernelError::Invalid(numeric::reason(e, column, scale)))?,
        ),
        (SqlType::Bool, Value::Bool(b)) => Param::Bool(*b),
        (SqlType::Timestamptz, Value::Time(t)) => Param::Time(*t),
        (SqlType::Date, Value::Date(d)) => Param::Date(*d),
        (SqlType::Jsonb, Value::Json(j)) => Param::Json(j.clone()),
        (ty, _) => {
            return Err(KernelError::Invalid(
                Reason::new("field.wrong_type")
                    .with("field", column)
                    .with("expected", ty.sql()),
            ));
        }
    })
}

/// Reads a row produced by the builder (columns in catalog order).
pub(crate) fn decode(table: &Table, row: &Row) -> Result<kernel_api::Record, KernelError> {
    let mut r = kernel_api::Record::new();
    for (i, c) in table.columns.iter().enumerate() {
        r.insert(c.name.to_string(), value(row, i, c.ty)?);
    }
    Ok(r)
}

/// Column `i` of `row` read as a `ty` (null as `Value::Null`).
pub(crate) fn value(row: &Row, i: usize, ty: SqlType) -> Result<Value, KernelError> {
    let v = match ty {
        SqlType::Uuid => row.try_get::<_, Option<Uuid>>(i).db()?.map(Value::Uuid),
        SqlType::Text => row.try_get::<_, Option<String>>(i).db()?.map(Value::Text),
        SqlType::Int8 => row.try_get::<_, Option<i64>>(i).db()?.map(Value::Int),
        SqlType::Numeric(_) => row
            .try_get::<_, Option<numeric::Numeric>>(i)
            .db()?
            .map(|n| Value::Decimal(n.0)),
        SqlType::Bool => row.try_get::<_, Option<bool>>(i).db()?.map(Value::Bool),
        SqlType::Timestamptz => row
            .try_get::<_, Option<DateTime<Utc>>>(i)
            .db()?
            .map(Value::Time),
        SqlType::Date => row
            .try_get::<_, Option<NaiveDate>>(i)
            .db()?
            .map(Value::Date),
        SqlType::Jsonb => row
            .try_get::<_, Option<serde_json::Value>>(i)
            .db()?
            .map(Value::Json),
        // A file's bytes are never a record value (ADR 031): only `files` reads them, by name.
        SqlType::Bytea => None,
    };
    Ok(v.unwrap_or(Value::Null))
}

/// A transaction-mode friendly pool: nothing relies on session state, and `Fast` recycling does not reset it, so
/// the fail-closed policy (not a session reset) is what protects against leftovers.
pub(crate) fn pool(url: &str, size: usize) -> Result<Pool, KernelError> {
    let cfg: tokio_postgres::Config = url
        .parse()
        .map_err(|e| KernelError::Config(format!("database url: {e}")))?;
    let mc = ManagerConfig {
        recycling_method: RecyclingMethod::Fast,
    };
    let mgr = Manager::from_config(cfg, NoTls, mc);
    Pool::builder(mgr)
        .max_size(size)
        .build()
        .map_err(|e| KernelError::Config(format!("pool: {e}")))
}
