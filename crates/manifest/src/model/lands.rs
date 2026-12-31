//! Where a change of a closed list ends (`lands:` of a blueprint): a pupil put back from `archived` to `active` waits as
//! `pre_registered` until they came to enough sessions. The kernel writes `lands` in the place of `to`, in the same
//! statement, whoever writes (`kernel::clears`).
use serde::Deserialize;

use super::*;

/// A write that takes `field` from `from` to `to` leaves it at `lands`, for the records `when` holds for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandsDecl {
    pub field: String,
    pub from: String,
    pub to: String,
    pub lands: String,
    /// A condition on the record's other visible fields, as the write leaves them.
    pub when: String,
    /// The change is kept as sent for the records this selects.
    #[serde(default)]
    pub unless: Option<LandsUnless>,
}

/// Records, selected as a schedule selects its own: a list filter that may compare a count with an agency's setting. Read
/// before the write, as the writer sees what is counted.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LandsUnless {
    pub filter: String,
    /// The settings the filter reads, name to key.
    #[serde(default)]
    pub settings: BTreeMap<String, String>,
}

impl LandsDecl {
    /// Checks the declaration against its blueprint; the message names what is wrong.
    pub(crate) fn check(&self, m: &Manifest, b: &Blueprint) -> Result<(), String> {
        let f = &self.field;
        let listed = |v: &String| {
            let x = b.field(f).filter(|x| x.ty == FieldType::Text);
            x.map(|x| &x.rules).is_some_and(|r| r.options.contains(v))
        };
        let steps = [&self.from, &self.to, &self.lands];
        if let Some(v) = steps.into_iter().find(|v| !listed(v)) {
            return Err(format!("{f}: {v} is no option of a text field"));
        }
        if self.lands == self.from || self.lands == self.to || self.from == self.to {
            return Err("from, to and lands are three values".into());
        }
        crate::cel::check_bool(&self.when, &crate::cel::rule_env(m, b))
            .map_err(|e| e.to_string())?;
        let read = crate::cel::selected(&self.when, "record");
        if crate::cel::idents(&self.when).iter().any(|r| r != "record")
            || crate::cel::used_whole(&self.when, "record")
        {
            return Err("when: reads record.<field>, nothing else".into());
        }
        let hidden = |x: &&String| b.field(x).is_none() || crate::sources::internal(b, x);
        if let Some(x) = read.iter().find(|x| hidden(x) || *x == f) {
            return Err(format!("when: reads {x}, not another visible field"));
        }
        // What the write answers would tell a hidden field.
        let filtered = (self.unless.iter()).flat_map(|u| crate::fanout::fields(&u.filter));
        for x in filtered {
            if &x == f {
                return Err(format!("unless: {x} is the field that lands"));
            }
            if crate::sources::internal(b, &x) {
                return Err(format!("unless: {x} is internal"));
            }
        }
        match super::clears::decided_before(b, f).or_else(|| self.asked_before(b)) {
            Some(by) => Err(format!("{f} is read by {by}, before it lands")),
            None => Ok(()),
        }
    }

    /// The form rule that would answer for `to` otherwise than for `lands`: it reads what was sent. One that only
    /// compares the field with other values answers alike.
    fn asked_before(&self, b: &Blueprint) -> Option<String> {
        let others = |src: &String| {
            let mut left = src.clone();
            let options = b.field(&self.field).map(|x| &x.rules);
            for v in options.iter().flat_map(|r| &r.options) {
                if *v != self.to && *v != self.lands {
                    for op in ["==", "!="] {
                        left = left.replace(&format!("record.{} {op} '{v}'", self.field), "true");
                    }
                }
            }
            crate::form_rules::reads(&b.relations, &left).contains(&self.field)
        };
        let rule = b.form_rules.iter().find(|r| {
            let parts = [&r.visible, &r.required, &r.read_only];
            parts.into_iter().flatten().any(others)
        })?;
        Some(format!("the form rule {}", rule.id))
    }
}
