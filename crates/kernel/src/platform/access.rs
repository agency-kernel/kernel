//! The operator decision point: the platform's own Cedar schema and policies (`operators.cedarschema`,
//! `operators.cedar`), apart from every tenant's. Anything but a clear allow is a deny: a role the schema does not
//! list, an action that does not apply to the area, a policy that does not load.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::str::FromStr;
use std::sync::LazyLock;

use cedar_policy::{
    Authorizer, Context, Decision, Entities, Entity, PolicySet, Request, RestrictedExpression,
    Schema, ValidationMode, Validator,
};

use crate::KernelError;
use crate::access::uid;

const SCHEMA: &str = include_str!("operators.cedarschema");
const POLICIES: &str = include_str!("operators.cedar");
/// Every area is one resource: the platform has one of each.
const AREA_ID: &str = "platform";

/// A platform area an operator acts on: a resource type of `operators.cedarschema`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Area(pub(crate) &'static str);

pub(crate) const OPERATORS: Area = Area("Operators");
pub(crate) const AUDIT: Area = Area("Audit");
pub(crate) const TENANTS: Area = Area("Tenants");
pub(crate) const VIEW: &str = "view";
/// The platform's values of the declared config keys.
pub(crate) const VALUES: Area = Area("Values");
pub(crate) const EDIT: &str = "edit";
/// Support grants: asking, deciding, ending, and reading under one.
pub(crate) const GRANTS: Area = Area("Grants");
pub(crate) const HEALTH: Area = Area("Health");
/// The packs the server runs and their candidates, with the upgrade dry run on one tenant's config.
pub(crate) const PACKS: Area = Area("Packs");
pub(crate) const REQUEST: &str = "request";
pub(crate) const COUNTERSIGN: &str = "countersign";
pub(crate) const END: &str = "end";
pub(crate) const READ: &str = "read";
/// Adds a tenant.
pub(crate) const CREATE: &str = "create";
/// Suspends a tenant or lets it back in.
pub(crate) const SET_STATUS: &str = "set_status";

struct Engine {
    schema: Schema,
    policies: PolicySet,
}

impl Engine {
    /// Strictly validated, like the tenant policies.
    fn new(schema: &str, policies: &str) -> Result<Self, KernelError> {
        let bad = |what: &str, e: String| KernelError::Config(format!("operator {what}: {e}"));
        let (schema, _) =
            Schema::from_cedarschema_str(schema).map_err(|e| bad("schema", e.to_string()))?;
        let policies = PolicySet::from_str(policies).map_err(|e| bad("policies", e.to_string()))?;
        let res = Validator::new(schema.clone()).validate(&policies, ValidationMode::Strict);
        if !res.validation_passed() {
            let errs: Vec<String> = res.validation_errors().map(|e| e.to_string()).collect();
            return Err(bad("policies", errs.join("; ")));
        }
        Ok(Self { schema, policies })
    }

    fn decide(&self, id: &str, role: &str, action: &str, area: &str) -> Option<bool> {
        let req = Request::new(
            uid("Operator", id).ok()?,
            uid("Action", action).ok()?,
            uid(area, AREA_ID).ok()?,
            Context::empty(),
            Some(&self.schema),
        )
        .ok()?;
        let role = RestrictedExpression::new_entity_uid(uid("OperatorRole", role).ok()?);
        let who = Entity::new(
            uid("Operator", id).ok()?,
            HashMap::from([("role".to_string(), role)]),
            HashSet::new(),
        )
        .ok()?;
        let ents = Entities::from_entities([who], Some(&self.schema)).ok()?;
        let r = Authorizer::new().is_authorized(&req, &self.policies, &ents);
        Some(r.decision() == Decision::Allow && r.diagnostics().errors().next().is_none())
    }

    /// Every action with the areas it applies to, read from the schema.
    fn actions(&self) -> BTreeSet<(String, String)> {
        let mut out = BTreeSet::new();
        for a in self.schema.actions() {
            for r in self.schema.resources_for_action(a).into_iter().flatten() {
                out.insert((r.to_string(), a.id().unescaped().to_string()));
            }
        }
        out
    }
}

static ENGINE: LazyLock<Result<Engine, KernelError>> =
    LazyLock::new(|| Engine::new(SCHEMA, POLICIES));

/// Whether `role` is an operator role: one the schema lists.
pub(crate) fn is_role(role: &str) -> bool {
    allowed("role", role, VIEW, OPERATORS)
}

/// May the operator `id`, holding `role`, do `action` on `area`?
pub(crate) fn allowed(id: &str, role: &str, action: &str, area: Area) -> bool {
    ENGINE
        .as_ref()
        .is_ok_and(|e| e.decide(id, role, action, area.0).unwrap_or(false))
}

/// The actions `role` holds per area (areas without any are absent): what the console shows, never what decides.
pub(crate) fn permits(id: &str, role: &str) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let Ok(e) = ENGINE.as_ref() else {
        return out;
    };
    for (area, action) in e.actions() {
        if e.decide(id, role, &action, &area).unwrap_or(false) {
            out.entry(area).or_default().push(action);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_policy_set_loads_and_each_role_views_the_operators() {
        assert!(ENGINE.is_ok(), "{:?}", ENGINE.as_ref().err());
        for role in ["platform_admin", "support", "read_only"] {
            assert!(allowed("o", role, VIEW, OPERATORS), "{role} views");
            let admin = role == "platform_admin";
            let want: &[&str] = match admin {
                true => &["countersign", "end", "request", "view"],
                false => &["view"],
            };
            assert_eq!(permits("o", role)["Operators"], want, "{role}");
        }
    }

    #[test]
    fn an_unknown_role_action_or_area_is_denied() {
        for (role, action, area) in [
            ("owner", VIEW, OPERATORS),
            ("", VIEW, OPERATORS),
            ("platform_admin", "erase", OPERATORS),
            ("platform_admin", VIEW, Area("Settings")),
        ] {
            assert!(
                !allowed("o", role, action, area),
                "operator access open to {role:?} {action} {area:?}"
            );
        }
        assert!(permits("o", "owner").is_empty());
    }

    #[test]
    fn a_policy_naming_an_unlisted_role_does_not_load() {
        let bad = POLICIES.replace("\"support\"", "\"supporter\"");
        assert!(
            Engine::new(SCHEMA, &bad).is_err(),
            "an unlisted role loaded"
        );
    }
}
