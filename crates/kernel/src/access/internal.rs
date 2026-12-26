//! ADR 004 field masks at the policy level: a policy whose condition reads a resource attribute mapped to an internal
//! field decides list membership, 404 against 200, the edit flag or the mask itself by a value the caller may not
//! see. Refused at load and at a tenant's publish:
//! - a forbid reading one, whatever its actions: what it leaves follows the hidden value;
//! - a permit for `view`, `edit` or `create` reading one, unless the same head is granted `view_internal` under the
//!   same condition (the policy names `view_internal` itself, or a permit of the same principal, resource and
//!   conditions does);
//! - a permit granting `view_internal` that reads one other than in a form binding the record to the caller
//!   (`resource.a == principal`, a role's own scope, children or units: `roles::bound_leaf`): `resource.a == "x"` or
//!   `resource has a` would turn null against a value into the answer.
//!
//! The tutoring pack's tutor policies (view, edit and view_internal on `resource.author == principal`) pass.
use std::collections::{BTreeMap, BTreeSet};

use cedar_policy::PolicySet;
use serde_json::Value;

use super::expr::{self, Expr};
use crate::KernelError;
use crate::catalog::Catalog;

/// Per Cedar entity type, the attributes mapped to an internal field of its table.
pub(crate) type InternalAttrs = BTreeMap<String, BTreeSet<String>>;

pub(crate) fn internal_attrs(cat: &Catalog) -> InternalAttrs {
    let mut out = InternalAttrs::new();
    for t in cat.tables() {
        let Some(a) = &t.access else { continue };
        let attrs: BTreeSet<String> = a
            .attrs
            .iter()
            .filter(|(_, at)| t.internal.contains(&at.column))
            .map(|(n, _)| n.to_string())
            .collect();
        if !attrs.is_empty() {
            out.insert(a.entity_type.to_string(), attrs);
        }
    }
    out
}

/// The resource attribute `e` reads directly (`resource.a`, `resource has a`), if it is such a read.
fn resource_read<'a>(e: &Expr<'a>) -> Option<&'a str> {
    match e {
        Expr::Attr(l, a) | Expr::Has(l, a) if l.is_var("resource") => Some(a),
        _ => None,
    }
}

/// The resource attributes `e` reads anywhere (walked by node kind: a record field named like a node is a field).
fn resource_reads(e: &Expr, out: &mut BTreeSet<String>) {
    if let Some(a) = resource_read(e) {
        out.insert(a.to_string());
    }
    e.children()
        .into_iter()
        .for_each(|c| resource_reads(c, out));
}

/// The actions a policy names (`None`: every action).
fn actions(p: &Value) -> Option<BTreeSet<String>> {
    let a = &p["action"];
    match a["op"].as_str() {
        Some("==") => Some(
            a["entity"]["id"]
                .as_str()
                .into_iter()
                .map(String::from)
                .collect(),
        ),
        Some("in") => Some(
            a["entities"]
                .as_array()
                .into_iter()
                .flatten()
                .chain(a.get("entity"))
                .filter_map(|e| e["id"].as_str().map(String::from))
                .collect(),
        ),
        _ => None,
    }
}

/// The first internal attribute `e` reads outside the forms that bind the record to the caller (as `role`). A
/// binding form is accepted at any depth (lesson rsp-9): whatever wraps it (`!`, `if`, `||`), the condition still
/// turns only on whether the record is the caller's own, never on the hidden value itself, so it reveals nothing the
/// caller does not already know.
fn unbound_read<'a>(
    e: &Expr,
    internal: &'a BTreeSet<String>,
    role: Option<&str>,
) -> Option<&'a String> {
    if super::roles::bound_leaf(e, role) {
        return None;
    }
    if let Some(a) = resource_read(e)
        && let Some(hit) = internal.iter().find(|i| i.as_str() == a)
    {
        return Some(hit);
    }
    e.children()
        .into_iter()
        .find_map(|c| unbound_read(c, internal, role))
}

/// See the module.
pub(crate) fn check_internal_reads(
    set: &PolicySet,
    internal: &InternalAttrs,
) -> Result<(), KernelError> {
    if internal.is_empty() {
        return Ok(());
    }
    let all: Vec<(String, Value)> = set
        .policies()
        .map(|p| {
            p.to_json()
                .map(|j| (p.id().to_string(), j))
                .map_err(|e| KernelError::Config(format!("cedar policy {}: {e}", p.id())))
        })
        .collect::<Result<_, _>>()?;
    let grants_internal = |p: &Value| actions(p).is_none_or(|a| a.contains("view_internal"));
    let is_forbid = |p: &Value| p["effect"].as_str() == Some("forbid");
    for (id, p) in &all {
        // The internal attributes of the entity types the policy may apply to.
        let attrs: BTreeSet<String> = match p["resource"]["entity_type"].as_str() {
            Some(t) => internal.get(t).cloned().unwrap_or_default(),
            None => internal.values().flatten().cloned().collect(),
        };
        if attrs.is_empty() {
            continue;
        }
        // An unknown shape refuses the set (fail closed), never walked around.
        let conditions = expr::conditions(p)
            .map_err(|e| KernelError::Config(format!("cedar policy {id}: {e}")))?;
        let mut reads = BTreeSet::new();
        for (_, b) in &conditions {
            resource_reads(b, &mut reads);
        }
        let Some(attr) = attrs.iter().find(|a| reads.contains(*a)) else {
            continue;
        };
        let refuse = |why: &str| {
            Err(KernelError::Config(format!(
                "cedar policy {id} reads resource.{attr}, an internal field, {why}: its answer would follow a \
                 value the caller may not see"
            )))
        };
        if is_forbid(p) {
            return refuse("in a forbid");
        }
        if grants_internal(p) {
            let role = super::roles::head_role(p);
            if conditions
                .iter()
                .any(|(_, b)| unbound_read(b, &attrs, role).is_some())
            {
                return refuse(
                    "in a view_internal grant other than as the caller's own (== principal, a role's scope, children or units)",
                );
            }
            continue;
        }
        let twin = all.iter().any(|(_, q)| {
            grants_internal(q)
                && !is_forbid(q)
                && q["principal"] == p["principal"]
                && q["resource"] == p["resource"]
                && q["conditions"] == p["conditions"]
        });
        if !twin {
            return refuse("without granting view_internal under the same condition");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::access::AccessEngine;

    const TUTOR: &str = "permit (principal in Role::\"tutor\", action in [Action::\"view\", Action::\"edit\", Action::\"view_internal\"], resource is ReportSection)";

    /// The pack loads (its tutor policies read the author and grant `view_internal` alike). A published set whose
    /// view policy reads the author without that grant is refused; with a twin granting it under the same
    /// condition, or naming it itself, it passes.
    #[test]
    fn a_policy_reading_an_internal_attribute_also_grants_view_internal() {
        let pack = manifest::tutoring();
        let engine = AccessEngine::builtin().expect("the pack's policies load");
        assert!(pack.policies.contains(TUTOR), "the tutor policy changed");
        let view_only = pack.policies.replacen(
            TUTOR,
            "permit (principal in Role::\"tutor\", action in [Action::\"view\", Action::\"edit\"], resource is ReportSection)",
            1,
        );
        let e = engine
            .with_policies(&view_only)
            .err()
            .expect("a view policy reading the author without view_internal");
        assert!(
            e.to_string()
                .contains("reads resource.author, an internal field"),
            "a policy reading an internal attribute is accepted: {e}"
        );
        // The same at load, from a pack with that policy.
        let mut m = pack.clone();
        m.policies = view_only.clone();
        assert!(
            AccessEngine::from_manifest(&m).is_err(),
            "a pack policy reading an internal attribute loads"
        );
        // A twin: the same head and condition granting view_internal.
        let twin = format!(
            "{view_only}\n@id(\"tutor-own-internal-twin\")\npermit (principal in Role::\"tutor\", action == Action::\"view_internal\", resource is ReportSection)\nwhen {{ resource.tenant == principal.tenant && resource.author == principal && resource.status != \"deleted\" }};\n"
        );
        engine
            .with_policies(&twin)
            .expect("a twin granting view_internal under the same condition");
    }

    /// A forbid reading an internal attribute is refused whatever its actions (what it leaves follows the hidden
    /// value); a view_internal grant reading one other than as the caller's own (`== principal`) is refused too.
    #[test]
    fn forbids_and_unbound_view_internal_conditions_read_no_internal_attribute() {
        let pack = manifest::tutoring();
        let engine = AccessEngine::builtin().unwrap();
        for (extra, needle) in [
            (
                "@id(\"probe\")\nforbid (principal in Role::\"parent\", action in [Action::\"view\", Action::\"view_internal\"], resource is ReportSection)\nwhen { resource.author == principal };\n",
                "in a forbid",
            ),
            (
                "@id(\"probe\")\npermit (principal in Role::\"manager\", action == Action::\"view_internal\", resource is ReportSection)\nwhen { resource.tenant == principal.tenant && resource.author != principal };\n",
                "in a view_internal grant other than as the caller's own",
            ),
        ] {
            let e = engine
                .with_policies(&format!("{}\n{extra}", pack.policies))
                .err()
                .unwrap_or_else(|| panic!("accepted: {extra}"));
            assert!(
                e.to_string().contains(needle),
                "a policy reading an internal attribute is accepted ({needle}): {e}"
            );
        }
    }
}
