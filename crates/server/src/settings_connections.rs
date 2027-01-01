//! `/v1/settings/connections`: a tenant's provider connections (ADR 037 decision 3). `GET` lists every declared kind
//! with its connection and the providers on offer; `PUT /{kind}` chooses a provider, its settings and `off`. The
//! kernel decides access (the settings door), the provider, every setting and the state; a secret never travels
//! here (a secret key in settings is refused; credentials go through `/v1/settings/secrets`). `/{kind}/test` asks the
//! provider whether it accepts the account, `/{kind}/clear-failure` takes the failure off, `/{kind}/deliveries` lists
//! the newest messages without their recipient or text.
use std::collections::BTreeMap;

use axum::extract::{Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use kernel::connections::{ConnectionPut, ConnectionView, SettingValue};
use kernel_api::{PortError, Reason};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/settings/connections", get(list))
        .route("/v1/settings/connections/{kind}", put(set))
        .route("/v1/settings/connections/{kind}/test", post(test))
        .route("/v1/settings/connections/{kind}/clear-failure", post(clear))
        .route("/v1/settings/connections/{kind}/deliveries", get(log))
}

/// What a failure's code says, in each language of the pack: an admin reads what to correct, not a code.
fn words(s: &Shared, code: Option<&str>) -> J {
    let Some(code) = code else { return J::Null };
    let key = format!("reason.{code}");
    let m = s.manifest;
    let said = m
        .languages()
        .into_iter()
        .filter_map(|l| Some((l.to_string(), m.label_in(&key, Some(l))?.into())));
    J::Object(said.collect())
}

fn view_json(s: &Shared, v: &ConnectionView) -> J {
    json!({
        "kind": v.kind,
        "label": s.manifest.labels.get(&v.label).cloned().unwrap_or_else(|| v.label.clone()),
        "recipients": v.recipients,
        "providers": v.providers,
        "offers": v.offers,
        "confirm": v.confirm,
        "templates": v.templates,
        "provider": v.provider,
        "state": v.state,
        "version": v.version,
        "settings": v.settings,
        "last_failure": v.last_failure,
        "last_failure_words": words(s, v.last_failure.as_deref()),
        "changed_by": v.changed_by,
        "changed_at": v.changed_at,
    })
}

async fn list(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let items = s.kernel.connection_views(&c).await?;
    let items: Vec<J> = items.iter().map(|x| view_json(&s, x)).collect();
    Ok(Json(json!({ "items": items })))
}

fn invalid(r: Reason) -> Problem {
    Problem(PortError::Invalid(r))
}

fn wrong(field: &str) -> Problem {
    invalid(Reason::new("field.wrong_type").with("field", field))
}

/// `{ "provider": "<id>", "settings": { "<name>": text | integer | bool }, "off"?: bool, "reason"?: "<text>" }`,
/// nothing else; the reason goes to the audit log.
fn put_of(body: J) -> Result<(ConnectionPut, Option<String>), Problem> {
    let J::Object(mut m) = body else {
        return Err(wrong("body"));
    };
    if let Some(k) = m
        .keys()
        .find(|k| !["provider", "settings", "off", "reason"].contains(&k.as_str()))
    {
        return Err(invalid(
            Reason::new("field.unknown").with("field", k.as_str()),
        ));
    }
    let reason = crate::settings_secrets::take_reason(&mut m)?;
    let provider = match m.remove("provider") {
        Some(J::String(p)) => p,
        None | Some(J::Null) => {
            return Err(invalid(
                Reason::new("field.missing").with("field", "provider"),
            ));
        }
        Some(_) => return Err(wrong("provider")),
    };
    let off = match m.remove("off") {
        None | Some(J::Null) => None,
        Some(J::Bool(b)) => Some(b),
        Some(_) => return Err(wrong("off")),
    };
    let mut settings = BTreeMap::new();
    match m.remove("settings") {
        None | Some(J::Null) => {}
        Some(J::Object(o)) => {
            for (k, v) in o {
                let v = match v {
                    J::String(t) => SettingValue::Text(t),
                    J::Bool(b) => SettingValue::Bool(b),
                    J::Number(n) => SettingValue::Int(n.as_i64().ok_or_else(|| {
                        invalid(Reason::new("connection.bad_setting").with("setting", k.as_str()))
                    })?),
                    _ => {
                        return Err(invalid(
                            Reason::new("connection.bad_setting").with("setting", k.as_str()),
                        ));
                    }
                };
                settings.insert(k, v);
            }
        }
        Some(_) => return Err(wrong("settings")),
    }
    let put = ConnectionPut {
        provider,
        settings,
        off,
    };
    Ok((put, reason))
}

async fn set(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(kind): Path<String>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let (p, reason) = put_of(body)?;
    let v = s
        .kernel
        .change_connection(&c, &kind, p, reason.as_deref())
        .await?;
    Ok(Json(view_json(&s, &v)))
}

/// `{ connection, failure, failure_words }`: the connection after the test, the code of what failed (`null`: it passed)
/// and what it says in each language.
async fn test(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(kind): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let t = s.kernel.test_connection(&c, &kind).await?;
    Ok(Json(
        json!({ "connection": view_json(&s, &t.connection), "failure": t.failure, "failure_words": words(&s, t.failure.as_deref()) }),
    ))
}

async fn clear(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(kind): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let v = s.kernel.clear_connection_failure(&c, &kind).await?;
    Ok(Json(view_json(&s, &v)))
}

async fn log(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Path(kind): Path<String>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let page = s.kernel.connection_log(&c, &kind).await?;
    let items: Vec<J> = page.items.iter().map(|i| i.json()).collect();
    Ok(Json(json!({ "items": items, "more": page.more })))
}
