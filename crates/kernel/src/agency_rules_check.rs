//! The console's check of an agency's form rules (ADR 033 decision 21): what a save would refuse, each condition as a
//! tree and as its text, and what differs from the rules in force. It reads settings and definitions, never a record,
//! and writes nothing.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{PortResult, Reason, RequestCtx};
use manifest::form_rules_agency::{text, tree};
use serde_json::{Map, Value as J};

use crate::agency_fields::is_own;
use crate::agency_rules::KEY;
use crate::catalog::Table;
use crate::form_rules::EntityForms;
use crate::tenant_fields::name;
use crate::{Kernel, KernelError, Session};

/// The conditions of a rule, by the name it writes them under.
const CONDITIONS: [&str; 3] = ["visible", "required", "read_only"];
/// The one part of a rule that changes nothing for a person who fills a form.
const NOTE: &str = "note";

/// One condition, both ways.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawn {
    pub rule: String,
    pub property: &'static str,
    pub text: String,
    /// None: it says more than a tree does.
    pub tree: Option<J>,
}

/// Rule ids, against the set in force.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Differs {
    pub added: Vec<String>,
    pub changed: Vec<String>,
    pub removed: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AgencyRulesCheck {
    /// The set as it is saved, each condition as its text.
    pub rules: J,
    pub refusals: Vec<Reason>,
    pub conditions: Vec<Drawn>,
    pub differs: Differs,
    /// The forms of the entity and role asked for, were this set in force.
    pub forms: Option<EntityForms>,
}

/// Whose form to tell.
#[derive(Debug, Clone)]
pub struct FormFor {
    pub entity: String,
    pub role: String,
}

/// Each condition sent as a tree becomes its text. A tree that is none is refused by the name of its rule; with them,
/// the id of each rule that holds one or more (once per rule, as the set then fails to read it once).
fn as_text(set: &mut J) -> (Vec<Reason>, Vec<String>) {
    let (mut out, mut broken) = (vec![], vec![]);
    for r in set.as_array_mut().into_iter().flatten() {
        let Some(r) = r.as_object_mut() else {
            continue;
        };
        let id = id_of(r);
        let before = out.len();
        for p in CONDITIONS {
            let Some(v) = r.get_mut(p).filter(|v| v.is_object()) else {
                continue;
            };
            match text(v) {
                Ok(src) => *v = J::String(src),
                Err(_) => out.push(
                    Reason::new("config.form_rule_format")
                        .with("rule", id.as_str())
                        .with("field", p),
                ),
            }
        }
        if out.len() > before {
            broken.push(id);
        }
    }
    (out, broken)
}

fn id_of(r: &Map<String, J>) -> String {
    let id = r.get("id").and_then(J::as_str);
    id.unwrap_or_default().to_string()
}

fn each(set: &J) -> impl Iterator<Item = &Map<String, J>> {
    set.as_array()
        .into_iter()
        .flatten()
        .filter_map(J::as_object)
}

/// `chars`: how long a condition may be to be read at all ([`Kernel::agency_refusals`]).
fn drawn(set: &J, chars: usize) -> Vec<Drawn> {
    let mut out = vec![];
    for r in each(set) {
        for property in CONDITIONS {
            if let Some(src) = r.get(property).and_then(J::as_str) {
                out.push(Drawn {
                    rule: id_of(r),
                    property,
                    text: src.into(),
                    tree: tree(src, chars),
                });
            }
        }
    }
    out
}

fn differs(live: &J, set: &J) -> Differs {
    let by_id = |set: &J| -> BTreeMap<String, Map<String, J>> {
        let rules = each(set).map(|r| {
            let mut means = r.clone();
            means.remove(NOTE);
            (id_of(r), means)
        });
        rules.collect()
    };
    let (live, mut set) = (by_id(live), by_id(set));
    // A rule without an id is refused, and is no rule to compare.
    set.remove("");
    let ids = |of: &BTreeMap<String, Map<String, J>>, keep: &dyn Fn(&str) -> bool| {
        let ids = of.keys().filter(|id| keep(id));
        ids.cloned().collect::<Vec<_>>()
    };
    Differs {
        added: ids(&set, &|id| !live.contains_key(id)),
        changed: ids(&set, &|id| live.get(id).is_some_and(|was| set[id] != *was)),
        removed: ids(&live, &|id| !set.contains_key(id)),
    }
}

impl Kernel {
    /// `POST /v1/settings/form-rules/check`: `set`, or without one the draft's rules, else those in force. `of`: a form
    /// to tell with them, for the page to try answers on.
    pub async fn check_form_rules(
        &self,
        ctx: &RequestCtx,
        set: Option<J>,
        of: Option<FormFor>,
    ) -> PortResult<AgencyRulesCheck> {
        let s = self.open(ctx, false).await?;
        let r = self.check_form_rules_in(&s, ctx, set, of).await;
        Ok(self.finish(s, r).await?)
    }

    async fn check_form_rules_in(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        set: Option<J>,
        of: Option<FormFor>,
    ) -> Result<AgencyRulesCheck, KernelError> {
        if !self.settings_allowed(s, ctx, "edit")? {
            return Err(KernelError::Forbidden);
        }
        self.require_tenant_wide(s, ctx).await?;
        let live = self.setting_in(&s.tx, ctx.tenant, KEY).await?;
        let mut rules = match set {
            Some(set) => set,
            None => match self.drafted(s, ctx, KEY.0).await? {
                Some(Some(set)) => set,
                Some(None) => self.base_setting(KEY.0)?,
                None => live.clone(),
            },
        };
        let (mut refusals, broken) = as_text(&mut rules);
        let own = self.own_fields(s, ctx, &rules).await?;
        let (mut found, chars) = self.agency_refusals(&rules, &own)?;
        // A rule with trees that are none is told by them: the set as it stands says the same of that rule once, by
        // another word. Only that one is left out, so another wrong of the same rule (two rules with its id) is still
        // told.
        for id in &broken {
            let of = |x: &Reason| {
                x.code == "config.form_rule_format"
                    && x.params.get("rule").and_then(J::as_str) == Some(id.as_str())
            };
            if let Some(i) = found.iter().position(of) {
                found.remove(i);
            }
        }
        refusals.extend(found);
        let forms = match of {
            None => None,
            Some(of) => {
                let mut open = self.catalog.tables().filter(|t| t.exposed);
                let t = open.find(|t| t.agency_rules == Some(&of.entity));
                let t = t.ok_or_else(|| {
                    let r = Reason::new("entity.unknown").with("entity", of.entity.as_str());
                    KernelError::Invalid(r)
                })?;
                let joined = self.would_join(t, &rules, &own)?;
                let role = of.role;
                let roles = BTreeSet::from([role.clone()]);
                let forms = self.forms_in(s, ctx, t, joined.as_ref(), &roles);
                Some(self.read_by_role(s, ctx, t, &role, forms.await?).await?)
            }
        };
        let conditions = chars.map_or(vec![], |n| drawn(&rules, n));
        Ok(AgencyRulesCheck {
            differs: differs(&live, &rules),
            refusals,
            conditions,
            forms,
            rules,
        })
    }

    /// `forms` without the fields `role` reads on no record: the caller, whose own were left out, may read more. A role
    /// that is none is refused.
    async fn read_by_role(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        role: &str,
        mut forms: EntityForms,
    ) -> Result<EntityForms, KernelError> {
        let may = self.role_may(s, ctx, t, role).await?;
        let internal = may.contains("view_internal");
        forms
            .fields
            .retain(|f, _| internal || !t.internal.contains(&f.as_str()));
        forms
            .follows
            .retain(|f, _| internal || !t.internal.contains(&f.as_str()));
        if !internal && forms.fields.keys().any(|f| is_own(f)) {
            let defs = self.tenant_defs(s, ctx, t).await?;
            // Its readers, and the person themself on a field they answer, where the role may change its own record.
            let theirs = may.contains("self_update");
            let read = defs.iter().filter(|d| {
                let given = may.contains("view") && d.read_by.iter().any(|r| r == role);
                given || (d.by_person && theirs)
            });
            let read: BTreeSet<String> = read.map(|d| name(&d.code)).collect();
            forms.fields.retain(|f, _| !is_own(f) || read.contains(f));
        }
        Ok(forms)
    }
}
