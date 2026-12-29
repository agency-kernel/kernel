//! Who creates, moves or calls off which kind of record (blueprint `access.doers`): the agency lists the roles per
//! kind. Nothing here names an entity, a kind or a role.
//!
//! - **Policies are the ceiling.** What a list lets a role do is asked of the policies for the caller holding only their
//!   listed roles ([`Kernel::residual_as`]): a role opens nothing outside its own reach, and one held elsewhere nothing here.
//! - **Every path.** Creates, commands and updates ask it where they ask the policies, so a batch, a series edit and
//!   the row flags give one answer.
//! - **People only.** An automation or the platform is judged by its own policy, as `creators`.
//! - **The first record decides.** What a write's cascades do to related records is asked of the policies alone: whoever
//!   may move a group session moves its parts with it, and moves none of them by itself.
//! - **Closed by default.** A kind nobody is listed for is done by nobody.
use std::collections::{BTreeMap, BTreeSet};

use kernel_api::{Cause, Record, RequestCtx, Value};

use crate::access::{Clause, Explained, Residual, both};
use crate::cascade::Trigger;
use crate::catalog::Table;
use crate::readers::{Lists, entries};
use crate::{Kernel, KernelError, Session};

/// `access.doers` as the kernel reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doers {
    /// The fields that say the kind, each with the value a create that gives none gets.
    of: Vec<(String, Option<String>)>,
    /// How many kinds there are.
    kinds: usize,
    pub(crate) create: Option<String>,
    pub(crate) commands: BTreeMap<String, String>,
    pub(crate) fields: BTreeMap<String, String>,
}

impl Doers {
    pub(crate) fn of(d: &manifest::DoersDecl, b: &manifest::Blueprint) -> Self {
        let options = |f: &String| b.field(f).map_or(0, |f| f.rules.options.len());
        let default = |f: &String| b.field(f)?.default.as_ref()?.as_str().map(str::to_string);
        Self {
            of: (d.of.iter()).map(|f| (f.clone(), default(f))).collect(),
            kinds: d.of.iter().map(options).product(),
            create: d.create.clone(),
            commands: d.commands.clone(),
            fields: d.fields.clone(),
        }
    }

    /// The kind of `rec` as an entry names it: `value:value`; `None` where a field holds none.
    pub(crate) fn kind(&self, rec: &Record) -> Option<String> {
        let v = self.of.iter().map(|(f, default)| match rec.get(f) {
            Some(Value::Text(v)) => Some(v.as_str()),
            None => default.as_deref(),
            Some(_) => None,
        });
        Some(v.collect::<Option<Vec<_>>>()?.join(":"))
    }

    /// Every setting it names: read with the other role lists when a session opens.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &String> {
        let some = self.create.iter().chain(self.commands.values());
        some.chain(self.fields.values())
    }

    /// The lists `w` was held to, and those of the fields it changed: its cascades write the same ones.
    pub(crate) fn asked(&self, w: &Trigger<'_>) -> BTreeSet<String> {
        let run = w.command.and_then(|(name, _)| self.commands.get(name));
        let made = self.create.as_ref().filter(|_| w.ev.created);
        let now = |f: &str| w.before.is_none_or(|b| b.get(f) != w.rec.get(f));
        let set = w.ev.fields.iter().map(String::as_str).filter(|f| now(f));
        let by = run.into_iter().chain(made);
        by.chain(self.of_fields(&set.collect())).cloned().collect()
    }

    /// The lists an update asks that changes `changed`.
    pub(crate) fn of_fields(&self, changed: &BTreeSet<&str>) -> BTreeSet<&String> {
        let hit = self
            .fields
            .iter()
            .filter(|(f, _)| changed.contains(f.as_str()));
        hit.map(|(_, key)| key).collect()
    }
}

/// What `role` creates in `t` as the page of what each role may do says it: `x`, what the policies let it create, less
/// the kinds whose list does not name it.
pub(crate) fn explain_create(t: &Table, role: &str, lists: &Lists, x: Explained) -> Explained {
    let created = t.doers.as_ref().and_then(|d| Some((d, d.create.as_ref()?)));
    let Some((d, key)) = created.filter(|_| x.decision != "never") else {
        return x;
    };
    let mine = entries(lists, key).filter(|(r, _)| *r == role);
    let kinds: BTreeSet<&str> = mine.map(|(_, k)| k).collect();
    if kinds.len() == d.kinds {
        return x;
    }
    if kinds.is_empty() {
        return Explained {
            decision: "never",
            when: vec![],
            unless: vec![],
        };
    }
    let of_kind = |k: &&str| -> Vec<Clause> {
        let each = d.of.iter().zip(k.split(':'));
        each.map(|((f, _), v)| Clause::Compare {
            field: f.clone(),
            op: "eq",
            value: serde_json::Value::String(v.into()),
        })
        .collect()
    };
    let every = vec![vec![]];
    let when = if x.when.is_empty() { &every } else { &x.when };
    let when = when.iter().flat_map(|w| {
        let with = |k| w.iter().cloned().chain(of_kind(k)).collect();
        kinds.iter().map(with).collect::<Vec<_>>()
    });
    Explained {
        decision: "when",
        when: when.collect(),
        unless: x.unless,
    }
}

impl Kernel {
    /// `may`, what the policies let the caller do (`action`) with records of `t`, held to the roles each of `keys` lists
    /// for the kind of `rec`.
    pub(crate) fn done_by_listed(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        (action, keys): (&str, &BTreeSet<&String>),
        rec: &Record,
        may: Residual,
    ) -> Result<Residual, KernelError> {
        let Some(d) = t.doers.as_ref().filter(|_| ctx.cause == Cause::User) else {
            return Ok(may);
        };
        let led = (s.cascade_lists.lock()).map_or_else(|_| BTreeSet::new(), |l| l.clone());
        let mut out = may;
        for key in keys.iter().filter(|k| !led.contains(**k)) {
            let Some(kind) = d.kind(rec) else {
                return Ok(Residual::Never);
            };
            let listed = roles(&s.reader_lists, key, Some(&kind));
            out = both(out, self.residual_as(s, ctx, t, Some(&listed), action)?);
        }
        Ok(out)
    }

    /// Whether the caller creates some kind of record of `t`: what its list leaves of `may`.
    pub(crate) fn creates_as_listed(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        may: bool,
    ) -> Result<bool, KernelError> {
        let key = t.doers.as_ref().and_then(|d| d.create.as_ref());
        let Some(key) = key.filter(|_| may && ctx.cause == Cause::User) else {
            return Ok(may);
        };
        let listed = roles(&s.reader_lists, key, None);
        Ok(self.residual_as(s, ctx, t, Some(&listed), "create")? != Residual::Never)
    }
}

/// The roles `key` lists, for `kind` or (`None`) for any.
fn roles(lists: &Lists, key: &str, kind: Option<&str>) -> Vec<String> {
    let of = entries(lists, key).filter(|(_, k)| kind.is_none_or(|w| w == *k));
    let roles: BTreeSet<&str> = of.map(|(role, _)| role).collect();
    roles.into_iter().map(str::to_string).collect()
}
