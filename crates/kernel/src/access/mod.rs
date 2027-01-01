//! Cedar access (ADR 004). One policy set drives list filters and record checks: typed partial evaluation with the
//! resource unknown gives residual policies; permits are OR-ed, forbids subtracted, and the result is rendered to an
//! SQL condition the query builder appends after the tenant predicate. RLS still applies underneath.
//!
//! One renderer, public: `Residual::to_sql` writes a residual into a query the kernel does not build (through an
//! `SqlTarget` that maps attributes to that query's columns), `Residual::to_text` shows it as readable text. The
//! kernel's own builders use the same renderer, so there is no second translator to drift (guard GR5).
mod expr;
mod internal;
mod render;
mod roles;
mod text;
mod translate;
mod words;

use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use cedar_policy::{
    Authorizer, Context, Decision, Entities, EntityId, EntityTypeName, EntityUid, PartialEntities,
    PartialEntityUid, PartialRequest, PolicySet, Request, RestrictedExpression, Schema,
    ValidationMode, Validator,
};
use kernel_api::{ActorId, TenantId};
use serde_json::{Value, json};
use uuid::Uuid;

pub(crate) use render::render;
pub use render::{ResidualSql, SqlColumn, SqlParam, SqlTarget};
pub(crate) use roles::unit_unlimited_roles;
pub(crate) use translate::Term;
pub use translate::{CmpOp, Cond, Operand, Residual};
use translate::{and, not, or, policy};
#[cfg(test)]
pub(crate) use translate::{policy as translate_policy, tr as translate_expr};
pub use words::{Clause, Explained, StandIns};

use crate::KernelError;
use crate::catalog::{AccessMap, Catalog};

/// The actions the kernel asks about. Code owns this vocabulary; agencies only compose roles from it.
/// `view_internal`: may read the fields a blueprint declares internal (`access.internal`) on a record.
/// `view_self`: may read the record's `access.self_view` fields as its own person (G6); granted by the self-profile
/// policies only, and still bound to `by` = the caller by the kernel.
/// `self_update`: may change the record's `access.self_update` fields as its own person (G6 self edit); granted by
/// the self policies only, bound to `by` = the caller acting as themself by the kernel, and only for an update that
/// sets nothing else.
/// `view_summary`: may read a record's `access.summary` fields only (G41), where `view` is not granted.
/// `view_guardian`: may read the record's `access.guardian_view` fields as a guardian of its person
/// (f-guardian-child); granted by a pack's guardian policies only, and still bound to `by` = one of the caller's
/// children by the kernel.
/// `guardian_update`: may change the record's `access.guardian_update` fields as a guardian of its person
/// (f-guardian-child); granted by a pack's guardian policies only, bound to `by` = one of the caller's children, acting
/// as themself, by the kernel, and only for an update that sets nothing else.
/// `view_contact`: may read the record's `access.contact_view` fields (how to reach its person) and nothing else of what is
/// internal (k-read-scopes).
/// `erase`: may ask that the record's person is erased, hold that and call it off (ADR 048); a pack gives it to its
/// administrators only.
pub const ACTIONS: [&str; 11] = [
    "view",
    "edit",
    "create",
    "view_internal",
    "view_self",
    "self_update",
    "view_summary",
    "view_guardian",
    "guardian_update",
    "view_contact",
    "erase",
];

/// The kernel entity type of a tenant's agency settings (not a record: the tenant-level config values).
pub const SETTINGS: &str = "Settings";
/// The signed-in person's inbox (`crate::inbox`): a kernel entity whose `owner` is the caller.
pub const INBOX: &str = "Inbox";
/// The signed-in person's popups (ADR 036), as [`INBOX`].
pub const POPUP: &str = "Popup";
/// The outside lookups of a tenant's forms (ADR 035 decision 9): a kernel entity, one per tenant.
pub const LOOKUP: &str = "Lookup";
/// The languages an agency offers in its apps (`crate::languages`): a kernel entity of the tenant.
pub const LANGUAGES: &str = "Languages";
/// Help (`crate::ui_overlays::help`): one per tenant; a pack says who reads it (`view`).
pub const HELP: &str = "Help";
/// The apps' crash reports and failed calls (`crate::diagnostics`): a kernel entity of the tenant its members send to.
pub const DIAGNOSTICS: &str = "Diagnostics";
/// The signed-in person's own preferences (`crate::user_prefs`): a kernel entity whose `owner` is the caller.
pub const PREFS: &str = "Prefs";
/// The caller's own push devices (ADR 045, `crate::push_devices`).
pub const DEVICES: &str = "Devices";
/// The caller's own account, as far as they may have it erased (ADR 048, `crate::erase`).
pub const ACCOUNT: &str = "Account";

/// What the policies may know about a principal. Comes from roles and relationships stored as tenant data.
///
/// A scope and a relationship set belong to a role: `scopes[role]` and `children[role]` are the unions over the
/// caller's memberships *with that role* only, never another role's. Policies read them as `Role::"<role>".scope`
/// and `Role::"<role>".children` (the role entity is built per request for this caller), and only under a head that
/// binds that role (`access::roles`), so a coordinator at one site who also holds a wider membership of another role
/// is a coordinator at that site only, and children listed on a staff membership are nobody's children as a parent.
/// There is no all-roles union in the policies; acting for someone (`Kernel::check_acting_for`) is role-independent
/// by design and reads `all_children`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrincipalInfo {
    pub roles: Vec<String>,
    pub scopes: BTreeMap<String, Vec<Uuid>>,
    pub children: BTreeMap<String, Vec<Uuid>>,
    /// The org units where the caller holds each role (their memberships' units, not what they manage): read as
    /// `Role::"<role>".units` under that role's own head, to tie a record to a role the caller holds there now.
    pub units: BTreeMap<String, Vec<Uuid>>,
    /// The other party (`to`) of the caller's live pairs in each role (a blueprint's `access.pairs`, G3), read per request
    /// from those records: `Role::"<role>".paired` under that role's own head.
    pub paired: BTreeMap<String, Vec<Uuid>>,
    /// The groups and the areas the caller's memberships of each role name (k-read-scopes): read as
    /// `Role::"<role>".groups` and `.areas` under that role's own head.
    pub groups: BTreeMap<String, Vec<Uuid>>,
    pub areas: BTreeMap<String, Vec<String>>,
    /// How far each role reads, as the agency lists it (`people.read_scopes`, `access.read_scopes`): words only the pack's policies know,
    /// read as `Role::"<role>".reads`. The same for every holder of the role; empty until a session read the setting.
    pub reads: BTreeMap<String, Vec<String>>,
    /// The kinds of record the agency keeps from each role (`access.hidden_types`), read as `Role::"<role>".hides`.
    pub hides: BTreeMap<String, Vec<Uuid>>,
    /// The rights staff gave the caller on a live record of theirs (`access.person_rights`, k-tutor-creates-pupil), per
    /// role that carries them: read as `Role::"<role>".rights` under that role's own head.
    pub rights: BTreeMap<String, Vec<String>>,
}

impl PrincipalInfo {
    /// One role with its scope and children (a single membership, a probe, a host directory entry).
    pub fn single(role: impl Into<String>, scope: Vec<Uuid>, children: Vec<Uuid>) -> Self {
        let role = role.into();
        Self {
            roles: vec![role.clone()],
            scopes: BTreeMap::from([(role.clone(), scope)]),
            children: BTreeMap::from([(role, children)]),
            ..Default::default()
        }
    }

    /// This caller holding `role` alone: every part of what the policies know of it, none of another role's.
    pub(crate) fn only(&self, role: &str) -> Self {
        fn of<T: Clone>(m: &BTreeMap<String, T>, role: &str) -> BTreeMap<String, T> {
            let held = m.get_key_value(role);
            held.map(|(k, v)| (k.clone(), v.clone()))
                .into_iter()
                .collect()
        }
        Self {
            roles: self.roles.iter().filter(|r| *r == role).cloned().collect(),
            scopes: of(&self.scopes, role),
            children: of(&self.children, role),
            units: of(&self.units, role),
            paired: of(&self.paired, role),
            groups: of(&self.groups, role),
            areas: of(&self.areas, role),
            reads: of(&self.reads, role),
            hides: of(&self.hides, role),
            rights: of(&self.rights, role),
        }
    }

    /// The org units `role` manages for this caller (empty when the role is not held or has no scope).
    pub fn scope_of(&self, role: &str) -> &[Uuid] {
        self.scopes.get(role).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The people `role` has legal authority for, for this caller (empty when the role is not held).
    pub fn children_of(&self, role: &str) -> &[Uuid] {
        self.children.get(role).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The org units where the caller holds `role` (empty when the role is not held).
    pub fn units_of(&self, role: &str) -> &[Uuid] {
        self.units.get(role).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The other party of the caller's live pairs as `role` (empty when the role is not held or has none).
    pub fn paired_of(&self, role: &str) -> &[Uuid] {
        self.paired.get(role).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The groups the caller's memberships of `role` name.
    pub fn groups_of(&self, role: &str) -> &[Uuid] {
        self.groups.get(role).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The areas the caller's memberships of `role` name.
    pub fn areas_of(&self, role: &str) -> &[String] {
        self.areas.get(role).map(Vec::as_slice).unwrap_or(&[])
    }

    /// How far `role` reads (empty: no further than its policies say without asking).
    pub fn reads_of(&self, role: &str) -> &[String] {
        self.reads.get(role).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Every child of every role the caller holds (acting for someone: role-independent by design).
    pub fn all_children(&self) -> BTreeSet<Uuid> {
        self.children.values().flatten().copied().collect()
    }
}

#[derive(Clone)]
pub struct AccessEngine {
    pub(crate) schema: Schema,
    pub(crate) policies: PolicySet,
    /// Per entity type, the attributes mapped to internal fields (ADR 004 field masks), checked in every set.
    pub(crate) internal: internal::InternalAttrs,
}

pub(crate) fn uid(ty: &str, id: &str) -> Result<EntityUid, KernelError> {
    let t = EntityTypeName::from_str(ty)
        .map_err(|e| KernelError::Config(format!("entity type {ty}: {e}")))?;
    Ok(EntityUid::from_type_name_and_id(t, EntityId::new(id)))
}

/// The Cedar type of an org unit (the principal's scope and units, a record's place).
pub(crate) const ORG_UNIT: &str = "OrgUnit";

fn ent(ty: &str, id: &str) -> Value {
    json!({"__entity": {"type": ty, "id": id}})
}

/// Entities TPE needs about the principal: the user with its roles, each role it holds with that role's own scope
/// and children (built for this request, so `Role::"x".scope` is this caller's scope as an `x`), and what they
/// reference.
pub(crate) fn principal_entities(tenant: TenantId, actor: ActorId, p: &PrincipalInfo) -> Value {
    let mut v = vec![
        json!({"uid": {"type": "Tenant", "id": tenant.to_string()}, "attrs": {}, "parents": []}),
    ];
    let mut units = BTreeSet::new();
    for r in &p.roles {
        let scope = p.scope_of(r);
        units.extend(scope.iter().copied());
        units.extend(p.units_of(r).iter().copied());
        v.push(json!({
            "uid": {"type": "Role", "id": r},
            "attrs": {
                "scope": scope.iter().map(|s| ent(ORG_UNIT, &s.to_string())).collect::<Vec<_>>(),
                "children": p.children_of(r).iter().map(|c| ent("User", &c.to_string())).collect::<Vec<_>>(),
                "units": p.units_of(r).iter().map(|u| ent("OrgUnit", &u.to_string())).collect::<Vec<_>>(),
                "paired": p.paired_of(r).iter().map(|c| ent("User", &c.to_string())).collect::<Vec<_>>(),
                "groups": p.groups_of(r).iter().map(|g| ent("Group", &g.to_string())).collect::<Vec<_>>(),
                "areas": p.areas_of(r),
                "reads": p.reads_of(r),
                "hides": p.hides.get(r).into_iter().flatten().map(|g| ent("Group", &g.to_string())).collect::<Vec<_>>(),
                "rights": p.rights.get(r).cloned().unwrap_or_default(),
            },
            "parents": [],
        }));
    }
    for s in units {
        v.push(
            json!({"uid": {"type": "OrgUnit", "id": s.to_string()}, "attrs": {}, "parents": []}),
        );
    }
    v.push(json!({
        "uid": {"type": "User", "id": actor.0.to_string()},
        "attrs": {
            "tenant": ent("Tenant", &tenant.to_string()),
        },
        "parents": p.roles.iter().map(|r| json!({"type": "Role", "id": r})).collect::<Vec<_>>(),
    }));
    Value::Array(v)
}

impl AccessEngine {
    /// Parses and strictly validates the policy set against the schema; a role's attributes are read only under
    /// that role's own head (`roles::check_role_attrs`).
    pub fn new(schema_src: &str, policies_src: &str) -> Result<Self, KernelError> {
        let (schema, _) = Schema::from_cedarschema_str(schema_src)
            .map_err(|e| KernelError::Config(format!("cedar schema: {e}")))?;
        let policies = PolicySet::from_str(policies_src)
            .map_err(|e| KernelError::Config(format!("cedar policies: {e}")))?;
        let res = Validator::new(schema.clone()).validate(&policies, ValidationMode::Strict);
        if !res.validation_passed() {
            let errs: Vec<String> = res.validation_errors().map(|e| e.to_string()).collect();
            return Err(KernelError::Config(format!(
                "cedar validation: {}",
                errs.join("; ")
            )));
        }
        roles::check_role_attrs(&policies)?;
        Ok(Self {
            schema,
            policies,
            internal: Default::default(),
        })
    }

    /// Parses without validation. Tests only: shows that SQL and Cedar agree even on policies strict validation
    /// would refuse (an optional attribute read without `has`), so the rendering is right on its own.
    #[cfg(test)]
    pub(crate) fn unvalidated(schema_src: &str, policies_src: &str) -> Result<Self, KernelError> {
        let (schema, _) = Schema::from_cedarschema_str(schema_src)
            .map_err(|e| KernelError::Config(format!("cedar schema: {e}")))?;
        let policies = PolicySet::from_str(policies_src)
            .map_err(|e| KernelError::Config(format!("cedar policies: {e}")))?;
        Ok(Self {
            schema,
            policies,
            internal: Default::default(),
        })
    }

    /// Residual of the whole policy set with the principal and action left out (every policy treated as a
    /// residual). Tests only: for policies whose heads are unconstrained and whose bodies only name the resource
    /// and literals, this is exactly what the SQL must match, without going through TPE (which needs validated
    /// policies).
    #[cfg(test)]
    pub(crate) fn residual_without_tpe(&self, map: &AccessMap) -> Result<Residual, KernelError> {
        let cedar = |e: &dyn std::fmt::Display| KernelError::AccessShape(format!("cedar: {e}"));
        let (mut permits, mut forbids) = (Term::Bool(false), Term::Bool(false));
        let mut shapes = BTreeSet::new();
        for pol in self.policies.policies() {
            let js = pol.to_json().map_err(|e| cedar(&e))?;
            let c = policy(&js, map, &mut shapes)?;
            match js["effect"].as_str() {
                Some("forbid") => forbids = or(forbids, c)?,
                _ => permits = or(permits, c)?,
            }
        }
        Ok(match and(permits, not(forbids)?)? {
            Term::Bool(true) => Residual::Always,
            Term::Bool(false) => Residual::Never,
            Term::Cond(c) => Residual::Conditional(c),
            other => {
                return Err(KernelError::AccessShape(format!(
                    "not a condition: {other:?}"
                )));
            }
        })
    }

    /// The tutoring pack's generated schema and default policies.
    pub fn builtin() -> Result<Self, KernelError> {
        Self::from_manifest(manifest::tutoring())
    }

    /// Schema generated from the pack's blueprints, with the pack's default policies.
    pub fn from_manifest(m: &manifest::Manifest) -> Result<Self, KernelError> {
        let cat = Catalog::from_manifest(m);
        let mut e = Self::new(&crate::schema::cedar_schema(&cat), &m.policies)?;
        e.internal = internal::internal_attrs(&cat);
        internal::check_internal_reads(&e.policies, &e.internal)?;
        Ok(e)
    }

    /// Same schema, another policy set (a tenant's published one). Validated strictly like the default, with the
    /// same role-attribute check.
    pub fn with_policies(&self, policies_src: &str) -> Result<Self, KernelError> {
        let policies = PolicySet::from_str(policies_src)
            .map_err(|e| KernelError::Config(format!("cedar policies: {e}")))?;
        self.validated(policies)
    }

    /// This set with a tenant's overlay added (ADR 004): one set, validated as a whole like a published one, so a
    /// pack fix reaches the tenant and the overlay is untouched. Policy ids never collide: Cedar renames a duplicate.
    pub fn with_overlay(&self, overlay_src: &str) -> Result<Self, KernelError> {
        let extra = PolicySet::from_str(overlay_src)
            .map_err(|e| KernelError::Config(format!("cedar overlay: {e}")))?;
        let mut policies = self.policies.clone();
        policies
            .merge(&extra, true)
            .map_err(|e| KernelError::Config(format!("cedar overlay: {e}")))?;
        // Strict validation holds each policy on its own and this set's were validated when it was made, so only the
        // overlay's are validated again (#722); the role and internal-read checks still read the whole union.
        self.validated_with(policies, &extra)
    }

    fn validated(&self, policies: PolicySet) -> Result<Self, KernelError> {
        let all = policies.clone();
        self.validated_with(policies, &all)
    }

    /// `policies`, with `new` (the policies of it not validated yet) held to strict validation, and the whole set to
    /// the role-attribute and internal-read checks.
    fn validated_with(&self, policies: PolicySet, new: &PolicySet) -> Result<Self, KernelError> {
        let res = Validator::new(self.schema.clone()).validate(new, ValidationMode::Strict);
        if !res.validation_passed() {
            let errs: Vec<String> = res.validation_errors().map(|e| e.to_string()).collect();
            return Err(KernelError::Config(format!(
                "cedar validation: {}",
                errs.join("; ")
            )));
        }
        roles::check_role_attrs(&policies)?;
        internal::check_internal_reads(&policies, &self.internal)?;
        Ok(Self {
            schema: self.schema.clone(),
            policies,
            internal: self.internal.clone(),
        })
    }

    /// Residual condition for `principal` doing `action` on any resource of `map`'s entity type at time `now`.
    pub fn residual(
        &self,
        map: &AccessMap,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        action: &str,
        now: i64,
    ) -> Result<Residual, KernelError> {
        self.residual_with_shapes(map, tenant, actor, p, action, now)
            .map(|(r, _)| r)
    }

    pub(crate) fn residual_with_shapes(
        &self,
        map: &AccessMap,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        action: &str,
        now: i64,
    ) -> Result<(Residual, BTreeSet<String>), KernelError> {
        if !ACTIONS.contains(&action) {
            return Err(KernelError::AccessShape(format!("unknown action {action}")));
        }
        let cedar = |e: &dyn std::fmt::Display| KernelError::AccessShape(format!("cedar: {e}"));
        let ctx = Context::from_pairs([("now".to_string(), RestrictedExpression::new_long(now))])
            .map_err(|e| cedar(&e))?;
        let rtype = EntityTypeName::from_str(map.entity_type).map_err(|e| cedar(&e))?;
        let req = PartialRequest::new(
            PartialEntityUid::from_concrete(uid("User", &actor.0.to_string())?),
            uid("Action", action)?,
            PartialEntityUid::new(rtype, None),
            Some(ctx),
            &self.schema,
        )
        .map_err(|e| cedar(&e))?;
        let pents =
            PartialEntities::from_json_value(principal_entities(tenant, actor, p), &self.schema)
                .map_err(|e| cedar(&e))?;
        let resp = self
            .policies
            .tpe(&req, &pents, &self.schema)
            .map_err(|e| cedar(&e))?;
        let mut shapes = BTreeSet::new();
        if let Some(d) = resp.decision() {
            return Ok((
                if d == Decision::Allow {
                    Residual::Always
                } else {
                    Residual::Never
                },
                shapes,
            ));
        }
        let mut permits = Term::Bool(resp.true_permits().next().is_some());
        let mut forbids = Term::Bool(resp.true_forbids().next().is_some());
        for pol in resp.residual_policies() {
            let js = pol.to_json().map_err(|e| cedar(&e))?;
            let c = policy(&js, map, &mut shapes)?;
            match js["effect"].as_str() {
                Some("forbid") => forbids = or(forbids, c)?,
                Some("permit") => permits = or(permits, c)?,
                other => return Err(KernelError::AccessShape(format!("effect {other:?}"))),
            }
        }
        let r = match and(permits, not(forbids)?)? {
            Term::Bool(true) => Residual::Always,
            Term::Bool(false) => Residual::Never,
            Term::Cond(c) => Residual::Conditional(c),
            other => {
                return Err(KernelError::AccessShape(format!(
                    "not a condition: {other:?}"
                )));
            }
        };
        Ok((r, shapes))
    }

    /// The decision for `principal` doing `action` on the tenant's agency settings (the kernel entity
    /// `Settings`, id the tenant): its attributes are the tenant and `editors`, the roles the declared key
    /// `admin.roles` lists, so a pack's policy can say "the listed roles edit" without naming them. Anything but
    /// a clear allow (an error, a policy that cannot be evaluated) is a deny: fail closed.
    pub(crate) fn settings_allowed(
        &self,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        editors: &[String],
        action: &str,
        now: i64,
    ) -> bool {
        if !ACTIONS.contains(&action) {
            return false;
        }
        let attrs = json!({
            "tenant": ent("Tenant", &tenant.to_string()),
            "editors": editors.iter().map(|r| ent("Role", r)).collect::<Vec<_>>(),
        });
        self.kernel_entity_allowed(
            tenant,
            actor,
            p,
            action,
            now,
            SETTINGS,
            &tenant.to_string(),
            attrs,
        )
    }

    /// One decision on a kernel entity (`Settings`, `Inbox`, `Lookup`): `principal` doing `action` on the entity `kind`/`id`
    /// with `attrs`. Anything but a clear allow (an error, a policy that cannot be evaluated) is a deny: fail closed.
    #[allow(clippy::too_many_arguments)]
    fn kernel_entity_allowed(
        &self,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        action: &str,
        now: i64,
        kind: &str,
        id: &str,
        attrs: Value,
    ) -> bool {
        let decide = || -> Option<bool> {
            let ctx =
                Context::from_pairs([("now".to_string(), RestrictedExpression::new_long(now))])
                    .ok()?;
            let req = Request::new(
                uid("User", &actor.0.to_string()).ok()?,
                uid("Action", action).ok()?,
                uid(kind, id).ok()?,
                ctx,
                Some(&self.schema),
            )
            .ok()?;
            let mut ents = match principal_entities(tenant, actor, p) {
                Value::Array(v) => v,
                _ => return None,
            };
            ents.push(json!({"uid": {"type": kind, "id": id}, "attrs": attrs, "parents": []}));
            let ents = Entities::from_json_value(Value::Array(ents), Some(&self.schema)).ok()?;
            let resp = Authorizer::new().is_authorized(&req, &self.policies, &ents);
            Some(resp.decision() == Decision::Allow && resp.diagnostics().errors().next().is_none())
        };
        decide().unwrap_or(false)
    }

    /// The decision for `principal` doing `action` on their own inbox: see [`Self::own_allowed`].
    pub(crate) fn inbox_allowed(
        &self,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        action: &str,
        now: i64,
    ) -> bool {
        self.own_allowed(INBOX, tenant, actor, p, action, now)
    }

    /// The decision for `principal` doing `action` on what is theirs alone (the kernel entities `Inbox` and `Popup`,
    /// id the caller, attributes the tenant and `owner`, the caller): a pack's policy says who has one with
    /// `resource.owner == principal`, as for a post-it. Anything but a clear allow is a deny: fail closed.
    pub(crate) fn own_allowed(
        &self,
        kind: &str,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        action: &str,
        now: i64,
    ) -> bool {
        if !ACTIONS.contains(&action) {
            return false;
        }
        let attrs = json!({
            "tenant": ent("Tenant", &tenant.to_string()),
            "owner": ent("User", &actor.0.to_string()),
        });
        self.kernel_entity_allowed(
            tenant,
            actor,
            p,
            action,
            now,
            kind,
            &actor.0.to_string(),
            attrs,
        )
    }

    /// Cedar `action` (`view` to read, `edit` to change) on the caller's own `Prefs` (attributes: the tenant and
    /// the caller as owner). Anything but a clear allow is a deny.
    pub(crate) fn prefs_allowed(
        &self,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        action: &str,
        now: i64,
    ) -> bool {
        if !ACTIONS.contains(&action) {
            return false;
        }
        let attrs = json!({
            "tenant": ent("Tenant", &tenant.to_string()),
            "owner": ent("User", &actor.0.to_string()),
        });
        self.kernel_entity_allowed(
            tenant,
            actor,
            p,
            action,
            now,
            PREFS,
            &actor.0.to_string(),
            attrs,
        )
    }

    /// Cedar `action` (`view` to read, `edit` to change) on the caller's own `Devices` (attributes: the tenant and
    /// the caller as owner, ADR 045). Anything but a clear allow is a deny.
    pub(crate) fn devices_allowed(
        &self,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        action: &str,
        now: i64,
    ) -> bool {
        if !ACTIONS.contains(&action) {
            return false;
        }
        let attrs = json!({
            "tenant": ent("Tenant", &tenant.to_string()),
            "owner": ent("User", &actor.0.to_string()),
        });
        let id = actor.0.to_string();
        self.kernel_entity_allowed(tenant, actor, p, action, now, DEVICES, &id, attrs)
    }

    /// Cedar `action` (`view` to read, `edit` to ask and call off) on the caller's own `Account` (attributes: the tenant
    /// and the caller as owner, ADR 048). Anything but a clear allow is a deny.
    pub(crate) fn account_allowed(
        &self,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        action: &str,
        now: i64,
    ) -> bool {
        if !ACTIONS.contains(&action) {
            return false;
        }
        let id = actor.0.to_string();
        let attrs = json!({
            "tenant": ent("Tenant", &tenant.to_string()),
            "owner": ent("User", &id),
        });
        self.kernel_entity_allowed(tenant, actor, p, action, now, ACCOUNT, &id, attrs)
    }

    /// May `principal` ask the outside lookups (`view` on the kernel entity `Lookup` of their tenant)? Anything but a
    /// clear allow is a deny: fail closed.
    pub(crate) fn lookup_allowed(
        &self,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        now: i64,
    ) -> bool {
        let id = tenant.to_string();
        let attrs = json!({ "tenant": ent("Tenant", &id) });
        self.kernel_entity_allowed(tenant, actor, p, "view", now, LOOKUP, &id, attrs)
    }

    /// Cedar `view` on the tenant's `Languages` (attributes: the tenant). Anything but a clear allow is a deny.
    pub(crate) fn languages_allowed(
        &self,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        now: i64,
    ) -> bool {
        let attrs = json!({ "tenant": ent("Tenant", &tenant.to_string()) });
        self.kernel_entity_allowed(
            tenant,
            actor,
            p,
            "view",
            now,
            LANGUAGES,
            &tenant.to_string(),
            attrs,
        )
    }

    /// The decision for `principal` reading the tenant's help (the kernel entity `Help`, id and attribute the tenant):
    /// a pack's policy says who has help. Anything but a clear allow is a deny: fail closed.
    pub(crate) fn help_allowed(
        &self,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        action: &str,
        now: i64,
    ) -> bool {
        if !ACTIONS.contains(&action) {
            return false;
        }
        let attrs = json!({ "tenant": ent("Tenant", &tenant.to_string()) });
        self.kernel_entity_allowed(
            tenant,
            actor,
            p,
            action,
            now,
            HELP,
            &tenant.to_string(),
            attrs,
        )
    }

    /// Cedar `create` on the tenant's `Diagnostics` (attributes: the tenant). Anything but a clear allow is a deny.
    pub(crate) fn diagnostics_allowed(
        &self,
        tenant: TenantId,
        actor: ActorId,
        p: &PrincipalInfo,
        now: i64,
    ) -> bool {
        let attrs = json!({ "tenant": ent("Tenant", &tenant.to_string()) });
        self.kernel_entity_allowed(
            tenant,
            actor,
            p,
            "create",
            now,
            DIAGNOSTICS,
            &tenant.to_string(),
            attrs,
        )
    }

    /// Publish-time check (ADR 004): every exposed table and action must translate for each probe principal.
    /// A role whose residuals contain a shape the translator does not know is rejected here, before it is live.
    pub fn check_publishable(
        &self,
        catalog: &Catalog,
        probes: &[PrincipalInfo],
        now: i64,
    ) -> Result<(), KernelError> {
        self.check_publishable_on(catalog, probes, now, None)
    }

    /// [`Self::check_publishable`] on the exposed tables whose entity type is one of `only.0` and the actions of
    /// `only.1`, every probe; `None` checks every table and action. For a tenant's overlay (ADR 004 (a)): its policies
    /// each name one action and one entity type in their scope, so the residual of any other table or action is the
    /// pack's own, held by the publish of a whole set (`replace`) and, in an upgrade, by the candidate's own check
    /// ([`crate::pack_upgrade::pack_access`]).
    pub fn check_publishable_on(
        &self,
        catalog: &Catalog,
        probes: &[PrincipalInfo],
        now: i64,
        only: Option<(&BTreeSet<String>, &BTreeSet<String>)>,
    ) -> Result<(), KernelError> {
        let (tenant, actor) = (TenantId(Uuid::nil()), ActorId(Uuid::nil()));
        for t in catalog.tables().filter(|t| t.exposed) {
            let map = t
                .access
                .as_ref()
                .ok_or_else(|| KernelError::Config(format!("{} has no access map", t.name)))?;
            if only.is_some_and(|(types, _)| !types.contains(map.entity_type)) {
                continue;
            }
            for p in probes {
                for a in ACTIONS {
                    if only.is_some_and(|(_, actions)| !actions.contains(a)) {
                        continue;
                    }
                    self.residual(map, tenant, actor, p, a, now)?;
                }
            }
        }
        Ok(())
    }
}

/// The mask of a `self_view` field (G6): shown where the reader may `view_internal` the row, or may `view_self` it (the
/// self-profile policies only, never the union of every `view` grant) and is the person its `by` attribute names. A row whose person is unset (NULL) shows the field only under
/// `view_internal`.
pub(crate) fn self_or_internal(
    t: &crate::catalog::Table,
    by: &str,
    actor: ActorId,
    internal: Residual,
    view_self: Residual,
) -> Result<Residual, KernelError> {
    person_or_internal(t, by, vec![actor.0], internal, view_self)
}

/// The mask of a `guardian_view` field (f-guardian-child): shown where the reader may `view_internal` the row, or may
/// `view_guardian` it (a pack's guardian policies only) and its `by` attribute names one of `children`, the caller's
/// (`PrincipalInfo::all_children`). A caller with no children reads them under `view_internal` only.
pub(crate) fn guardian_or_internal(
    t: &crate::catalog::Table,
    by: &str,
    children: &BTreeSet<Uuid>,
    internal: Residual,
    view_guardian: Residual,
) -> Result<Residual, KernelError> {
    if children.is_empty() {
        return Ok(internal);
    }
    person_or_internal(
        t,
        by,
        children.iter().copied().collect(),
        internal,
        view_guardian,
    )
}

/// `internal` OR (`grant` AND the `by` attribute is one of `people`).
fn person_or_internal(
    t: &crate::catalog::Table,
    by: &str,
    people: Vec<Uuid>,
    internal: Residual,
    view_self: Residual,
) -> Result<Residual, KernelError> {
    let map = t.access.as_ref().ok_or(KernelError::Forbidden)?;
    let attr = map
        .attrs
        .get(by)
        .ok_or_else(|| KernelError::Config(format!("self_view: {by} is not an access attribute")))?
        .clone();
    let own = Cond::Applies(Box::new(Cond::AnyOf {
        attr,
        ids: people.iter().map(Uuid::to_string).collect(),
    }));
    let own = match view_self {
        Residual::Never => return Ok(internal),
        Residual::Always => own,
        Residual::Conditional(v) => Cond::And(Box::new(v), Box::new(own)),
    };
    Ok(match internal {
        Residual::Always => Residual::Always,
        Residual::Never => Residual::Conditional(own),
        Residual::Conditional(i) => Residual::Conditional(Cond::Or(Box::new(i), Box::new(own))),
    })
}

/// `a` OR `b`: the rows either residual allows (G41: `view` widened by `view_summary`).
pub(crate) fn either(a: Residual, b: Residual) -> Residual {
    match (a, b) {
        (Residual::Always, _) | (_, Residual::Always) => Residual::Always,
        (Residual::Never, x) | (x, Residual::Never) => x,
        (Residual::Conditional(x), Residual::Conditional(y)) => {
            Residual::Conditional(Cond::Or(Box::new(x), Box::new(y)))
        }
    }
}

/// `a` AND `b`: the rows both residuals allow.
pub(crate) fn both(a: Residual, b: Residual) -> Residual {
    match (a, b) {
        (Residual::Never, _) | (_, Residual::Never) => Residual::Never,
        (Residual::Always, x) | (x, Residual::Always) => x,
        (Residual::Conditional(x), Residual::Conditional(y)) => {
            Residual::Conditional(Cond::And(Box::new(x), Box::new(y)))
        }
    }
}

/// The rows whose `column` holds no value.
pub(crate) fn unset(column: &'static str) -> Residual {
    Residual::Conditional(Cond::Unset { column })
}

/// The rows whose multiple choice `column` holds `value`, or nothing at all when `unset`.
pub(crate) fn has_option(column: &'static str, value: &str, unset: bool) -> Residual {
    Residual::Conditional(Cond::Option {
        column,
        value: value.to_string(),
        unset,
    })
}

/// The rows [`has_option`] leaves out.
pub(crate) fn lacks_option(column: &'static str, value: &str, unset: bool) -> Residual {
    Residual::Conditional(Cond::Not(Box::new(Cond::Option {
        column,
        value: value.to_string(),
        unset,
    })))
}

/// The rows whose `column` names a row of `parent` that `r` allows.
pub(crate) fn of_parent(
    column: &'static str,
    parent: &crate::catalog::Table,
    r: Residual,
) -> Residual {
    match r {
        Residual::Conditional(c) => Residual::Conditional(Cond::Parent {
            column,
            table: parent.name,
            id: parent.id_column,
            tenant: parent.tenant_column,
            inner: Box::new(c),
        }),
        all_or_none => all_or_none,
    }
}

/// `view` narrowed to the rows whose person attribute `by` (a `User` attribute) is `actor` (G86 "mine").
pub(crate) fn own_rows(
    t: &crate::catalog::Table,
    by: &str,
    actor: ActorId,
    view: Residual,
) -> Result<Residual, KernelError> {
    let map = t.access.as_ref().ok_or(KernelError::Forbidden)?;
    let attr = map
        .attrs
        .get(by)
        .ok_or_else(|| KernelError::Config(format!("self: {by} is not an access attribute")))?
        .clone();
    let own = Cond::Applies(Box::new(Cond::AnyOf {
        attr,
        ids: vec![actor.0.to_string()],
    }));
    Ok(match view {
        Residual::Never => Residual::Never,
        Residual::Always => Residual::Conditional(own),
        Residual::Conditional(v) => Residual::Conditional(Cond::And(Box::new(v), Box::new(own))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A caller seen as one role keeps all that role has, its reach included, and nothing of another's.
    #[test]
    fn one_role_alone_is_that_role_whole() {
        let (one, two) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let ids = |held: &[(&str, Uuid)]| -> BTreeMap<String, Vec<Uuid>> {
            held.iter()
                .map(|(r, u)| (r.to_string(), vec![*u]))
                .collect()
        };
        let words = |held: &[(&str, &str)]| -> BTreeMap<String, Vec<String>> {
            held.iter()
                .map(|(r, w)| (r.to_string(), vec![w.to_string()]))
                .collect()
        };
        let info = |i: &[(&str, Uuid)], w: &[(&str, &str)]| PrincipalInfo {
            roles: i.iter().map(|(r, _)| r.to_string()).collect(),
            scopes: ids(i),
            children: ids(i),
            units: ids(i),
            paired: ids(i),
            groups: ids(i),
            areas: words(w),
            reads: words(w),
            hides: ids(i),
            rights: words(w),
        };
        let both = info(&[("a", one), ("b", two)], &[("a", "site"), ("b", "all")]);
        assert_eq!(both.only("a"), info(&[("a", one)], &[("a", "site")]));
        assert_eq!(both.only("c"), PrincipalInfo::default());
    }
}
