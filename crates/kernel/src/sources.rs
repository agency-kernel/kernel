//! The source of a field's choices (ADR 035), checked on the row as stored: a chosen record is one the writer sees,
//! in a live state, that fits the fields it depends on. The form offers the same set; this is the wall.
use std::collections::BTreeMap;

use kernel_api::{Cause, Clock, PortResult, Reason, Record, RequestCtx, Value};
use manifest::{Blueprint, CommandDecl, DependsDecl, Field, ROLES, WhenEmpty};
use serde_json::json;
use uuid::Uuid;

use crate::access::Residual;
use crate::catalog::{Table, intern};
use crate::{Kernel, KernelError, Session, query};

/// A declared source, resolved to its target table (blueprint `source`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub target: &'static str,
    /// The fixed values (`ref_where`) and the live states, as conditions on the target.
    fixed: Vec<Cond>,
    live: Option<Cond>,
    generated_by: Option<String>,
    /// Each dependency with the target's column it compares.
    depends: Vec<(DependsDecl, &'static str)>,
    /// The text field for a choice outside the list: never set beside this one.
    other: Option<String>,
    pub(crate) fill: Vec<manifest::FillDecl>,
    /// The fields `fill` writes that no caller may: always the server's copy.
    pub(crate) locked: Vec<String>,
}

/// `column` of the target holds one of `any`, or, with `or_empty`, nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cond {
    pub column: &'static str,
    pub any: Vec<String>,
    pub or_empty: bool,
}

/// The target holds exactly `value` in `column`.
pub(crate) fn holds(column: &'static str, value: String) -> Cond {
    Cond {
        column,
        any: vec![value],
        or_empty: false,
    }
}

impl Source {
    /// The source of field `f` of `b`, whose target blueprint is `tb` in table `target` (names are checked at load).
    pub(crate) fn of(
        b: &Blueprint,
        f: &Field,
        tb: &Blueprint,
        target: &'static str,
    ) -> Option<Source> {
        let s = f.source.as_ref()?;
        let cond = |column: &str, any: Vec<String>| Cond {
            column: intern(column),
            any,
            or_empty: false,
        };
        Some(Source {
            target,
            fixed: f
                .ref_where
                .iter()
                .map(|(k, v)| cond(k, vec![v.clone()]))
                .collect(),
            live: match (&tb.lifecycle, s.live.is_empty()) {
                (Some(lc), false) => Some(cond(&lc.field, s.live.clone())),
                _ => None,
            },
            generated_by: s.generated_by.clone(),
            depends: s
                .depends
                .iter()
                .map(|d| (d.clone(), intern(&d.match_field)))
                .collect(),
            other: s.other.clone(),
            fill: s.fill.clone(),
            locked: crate::sources_fill::locked(b, s),
        })
    }

    /// The record's own fields this source follows: a write of one asks the choice again.
    pub(crate) fn parents(&self) -> impl Iterator<Item = &str> {
        let on = self.depends.iter().map(|(d, _)| d.on.as_str());
        on.filter(|on| *on != ROLES)
    }

    /// What the field `d` depends on asks of the target; none: nothing. An empty parent asks for a value nothing holds.
    fn asked(d: &DependsDecl, column: &'static str, rec: &Record) -> Option<Cond> {
        let any = match held_by(rec, &d.on) {
            v if v.is_empty() && d.when_empty == WhenEmpty::Any => return None,
            v if d.map.is_empty() => v,
            v => (v.iter().filter_map(|v| d.map.get(v)).flatten().cloned()).collect(),
        };
        // `or_empty` widens a set parent's choices, never an empty parent's.
        let or_empty = d.or_empty && !any.is_empty();
        Some(Cond {
            column,
            any,
            or_empty,
        })
    }

    /// The state a new choice must be in; none for a row created with the values of the record it is generated from.
    fn live(&self, before: Option<&Record>, rec: &Record) -> Option<Cond> {
        let by = self.generated_by.as_ref().and_then(|f| rec.get(f));
        let generated = before.is_none() && matches!(by, Some(Value::Uuid(_)));
        self.live.clone().filter(|_| !generated)
    }

    /// What the record's own fields ask of the target.
    fn by_fields(&self, rec: &Record) -> Vec<Cond> {
        let of_fields = self.depends.iter().filter(|(d, _)| d.on != ROLES);
        of_fields
            .filter_map(|(d, column)| Source::asked(d, column, rec))
            .collect()
    }

    /// What the caller's roles ask of the target.
    fn by_roles(&self, roles: &[String]) -> Vec<Cond> {
        let of_roles = self.depends.iter().filter(|(d, _)| d.on == ROLES);
        of_roles
            .map(|(d, column)| {
                let any = role_values(d, roles);
                let or_empty = d.or_empty && !any.is_empty();
                Cond {
                    column,
                    any,
                    or_empty,
                }
            })
            .collect()
    }
}

/// The values the parent `on` holds, sorted, each once: a target fits a list when it fits one of them, whatever their
/// order. An id reads the same however it was written.
fn held_by(rec: &Record, on: &str) -> Vec<String> {
    let mut held = match rec.get(on) {
        Some(Value::Text(v)) if !v.is_empty() => vec![v.clone()],
        Some(Value::Uuid(v)) => vec![v.to_string()],
        Some(Value::Json(serde_json::Value::Array(xs))) => xs
            .iter()
            .filter_map(|x| x.as_str())
            .map(|x| Uuid::parse_str(x).map_or_else(|_| x.to_string(), |id| id.to_string()))
            .collect(),
        _ => vec![],
    };
    held.sort();
    held.dedup();
    held
}

/// The values a `$roles` entry allows the holder of `roles`: the union over them.
fn role_values(d: &DependsDecl, roles: &[String]) -> Vec<String> {
    let mut any: Vec<String> = roles
        .iter()
        .filter_map(|r| d.map.get(r))
        .flatten()
        .cloned()
        .collect();
    any.sort();
    any.dedup();
    any
}

/// The ids a reference, or a list of them, holds.
fn ids_of(v: Option<&Value>) -> Vec<Uuid> {
    match v {
        Some(Value::Uuid(id)) => vec![*id],
        Some(Value::Json(serde_json::Value::Array(xs))) => xs
            .iter()
            .filter_map(|x| Uuid::parse_str(x.as_str()?).ok())
            .collect(),
        _ => vec![],
    }
}

/// The choices `rec` holds through the sources of `t`: the target table and the id of each.
pub(crate) fn choices(t: &Table, rec: &Record) -> Vec<(&'static str, Uuid)> {
    let ids = |f: &str, target| ids_of(rec.get(f)).into_iter().map(move |id| (target, id));
    t.sources
        .iter()
        .flat_map(|(f, src)| ids(f, src.target))
        .collect()
}

impl Kernel {
    /// Checks every source of `t` on `rec`, the row as this write stored it (`before`: the row it replaced, none for a
    /// create); a refusal rolls the write back. An id the record did not hold must be visible to the writer, live and
    /// fit every condition, else `field.ref_not_found`, the answer for an id nobody holds. An id it already held is
    /// asked again only when a field it depends on changed, and then only that it is visible and fits the record's own
    /// fields: `field.choice_outdated` otherwise, for a hidden target and a wrong one alike. An id a command's cascade
    /// hands on fitted the first record: here it must be visible, live and of the declared list, whatever this record's
    /// own fields ask.
    pub(crate) async fn check_sources(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        before: Option<&Record>,
        rec: &Record,
    ) -> Result<(), KernelError> {
        let given = s.handed.lock().map(|h| h.clone()).unwrap_or_default();
        for (f, src) in &t.sources {
            if let Some(o) = &src.other
                && !matches!(rec.get(*f), None | Some(Value::Null))
                && crate::text_of(rec, o).is_some_and(|v| !v.is_empty())
            {
                return Err(KernelError::Invalid(
                    Reason::new("field.other_with_choice").with("field", o.as_str()),
                ));
            }
            let held = ids_of(before.and_then(|b| b.get(*f)));
            let (kept, new): (Vec<Uuid>, Vec<Uuid>) = ids_of(rec.get(*f))
                .into_iter()
                .partition(|id| held.contains(id));
            let mut conds = src.fixed.clone();
            conds.extend(src.by_fields(rec));
            let moved: Vec<_> = src
                .depends
                .iter()
                .filter(|(d, _)| {
                    d.on != ROLES
                        && before.is_some_and(|b| held_by(b, &d.on) != held_by(rec, &d.on))
                })
                .collect();
            if let Some((first, _)) = moved.first()
                && !self.all_fit(s, ctx, src.target, &kept, &conds).await?
            {
                // Names the changed parent the choice no longer fits; the first one for a hidden target, fit or not.
                let mut d = first;
                for (x, column) in &moved {
                    let own = Vec::from_iter(Source::asked(x, column, rec));
                    if !self.all_fit(s, ctx, src.target, &kept, &own).await? {
                        d = x;
                        break;
                    }
                }
                return Err(KernelError::Invalid(
                    Reason::new("field.choice_outdated")
                        .with("field", *f)
                        .with("on", d.on.as_str()),
                ));
            }
            let (handed, new): (Vec<Uuid>, Vec<Uuid>) = new
                .into_iter()
                .partition(|id| given.contains(&(src.target, *id)));
            let mut rest = Vec::from_iter(src.live(before, rec));
            rest.extend(src.by_roles(&s.principal.roles));
            conds.extend(rest.clone());
            rest.extend(src.fixed.clone());
            if !self.all_fit(s, ctx, src.target, &new, &conds).await?
                || !self.all_fit(s, ctx, src.target, &handed, &rest).await?
            {
                return Err(KernelError::Invalid(
                    Reason::new("field.ref_not_found").with("field", *f),
                ));
            }
        }
        Ok(())
    }

    /// The choices of `t` that `given` empties because `after` changes a field they depend on and they no longer fit
    /// it: kept, this write is refused (`field.choice_outdated`), so whoever may make the change may empty them too.
    pub(crate) async fn outgrown(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        before: &Record,
        after: &Record,
        given: &Record,
    ) -> Result<Vec<&'static str>, KernelError> {
        let mut out = vec![];
        for (f, src) in &t.sources {
            let moved = |on: &str| held_by(before, on) != held_by(after, on);
            if given.get(*f) == Some(&Value::Null) && src.parents().any(moved) {
                let mut conds = src.fixed.clone();
                conds.extend(src.by_fields(after));
                let held = ids_of(before.get(*f));
                if !self.all_fit(s, ctx, src.target, &held, &conds).await? {
                    out.push(*f);
                }
            }
        }
        Ok(out)
    }

    /// Does the writer see every one of `ids`, each fitting `conds`? One query, none for no id.
    pub(crate) async fn all_fit(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        target: &str,
        ids: &[Uuid],
        conds: &[Cond],
    ) -> Result<bool, KernelError> {
        if ids.is_empty() {
            return Ok(true);
        }
        let tt = self.exposed(target)?;
        let view = self.residual(s, ctx, tt, "view")?;
        if view == Residual::Never {
            return Ok(false);
        }
        let q = query::ids_fitting(tt, ctx.tenant, ids, &view, conds)?;
        Ok(s.tx.query(&q).await?.len() == ids.len())
    }

    /// Refuses a caller the policies do not let ask the outside lookups, and anyone but a person signed in.
    pub async fn check_lookup(&self, ctx: &RequestCtx) -> PortResult<()> {
        if ctx.cause != Cause::User {
            return Err(KernelError::Forbidden.into());
        }
        let s = self.open(ctx, false).await?;
        let now = self.clock.now(ctx.tenant).timestamp();
        let ok = s
            .engine
            .lookup_allowed(ctx.tenant, ctx.actor, &s.principal, now);
        let r = if ok {
            Ok(())
        } else {
            Err(KernelError::Forbidden)
        };
        Ok(self.finish(s, r).await?)
    }

    /// The sources of `b`'s fields as a client reads them (`/v1/meta`), by field: the caller's roles are resolved to
    /// the values they allow, and the map by role is never served.
    pub async fn source_meta(
        &self,
        ctx: &RequestCtx,
        b: &Blueprint,
    ) -> PortResult<BTreeMap<String, serde_json::Value>> {
        let declared = || {
            b.fields
                .iter()
                .filter_map(|f| Some((f, f.source.as_ref()?)))
        };
        let by_role = declared().any(|(_, s)| s.depends.iter().any(|d| d.on == ROLES));
        let roles = if by_role {
            let s = self.open(ctx, false).await?;
            let roles = s.principal.roles.clone();
            self.finish(s, Ok(())).await?;
            roles
        } else {
            vec![]
        };
        let entry = |d: &DependsDecl| {
            if d.on == ROLES {
                return json!({ "match": d.match_field, "values": role_values(d, &roles), "or_empty": d.or_empty });
            }
            let mut j = json!({ "on": d.on, "match": d.match_field, "or_empty": d.or_empty, "when_empty": d.when_empty });
            if !d.map.is_empty() {
                j["map"] = json!(d.map);
            }
            j
        };
        Ok(declared()
            .map(|(f, s)| {
                let depends: Vec<_> = s.depends.iter().map(entry).collect();
                let mut j = json!({
                    "where": f.ref_where, "live": s.live, "depends": depends, "code": s.code,
                    "search": s.search, "auto_select": s.auto_select, "other": s.other,
                    "fill": s.fill, "locked": crate::sources_fill::locked(b, s),
                });
                if let Some(c) = s.connector {
                    j["connector"] = json!(c);
                }
                (f.name.clone(), j)
            })
            .collect())
    }
}

/// The field with a source that input `input` of `c` writes (`set: { <field>: inputs.<input> }`), and that source as
/// `/v1/meta` serves it for this command: a dependency on a field the command itself sets to a text is resolved to
/// the values it allows, so the form offers that list and no other. `served` is [`Kernel::source_meta`]'s answer.
pub fn input_source<'a>(
    b: &'a Blueprint,
    c: &CommandDecl,
    input: &str,
    served: &BTreeMap<String, serde_json::Value>,
) -> Option<(&'a Field, serde_json::Value)> {
    let from = format!("inputs.{input}");
    let (name, _) = c.set.iter().find(|(_, src)| src.trim() == from)?;
    let f = b.field(name)?;
    let s = f.source.as_ref()?;
    let mut j = served.get(name)?.clone();
    for (i, d) in s.depends.iter().enumerate() {
        let set = c.set.get(&d.on).map(|src| src.trim());
        let text = set.and_then(|x| x.strip_prefix('\'')?.strip_suffix('\''));
        if let Some(v) = text {
            let values = if d.map.is_empty() {
                vec![v.to_string()]
            } else {
                d.map.get(v).cloned().unwrap_or_default()
            };
            j["depends"][i] =
                json!({ "match": d.match_field, "values": values, "or_empty": d.or_empty });
        }
    }
    Some((f, j))
}

#[cfg(test)]
mod lookup_tests {
    use crate::access::{AccessEngine, PrincipalInfo};
    use kernel_api::{ActorId, TenantId};
    use uuid::Uuid;

    /// The pack's own wall, behind the one of `check_lookup` on the cause.
    #[test]
    fn no_system_principal_asks_a_lookup() {
        let engine = AccessEngine::builtin().unwrap();
        let asks = |role: &str| {
            let p = PrincipalInfo {
                roles: vec![role.to_string()],
                ..Default::default()
            };
            let tenant = TenantId(Uuid::new_v4());
            engine.lookup_allowed(tenant, ActorId(Uuid::new_v4()), &p, 0)
        };
        assert!(asks("tutor"), "a tutor asks");
        for role in ["timer", "flow", "webhook", "reminders", "planning"] {
            assert!(
                !asks(&format!("system_{role}")),
                "system_{role} asks a lookup"
            );
        }
    }
}

#[cfg(test)]
mod parent_tests {
    use super::held_by;
    use kernel_api::{Record, Value};
    use serde_json::json;

    /// A list is read as a set, and an id the same in capitals: else a choice that fits is refused, and a list put in
    /// another order counts as a change.
    #[test]
    fn a_list_parent_is_a_set_of_values() {
        let held = |v: serde_json::Value| {
            let rec = Record::from([("on".to_string(), Value::Json(v))]);
            held_by(&rec, "on")
        };
        let id = "01a2b322-0000-4000-8000-00000000000a";
        assert_eq!(held(json!([id.to_uppercase()])), [id], "AN ID IN CAPITALS");
        assert_eq!(
            held(json!(["b", "a", "b"])),
            held(json!(["a", "b"])),
            "A LIST IN ANOTHER ORDER"
        );
        assert!(held(json!([])).is_empty() && held(json!(null)).is_empty());
    }
}
