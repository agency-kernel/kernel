//! The grant table of a pack (`access/grants.d/<area>.yaml`, ADR 004): which roles do what on which records, and how
//! far, one row per right. A row is compiled to one Cedar permit per role and joined to the pack's policies at load, so
//! it is held to every check those are: strict validation, the role a scope is read under, internal reads, a
//! translatable residual. A right with any other condition, and every forbid, stays Cedar.
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::model::Blueprint;
use crate::{ManifestError, err};

pub const FORMAT: &str = "grants/1";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantsFile {
    pub format: String,
    pub grants: Vec<GrantRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrantRow {
    /// Its name in the pack, for good: what an agency will switch off.
    pub id: String,
    /// Roles of `access.role_order`.
    pub roles: Vec<String>,
    /// The `access.entity_type` of a blueprint.
    pub records: String,
    pub actions: Vec<Act>,
    pub reach: Reach,
}

/// What a row may grant. The kernel's own actions (internal fields, contacts, self and guardian rights) are not here:
/// they come from the pack's Cedar only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    View,
    Edit,
    Create,
}

impl Act {
    fn name(self) -> &'static str {
        match self {
            Act::View => "view",
            Act::Edit => "edit",
            Act::Create => "create",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reach {
    /// Records in the org units the role manages (`Role::"<role>".scope`).
    Unit,
    /// Every record of the agency.
    All,
}

/// The most an agency may give away (`access/offers.d/<area>.yaml`): a permit of its policy overlay stays inside one
/// row, or it is refused. Records without a row take no permit. It limits the agency, never the pack.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OffersFile {
    pub format: String,
    pub offers: Vec<Offer>,
}

pub const OFFERS_FORMAT: &str = "offers/1";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    /// The `access.entity_type` of a blueprint.
    pub records: String,
    /// Roles of `access.role_order`.
    pub roles: Vec<String>,
    pub actions: Vec<Act>,
    /// The widest reach: `all` allows `unit` too.
    pub reach: Reach,
}

impl Offer {
    /// Whether it lets an agency give `role` the right to do `action` on `records`, agency-wide or not.
    pub fn covers(&self, role: &str, action: &str, records: &str, agency_wide: bool) -> bool {
        self.records == records
            && self.roles.iter().any(|r| r == role)
            && self.actions.iter().any(|a| a.name() == action)
            && (self.reach == Reach::All || !agency_wide)
    }
}

/// The rows of `files` (file name to rows), in file order: each names a blueprint's records and roles people hold.
pub(crate) fn offers(
    files: BTreeMap<String, OffersFile>,
    blueprints: &[Blueprint],
    roles: &[&str],
) -> Result<Vec<Offer>, ManifestError> {
    let mut out = Vec::new();
    for (name, file) in files {
        let path = format!("access/offers.d/{name}");
        for o in file.offers {
            let bad = |why: String| err(&path, format!("offer of {}: {why}", o.records));
            if o.roles.is_empty() || o.actions.is_empty() {
                return Err(bad("at least one role and one action".into()));
            }
            if let Some(r) = o.roles.iter().find(|r| !roles.contains(&r.as_str())) {
                return Err(bad(format!("{r} is not a role of access.role_order")));
            }
            let b = blueprints
                .iter()
                .find(|b| (b.access.as_ref()).is_some_and(|a| a.entity_type == o.records))
                .ok_or_else(|| bad("no blueprint has such records".into()))?;
            if o.reach == Reach::Unit && unit_attr(b).is_none() {
                return Err(bad("they sit in no org unit: reach all".into()));
            }
            out.push(o);
        }
    }
    Ok(out)
}

/// The attribute that places a record of `b` in the org tree, and whether it may be empty: one that is always set first.
fn unit_attr(b: &Blueprint) -> Option<(&str, bool)> {
    let attrs = b.access.iter().flat_map(|a| &a.attrs);
    let units = attrs
        .filter(|(_, at)| at.ref_type.as_deref() == Some("OrgUnit") && at.closure.is_some())
        .map(|(n, at)| (n.as_str(), b.field(&at.field).is_none_or(|f| f.nullable)));
    let units: Vec<_> = units.collect();
    units.iter().find(|u| !u.1).or(units.first()).copied()
}

/// The Cedar text of the rows of `files` (file name to rows), in file order. `roles` are the roles people hold.
pub(crate) fn compile(
    files: &BTreeMap<String, GrantsFile>,
    blueprints: &[Blueprint],
    roles: &[&str],
) -> Result<String, ManifestError> {
    let mut out = String::new();
    let mut ids = BTreeSet::new();
    for (name, file) in files {
        let path = format!("access/grants.d/{name}");
        for g in &file.grants {
            let bad = |why: String| err(&path, format!("grant {}: {why}", g.id));
            let word = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            if g.id.is_empty() || !g.id.chars().all(word) {
                return Err(bad("an id is lower-case letters, digits and dashes".into()));
            }
            if !ids.insert(g.id.as_str()) {
                return Err(bad("the id is taken".into()));
            }
            let once = |n: usize, set: usize| n > 0 && n == set;
            if !once(g.roles.len(), g.roles.iter().collect::<BTreeSet<_>>().len())
                || !once(
                    g.actions.len(),
                    g.actions.iter().collect::<BTreeSet<_>>().len(),
                )
            {
                return Err(bad(
                    "roles and actions are listed once each, at least one".into()
                ));
            }
            if let Some(r) = g.roles.iter().find(|r| !roles.contains(&r.as_str())) {
                return Err(bad(format!("{r} is not a role of access.role_order")));
            }
            let b = blueprints
                .iter()
                .find(|b| (b.access.as_ref()).is_some_and(|a| a.entity_type == g.records))
                .ok_or_else(|| bad(format!("no blueprint's records are {}", g.records)))?;
            let unit =
                match g.reach {
                    Reach::All => None,
                    Reach::Unit => Some(unit_attr(b).ok_or_else(|| {
                        bad(format!("{} sits in no org unit: reach all", g.records))
                    })?),
                };
            let actions: Vec<String> = (g.actions.iter())
                .map(|a| format!("Action::\"{}\"", a.name()))
                .collect();
            for role in &g.roles {
                let place = match unit {
                    None => String::new(),
                    Some((attr, nullable)) => {
                        let has = if nullable {
                            format!(" && resource has {attr}")
                        } else {
                            String::new()
                        };
                        format!("{has} && resource.{attr} in Role::\"{role}\".scope")
                    }
                };
                out.push_str(&format!(
                    "\n@id(\"grant-{}-{role}\")\npermit (principal in Role::\"{role}\", action in [{}], resource is {})\n\
                     when {{ resource.tenant == principal.tenant{place} }};\n",
                    g.id,
                    actions.join(", "),
                    g.records
                ));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use crate::{Manifest, Sources, tutoring_sources};

    const PATH: &str = "packs/tutoring/access/grants.d/zz.yaml";

    fn with(path: &str, text: &str) -> Result<Manifest, String> {
        let mut files = tutoring_sources().files;
        files.push((path, text));
        Manifest::from_sources(&Sources { files }).map_err(|e| e.to_string())
    }

    fn row(id: &str, roles: &str, records: &str, actions: &str, reach: &str) -> String {
        format!(
            "format: grants/1\ngrants:\n  - {{ id: {id}, roles: [{roles}], records: {records}, actions: [{actions}], reach: {reach} }}\n"
        )
    }

    /// A row is the permit the pack's authors would write by hand, one per role; the tenant is in each, always.
    #[test]
    fn a_grant_row_is_one_permit_per_role() {
        let m = with(
            PATH,
            &row(
                "zz",
                "coordinator, tutor",
                "SchoolClass",
                "view, edit",
                "unit",
            ),
        )
        .unwrap();
        for role in ["coordinator", "tutor"] {
            let want = format!(
                "@id(\"grant-zz-{role}\")\npermit (principal in Role::\"{role}\", action in [Action::\"view\", Action::\"edit\"], resource is SchoolClass)\nwhen {{ resource.tenant == principal.tenant && resource.site in Role::\"{role}\".scope }};\n"
            );
            assert!(m.policies.contains(&want), "OWN UNITS: {want}");
        }
        let m = with(PATH, &row("zz", "tutor", "SchoolClass", "create", "all")).unwrap();
        let want = "resource is SchoolClass)\nwhen { resource.tenant == principal.tenant };\n";
        let at = m.policies.find("@id(\"grant-zz-tutor\")").unwrap();
        assert!(m.policies[at..].contains(want), "ITS AGENCY ONLY");
    }

    /// A record that may sit in no unit is asked whether it does, or strict validation refuses the permit.
    #[test]
    fn a_grant_row_asks_for_an_optional_unit() {
        let m = with(PATH, &row("zz", "tutor", "Availability", "view", "unit")).unwrap();
        let at = m.policies.find("@id(\"grant-zz-tutor\")").unwrap();
        let want = "&& resource has site && resource.site in Role::\"tutor\".scope";
        assert!(m.policies[at..].contains(want), "MAYBE NO UNIT");
    }

    /// What the table does not know is refused at load, never skipped.
    #[test]
    fn a_grant_row_is_checked_at_load() {
        let twice = row("zz", "tutor", "SchoolClass", "view", "all").replace(
            "grants:\n",
            "grants:\n  - { id: zz, roles: [tutor], records: SchoolClass, actions: [edit], reach: all }\n",
        );
        for (why, text, needle) in [
            (
                "AN UNKNOWN ROLE",
                row("zz", "tuter", "SchoolClass", "view", "all"),
                "tuter is not a role",
            ),
            (
                "A SYSTEM ROLE",
                row("zz", "system_timer", "SchoolClass", "view", "all"),
                "system_timer is not a role",
            ),
            (
                "NO SUCH RECORD",
                row("zz", "tutor", "SchoolClasses", "view", "all"),
                "no blueprint's records",
            ),
            (
                "NO UNIT",
                row("zz", "tutor", "Partner", "view", "unit"),
                "sits in no org unit",
            ),
            (
                "A KERNEL ACTION",
                row("zz", "tutor", "SchoolClass", "view_internal", "all"),
                "unknown variant",
            ),
            (
                "A ROLE TWICE",
                row("zz", "tutor, tutor", "SchoolClass", "view", "all"),
                "listed once",
            ),
            (
                "NO ACTION",
                row("zz", "tutor", "SchoolClass", "", "all"),
                "listed once",
            ),
            ("AN ID TWICE", twice, "the id is taken"),
            (
                "A BAD ID",
                row("Zz_", "tutor", "SchoolClass", "view", "all"),
                "an id is",
            ),
            (
                "A FORMAT",
                row("zz", "tutor", "SchoolClass", "view", "all").replace("grants/1", "grants/2"),
                "grants/2",
            ),
        ] {
            let e = with(PATH, &text).err().unwrap_or_default();
            assert!(e.contains(needle), "{why}: {e}");
        }
        let e = with("packs/tutoring/access/grants.d/zz.yml", "x").err();
        assert!(
            e.unwrap_or_default().contains("unknown file"),
            "A MISNAMED FILE"
        );
        assert!(
            crate::pack_files::is_pack_file("packs/x/access/grants.d", "zz.yml"),
            "SKIPPED UNREAD"
        );
    }

    /// An offer names records and roles that exist, and a reach its records can have.
    #[test]
    fn an_offer_is_checked_at_load() {
        const AT: &str = "packs/tutoring/access/offers.d/zz.yaml";
        let offer = |records: &str, roles: &str, reach: &str| {
            with(
                AT,
                &format!(
                    "format: offers/1\noffers:\n  - {{ records: {records}, roles: [{roles}], actions: [view], reach: {reach} }}\n"
                ),
            )
        };
        for (records, roles, reach, why) in [
            ("Nothing", "tutor", "all", "no blueprint has such records"),
            ("Partner", "nobody", "all", "nobody is not a role"),
            ("Partner", "tutor", "unit", "they sit in no org unit"),
            ("Partner", "", "all", "at least one role"),
        ] {
            let e = offer(records, roles, reach).err();
            assert!(
                e.as_ref().is_some_and(|e| e.contains(why)),
                "AN OFFER OF {records} TO [{roles}] LOADED: {e:?}"
            );
        }
        let m = offer("SchoolClass", "learner", "unit").unwrap();
        let o = m.offers.iter().find(|o| o.roles == ["learner"]).unwrap();
        assert!(o.covers("learner", "view", "SchoolClass", false));
        assert!(!o.covers("learner", "view", "SchoolClass", true), "WIDER");
    }
}
