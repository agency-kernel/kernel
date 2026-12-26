//! Bulk commands over HTTP (planning step 6): the bulk form of the generic command route. `POST
//! /v1/bulk/{entity}/{command}` plans one job that runs the blueprint command on every item (`Kernel::bulk_submit`)
//! and answers it (202); `GET /v1/bulk/{entity}/jobs/{id}` answers its progress and per-item results, to the caller
//! who sent it only (`Kernel::bulk_status`). The entity is a blueprint's entity or table name, as on the command
//! route; module-only commands are refused here as there. `?dry_run=true` previews: the same job, each item tried and
//! undone, its results what a real run would answer. No entity, command or limit is named here.
//!
//! `POST /v1/bulk/{entity}/create` (lane KD4, D18: CSV import), on an entity that declares no `create` command, makes
//! each item a new record: `{ "items": [ { "fields": {...} } ] }`, one outcome per item in item order (the row of the
//! file), each naming the record it made or every reason the single create would answer. An entity whose create is
//! a module's (`module_only`) is refused (by the kernel, as the records edge refuses it).
//!
//! `POST /v1/bulk/{entity}/update` (G-PCW-40), on an entity that declares no `update` command, writes each item's
//! `fields` as the single update of its record: `{ "items": [ { "id", "fields" } ] }`, with the update route's edge
//! fields checked here (`update.edge_fields`), a module's update refused by the kernel, and each item judged by the
//! kernel as the single update when it runs.
use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use kernel_api::{BulkItem, BulkJob, PortError, Reason, Record, RecordId, Uuid, Value};
use manifest::Blueprint;
use serde_json::{Value as J, json};

use crate::records::{DRY_RUN, dry_run_of, replay_key};
use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/bulk/{entity}/{command}", post(submit))
        .route("/v1/bulk/{entity}/jobs/{id}", get(status))
}

/// The blueprint the bulk route serves: by entity or table name (as the command route), then through the records
/// edge's own filter (`records::bp`: `generic_api` only, else `entity.unknown`), so the two never drift apart. A table
/// kept off the edge (a delegation, a report) is not written in bulk either (review of lane KD4's bulk create).
fn blueprint(s: &Shared, e: &str) -> Result<&'static Blueprint, Problem> {
    let entity = s
        .manifest
        .blueprint_for_table(e)
        .map_or(e, |b| b.entity.as_str());
    crate::records::bp(s, entity)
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

/// `{ "items": [ { "id", "inputs"?, "fields"? } ] }`; for a create, `{ "items": [ { "fields" } ] }` (the kernel
/// picks each new record's id); for an update, `{ "items": [ { "id", "fields" } ] }`.
fn items_of(body: &J, create: bool, update: bool) -> Result<Vec<BulkItem>, Problem> {
    let Some(items) = body.get("items").and_then(J::as_array) else {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.wrong_type").with("field", "items"),
        )));
    };
    items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let keys: &[&str] = if create {
                &["fields"]
            } else if update {
                &["id", "fields"]
            } else {
                &["id", "inputs", "fields"]
            };
            if !it.is_object()
                || it
                    .as_object()
                    .is_some_and(|o| o.keys().any(|k| !keys.contains(&k.as_str())))
            {
                return Err(bad_item(i));
            }
            let id = if create {
                Uuid::nil()
            } else {
                it.get("id")
                    .and_then(J::as_str)
                    .and_then(|s| Uuid::parse_str(s).ok())
                    .ok_or_else(|| bad_item(i))?
            };
            Ok(BulkItem {
                id: RecordId(id),
                inputs: raw(it.get("inputs"), i)?,
                fields: raw(it.get("fields"), i)?,
            })
        })
        .collect()
}

fn job_json(j: &BulkJob) -> J {
    // A previewed create made no record: its rows name none.
    let id = |r: &kernel_api::BulkResult| {
        (!(j.preview && j.command == kernel::BULK_CREATE)).then_some(r.id.0)
    };
    let results: Vec<J> = j
        .results
        .iter()
        .map(|r| match &r.refused {
            None => json!({ "item": r.item, "id": id(r), "outcome": "ok" }),
            Some(why) => {
                let errors: Vec<J> = why
                    .clone()
                    .each()
                    .into_iter()
                    .map(|x| json!({ "code": x.code, "params": x.params }))
                    .collect();
                json!({ "item": r.item, "id": id(r), "outcome": "refused", "code": why.code,
                        "params": why.params, "errors": errors })
            }
        })
        .collect();
    json!({
        "id": j.id, "entity": j.entity, "command": j.command, "state": j.state,
        "total": j.total, "preview": j.preview, "processed": j.results.len(), "results": results,
    })
}

async fn submit(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path((e, cmd)): Path<(String, String)>,
    Query(q): Query<BTreeMap<String, String>>,
    Json(body): Json<J>,
) -> Result<(StatusCode, Json<J>), Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let b = blueprint(&s, &e)?;
    let create = cmd == kernel::BULK_CREATE && !b.commands.contains_key(&cmd);
    let update = matches!(cmd.as_str(), kernel::BULK_UPDATE) && !b.commands.contains_key(&cmd);
    // A module's create or update (its own route, its own checks) is refused by the kernel (`Kernel::bulk_submit`),
    // whoever calls it; a module-only command is refused here as on the command route.
    if !create && !update {
        s.edge_command(&b.table, &cmd)?;
    }
    // A misspelt `dry_run` would write what the caller meant to try.
    if let Some(k) = q.keys().find(|k| k.as_str() != DRY_RUN) {
        return Err(Problem(PortError::Invalid(
            Reason::new("field.unknown").with("field", k.clone()),
        )));
    }
    let preview = dry_run_of(&q)?;
    let items = items_of(&body, create, update)?;
    if update {
        items
            .iter()
            .try_for_each(|i| crate::records::edge_fields(b, &i.fields))?;
    }
    let key = replay_key(&h)?;
    let job = s
        .kernel
        .bulk_submit(&c, key.as_deref(), &b.table, &cmd, items, preview)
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
