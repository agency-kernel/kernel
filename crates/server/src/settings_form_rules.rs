//! The check of an agency's form rules (ADR 033 decision 21, `kernel::agency_rules_check`): the kernel decides access and
//! what is wrong; this edge only parses the body and shapes the JSON.
use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::post;
use axum::{Json, Router};
use kernel::agency_rules_check::FormFor;
use kernel_api::{PortError, Reason};
use serde_json::{Value as J, json};

use crate::{Problem, Shared, ctx};

const RULES: &str = "rules";
const FORM: &str = "form";
const FORM_FOR: [&str; 2] = ["entity", "role"];

pub fn routes() -> Router<Shared> {
    Router::new().route("/v1/settings/form-rules/check", post(check))
}

fn invalid(code: &str, field: &str) -> Problem {
    Problem(PortError::Invalid(Reason::new(code).with("field", field)))
}

/// `{ "entity", "role" }`: whose form to answer with the rules in force.
fn form_for(of: J) -> Result<FormFor, Problem> {
    let J::Object(mut m) = of else {
        return Err(invalid("field.wrong_type", FORM));
    };
    let mut text = |f: &str| match m.remove(f) {
        Some(J::String(v)) => Ok(v),
        Some(_) => Err(invalid("field.wrong_type", f)),
        None => Err(invalid("field.missing", f)),
    };
    let [entity, role] = FORM_FOR;
    let (entity, role) = (text(entity)?, text(role)?);
    match m.keys().next() {
        Some(k) => Err(invalid("field.unknown", k)),
        None => Ok(FormFor { entity, role }),
    }
}

/// `{ "rules": [...] }`, or without them for the draft; `form` is optional. Each condition of a rule is its text or a tree.
async fn check(
    State(s): State<Shared>,
    h: HeaderMap,
    signed: Option<axum::Extension<crate::auth::SignedIn>>,
    Json(body): Json<J>,
) -> Result<Json<J>, Problem> {
    let c = ctx(&s, &h, signed.as_deref()).await?;
    let J::Object(mut m) = body else {
        return Err(invalid("field.wrong_type", RULES));
    };
    let set = m.remove(RULES).filter(|x| !x.is_null());
    let of = m.remove(FORM).filter(|x| !x.is_null());
    let of = of.map(form_for).transpose()?;
    if let Some(k) = m.keys().next() {
        return Err(invalid("field.unknown", k));
    }
    let d = s.kernel.check_form_rules(&c, set, of).await?;
    let conditions = d
        .conditions
        .iter()
        .map(|x| json!({ "rule": x.rule, "property": x.property, "text": x.text, "tree": x.tree }));
    let refusals = d.refusals.iter();
    let refusals = refusals.map(|r| json!({ "code": r.code, "params": r.params }));
    Ok(Json(json!({
        "rules": d.rules,
        "refusals": refusals.collect::<Vec<_>>(),
        "conditions": conditions.collect::<Vec<_>>(),
        "added": d.differs.added,
        "changed": d.differs.changed,
        "dropped": d.differs.removed,
        // The conditions as `/v1/meta` serves them, on what the role reads: a page tries answers with the form's own evaluator.
        "form": d.forms.map(|f| json!({
            "fields": f.fields, "inputs": f.inputs, "defaults": f.defaults, "settings": f.settings, "time_zone": f.time_zone,
        })),
    })))
}
