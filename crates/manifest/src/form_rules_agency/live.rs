//! The rules of an agency as a write and a form use them (ADR 033 decision 20). They passed when they were saved; since
//! then a pack was upgraded, a field archived or a reader changed. One that no longer passes is left out whole, and the
//! pack's rules always apply: records stay writable, whatever an agency stored.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::ConfigKey;

use super::check::kept_fields;
use super::{AgencyFields, AgencyRule, Reader, Refusal, Why, check, limit, parse, whole};
use crate::form_rules::{FormRule, FormRules, WhenHidden, beside};
use crate::model::{Blueprint, Json, Manifest};

/// The rules of one entity, the agency's joined to the pack's.
#[derive(Debug, Clone, Default)]
pub struct Joined {
    pub fields: FormRules,
    /// The agency's on the inputs of a command, by command.
    pub commands: BTreeMap<String, Vec<FormRule>>,
    /// Why each rule was left out, for the console and the log.
    pub left_out: Vec<Refusal>,
}

/// A stored set, rule by rule when it no longer passes whole: each one that still fits what the platform allows.
pub fn read(m: &Manifest, set: &Json) -> (Vec<AgencyRule>, Vec<Refusal>) {
    // Whether its entity is still there is no part of parsing: a set with such a rule is read one by one, to name it.
    if let Ok(all) = parse(m, set)
        && all.iter().all(|r| m.blueprint(&r.entity).is_some())
    {
        return (all, vec![]);
    }
    let Json::Array(items) = set else {
        return (vec![], whole(Why::Format, "not a list of rules".into()));
    };
    // Of the brackets of the list and of a comma after the last rule: one byte too few, never one too many.
    let bytes = limit(m, ConfigKey("forms.agency_rules_max_bytes")).map(|n| n.saturating_sub(1));
    let mut set = match bytes.and_then(|n| Reader::new(m, n)) {
        Ok(set) => set,
        Err(why) => return (vec![], why),
    };
    let (mut rules, mut out) = (vec![], vec![]);
    for item in items {
        match set.next(item) {
            // Told here: the rules of an entity are judged where it is.
            Ok(r) if m.blueprint(&r.entity).is_none() => {
                out.push(r.refusal(Why::Unknown, None, format!("no entity {}", r.entity)));
            }
            Ok(r) => rules.push(r),
            Err(why) => out.extend(why),
        }
    }
    (rules, out)
}

/// `set`: the agency's rules, of every entity. `asked`: its fields on this one that their definition asks for.
pub fn live(
    m: &Manifest,
    b: &Blueprint,
    pack: &FormRules,
    set: &[AgencyRule],
    fields: &AgencyFields,
    asked: BTreeSet<String>,
) -> Joined {
    let mut out = Joined {
        fields: pack.clone(),
        ..Joined::default()
    };
    let mut on: Vec<AgencyRule> = set
        .iter()
        .filter(|r| r.entity == b.entity)
        .cloned()
        .collect();
    // What is left is judged again without it: a rule may have leaned on one that went.
    loop {
        let found = check(m, &on, fields);
        if found.is_empty() {
            break;
        }
        let before = on.len();
        on.retain(|r| found.iter().all(|x| x.rule != r.id));
        if on.len() == before {
            on.clear();
        }
        out.left_out.extend(found);
    }
    let (commands, own): (Vec<_>, Vec<_>) = on.iter().partition(|r| r.command.is_some());
    // What its record cannot do without is locked once it is filled (decision 15).
    let asked = asked.into_iter().chain(kept_fields(b)).collect();
    match pack.with_agency(own.into_iter().map(AgencyRule::form).collect(), asked) {
        Ok(joined) => out.fields = joined,
        // The check above refuses every loop; were one missed, the pack's rules stand alone.
        Err(e) => out.left_out.push(Refusal {
            why: Why::Loop,
            rule: String::new(),
            field: None,
            detail: e,
        }),
    }
    for r in commands {
        let c = r.command.clone().unwrap_or_default();
        let pack = b.commands.get(&c).map_or(&[][..], |c| &c.form_rules);
        let rules = out.commands.entry(c).or_default();
        rules.extend(beside(pack, vec![r.form()], WhenHidden::Clear));
    }
    out
}
