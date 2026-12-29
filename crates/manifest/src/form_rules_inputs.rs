//! Form rules on a command's inputs (ADR 033 decisions 1, 5 and 10): when an input is asked and when it must be given,
//! declared under the command (`commands.<c>.form_rules`) with the same rules as a field. An input is a question of
//! one moment: nothing is stored under it, so a hidden one is dropped or refused, never kept, and it has no read-only.
use std::collections::BTreeSet;

use cel_parser::ast::{Expr, IdedExpr};
use kernel_api::ConfigKey;

use crate::cel;
use crate::form_rules::{
    FieldForm, FormRule, PROPERTIES, WhenHidden, check_expr, covered, env, hidden_policy, internal,
    literals, order_by, reads, resolve_joined, settings_ty, slot, waiting,
};
use crate::model::{Blueprint, CommandDecl, FieldType, Manifest};
use crate::targets::{self, Audiences, Dimension};

/// The inputs with a rule, for a caller holding `roles`, each after every input its `visible` reads. `agency`: the
/// agency's rules on this command, as `form_rules_agency::Joined` holds them.
pub fn resolve_inputs(
    c: &CommandDecl,
    agency: &[FormRule],
    roles: &BTreeSet<String>,
) -> Result<Vec<(String, FieldForm)>, String> {
    let mut forms = resolve_joined(&c.form_rules, agency, &BTreeSet::new(), roles)?;
    Ok(order(&waiting(&c.form_rules, agency))?
        .into_iter()
        .filter_map(|i| forms.remove(&i).map(|f| (i, f)))
        .collect())
}

fn order(rules: &[FormRule]) -> Result<Vec<String>, String> {
    order_by(rules, |src| cel::selected(src, "inputs"))
}

/// A text literal compared with an input that has options is one of them, and an id is never compared with one.
pub(crate) fn codes_only(c: &CommandDecl, e: &IdedExpr) -> Result<(), String> {
    let Expr::Call(call) = &e.expr else {
        return Ok(());
    };
    if let [l, r] = call.args.as_slice() {
        for (read, other) in [(l, r), (r, l)] {
            let Expr::Select(s) = &read.expr else {
                continue;
            };
            let of_inputs = matches!(&s.operand.expr, Expr::Ident(n) if n == "inputs");
            let Some(i) = c.inputs.iter().find(|i| of_inputs && i.name == s.field) else {
                continue;
            };
            let lits = literals(other);
            if i.ty == FieldType::Uuid && !lits.is_empty() {
                return Err(format!("{} holds an id: not a literal", i.name));
            }
            let known = |x: &&&str| i.options.is_empty() || i.options.iter().any(|o| o == **x);
            if let Some(x) = lits.iter().find(|x| !known(x)) {
                return Err(format!("{x} is not a value of {}", i.name));
            }
        }
    }
    call.args.iter().try_for_each(|x| codes_only(c, x))
}

/// ADR 004: whoever sees the form is told what a condition reads, so it never reads an internal field.
pub(crate) fn masks(m: &Manifest, b: &Blueprint, src: &str) -> Result<(), String> {
    if let Some(f) = reads(&b.relations, src).iter().find(|f| internal(b, f)) {
        return Err(format!("reads internal field {f}"));
    }
    for (rel, f) in cel::selected_paths(src, "related") {
        if let (Some(t), Some(f)) = (m.blueprint(&b.relations[&rel].entity), &f)
            && internal(t, f)
        {
            return Err(format!("reads internal field {rel}.{f}"));
        }
    }
    Ok(())
}

/// Checks the `form_rules` of command `c` of `b`. The message names what is wrong.
pub(crate) fn check(m: &Manifest, b: &Blueprint, c: &CommandDecl) -> Result<(), String> {
    let rules = &c.form_rules;
    if rules.is_empty() {
        return Ok(());
    }
    let max = m.limit(ConfigKey("forms.rules_max"))?;
    if rules.len() > max {
        return Err(format!("more than {max} rules"));
    }
    let mut env = env(m, b);
    env.insert("inputs".into(), cel::inputs_ty(c));
    let mut ids = BTreeSet::new();
    for r in rules {
        let at = |e: String| format!("{}: {e}", r.id);
        if !crate::validate::ident(&r.id) {
            return Err(at("an id is lowercase letters, digits and _".into()));
        }
        if !ids.insert(&r.id) {
            return Err(at("declared twice".into()));
        }
        if r.fields.is_empty() || (r.visible.is_none() && r.required.is_none()) {
            return Err(at("names an input and one of visible, required".into()));
        }
        if r.read_only.is_some() {
            return Err(at(
                "an input is never read-only: nothing is stored under it".into(),
            ));
        }
        if r.when_hidden.is_some() && r.visible.is_none() {
            return Err(at("when_hidden goes with visible".into()));
        }
        if r.when_hidden == Some(WhenHidden::Keep) {
            return Err(at(
                "an input is cleared or refused: nothing is stored to keep".into(),
            ));
        }
        if let Some((d, _)) = r
            .applies_when
            .conditions()
            .find(|(d, _)| *d != Dimension::Audience)
        {
            return Err(at(format!(
                "{} is the client's word, a form rule applies by audience only",
                d.as_str()
            )));
        }
        env.insert("settings".into(), settings_ty(m, b, r).map_err(at)?);
        for (what, get) in PROPERTIES {
            if let Some(src) = get(r) {
                check_expr(m, b, &env, src)
                    .and_then(|()| codes_only(c, &cel::parse(src)?))
                    .and_then(|()| masks(m, b, src))
                    .map_err(|e| at(format!("{what}: {e}")))?;
            }
        }
        for f in &r.fields {
            let i = c
                .inputs
                .iter()
                .find(|i| i.name == *f)
                .ok_or_else(|| at(format!("{f} is no input of the command")))?;
            // They are checked before the record is read, so they would ask for an input that is not shown.
            if i.required || i.required_when.is_some() {
                return Err(at(format!(
                    "{f} has required or required_when: say it in a rule instead"
                )));
            }
            if r.visible.is_some() && r.when_hidden.unwrap_or_default() != hidden_policy(rules, f) {
                return Err(at(format!(
                    "{f}: every rule hiding it says the same when_hidden"
                )));
            }
        }
    }
    for f in covered(rules) {
        for (what, get) in PROPERTIES {
            let entries = slot(rules, f, get);
            let slot = format!("{what} of {f}");
            targets::check_slot(&m.targets, Audiences::Roles, &slot, &entries)?;
        }
    }
    order(rules).map(|_| ())
}
