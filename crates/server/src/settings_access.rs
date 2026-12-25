//! Roles and access, read only (bo-roles-access): `GET /v1/settings/access` says what each role may do on each
//! entity type, and `GET /v1/settings/access/check` answers one role, entity type and action. The kernel decides
//! who may read it (the same Cedar `view` on the tenant's `Settings` as `GET /v1/settings`) and what each role may
//! do (`kernel::access_explain`, from the live policy set); this edge only words it, in the caller's locale
//! (`?locale=`, English otherwise), from `packs/core/i18n/access.<lang>.yaml`. Nothing here grants or writes.
use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::routing::get;
use axum::{Json, Router};
use kernel::access_explain::{AccessItem, AccessQuery, Clause};
use kernel_api::{PortError, Reason};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/v1/settings/access", get(read))
        .route("/v1/settings/access/check", get(check))
}

/// The wording keys this edge uses (a test checks that every language has each of them).
pub const WORDING: [&str; 27] = [
    "access.always",
    "access.never",
    "access.any",
    "access.now",
    "access.when",
    "access.and",
    "access.or",
    "access.except",
    "access.clause.in_scope",
    "access.clause.in_units",
    "access.clause.children",
    "access.clause.paired",
    "access.clause.groups",
    "access.clause.areas",
    "access.clause.is_self",
    "access.clause.not_self",
    "access.clause.eq",
    "access.clause.ne",
    "access.clause.lt",
    "access.clause.le",
    "access.clause.gt",
    "access.clause.ge",
    "access.clause.holds",
    "access.clause.lacks",
    "access.clause.is_set",
    "access.clause.is_unset",
    "access.clause.other",
];

struct Words<'a> {
    s: &'a Shared,
    locale: Option<&'a str>,
}

impl Words<'_> {
    /// `key`'s text with each `{name}` replaced; the key itself when it has no text (the wording test prevents it).
    fn say(&self, key: &str, args: &[(&str, &str)]) -> String {
        let mut t = self
            .s
            .manifest
            .label_in(key, self.locale)
            .map_or_else(|| key.to_string(), String::from);
        for (k, v) in args {
            t = t.replace(&format!("{{{k}}}"), v);
        }
        t
    }

    fn join(&self, key: &str, parts: Vec<String>) -> String {
        parts
            .into_iter()
            .reduce(|a, b| self.say(key, &[("a", &a), ("b", &b)]))
            .unwrap_or_default()
    }

    fn clause(&self, c: &Clause, role: &str) -> String {
        let f = |field: &str| field.trim_end_matches("_id").replace('_', " ");
        match c {
            Clause::InScope { field } => self.say(
                "access.clause.in_scope",
                &[("field", &f(field)), ("role", role)],
            ),
            Clause::InUnits { field } => self.say(
                "access.clause.in_units",
                &[("field", &f(field)), ("role", role)],
            ),
            Clause::Children { field } => {
                self.say("access.clause.children", &[("field", &f(field))])
            }
            Clause::Paired { field } => self.say(
                "access.clause.paired",
                &[("field", &f(field)), ("role", role)],
            ),
            Clause::Groups { field } => self.say(
                "access.clause.groups",
                &[("field", &f(field)), ("role", role)],
            ),
            Clause::Areas { field } => self.say(
                "access.clause.areas",
                &[("field", &f(field)), ("role", role)],
            ),
            Clause::TakesPart => self.say("access.clause.takes_part", &[]),
            Clause::IsSelf { field } => self.say("access.clause.is_self", &[("field", &f(field))]),
            Clause::NotSelf { field } => {
                self.say("access.clause.not_self", &[("field", &f(field))])
            }
            Clause::Compare { field, op, value } => {
                let v = match value {
                    J::String(s) => s.clone(),
                    other => other.to_string(),
                };
                self.say(
                    &format!("access.clause.{op}"),
                    &[("field", &f(field)), ("value", &v)],
                )
            }
            Clause::CompareNow { field, op } => {
                let now = self.say("access.now", &[]);
                self.say(
                    &format!("access.clause.{op}"),
                    &[("field", &f(field)), ("value", &now)],
                )
            }
            Clause::IsSet { field } => self.say("access.clause.is_set", &[("field", &f(field))]),
            Clause::IsUnset { field } => {
                self.say("access.clause.is_unset", &[("field", &f(field))])
            }
            Clause::Other { text } => {
                let now = self.say("access.now", &[]);
                self.say(
                    "access.clause.other",
                    &[("text", &text.replace("{now}", &now))],
                )
            }
        }
    }

    /// One alternative: its clauses joined with "and"; an empty one holds on every record.
    fn alternative(&self, alt: &[Clause], role: &str) -> String {
        if alt.is_empty() {
            return self.say("access.any", &[]);
        }
        self.join(
            "access.and",
            alt.iter().map(|c| self.clause(c, role)).collect(),
        )
    }

    fn alternatives(&self, alts: &[Vec<Clause>], role: &str) -> String {
        self.join(
            "access.or",
            alts.iter().map(|a| self.alternative(a, role)).collect(),
        )
    }

    fn sentence(&self, x: &AccessItem) -> String {
        match x.decision {
            "always" => self.say("access.always", &[]),
            "never" => self.say("access.never", &[]),
            _ => {
                let when = self.say(
                    "access.when",
                    &[("a", &self.alternatives(&x.when, &x.role))],
                );
                if x.unless.is_empty() {
                    when
                } else {
                    let unless = self.alternatives(&x.unless, &x.role);
                    self.say("access.except", &[("a", &when), ("b", &unless)])
                }
            }
        }
    }
}

fn item_json(w: &Words, x: &AccessItem) -> J {
    json!({
        "role": x.role,
        "entity": x.entity,
        "action": x.action,
        "decision": x.decision,
        "when": x.when,
        "unless": x.unless,
        "sentence": w.sentence(x),
    })
}

fn query(p: &BTreeMap<String, String>) -> AccessQuery {
    AccessQuery {
        role: p.get("role").cloned(),
        entity: p.get("entity").cloned(),
        action: p.get("action").cloned(),
    }
}

async fn read(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let d = s.kernel.access_explain(&c, &query(&p)).await?;
    let w = Words {
        s: &s,
        locale: p.get("locale").map(String::as_str),
    };
    let items: Vec<J> = d.items.iter().map(|x| item_json(&w, x)).collect();
    Ok(Json(json!({
        "roles": d.roles,
        "entities": d.entities,
        "actions": d.actions,
        "items": items,
    })))
}

/// One role, entity type and action, all three required: its decision, clauses and sentence.
async fn check(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Query(p): Query<BTreeMap<String, String>>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let q = query(&p);
    // The kernel decides access first: a reader without it gets the 403, whatever the query names.
    let d = s.kernel.access_explain(&c, &q).await?;
    for (name, v) in [
        ("role", &q.role),
        ("entity", &q.entity),
        ("action", &q.action),
    ] {
        if v.is_none() {
            return Err(Problem(PortError::Invalid(
                Reason::new("field.missing").with("field", name),
            )));
        }
    }
    let w = Words {
        s: &s,
        locale: p.get("locale").map(String::as_str),
    };
    // All three names are known (the kernel refuses an unknown one), so exactly one item answers.
    let x = d.items.first().ok_or(Problem(PortError::NotFound))?;
    Ok(Json(item_json(&w, x)))
}
