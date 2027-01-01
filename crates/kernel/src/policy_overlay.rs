//! A tenant's policy overlay (ADR 004, k-policy-overlay): structured grants an agency's admin adds to the pack's set,
//! never Cedar text. Each grant compiles to one Cedar policy under the `overlay-` prefix; the set a request uses is
//! the pack's with them added, validated as a whole ([`AccessEngine::with_overlay`]) and probed for every role of the
//! union ([`AccessEngine::check_publishable`]). That check runs at publish and in the pack upgrade dry run on the
//! candidate, so a grant a new pack breaks is reported before the upgrade goes live; at run time the grants are
//! compiled and validated on the union (no probes on the request path).
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

use kernel_api::Reason;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::KernelError;
use crate::access::{AccessEngine, PrincipalInfo};
use crate::catalog::Catalog;

/// Actions the kernel grants by its own rules from the pack's policies only (ADR 004): never through an overlay.
pub const KERNEL_ACTIONS: [&str; 7] = [
    "erase",
    "view_internal",
    "view_self",
    "self_update",
    "view_guardian",
    "guardian_update",
    "view_contact",
];

/// One grant of an overlay: `effect` for `role` doing `action` on `entity`, on the role's own units or the agency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub effect: Effect,
    pub role: String,
    pub action: String,
    pub entity: String,
    pub reach: Reach,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    Permit,
    Forbid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// Records in the role's own org units (`Role::"<role>".scope`), as the pack's unit permits say it.
    Unit,
    /// Every record of the agency.
    All,
}

fn word(s: &str, first: fn(char) -> bool) -> bool {
    s.chars().next().is_some_and(first) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn grant_reason(code: &'static str, i: usize, g: &Grant) -> Reason {
    Reason::new(code)
        .with("grant", i.to_string())
        .with("role", g.role.as_str())
        .with("action", g.action.as_str())
        .with("entity", g.entity.as_str())
}

/// The Cedar text of `grants` on `pack`'s roles and `catalog`'s entities. Refused, naming the grant: a kernel-granted
/// action (`access.overlay_kernel_action`), a role the pack's policies do not name or a malformed name
/// (`access.overlay_unknown_name`), a unit reach on an entity that sits in no org unit (`access.overlay_no_unit`).
/// `people` are the roles people hold (`access.role_order`): no grant reaches a module's own role.
pub fn compile(
    grants: &[Grant],
    pack: &AccessEngine,
    catalog: &Catalog,
    people: &[String],
) -> Result<String, Reason> {
    let mut roles = pack
        .role_names()
        .map_err(|e| Reason::new("access.policy_invalid").with("detail", e.to_string()))?;
    roles.retain(|r| people.contains(r));
    let mut out = String::new();
    for (i, g) in grants.iter().enumerate() {
        if KERNEL_ACTIONS.contains(&g.action.as_str()) {
            return Err(grant_reason("access.overlay_kernel_action", i, g));
        }
        let names = roles.contains(&g.role)
            && word(&g.action, |c| c.is_ascii_lowercase())
            && word(&g.entity, |c| c.is_ascii_uppercase());
        if !names {
            return Err(grant_reason("access.overlay_unknown_name", i, g));
        }
        let mut when = "resource.tenant == principal.tenant".to_string();
        if g.reach == Reach::Unit {
            // Every attribute an org-unit closure answers, in the closures' order; one that is never NULL first (an
            // optional one is guarded with `has`, as the pack writes it, or strict validation refuses the grant).
            let units: Vec<(&str, bool)> = catalog
                .tables()
                .filter_map(|t| t.access.as_ref())
                .filter(|a| a.entity_type == g.entity)
                .flat_map(|a| {
                    a.closures.iter().filter_map(|c| {
                        a.attrs
                            .iter()
                            .find(|(_, at)| at.column == c.column && at.people.is_none())
                            .map(|(n, at)| (*n, at.nullable))
                    })
                })
                .collect();
            let unit = units.iter().find(|u| !u.1).or(units.first());
            let Some(&(attr, nullable)) = unit else {
                return Err(grant_reason("access.overlay_no_unit", i, g));
            };
            if nullable {
                when.push_str(&format!(" && resource has {attr}"));
            }
            when.push_str(&format!(
                " && resource.{attr} in Role::\"{}\".scope",
                g.role
            ));
        }
        let effect = match g.effect {
            Effect::Permit => "permit",
            Effect::Forbid => "forbid",
        };
        out.push_str(&format!(
            "@id(\"overlay-{i}\")\n{effect} (principal in Role::\"{}\", action == Action::\"{}\", resource is {})\n\
             when {{ {when} }};\n",
            g.role, g.action, g.entity
        ));
    }
    Ok(out)
}

/// The first grant beyond what the pack lets an agency give away (`access/offers.d/`), refused by its place. A forbid
/// only takes away, so it needs no offer.
pub fn within_offers(grants: &[Grant], catalog: &Catalog) -> Result<(), Reason> {
    for (i, g) in grants.iter().enumerate() {
        let all = g.reach == Reach::All;
        let mut offers = catalog.offers.iter();
        if g.effect == Effect::Permit
            && !offers.any(|o| o.covers(&g.role, &g.action, &g.entity, all))
        {
            return Err(grant_reason("access.overlay_not_offered", i, g));
        }
    }
    Ok(())
}

/// The pack's set with `grants` added, held to every check a published set has, on the union: strict validation,
/// role attributes, internal reads (`access.policy_invalid`) and a translatable residual for every role the union
/// names (`access.policy_untranslatable`), and to what the pack offers (`access.overlay_not_offered`). `reads` and
/// `rights` are what the probes hold: every read scope an agency may give, every person right. The compiled text on
/// success.
pub fn check(
    grants: &[Grant],
    pack: &AccessEngine,
    catalog: &Catalog,
    people: &[String],
    reads: &BTreeMap<String, Vec<String>>,
    rights: &[String],
    now: i64,
) -> Result<String, Reason> {
    let src = compile(grants, pack, catalog, people)?;
    let eng = pack
        .with_overlay(&src)
        .map_err(|e| Reason::new("access.policy_invalid").with("detail", e.to_string()))?;
    within_offers(grants, catalog)?;
    let probes = probes_of(&eng, reads, rights)?;
    let only = touched(&src);
    eng.check_publishable_on(catalog, &probes, now, only.as_ref().map(|(t, a)| (t, a)))
        .map_err(|e| Reason::new("access.policy_untranslatable").with("detail", e.to_string()))?;
    Ok(src)
}

/// One probe with no role, then one per role `eng` names, each holding every read scope and person right an agency
/// may give.
fn probes_of(
    eng: &AccessEngine,
    reads: &BTreeMap<String, Vec<String>>,
    rights: &[String],
) -> Result<Vec<PrincipalInfo>, Reason> {
    let mut probes = vec![PrincipalInfo::default()];
    let roles = eng
        .role_names()
        .map_err(|e| Reason::new("access.policy_invalid").with("detail", e.to_string()))?;
    for role in roles {
        let mut p = PrincipalInfo::single(&role, vec![Uuid::new_v4()], vec![Uuid::new_v4()]);
        p.groups.insert(role.clone(), vec![Uuid::new_v4()]);
        p.areas.insert(role.clone(), vec!["area".into()]);
        p.hides.insert(role.clone(), vec![Uuid::new_v4()]);
        p.rights.insert(role.clone(), rights.to_vec());
        p.reads = reads.clone();
        probes.push(p);
    }
    Ok(probes)
}

/// What a pack upgrade's `candidate` holds that `current` does not, by policy text: its added and changed policies
/// (a removed one adds nothing to translate). `Err` when one set does not parse.
pub fn added(current: &str, candidate: &str) -> Result<String, Reason> {
    use cedar_policy::PolicySet;
    let text = |s: &str| -> Result<BTreeSet<String>, Reason> {
        Ok(PolicySet::from_str(s)
            .map_err(|e| Reason::new("access.policy_invalid").with("detail", e.to_string()))?
            .policies()
            .map(|p| p.to_string())
            .collect())
    };
    let (live, next) = (text(current)?, text(candidate)?);
    Ok(next.difference(&live).map(|p| format!("{p}\n")).collect())
}

/// The pack `m`'s own set held to the publish check, every role a probe, on `only` (tables and actions, from
/// [`touched`]); `None`: every table and action. For a pack upgrade: the loader validates a candidate but does not
/// translate it, and an overlay's check covers only the overlay's own tables and actions. Slow on a whole set
/// (seconds): never on a thread that serves requests.
pub fn own_check(
    m: &manifest::Manifest,
    only: Option<&(BTreeSet<String>, BTreeSet<String>)>,
) -> Result<(), Reason> {
    let eng = AccessEngine::from_manifest(m)
        .map_err(|e| Reason::new("access.policy_invalid").with("detail", e.to_string()))?;
    let catalog = Catalog::from_manifest(m);
    let reads = crate::readers::all_read_scopes_of(&m.registry);
    let probes = probes_of(&eng, &reads, &catalog.person_rights())?;
    eng.check_publishable_on(&catalog, &probes, 0, only.map(|(t, a)| (t, a)))
        .map_err(|e| Reason::new("access.policy_untranslatable").with("detail", e.to_string()))
}

/// The Cedar entity types of an overlay policy's principal and action (`compile` writes them).
const ROLE_TYPE: &str = "Role";
const ACTION_TYPE: &str = "Action";

/// The entity types and actions a set of policies can change, when every one has the shape
/// `permit|forbid (principal in Role::"R", action == Action::"A" | action in [Action::"A", ...], resource is E)`: the
/// residual of any other table or action is the rest of the set's (Cedar drops a policy whose scope does not match;
/// the schema declares no action groups, so `in [..]` names exactly its actions). `None` for any other shape, a
/// future one included: the full check then runs.
pub(crate) fn touched(src: &str) -> Option<(BTreeSet<String>, BTreeSet<String>)> {
    use cedar_policy::{ActionConstraint, PolicySet, PrincipalConstraint, ResourceConstraint};
    let set = PolicySet::from_str(src).ok()?;
    let (mut types, mut actions) = (BTreeSet::new(), BTreeSet::new());
    for p in set.policies() {
        let (PrincipalConstraint::In(role), ResourceConstraint::Is(entity)) =
            (p.principal_constraint(), p.resource_constraint())
        else {
            return None;
        };
        let named = match p.action_constraint() {
            ActionConstraint::Eq(action) => vec![action],
            ActionConstraint::In(list) if !list.is_empty() => list,
            _ => return None,
        };
        if role.type_name().to_string() != ROLE_TYPE
            || named
                .iter()
                .any(|a| a.type_name().to_string() != ACTION_TYPE)
        {
            return None;
        }
        types.insert(entity.to_string());
        actions.extend(named.iter().map(|a| a.id().unescaped().to_string()));
    }
    Some((types, actions))
}

/// The grants of a stored `access_policies` row: `None` for a whole set (`replace`), the overlay's for `add`.
pub(crate) fn stored(r: &kernel_api::Record) -> Result<Option<Vec<Grant>>, KernelError> {
    if crate::text_of(r, "kind").as_deref() != Some("add") {
        return Ok(None);
    }
    // An `add` row without its grants is broken, never "no grants": the pack's set alone would lose nothing the
    // overlay forbids (ADR 004 (b): refused).
    let Some(kernel_api::Value::Json(v)) = r.get("grants").cloned() else {
        return Err(KernelError::Db(
            "access_policies: an add row without grants".into(),
        ));
    };
    serde_json::from_value(v)
        .map(Some)
        .map_err(|e| KernelError::Db(format!("access_policies grants: {e}")))
}

/// [`check`] on manifest `m` (a pack upgrade's candidate, or the pack it replaces), the probes holding every read scope
/// its registry allows. On failure, the first grant whose addition fails, named, with the check's reason as `cause`.
/// `platform` is the platform's value of `access.role_order`, if it sets one (it applies where the pack sets none).
pub fn check_on(
    m: &manifest::Manifest,
    platform: Option<&[String]>,
    grants: &[Grant],
) -> Result<(), Reason> {
    let pack = AccessEngine::from_manifest(m)
        .map_err(|e| Reason::new("access.policy_invalid").with("detail", e.to_string()))?;
    let catalog = Catalog::from_manifest(m);
    let reads = crate::readers::all_read_scopes_of(&m.registry);
    let rights = catalog.person_rights();
    let default = m
        .registry
        .iter()
        .find(|d| d.key == ROLE_ORDER)
        .map(|d| &d.default);
    let people = match (m.pack_config.get(ROLE_ORDER), platform) {
        (None, Some(p)) => p.to_vec(),
        (own, _) => roles_of(own.or(default)),
    };
    let run = |g: &[Grant]| check(g, &pack, &catalog, &people, &reads, &rights, 0).map(|_| ());
    let Err(why) = run(grants) else {
        return Ok(());
    };
    // The first grant whose addition fails, by halving. Each prefix runs the same check as the whole set: it compiles,
    // the union validates (`with_overlay`), and only then its residuals translate, on the tables and actions that
    // prefix names. Each policy is held on its own, so once a prefix fails every longer one fails too: about log2(n)
    // checks instead of one per grant.
    let i = first_failing(grants.len(), |i| run(&grants[..=i]).is_err());
    let mut r = Reason::new("upgrade.access_refused").with("cause", why.code.as_str());
    if let Some(g) = grants.get(i) {
        r = r
            .with("grant", i.to_string())
            .with("role", g.role.as_str())
            .with("action", g.action.as_str())
            .with("entity", g.entity.as_str());
    }
    Err(r)
}

const ROLE_ORDER: &str = crate::reach::ROLE_ORDER.0;

/// The roles of an `access.role_order` value.
pub(crate) fn roles_of(v: Option<&serde_json::Value>) -> Vec<String> {
    let all = v.and_then(|v| v.as_array()).into_iter().flatten();
    all.filter_map(|r| r.as_str().map(String::from)).collect()
}

/// The least `i < n` with `fails(i)`, for a `fails` that stays true once true (the last index when none fails).
pub(crate) fn first_failing(n: usize, fails: impl Fn(usize) -> bool) -> usize {
    let (mut lo, mut hi) = (0, n.saturating_sub(1));
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if fails(mid) {
            hi = mid;
        } else {
            lo = mid + 1;
        }
    }
    lo
}
