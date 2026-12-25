//! `source.fill` (ADR 035, decision 5): the fields of the record one choice writes, by a closed list of operations. No
//! expression and no template: what an entry can do is what [`FillDecl::values`] does.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::model::{Blueprint, Field, FieldType};
use crate::sources::{SUGGESTED, internal, listed};

/// `pick:` of the target's display instead of one of its fields.
pub const DISPLAY: &str = "$label";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum FillDecl {
    /// The target's field as it is, or through `map`: a value with no line gives `else`, or nothing.
    Pick {
        pick: String,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        map: BTreeMap<String, String>,
        #[serde(default, rename = "else", skip_serializing_if = "Option::is_none")]
        otherwise: Option<String>,
        to: String,
    },
    /// The fields that hold something, in order, separated by `with`.
    Join {
        join: Vec<String>,
        with: String,
        to: String,
    },
    /// The parts of a text between each `on`, left to right; the last field takes the rest, a missing part is null.
    Split {
        split: String,
        on: String,
        to: Vec<String>,
    },
}

impl FillDecl {
    /// The fields of the record it writes.
    pub fn to(&self) -> Vec<&str> {
        match self {
            FillDecl::Pick { to, .. } | FillDecl::Join { to, .. } => vec![to],
            FillDecl::Split { to, .. } => to.iter().map(String::as_str).collect(),
        }
    }

    /// The fields of the target it reads.
    pub fn reads(&self) -> Vec<&str> {
        match self {
            FillDecl::Pick { pick, .. } => vec![pick],
            FillDecl::Join { join, .. } => join.iter().map(String::as_str).collect(),
            FillDecl::Split { split, .. } => vec![split],
        }
    }

    /// The texts it gives, one per `to`, from the target's (`text`: none for an empty field). A `pick` without `map`
    /// copies the value itself, whatever its type: the caller does it.
    pub fn texts(&self, text: &dyn Fn(&str) -> Option<String>) -> Vec<Option<String>> {
        let full = |f: &str| text(f).filter(|v| !v.is_empty());
        match self {
            FillDecl::Pick {
                pick,
                map,
                otherwise,
                ..
            } => {
                let v = full(pick);
                vec![match (v, map.is_empty()) {
                    (v, true) => v,
                    (Some(v), false) => map.get(&v).or(otherwise.as_ref()).cloned(),
                    (None, false) => None,
                }]
            }
            FillDecl::Join { join, with, .. } => {
                let vs: Vec<String> = join.iter().filter_map(|f| full(f)).collect();
                vec![(!vs.is_empty()).then(|| vs.join(with))]
            }
            FillDecl::Split { split, on, to } => {
                let v = full(split).unwrap_or_default();
                let mut parts = v.splitn(to.len(), on.as_str()).map(str::trim);
                to.iter()
                    .map(|_| parts.next().filter(|p| !p.is_empty()).map(str::to_string))
                    .collect()
            }
        }
    }
}

/// May a caller write `f` themself, by a create, an update or a command? A `to` field no caller writes is locked: the
/// server alone computes it.
pub fn writable(b: &Blueprint, f: &str) -> bool {
    let open = |fields: Option<&Vec<String>>| fields.is_none_or(|fs| fs.iter().any(|x| x == f));
    open(b.create.as_ref().and_then(|c| c.fields.as_ref()))
        || open(b.update.as_ref().and_then(|u| u.fields.as_ref()))
        || b.commands
            .values()
            .any(|c| c.fields.iter().any(|x| x == f) || c.set.contains_key(f))
}

/// Checks the `fill` of `f`, whose targets are records of `tb`; `taken` holds the fields other entries write.
pub(crate) fn check<'a>(
    b: &'a Blueprint,
    tb: &Blueprint,
    f: &Field,
    fill: &'a [FillDecl],
    taken: &mut BTreeSet<&'a str>,
) -> Result<(), String> {
    if fill.is_empty() {
        return Ok(());
    }
    if f.single_ref().is_none() {
        return Err("fill: needs a single reference".into());
    }
    for d in fill {
        let mut froms = vec![];
        for r in d.reads() {
            let ty = match tb.field(r) {
                None if r == DISPLAY && tb.display.is_some() => FieldType::Text,
                Some(x) if x.name != "id" && x.ref_to.is_none() && x.ty != FieldType::Json => x.ty,
                _ => return Err(format!("fill: {r} is not a plain field of {}", tb.entity)),
            };
            // A copy would show what the target hides from its own readers (ADR 004).
            if internal(tb, r) {
                return Err(format!("fill: {r} is internal"));
            }
            froms.push((r, ty));
        }
        let as_text = match d {
            FillDecl::Pick { map, otherwise, .. } => {
                if map.is_empty() && otherwise.is_some() {
                    return Err("fill: else is for a map".into());
                }
                let from = tb.field(froms[0].0);
                if let Some(v) = from.and_then(|x| listed(x, map.keys())) {
                    return Err(format!("fill: {v} is not an option of {}", froms[0].0));
                }
                !map.is_empty()
            }
            FillDecl::Join { join, .. } => {
                if join.len() < 2 {
                    return Err("fill: join needs two fields or more".into());
                }
                // A number reads as its digits; the other types have no one text form.
                froms.retain(|(_, ty)| *ty != FieldType::Int);
                true
            }
            FillDecl::Split { on, to, .. } => {
                if on.is_empty() || to.len() < 2 {
                    return Err("fill: split needs a separator and two fields or more".into());
                }
                true
            }
        };
        if let Some((r, _)) = froms
            .iter()
            .find(|(_, ty)| as_text && *ty != FieldType::Text)
        {
            return Err(format!("fill: {r} is not a text"));
        }
        for to in d.to() {
            let tf = target_field(b, f, to)?;
            if !taken.insert(&tf.name) {
                return Err(format!("fill: {to} is written twice"));
            }
            let ty = if as_text { FieldType::Text } else { froms[0].1 };
            if tf.ty != ty {
                return Err(format!("fill: {to} is of another type"));
            }
            if let FillDecl::Pick { map, otherwise, .. } = d
                && let Some(v) = listed(tf, map.values().chain(otherwise))
            {
                return Err(format!("fill: {v} is not an option of {to}"));
            }
        }
    }
    Ok(())
}

/// Checks the `fill` of a connector's field: it reads what a suggestion holds, and every field it writes is one a person
/// may write, because the server cannot check an outside answer again. The field itself takes the suggestion's label,
/// unless an entry gives it a part (the street, when the town has a field of its own).
pub(crate) fn check_connector<'a>(
    b: &'a Blueprint,
    f: &'a Field,
    fill: &'a [FillDecl],
    taken: &mut BTreeSet<&'a str>,
) -> Result<(), String> {
    for d in fill {
        if let Some(r) = d
            .reads()
            .into_iter()
            .find(|r| *r != DISPLAY && !SUGGESTED.contains(r))
        {
            return Err(format!("fill: {r} is not part of a suggestion"));
        }
        for to in d.to() {
            let tf = if to == f.name {
                f
            } else {
                target_field(b, f, to)?
            };
            if tf.ty != FieldType::Text {
                return Err(format!("fill: {to} is of another type"));
            }
            if !writable(b, to) {
                return Err(format!(
                    "fill: {to} is locked, an outside answer fills none"
                ));
            }
            if !taken.insert(&tf.name) {
                return Err(format!("fill: {to} is written twice"));
            }
        }
    }
    Ok(())
}

/// A field a copy may land in: a plain, nullable one that decides neither access nor the record's state.
fn target_field<'a>(b: &'a Blueprint, f: &Field, to: &str) -> Result<&'a Field, String> {
    let plain = b.field(to).filter(|x| {
        x.name != "id" && x.name != f.name && x.ref_to.is_none() && x.ty != FieldType::Json
    });
    let tf = plain.ok_or_else(|| format!("fill: {to} is not a plain field of the record"))?;
    if !tf.nullable {
        return Err(format!("fill: {to} is not nullable"));
    }
    let attr = b
        .access
        .as_ref()
        .is_some_and(|a| a.attrs.values().any(|x| x.field == to));
    let state = b.lifecycle.as_ref().is_some_and(|l| l.field == to);
    if attr || state || internal(b, to) || crate::KERNEL_COLUMNS.contains(&to) {
        return Err(format!(
            "fill: {to} decides access, is the state, or is internal"
        ));
    }
    Ok(tf)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(yaml: &str, rec: &[(&str, &str)]) -> Vec<Option<String>> {
        let d: FillDecl = serde_yaml_ng::from_str(yaml).unwrap();
        d.texts(&|f| {
            rec.iter()
                .find(|(k, _)| *k == f)
                .map(|(_, v)| v.to_string())
        })
    }

    #[test]
    fn the_operations_give_what_the_adr_says() {
        let some = |v: &str| Some(v.to_string());
        let r = [("a", "x"), ("b", ""), ("c", "z"), ("n", "Ada May Lee")];
        assert_eq!(texts("{ pick: a, to: t }", &r), [some("x")]);
        assert_eq!(texts("{ pick: b, to: t }", &r), [None]);
        let map = "{ pick: a, map: { x: one }, else: other, to: t }";
        assert_eq!(texts(map, &r), [some("one")]);
        assert_eq!(texts(&map.replace("x:", "y:"), &r), [some("other")]);
        assert_eq!(texts("{ pick: a, map: { y: one }, to: t }", &r), [None]);
        assert_eq!(
            texts(&map.replace("pick: a", "pick: b"), &r),
            [None],
            "an empty field has no else"
        );
        assert_eq!(
            texts("{ join: [a, b, c], with: ', ', to: t }", &r),
            [some("x, z")],
            "an empty field leaves no separator"
        );
        assert_eq!(texts("{ join: [b, d], with: ' ', to: t }", &r), [None]);
        assert_eq!(
            texts("{ split: n, on: ' ', to: [t, u] }", &r),
            [some("Ada"), some("May Lee")],
            "the last takes the rest"
        );
        assert_eq!(
            texts("{ split: a, on: ' ', to: [t, u] }", &r),
            [some("x"), None],
            "a missing part"
        );
        for bad in [
            "{ pick: a, eval: x, to: t }",
            "{ pick: a }",
            "{ template: x, to: t }",
        ] {
            assert!(serde_yaml_ng::from_str::<FillDecl>(bad).is_err(), "{bad}");
        }
    }
}
