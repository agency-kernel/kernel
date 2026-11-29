//! Bulk commands over HTTP (planning step 6): the bulk form of the generic command route. `POST
//! /v1/bulk/{entity}/{command}` plans one job that runs the blueprint command on every item (`Kernel::bulk_submit`)
//! and answers it (202); `GET /v1/bulk/{entity}/jobs/{id}` answers its progress and per-item results, to the caller
//! who sent it only (`Kernel::bulk_status`). The entity is a blueprint's entity or table name, as on the command
//! route; module-only commands are refused here as there. No entity, command or limit is named here.
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use kernel_api::{BulkItem, BulkJob, PortError, Reason, Record, RecordId, Uuid, Value};
use manifest::Blueprint;
use serde_json::{Value as J, json};

use crate::records::replay_key;
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/bulk/{entity}/{command}", post(submit))
        .route("/v1/bulk/{entity}/jobs/{id}", get(status))
}

fn blueprint(s: &Shared, e: &str) -> Result<&'static Blueprint, Problem> {
    s.manifest
        .blueprint(e)
        .or_else(|| s.manifest.blueprint_for_table(e))
        .ok_or_else(|| {
            Problem(PortError::Invalid(
                Reason::new("entity.unknown").with("entity", e),
            ))
        })
}

fn bad_item(i: usize) -> Problem {
    Problem(PortError::Invalid(
        Reason::new("field.wrong_type")
            .with("field", "items")
            .with("item", i),
    ))
}

/// An object of the body as values the kernel types by the command's declarations and the table's columns, when
/// each item runs (a mistyped one is that item's refusal).
fn raw(j: Option<&J>, i: usize) -> Result<Record, Problem> {
    match j {
        None | Some(J::Null) => Ok(Record::new()),
        Some(J::Object(m)) => Ok(m
            .iter()
            .map(|(k, v)| (k.clone(), Value::Json(v.clone())))
            .collect()),
        Some(_) => Err(bad_item(i)),
    }
}

/// `{ "items": [ { "id", "inputs"?, "fields"? } ] }`.
fn items_of(body: &J) -> Result<Vec<BulkItem>, Problem> {
    let Some(items) = body.get("items").and_then(J::as_array) else {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", "items"),
        )));
    };
    items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let id = it
                .get("id")
                .and_then(J::as_str)
                .and_then(|s| Uuid::parse_str(s).ok())
                .ok_or_else(|| bad_item(i))?;
            if it.as_object().is_some_and(|o| {
                o.keys()
                    .any(|k| !["id", "inputs", "fields"].contains(&k.as_str()))
            }) {
                return Err(bad_item(i));
            }
            Ok(BulkItem {
                id: RecordId(id),
                inputs: raw(it.get("inputs"), i)?,
                fields: raw(it.get("fields"), i)?,
            })
        })
        .collect()
}

fn job_json(j: &BulkJob) -> J {
    let results: Vec<J> = j
        .results
        .iter()
        .map(|r| match &r.refused {
            None => json!({ "item": r.item, "id": r.id.0, "outcome": "ok" }),
            Some(why) => {
                let errors: Vec<J> = why
                    .clone()
                    .each()
                    .into_iter()
                    .map(|x| json!({ "code": x.code, "params": x.params }))
                    .collect();
                json!({ "item": r.item, "id": r.id.0, "outcome": "refused", "code": why.code,
                        "params": why.params, "errors": errors })
            }
        })
        .collect();
    json!({
        "id": j.id, "entity": j.entity, "command": j.command, "state": j.state,
        "total": j.total, "processed": j.results.len(), "results": results,
    })
}

async fn submit(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, cmd)): Path<(String, String)>,
    Json(body): Json<J>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = blueprint(&s, &e)?;
    s.edge_command(&b.table, &cmd)?;
    let items = items_of(&body)?;
    let key = replay_key(&h)?;
    let job = s
        .kernel
        .bulk_submit(&c, key.as_deref(), &b.table, &cmd, items)
        .await?;
    Ok((StatusCode::ACCEPTED, Json(job_json(&job))))
}

async fn status(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, id)): Path<(String, String)>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = blueprint(&s, &e)?;
    let id = Uuid::parse_str(&id).map_err(|_| Problem(PortError::NotFound))?;
    let job = s.kernel.bulk_status(&c, &b.table, id).await?;
    Ok(Json(job_json(&job)))
}
