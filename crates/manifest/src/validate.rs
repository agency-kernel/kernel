//! Load-time checks. Everything a pack author can get wrong without a tenant is refused here.
use std::collections::{BTreeMap, BTreeSet};

use crate::model::*;
use crate::targets::{
    AppliesWhen, Audiences, Dimension, DimensionSource, Entry, TARGET_IN_NAME, TARGET_NOT_ALLOWED,
    TargetedValue, TargetsFile, UNKNOWN_TARGET, check_slot, kernel_audiences,
};
use crate::ui::{Node, Overlay, property_entries};
use crate::{ManifestError, err};

/// Closure tables the kernel provides for `in` on hierarchies.
pub const CLOSURES: [&str; 1] = ["org_closure"];
/// Entity types principals and references may point to (core vocabulary).
pub const REF_TYPES: [&str; 3] = ["Tenant", "OrgUnit", "User"];
/// Named value formats a field rule may use (checked by the kernel, mirrored by clients).
/// Named value formats and their pattern: the one source for the kernel's check and the clients' (served in the
/// entity metadata). The pattern uses the syntax shared by Rust `regex` and JavaScript `RegExp`.
pub const FORMATS: [(&str, &str); 1] = [("email", r"^[^@\s]+@[^@\s.][^@\s]*\.[^@\s]*[^@\s.]$")];

/// The pattern of a declared format.
pub fn format_pattern(name: &str) -> Option<&'static str> {
    FORMATS.iter().find(|(n, _)| *n == name).map(|(_, p)| *p)
}

/// Columns the kernel adds to every tenant table.
pub const KERNEL_COLUMNS: [&str; 3] = ["tenant_id", "version", "updated_at"];

/// The kernel's version column: 1 at create, one more on every update or command (optimistic concurrency, GT13).
pub const VERSION: &str = "version";

/// The kernel's own tables (its tenant tables and the control plane's `tenants`). No pack may declare an entity or
/// a table with one of these names: it would override a kernel entity. The kernel's catalogue test
/// `kernel_tables_are_the_ones_packs_may_not_declare` keeps this list equal to the tables the kernel creates.
pub const KERNEL_TABLES: [&str; 14] = [
    "accounts",
    "account_links",
    "tenants",
    "org_closure",
    "trail",
    "config_values",
    "config_versions",
    "org_unit_config_values",
    "contact_points",
    "deliveries",
    "saved_views",
    "jobs",
    "command_replays",
    "access_policies",
];

fn ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() < 64
        && s.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn code(s: &str) -> bool {
    !s.is_empty() && s.split('.').all(ident)
}

/// Default reason of a field lock.
pub const LOCKED: &str = "field.locked";

/// A guard's or lock's reason is declared, and is a conflict (409: the state forbids the change, ADR 024).
fn conflict_code(m: &Manifest, f: &str, what: &str, code: &str) -> Result<(), ManifestError> {
    match m.reason(code) {
        Some(r) if r.status == 409 => Ok(()),
        Some(r) => Err(err(
            f,
            format!("{what}: reason {code} has status {}, not 409", r.status),
        )),
        None => Err(err(f, format!("{what}: reason {code} is not declared"))),
    }
}

/// A blueprint's overlap rule: typed fields, known states, a declared 409.
fn conflict_decl(
    m: &Manifest,
    b: &Blueprint,
    states: &BTreeSet<&str>,
    c: &ConflictDecl,
) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    let typed = |name: &str, ty: FieldType| match b.field(name) {
        Some(fd) if fd.ty == ty => Ok(()),
        _ => Err(err(f, format!("conflicts: {name} is not a {ty:?} field"))),
    };
    typed(&c.starts, FieldType::Timestamp)?;
    typed(&c.ends, FieldType::Timestamp)?;
    if c.over.is_empty() {
        return Err(err(f, "conflicts: `over` names no field".to_string()));
    }
    for o in &c.over {
        typed(o, FieldType::Uuid)?;
    }
    if let Some(s) = c
        .ignore_states
        .iter()
        .find(|s| !states.contains(s.as_str()))
    {
        return Err(err(f, format!("conflicts: unknown state {s}")));
    }
    if let Some(g) = &c.group {
        match b.field(g) {
            Some(fd)
                if fd.ty == FieldType::Uuid && fd.ref_to.as_deref() == Some(b.entity.as_str()) => {}
            _ => {
                return Err(err(
                    f,
                    format!("conflicts: group {g} is not a reference to {}", b.entity),
                ));
            }
        }
    }
    if let Some(s) = c.group_shares.iter().find(|s| !c.over.contains(s)) {
        return Err(err(
            f,
            format!("conflicts: group_shares {s} is not an `over` field"),
        ));
    }
    if !c.group_shares.is_empty() && c.group.is_none() {
        return Err(err(f, "conflicts: group_shares needs a group".to_string()));
    }
    conflict_code(m, f, "conflicts", &c.refused)
}

/// Inputs, guards and `set` of one command.
fn command_rules(
    m: &Manifest,
    b: &Blueprint,
    name: &str,
    c: &CommandDecl,
    label: &dyn Fn(&str, &str) -> Result<(), ManifestError>,
) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    let mut seen = BTreeSet::new();
    for i in &c.inputs {
        let what = format!("command {name}: input {}", i.name);
        if !ident(&i.name) || !seen.insert(i.name.as_str()) {
            return Err(err(f, format!("{what} is malformed or declared twice")));
        }
        label(f, &i.label)?;
        let text = i.ty == FieldType::Text;
        if (!i.options.is_empty() || i.format.is_some()) && !text {
            return Err(err(f, format!("{what}: options and format need type text")));
        }
        if (i.min.is_some() || i.max.is_some()) && !(text || i.ty == FieldType::Int) {
            return Err(err(f, format!("{what}: min and max need type text or int")));
        }
        if text && i.min.is_some_and(|v| v < 0) {
            return Err(err(f, format!("{what}: a length cannot be negative")));
        }
        if let (Some(lo), Some(hi)) = (i.min, i.max)
            && lo > hi
        {
            return Err(err(f, format!("{what}: min is above max")));
        }
        let mut opts = BTreeSet::new();
        for o in &i.options {
            if !ident(o) || !opts.insert(o.as_str()) {
                return Err(err(
                    f,
                    format!("{what}: option {o} is malformed or repeated"),
                ));
            }
            label(f, &format!("{}.{o}", i.label))?;
        }
        if let Some(w) = &i.required_when {
            if i.required {
                return Err(err(f, format!("{what}: required and required_when")));
            }
            crate::cel::check_bool(w, &crate::cel::inputs_env(c))
                .map_err(|e| err(f, format!("{what}: required_when: {e}")))?;
        }
    }
    let env = crate::cel::command_env(m, b, c);
    for g in &c.guards {
        let what = format!("command {name}: guard `{}`", g.require);
        crate::cel::check_bool(&g.require, &env).map_err(|e| err(f, format!("{what}: {e}")))?;
        conflict_code(m, f, &what, &g.refused)?;
    }
    let lifecycle = b.lifecycle.as_ref().map(|l| l.field.as_str());
    for (field, expr) in &c.set {
        let what = format!("command {name}: set {field}");
        // The same fields the kernel refuses at runtime: its own columns, the lifecycle field and the subject of
        // any command of the blueprint (setting one would hand that command to someone else, ADR 004).
        if field == "id"
            || KERNEL_COLUMNS.contains(&field.as_str())
            || Some(field.as_str()) == lifecycle
            || b.commands
                .values()
                .any(|o| o.subject_field.as_deref() == Some(field.as_str()))
        {
            return Err(err(f, format!("{what}: the kernel owns this field")));
        }
        let fd = b
            .field(field)
            .ok_or_else(|| err(f, format!("{what}: unknown field")))?;
        let want = crate::cel::field_ty(fd.ty);
        let got = crate::cel::check(expr, &env).map_err(|e| err(f, format!("{what}: {e}")))?;
        let fits = got == want
            || got == crate::cel::Ty::Dyn
            || want == crate::cel::Ty::Dyn
            || (got == crate::cel::Ty::Null && fd.nullable);
        if !fits {
            return Err(err(
                f,
                format!("{what}: gives {got:?}, the field needs {want:?}"),
            ));
        }
    }
    Ok(())
}

/// Compiles a CEL expression (syntax only; types are checked when evaluated against a record). The parser can
/// panic on truncated input: a panic is a refusal, never a crash of the loader.
pub fn cel_parses(src: &str) -> Result<(), String> {
    let src = src.to_string();
    std::panic::catch_unwind(move || {
        cel_interpreter::Program::compile(&src)
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .unwrap_or_else(|_| Err("the expression does not parse".into()))
}

pub(crate) fn manifest(m: &Manifest) -> Result<(), ManifestError> {
    let label = |file: &str, key: &str| -> Result<(), ManifestError> {
        if m.labels.contains_key(key) {
            Ok(())
        } else {
            Err(err(file, format!("label {key} has no translation")))
        }
    };
    label("pack.yaml", &m.pack_label)?;

    let mut keys = BTreeSet::new();
    for k in &m.registry {
        let f = "config-registry.yaml";
        if !code(&k.key) || !keys.insert(k.key.as_str()) {
            return Err(err(
                f,
                format!("key {} is malformed or declared twice", k.key),
            ));
        }
        if k.ty == KeyType::Int && (k.min.is_none() || k.max.is_none() || k.min > k.max) {
            return Err(err(f, format!("{}: an int key declares min <= max", k.key)));
        }
        if k.ty == KeyType::DateList && (k.min.is_some() || k.max.is_none_or(|m| m < 1)) {
            return Err(err(
                f,
                format!("{}: a date_list key declares max >= 1 (and no min)", k.key),
            ));
        }
        let bounded = matches!(k.ty, KeyType::Int | KeyType::DateList);
        if (!bounded && (k.min.is_some() || k.max.is_some())) || (k.ty != KeyType::Int && k.ceiling)
        {
            return Err(err(
                f,
                format!("{}: bounds and ceiling are for int keys", k.key),
            ));
        }
        let list = matches!(k.ty, KeyType::TextList | KeyType::DateList);
        if k.inherit == Inherit::Union && !(list && k.scopes.contains(&Scope::OrgUnit)) {
            return Err(err(
                f,
                format!(
                    "{}: inherit union is for list keys a unit of the tree may set",
                    k.key
                ),
            ));
        }
        if !k.accepts(&k.default) {
            return Err(err(f, format!("{}: default does not fit the type", k.key)));
        }
        if k.consumers.is_empty() || k.owner.is_empty() || k.scopes.is_empty() {
            return Err(err(
                f,
                format!("{}: owner, scopes and a consumer are required", k.key),
            ));
        }
        label(f, &k.label)?;
    }
    for k in &m.registry {
        if let Some(t) = k.targets.iter().find(|t| Dimension::parse(t).is_none()) {
            return Err(err(
                "config-registry.yaml",
                format!("{}: {UNKNOWN_TARGET}: dimension {t}", k.key),
            ));
        }
    }
    for (key, v) in &m.pack_config {
        let f = "config.yaml";
        let d = m
            .key(key)
            .ok_or_else(|| err(f, format!("{key} is not a declared key")))?;
        if !d.scopes.contains(&Scope::Pack) {
            return Err(err(f, format!("{key} may not be set by a pack")));
        }
        if !d.accepts(v) {
            return Err(err(f, format!("{key}: {v} does not fit the type")));
        }
    }
    targeted_config(m)?;
    target_names(m)?;

    let mut codes = BTreeSet::new();
    for r in &m.reasons {
        let f = "reasons.yaml";
        if !code(&r.code) || !codes.insert(r.code.as_str()) {
            return Err(err(
                f,
                format!("reason {} is malformed or declared twice", r.code),
            ));
        }
        if !(400..600).contains(&r.status) {
            return Err(err(f, format!("{}: status {}", r.code, r.status)));
        }
        // Retrying helps only when another request was in the way (409) or a service is down (503).
        if r.retryable && ![409, 503].contains(&r.status) {
            return Err(err(
                f,
                format!("{}: retryable needs status 409 or 503", r.code),
            ));
        }
        // A job's re-run helps for the same reasons: something was in the way, or a service was down.
        if r.rerun_cures && ![409, 503].contains(&r.status) {
            return Err(err(
                f,
                format!("{}: rerun_cures needs status 409 or 503", r.code),
            ));
        }
        label(f, &r.label())?;
    }

    for (name, sc) in &m.schemas {
        let f = "schemas.yaml";
        if !ident(name) || JSON_SCALARS.contains(&name.as_str()) {
            return Err(err(
                f,
                format!("schema name {name} is malformed or a scalar kind"),
            ));
        }
        let refs: Vec<&String> = match sc {
            JsonSchema::List { items } => vec![items],
            JsonSchema::Object {
                properties,
                optional,
                additional,
            } => {
                if let Some(o) = optional.iter().find(|o| !properties.contains_key(*o)) {
                    return Err(err(f, format!("{name}: optional {o} is not a property")));
                }
                properties.values().chain(additional.iter()).collect()
            }
        };
        for r in refs {
            if !JSON_SCALARS.contains(&r.as_str()) && !m.schemas.contains_key(r) {
                return Err(err(f, format!("{name}: unknown shape {r}")));
            }
        }
    }
    messaging(m, &label)?;
    ui(m)?;

    let mut tables = BTreeSet::new();
    for b in &m.blueprints {
        blueprint(m, b, &label)?;
        if !tables.insert(b.table.as_str()) {
            return Err(err(&b.entity, format!("table {} used twice", b.table)));
        }
    }
    automations(m, &label)?;
    modules(m, &label)?;
    module_reach(m)?;
    for mt in &m.matching.matchers {
        label("matching.yaml", &mt.label)?;
        for r in &mt.request {
            label("matching.yaml", &r.label)?;
        }
        for s in &mt.scoring {
            label("matching.yaml", &format!("{}.rule.{}", mt.label, s.name))?;
        }
    }
    crate::matching::validate(m).map_err(|e| err("matching.yaml", e))?;
    Ok(())
}

/// Principals and automations (docs/automations.md): every name resolves in the pack, every condition parses,
/// every action is a blueprint command a flow may run or a typed message step.
fn automations(
    m: &Manifest,
    label: &dyn Fn(&str, &str) -> Result<(), ManifestError>,
) -> Result<(), ManifestError> {
    let f = "automations.yaml";
    let af = &m.automations;
    let mut ids = BTreeSet::new();
    for p in &af.principals {
        // Causes are the built-in system principals; a declared principal may not take one of their names.
        let cause = CauseName::ALL.iter().any(|c| c.as_str() == p.id);
        if !ident(&p.id) || cause || !ids.insert(p.id.as_str()) {
            return Err(err(
                f,
                format!("principal {} malformed, a cause name or repeated", p.id),
            ));
        }
        label(f, &p.label)?;
    }
    let mut versions = BTreeSet::new();
    for a in &af.automations {
        let what = format!("automation {} v{}", a.id, a.version);
        if !ident(&a.id) || a.version < 1 || !versions.insert((a.id.as_str(), a.version)) {
            return Err(err(f, format!("{what}: malformed or repeated")));
        }
        label(f, &a.label)?;
        if m.principal(&a.run_as).is_none() {
            return Err(err(
                f,
                format!("{what}: run_as {} is not a declared principal", a.run_as),
            ));
        }
        if let Some(w) = &a.when {
            cel_parses(w).map_err(|e| err(f, format!("{what}: when: {e}")))?;
        }
        let entity = a.trigger.entity();
        let b = m
            .blueprint(entity)
            .ok_or_else(|| err(f, format!("{what}: unknown entity {entity}")))?;
        let field = |name: &str, want: Option<FieldType>| -> Result<(), ManifestError> {
            match b.field(name) {
                Some(fd) if want.is_none_or(|t| t == fd.ty) => Ok(()),
                _ => Err(err(f, format!("{what}: field {name} of {entity}"))),
            }
        };
        match &a.trigger {
            Trigger::RecordCreated { .. } => {}
            Trigger::RecordChanged { fields, .. } => {
                for fd in fields {
                    field(fd, None)?;
                }
            }
            Trigger::StateEntered { states, .. } => {
                let lc = b
                    .lifecycle
                    .as_ref()
                    .ok_or_else(|| err(f, format!("{what}: {entity} has no lifecycle")))?;
                if states.is_empty() || states.iter().any(|s| !lc.has_state(s)) {
                    return Err(err(f, format!("{what}: states {states:?}")));
                }
            }
            Trigger::CommandRun { commands, .. } => {
                let uniq: BTreeSet<_> = commands.iter().collect();
                if commands.is_empty()
                    || uniq.len() != commands.len()
                    || commands.iter().any(|c| !b.commands.contains_key(c))
                {
                    return Err(err(f, format!("{what}: commands {commands:?} of {entity}")));
                }
            }
            Trigger::RelativeTime {
                field: fd, offset, ..
            } => {
                field(fd, Some(FieldType::Timestamp))?;
                if offset.minutes.is_some() == offset.days.is_some() {
                    return Err(err(
                        f,
                        format!("{what}: offset needs exactly one of minutes or days"),
                    ));
                }
            }
            Trigger::Schedule {
                at, days, filter, ..
            } => {
                if chrono::NaiveTime::parse_from_str(at, "%H:%M").is_err() {
                    return Err(err(f, format!("{what}: at {at} is not HH:MM")));
                }
                let uniq: BTreeSet<_> = days.iter().collect();
                if uniq.len() != days.len() {
                    return Err(err(f, format!("{what}: repeated day")));
                }
                if let Some(src) = filter {
                    fanout_filter(b, src).map_err(|e| err(f, format!("{what}: filter: {e}")))?;
                }
            }
        }
        if a.actions.is_empty() {
            return Err(err(f, format!("{what}: no action")));
        }
        let mut steps = BTreeSet::new();
        for act in &a.actions {
            match act {
                Action::Command(c) => {
                    let name = &c.name;
                    let cmd = b
                        .commands
                        .get(name)
                        .ok_or_else(|| err(f, format!("{what}: {entity} has no command {name}")))?;
                    if !cmd.by.contains(&CauseName::Flow) {
                        return Err(err(
                            f,
                            format!("{what}: command {name} cannot be run by a flow"),
                        ));
                    }
                    crate::action_inputs::check(cmd, &c.inputs)
                        .map_err(|e| err(f, format!("{what}: command {name}: {e}")))?;
                }
                Action::Notify(n) => {
                    if !ident(&n.id) || !steps.insert(n.id.as_str()) {
                        return Err(err(
                            f,
                            format!("{what}: notify {} malformed or repeated", n.id),
                        ));
                    }
                    field(&n.to, Some(FieldType::Uuid))?;
                    notify_step(m, b, &format!("{}/{}", a.flow(), a.step(&n.id)), n)?;
                }
            }
        }
    }
    Ok(())
}

/// A schedule's fan-out filter: a boolean over `record` and `now` (type-checked like every expression), in the
/// subset that compiles to a list filter, on fields the entity's `list.filter` declares. Value kinds (closed lists,
/// references) are checked again by the kernel's filter checker at start (`Kernel::check_fanout_filters`).
fn fanout_filter(b: &Blueprint, src: &str) -> Result<(), String> {
    let env = crate::cel::Env::from([
        ("record".to_string(), crate::cel::record_ty("record", b)),
        ("now".to_string(), crate::cel::Ty::Timestamp),
    ]);
    crate::cel::check_bool(src, &env)?;
    crate::fanout::to_filter(src, chrono::DateTime::UNIX_EPOCH)?;
    let list = b.list.filter.as_slice();
    match crate::fanout::fields(src)
        .into_iter()
        .find(|x| !list.contains(x))
    {
        Some(x) => Err(format!("{x} is not in the list.filter of {}", b.entity)),
        None => Ok(()),
    }
}

fn blueprint(
    m: &Manifest,
    b: &Blueprint,
    label: &dyn Fn(&str, &str) -> Result<(), ManifestError>,
) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    if !ident(&b.entity) || !ident(&b.table) {
        return Err(err(f, "entity and table must be identifiers"));
    }
    if let Some(k) = [&b.entity, &b.table]
        .into_iter()
        .find(|n| KERNEL_TABLES.contains(&n.as_str()))
    {
        return Err(err(
            f,
            format!("{k} is a kernel entity: a pack cannot declare or override it"),
        ));
    }
    label(f, &b.label)?;
    let mut names = BTreeSet::new();
    for fd in &b.fields {
        if !ident(&fd.name) || !names.insert(fd.name.as_str()) {
            return Err(err(
                f,
                format!("field {} is malformed or declared twice", fd.name),
            ));
        }
        if KERNEL_COLUMNS.contains(&fd.name.as_str()) {
            return Err(err(f, format!("{} is added by the kernel", fd.name)));
        }
        label(f, &fd.label)?;
        // H9: a json field names its declared schema; other types never carry one.
        match (fd.ty, &fd.schema) {
            (FieldType::Json, None) => {
                return Err(err(
                    f,
                    format!("{}: a json field needs a declared schema (H9)", fd.name),
                ));
            }
            (FieldType::Json, Some(sc)) if !m.schemas.contains_key(sc) => {
                return Err(err(f, format!("{}: unknown schema {sc}", fd.name)));
            }
            (FieldType::Json, Some(sc)) => {
                if let Some(serde_yaml_ng::Value::String(d)) = &fd.default {
                    let v: Json = serde_json::from_str(d)
                        .map_err(|_| err(f, format!("{}: default is not JSON", fd.name)))?;
                    if let Err(path) = m.check_json(sc, &v) {
                        return Err(err(
                            f,
                            format!("{}: default does not fit {sc} at {path}", fd.name),
                        ));
                    }
                }
            }
            (_, Some(_)) => {
                return Err(err(
                    f,
                    format!("{}: only json fields take a schema", fd.name),
                ));
            }
            (_, None) => {}
        }
        if let Some(d) = &fd.default {
            let ok = match (fd.ty, d) {
                (FieldType::Json, serde_yaml_ng::Value::String(s)) => {
                    serde_json::from_str::<Json>(s).is_ok()
                }
                (FieldType::Text, serde_yaml_ng::Value::String(_)) => true,
                (FieldType::Int, serde_yaml_ng::Value::Number(n)) => n.is_i64(),
                (FieldType::Bool, serde_yaml_ng::Value::Bool(_)) => true,
                (FieldType::Timestamp, serde_yaml_ng::Value::String(s)) => s == "now",
                _ => false,
            };
            if !ok {
                return Err(err(
                    f,
                    format!("{}: default does not fit {:?}", fd.name, fd.ty),
                ));
            }
        }
    }
    for fd in &b.fields {
        rules(b, fd, label)?;
        if fd.ref_edit && fd.ref_to.is_none() {
            return Err(err(f, format!("{}: ref_edit needs a ref", fd.name)));
        }
        if let Some(target) = &fd.ref_to {
            // The target's view decides what the caller may link: it needs an access map (fail closed).
            let known = m
                .blueprints
                .iter()
                .any(|x| &x.entity == target && x.access.is_some());
            if fd.ty != FieldType::Uuid || !known {
                return Err(err(
                    f,
                    format!(
                        "{}: ref {target} must be a uuid field to a known entity with access",
                        fd.name
                    ),
                ));
            }
        }
    }
    // A command's subject (who may perform it) never changes after create, by a plain update or by a command.
    let subject = |x: &str| {
        b.commands
            .values()
            .any(|c| c.subject_field.as_deref() == Some(x))
    };
    // Create and update allow-lists: blueprint fields only, never the id, the lifecycle field or kernel-owned;
    // an update never names a command's subject (a create sets it).
    let lc_field = b.lifecycle.as_ref().map(|l| l.field.as_str());
    for (what, decl) in [("update", &b.update), ("create", &b.create)] {
        // An open list says nothing unless the write is a module's: a declaration that closes nothing is a mistake.
        if decl
            .as_ref()
            .is_some_and(|u| u.fields.is_none() && !u.module_only)
        {
            return Err(err(
                f,
                format!("{what}: give `fields`, or `module_only: true`"),
            ));
        }
        for name in decl.iter().flat_map(|u| u.fields.iter().flatten()) {
            match b.field(name) {
                Some(fd)
                    if name != "id"
                        && Some(name.as_str()) != lc_field
                        && !fd.kernel_owned()
                        && (what == "create" || !subject(name)) => {}
                _ => {
                    return Err(err(
                        f,
                        format!(
                            "{what}: {name} is unknown, the id, the lifecycle field, kernel-owned or a command's subject"
                        ),
                    ));
                }
            }
        }
    }
    read_model(m, b, label)?;
    let id = b
        .field("id")
        .ok_or_else(|| err(f, "an entity needs an `id` field"))?;
    if id.ty != FieldType::Uuid || id.nullable {
        return Err(err(f, "`id` is a non-null uuid"));
    }
    let has = |c: &str| c == "tenant_id" || b.field(c).is_some();
    let field_of = |name: &str, ty: FieldType, what: &str| -> Result<&Field, ManifestError> {
        match b.field(name) {
            Some(fd) if fd.ty == ty => Ok(fd),
            _ => Err(err(f, format!("{what}: {name} is not a {ty:?} field"))),
        }
    };
    for ix in &b.indexes {
        if !ident(&ix.name) || ix.columns.first().map(String::as_str) != Some("tenant_id") {
            return Err(err(
                f,
                format!("index {}: tenant_id comes first (ADR 003)", ix.name),
            ));
        }
        for c in &ix.columns {
            let name = c.strip_suffix(" DESC").unwrap_or(c);
            if !has(name) {
                return Err(err(f, format!("index {}: unknown column {name}", ix.name)));
            }
        }
    }

    for (name, r) in &b.relations {
        let target = m
            .blueprint(&r.entity)
            .ok_or_else(|| err(f, format!("relation {name}: unknown entity {}", r.entity)))?;
        if !ident(name) {
            return Err(err(f, format!("relation {name} is not an identifier")));
        }
        field_of(&r.on, FieldType::Uuid, &format!("relation {name}"))?;
        match target.field(&r.to) {
            Some(fd) if fd.ty == FieldType::Uuid => {}
            _ => {
                return Err(err(
                    f,
                    format!("relation {name}: {}.{} is not a uuid field", r.entity, r.to),
                ));
            }
        }
        // One record at most: the target's id, or a unique index on exactly (tenant_id, to).
        let unique = r.to == "id"
            || target
                .indexes
                .iter()
                .any(|ix| ix.unique && ix.columns == ["tenant_id", r.to.as_str()]);
        if r.read == RelationRead::Kernel {
            kernel_read_is_a_fixed_parent_link(b, name, r).map_err(|e| err(f, e))?;
        }
        if !r.many && !unique {
            return Err(err(
                f,
                format!(
                    "relation {name}: {}.{} is not unique; declare many",
                    r.entity, r.to
                ),
            ));
        }
    }

    for c in &b.cascades {
        c.check(m, b).map_err(|e| err(f, e))?;
    }

    let states: BTreeSet<&str> = b
        .lifecycle
        .iter()
        .flat_map(|l| l.states.iter().map(|s| s.id.as_str()))
        .collect();
    if let Some(l) = &b.lifecycle {
        field_of(&l.field, FieldType::Text, "lifecycle")?;
        if !l.has_state(&l.initial) {
            return Err(err(
                f,
                format!("initial state {} is not declared", l.initial),
            ));
        }
        if let Some(s) = l.read_only.iter().find(|s| !l.has_state(s)) {
            return Err(err(f, format!("read_only state {s} is not declared")));
        }
        for s in &l.states {
            if !ident(&s.id) {
                return Err(err(f, format!("state {} is not an identifier", s.id)));
            }
            label(f, &s.label)?;
        }
        for t in &l.transitions {
            if !l.has_state(&t.from) || !l.has_state(&t.to) || t.by.is_empty() {
                return Err(err(
                    f,
                    format!(
                        "transition {} -> {}: unknown state or no cause",
                        t.from, t.to
                    ),
                ));
            }
        }
    }
    crate::variants::reachability(b, &states)?;
    crate::variants::variants(m, b, &states)?;
    crate::variants::instants(m, b)?;
    for (name, c) in &b.commands {
        if !ident(name) {
            return Err(err(f, format!("command {name} is not an identifier")));
        }
        label(f, &c.label)?;
        if let Some(code) = &c.refused
            && m.reason(code).is_none()
        {
            return Err(err(
                f,
                format!("command {name}: reason {code} is not declared"),
            ));
        }
        if b.lifecycle.is_none()
            || !states.contains(c.to.as_str())
            || c.from.iter().any(|s| !states.contains(s.as_str()))
            || c.by.is_empty()
        {
            return Err(err(f, format!("command {name}: unknown state or no cause")));
        }
        match (&c.subject_field, c.subject_only) {
            (Some(sf), _) => {
                field_of(sf, FieldType::Uuid, "subject_field")?;
            }
            (None, true) => {
                return Err(err(
                    f,
                    format!("command {name}: subject_only needs subject_field"),
                ));
            }
            (None, false) => {}
        }
        command_rules(m, b, name, c, &label)?;
    }
    for lk in &b.locks {
        let what = format!("lock `{}`", lk.when);
        for fd in &lk.fields {
            if b.field(fd).is_none() {
                return Err(err(f, format!("{what}: unknown field {fd}")));
            }
        }
        crate::cel::check_bool(&lk.when, &crate::cel::lock_env(m, b))
            .map_err(|e| err(f, format!("{what}: {e}")))?;
        conflict_code(m, f, &what, lk.refused.as_deref().unwrap_or(LOCKED))?;
    }
    for r in &b.rules {
        let what = format!("rule `{}`", r.require);
        if let Some(fd) = r.on_set.iter().find(|fd| b.field(fd).is_none()) {
            return Err(err(f, format!("{what}: on_set names no field {fd}")));
        }
        crate::cel::check_bool(&r.require, &crate::cel::rule_env(m, b))
            .map_err(|e| err(f, format!("{what}: {e}")))?;
        match m.reason(&r.refused) {
            Some(d) if d.status == 409 || d.status == 422 => {}
            Some(d) => {
                return Err(err(
                    f,
                    format!(
                        "{what}: reason {} has status {}, not 409 or 422",
                        r.refused, d.status
                    ),
                ));
            }
            None => {
                return Err(err(
                    f,
                    format!("{what}: reason {} is not declared", r.refused),
                ));
            }
        }
    }
    if let Some(c) = &b.conflicts {
        conflict_decl(m, b, &states, c)?;
    }
    crate::variants::derived(m, b, &states)?;
    for t in &b.timers {
        field_of(&t.field, FieldType::Timestamp, "timer")?;
        if let Some(k) = &t.offset_key {
            match m.key(k) {
                Some(d) if d.ty == KeyType::Int => {}
                _ => {
                    return Err(err(
                        f,
                        format!("timer {}: {k} is not a declared int key", t.id),
                    ));
                }
            }
        }
        crate::cel::check_bool(&t.when, &crate::cel::derived_env(m, b, true))
            .map_err(|e| err(f, format!("timer {}: {e}", t.id)))?;
        let mut ids = BTreeSet::new();
        for n in &t.notify {
            if !ident(&n.id) || !ids.insert(n.id.as_str()) {
                return Err(err(
                    f,
                    format!("timer {}: notify id {} malformed or repeated", t.id, n.id),
                ));
            }
            field_of(&n.to, FieldType::Uuid, "notify.to")?;
            notify_step(m, b, &format!("{}.{}", t.id, n.id), n)?;
        }
    }
    for (role, fields) in &b.participants {
        if !ident(role) || fields.is_empty() {
            return Err(err(f, format!("participant role {role}")));
        }
        for fd in fields {
            field_of(fd, FieldType::Uuid, "participants")?;
        }
    }
    for (name, c) in &b.commands {
        for x in &c.fields {
            // The same fields the kernel refuses at runtime: a command's subject, a field the command `set`s
            // itself, the kernel's own columns.
            if b.field(x).is_none()
                || x == "id"
                || b.lifecycle.as_ref().is_some_and(|l| &l.field == x)
                || subject(x)
                || c.set.contains_key(x)
                || KERNEL_COLUMNS.contains(&x.as_str())
            {
                return Err(err(f, format!("command {name}: field {x} cannot be set")));
            }
        }
    }
    let l = &b.list;
    for (what, xs) in [
        ("search", &l.search),
        ("filter", &l.filter),
        ("sort", &l.sort),
    ] {
        for x in xs {
            // A json field has no filter operator (docs/filters.md), and search is over text. Read-model labels
            // and counts sort only: a label is masked per reader (S66) and a count is no column a typed
            // filter can read; a computed column filters and searches like a field of its type.
            let base = b.field(x).is_some() || b.read_model.computed.iter().any(|c| &c.name == x);
            let ok = match column_type(b, x) {
                Some(t) if what == "search" => base && t == FieldType::Text,
                Some(t) if what == "filter" => base && t != FieldType::Json,
                Some(_) => true,
                None => false,
            };
            if !ok {
                return Err(err(f, format!("list.{what}: {x} is not a usable field")));
            }
        }
    }
    if let Some(d) = &l.default_sort
        && !l.sort.contains(d)
    {
        return Err(err(
            f,
            format!("list.default_sort: {d} is not in list.sort"),
        ));
    }
    if let Some(a) = &b.access {
        if !a.entity_type.starts_with(|c: char| c.is_ascii_uppercase())
            || !a.entity_type.chars().all(|c| c.is_ascii_alphanumeric())
        {
            return Err(err(f, format!("entity type {}", a.entity_type)));
        }
        if !a.attrs.contains_key("tenant") {
            return Err(err(f, "access: a `tenant` attribute is required"));
        }
        for (name, at) in &a.attrs {
            if !ident(name) || !has(&at.field) {
                return Err(err(
                    f,
                    format!("access attr {name}: unknown field {}", at.field),
                ));
            }
            match (&at.ref_type, at.kind) {
                (Some(r), None) if REF_TYPES.contains(&r.as_str()) => {}
                (None, Some(_)) => {}
                _ => {
                    return Err(err(
                        f,
                        format!("access attr {name}: exactly one of ref or kind"),
                    ));
                }
            }
            if let Some(c) = &at.closure
                && !CLOSURES.contains(&c.as_str())
            {
                return Err(err(f, format!("access attr {name}: unknown closure {c}")));
            }
        }
    }
    Ok(())
}

/// Type of a readable column of `b`: a field, or a read-model column (labels are text, counts int, computed
/// columns the type of their expression).
pub fn column_type(b: &Blueprint, name: &str) -> Option<FieldType> {
    if let Some(fd) = b.field(name) {
        return Some(fd.ty);
    }
    let r = &b.read_model;
    if r.labels.iter().any(|l| l.name == name) {
        return Some(FieldType::Text);
    }
    if r.counts.iter().any(|c| c.name == name) {
        return Some(FieldType::Int);
    }
    let c = r.computed.iter().find(|c| c.name == name)?;
    crate::expr::compile(&c.expr, &|n| base_type(b, n))
        .ok()
        .map(|(_, t)| t)
}

/// Columns a computed expression may read: the blueprint's own fields. Not reference labels (a stored generated
/// value cannot be masked per reader, lesson S66), not other computed columns or counts.
pub fn base_type(b: &Blueprint, name: &str) -> Option<FieldType> {
    b.field(name).map(|f| f.ty)
}

/// Display templates, reference labels, computed columns and counts (H8: every copy is declared).
fn read_model(
    m: &Manifest,
    b: &Blueprint,
    label: &dyn Fn(&str, &str) -> Result<(), ManifestError>,
) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    if let Some(d) = &b.display {
        let ph = b.display_fields();
        if ph.is_empty() {
            return Err(err(f, format!("display {d:?} names no field")));
        }
        for p in ph {
            match b.field(p) {
                Some(fd) if fd.ty != FieldType::Json => {}
                _ => return Err(err(f, format!("display: {p} is not a field"))),
            }
        }
    }
    let mut names: BTreeSet<&str> = b.fields.iter().map(|x| x.name.as_str()).collect();
    for n in b.read_columns() {
        if !ident(n) || KERNEL_COLUMNS.contains(&n) || !names.insert(n) {
            return Err(err(
                f,
                format!("read_model: {n} is malformed, a kernel column or declared twice"),
            ));
        }
    }
    let r = &b.read_model;
    for l in &r.labels {
        label(f, &l.label)?;
        let target = b
            .field(&l.of)
            .and_then(|fd| fd.ref_to.as_deref())
            .and_then(|t| m.blueprints.iter().find(|x| x.entity == t));
        match target {
            Some(t) if t.display.is_some() => {}
            Some(t) => {
                return Err(err(
                    f,
                    format!("label {}: {} declares no display", l.name, t.entity),
                ));
            }
            None => {
                return Err(err(
                    f,
                    format!("label {}: {} is not a ref field", l.name, l.of),
                ));
            }
        }
    }
    for c in &r.computed {
        label(f, &c.label)?;
        crate::expr::compile(&c.expr, &|n| base_type(b, n))
            .map_err(|e| err(f, format!("computed {}: {e}", c.name)))?;
    }
    for c in &r.counts {
        label(f, &c.label)?;
        let ok = m
            .blueprints
            .iter()
            .find(|x| x.entity == c.entity)
            .is_some_and(|x| {
                x.access.is_some()
                    && x.field(&c.by)
                        .is_some_and(|fd| fd.ref_to.as_deref() == Some(b.entity.as_str()))
            });
        if !ok {
            return Err(err(
                f,
                format!(
                    "count {}: {}.{} must be a ref to {} on an entity with access",
                    c.name, c.entity, c.by, b.entity
                ),
            ));
        }
    }
    Ok(())
}

/// Every declaration of a blueprint that reaches another entity's records, with that entity: reference fields,
/// relations (read by command guards and locks) and counts (records of `entity` pointing here). A reference label
/// copies the display of its `of` field's target, and `of` must be a ref field (`read_model`), so the label is
/// gated exactly when its field is. Computed columns and the display template read only the blueprint's own
/// fields (`base_type`, `display_fields`), so they reach no other entity.
fn reaches(b: &Blueprint) -> Vec<(&str, &str)> {
    let refs = b
        .fields
        .iter()
        .filter_map(|fd| fd.ref_to.as_deref().map(|t| (fd.name.as_str(), t)));
    let relations = b
        .relations
        .iter()
        .map(|(n, r)| (n.as_str(), r.entity.as_str()));
    let counts = b
        .read_model
        .counts
        .iter()
        .map(|c| (c.name.as_str(), c.entity.as_str()));
    refs.chain(relations).chain(counts).collect()
}

/// A declaration that reaches a module's entity is gated by that module: it belongs to an entity the same module
/// provides, or to one of a module that needs it (resolution then keeps the target's module on whenever the
/// declaring one is). A platform entity is always on, so it may reach no module's entity at all: for a tenant with
/// that module off, the kernel would check, copy or count records that are not there for it.
fn module_reach(m: &Manifest) -> Result<(), ManifestError> {
    for b in &m.blueprints {
        let own = m.module_of_entity(&b.entity);
        for (name, target) in reaches(b) {
            let Some(other) = m.module_of_entity(target) else {
                continue;
            };
            let e = &b.entity;
            match own {
                Some(md) if md.id == other.id || md.needs.modules.contains_key(&other.id) => {}
                Some(md) => {
                    return Err(err(
                        &md.id,
                        format!(
                            "{e}.{name} refers to module {}, which is not in needs.modules",
                            other.id
                        ),
                    ));
                }
                None => {
                    return Err(err(
                        e,
                        format!(
                            "{e}.{name} refers to module {}, which can be off for a tenant, but {e} is always on: \
                             provide {e} from {0} or from a module that needs it",
                            other.id
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// Field rules fit the field type, formats are known, and every option has a label.
fn rules(
    b: &Blueprint,
    fd: &Field,
    label: &dyn Fn(&str, &str) -> Result<(), ManifestError>,
) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    let r = &fd.rules;
    let texty =
        r.min_len.is_some() || r.max_len.is_some() || !r.options.is_empty() || r.format.is_some();
    if texty && fd.ty != FieldType::Text {
        return Err(err(
            f,
            format!("{}: rules apply to text fields only", fd.name),
        ));
    }
    if let (Some(a), Some(z)) = (r.min_len, r.max_len)
        && a > z
    {
        return Err(err(f, format!("{}: min_len > max_len", fd.name)));
    }
    if let Some(x) = &r.format
        && format_pattern(x).is_none()
    {
        return Err(err(f, format!("{}: unknown format {x}", fd.name)));
    }
    for o in &r.options {
        if !ident(o) {
            return Err(err(
                f,
                format!("{}: option {o} is not an identifier", fd.name),
            ));
        }
        label(f, &format!("option.{}.{}.{o}", b.entity, fd.name))?;
    }
    if let Some(serde_yaml_ng::Value::String(d)) = &fd.default
        && !r.options.is_empty()
        && !r.options.contains(d)
    {
        return Err(err(f, format!("{}: default is not an option", fd.name)));
    }
    Ok(())
}

/// `{name}` placeholders of a label text.
pub fn placeholders(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = text;
    while let Some(i) = rest.find('{') {
        let after = &rest[i + 1..];
        match after.find('}') {
            Some(j) => {
                out.insert(after[..j].to_string());
                rest = &after[j + 1..];
            }
            None => {
                out.insert(after.to_string());
                break;
            }
        }
    }
    out
}

/// Channels, purposes, targets and templates (GM5, GM6, H10).
fn messaging(
    m: &Manifest,
    label: &dyn Fn(&str, &str) -> Result<(), ManifestError>,
) -> Result<(), ManifestError> {
    let f = "messaging.yaml";
    let mf = &m.messaging;
    let vocab: [(&str, &Vec<String>); 2] = [("channel", &mf.channels), ("purpose", &mf.purposes)];
    for (dim, values) in vocab {
        let mut seen = BTreeSet::new();
        for v in values {
            if !ident(v) || !seen.insert(v.as_str()) {
                return Err(err(f, format!("{dim} {v} malformed or repeated")));
            }
        }
    }
    let mut keys = BTreeSet::new();
    for t in &mf.templates {
        if !code(&t.key) || !keys.insert(t.key.as_str()) {
            return Err(err(
                f,
                format!("template {} malformed or declared twice", t.key),
            ));
        }
        for v in t.variables.keys() {
            if !ident(v) {
                return Err(err(f, format!("template {}: variable {v}", t.key)));
            }
        }
        if t.variants
            .iter()
            .filter(|v| v.applies_when.is_empty())
            .count()
            != 1
        {
            return Err(err(
                f,
                format!(
                    "template {}: exactly one variant without applies_when (the default)",
                    t.key
                ),
            ));
        }
        let entries: Vec<Entry<'_, String>> = t
            .variants
            .iter()
            .map(|v| Entry {
                when: &v.applies_when,
                value: &v.id,
            })
            .collect();
        check_slot(
            &m.targets,
            Audiences::Delivery,
            &format!("template {}", t.key),
            &entries,
        )
        .map_err(|e| err(f, e))?;
        let mut ids = BTreeSet::new();
        for v in &t.variants {
            if !ident(&v.id) || !ids.insert(v.id.as_str()) {
                return Err(err(
                    f,
                    format!("template {}: variant {} malformed or repeated", t.key, v.id),
                ));
            }
            label(f, &v.text)?;
            // GM6: every placeholder is a declared, typed variable.
            for p in placeholders(&m.labels[&v.text]) {
                if !t.variables.contains_key(&p) {
                    return Err(err(
                        f,
                        format!(
                            "template {} variant {}: placeholder {{{p}}} is not a declared variable",
                            t.key, v.id
                        ),
                    ));
                }
            }
        }
    }
    Ok(())
}

/// A sending step: declared channel, purpose and template, and a payload whose types equal the template's
/// variables (publish-time check, GM6).
fn notify_step(m: &Manifest, b: &Blueprint, step: &str, n: &Notify) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    let mf = &m.messaging;
    if !mf.channels.contains(&n.channel) {
        return Err(err(
            f,
            format!("step {step}: channel {} is not declared", n.channel),
        ));
    }
    if !mf.purposes.contains(&n.purpose) {
        return Err(err(
            f,
            format!("step {step}: purpose {} is not declared", n.purpose),
        ));
    }
    let t = m.template(&n.template).ok_or_else(|| {
        err(
            f,
            format!("step {step}: template {} is not declared", n.template),
        )
    })?;
    for (var, field) in &n.payload {
        let fd = b.field(field).ok_or_else(|| {
            err(
                f,
                format!("step {step}: payload {var} reads unknown field {field}"),
            )
        })?;
        if fd.nullable {
            return Err(err(
                f,
                format!("step {step}: payload {var} reads nullable field {field}"),
            ));
        }
        match t.variables.get(var) {
            None => {
                return Err(err(
                    f,
                    format!(
                        "step {step}: payload {var} is not a variable of template {}",
                        t.key
                    ),
                ));
            }
            Some(ty) if ty.field_type() != fd.ty => {
                return Err(err(
                    f,
                    format!(
                        "step {step}: variable {var} is {ty:?} in template {} but field {field} is {:?}",
                        t.key, fd.ty
                    ),
                ));
            }
            Some(_) => {}
        }
    }
    for var in t.variables.keys() {
        if !n.payload.contains_key(var) {
            return Err(err(
                f,
                format!(
                    "step {step}: template {} needs variable {var}, the payload does not give it",
                    t.key
                ),
            ));
        }
    }
    Ok(())
}

/// The declared source of each dimension (`targets.yaml`); an unknown dimension name is refused.
pub(crate) fn dimension_sources(
    tf: Option<TargetsFile>,
) -> Result<BTreeMap<Dimension, DimensionSource>, ManifestError> {
    let mut out = BTreeMap::new();
    for (name, src) in tf.map(|t| t.dimensions).unwrap_or_default() {
        let d = Dimension::parse(&name).ok_or_else(|| {
            err(
                "targets.yaml",
                format!("{UNKNOWN_TARGET}: dimension {name} is not in the vocabulary"),
            )
        })?;
        out.insert(d, src);
    }
    Ok(out)
}

/// The values of every declared dimension, from the manifest only: listed values (identifiers, labelled
/// `target.<dimension>.<value>` except audience roles) or a blueprint field's options. Audience values are roles the pack's policies
/// name (the kernel's delivery audiences are separate: `targets::kernel_audiences`).
pub(crate) fn dimension_values(
    m: &Manifest,
) -> Result<BTreeMap<Dimension, BTreeSet<String>>, ManifestError> {
    let f = "targets.yaml";
    let mut out: BTreeMap<Dimension, BTreeSet<String>> = BTreeMap::new();
    // Roles the policies name in code (`Role::"x"`), comments left out.
    let policy_roles: BTreeSet<String> = m
        .policies
        .lines()
        .map(|l| l.split("//").next().unwrap_or(""))
        .flat_map(|l| {
            l.split("Role::\"")
                .skip(1)
                .filter_map(|r| r.split('"').next())
        })
        .map(str::to_string)
        .collect();
    for (d, src) in &m.targets.sources {
        let dim = d.as_str();
        let values: Vec<String> = match src {
            DimensionSource::Values { values } => {
                // Audience values are roles (named by the policies, labelled as roles).
                for v in values.iter().filter(|_| *d != Dimension::Audience) {
                    let key = format!("target.{dim}.{v}");
                    if !m.labels.contains_key(&key) {
                        return Err(err(f, format!("label {key} has no translation")));
                    }
                }
                values.clone()
            }
            DimensionSource::Field { field } => {
                let (entity, name) = field.split_once('.').unwrap_or((field, ""));
                let fd = m
                    .blueprint(entity)
                    .and_then(|b| b.field(name))
                    .ok_or_else(|| err(f, format!("{dim}: field {field} is not declared")))?;
                if fd.rules.options.is_empty() {
                    return Err(err(f, format!("{dim}: field {field} has no options")));
                }
                fd.rules.options.clone()
            }
        };
        if values.is_empty() {
            return Err(err(f, format!("{dim}: no values")));
        }
        let set = out.entry(*d).or_default();
        for v in values {
            if !ident(&v) || !set.insert(v.clone()) {
                return Err(err(f, format!("{dim} {v} malformed or repeated")));
            }
            if *d == Dimension::Audience && kernel_audiences().contains(&v) {
                return Err(err(f, format!("audience {v} is the kernel's")));
            }
            if *d == Dimension::Audience && !policy_roles.contains(&v) {
                return Err(err(
                    f,
                    format!("audience {v} is not a role the pack's policies name"),
                ));
            }
        }
    }

    Ok(out)
}

/// Targeted pack values: a declared key, set by a pack, of the right type, targeted only by the dimensions its
/// registry entry lists, and one unambiguous winner per context (with the untargeted pack value as default).
fn targeted_config(m: &Manifest) -> Result<(), ManifestError> {
    let f = "config.yaml";
    let mut by_key: BTreeMap<&str, Vec<&TargetedValue>> = BTreeMap::new();
    for t in &m.targeted_config {
        let d = m
            .key(&t.key)
            .ok_or_else(|| err(f, format!("{} is not a declared key", t.key)))?;
        if !d.scopes.contains(&Scope::Pack) {
            return Err(err(f, format!("{} may not be set by a pack", t.key)));
        }
        if !d.accepts(&t.value) {
            return Err(err(
                f,
                format!("{}: {} does not fit the type", t.key, t.value),
            ));
        }
        if t.applies_when.is_empty() {
            return Err(err(
                f,
                format!(
                    "{}: a targeted value needs applies_when (else use values)",
                    t.key
                ),
            ));
        }
        for (dim, _) in t.applies_when.conditions() {
            if !d.targets.iter().any(|x| x == dim.as_str()) {
                return Err(err(
                    f,
                    format!(
                        "{TARGET_NOT_ALLOWED}: {} may not vary by {} (registry targets: [{}])",
                        t.key,
                        dim.as_str(),
                        d.targets.join(", ")
                    ),
                ));
            }
        }
        by_key.entry(t.key.as_str()).or_default().push(t);
    }
    let none = AppliesWhen::default();
    for (key, ts) in by_key {
        let mut entries: Vec<Entry<'_, Json>> = ts
            .iter()
            .map(|t| Entry {
                when: &t.applies_when,
                value: &t.value,
            })
            .collect();
        if let Some(v) = m.pack_config.get(key) {
            entries.push(Entry {
                when: &none,
                value: v,
            });
        }
        check_slot(
            &m.targets,
            Audiences::Roles,
            &format!("config {key}"),
            &entries,
        )
        .map_err(|e| err(f, e))?;
    }
    Ok(())
}

/// H10: no key or id spells a target value: config keys, template keys, routes, pages and page nodes (the things
/// that would be copied per target). Variant ids are not slots: they name the variant, not a copy of the key.
fn target_names(m: &Manifest) -> Result<(), ManifestError> {
    let mut names: Vec<(&str, &str, String)> = vec![];
    for k in &m.registry {
        names.push(("config-registry.yaml", "config key", k.key.clone()));
    }
    for t in &m.messaging.templates {
        names.push(("messaging.yaml", "template", t.key.clone()));
    }
    for r in m.ui.routes.keys() {
        names.push(("ui/screens.yaml", "route", r.clone()));
    }
    for p in m.ui.pages.values() {
        names.push(("ui/pages", "page", p.id.clone()));
        let mut nodes = vec![];
        p.root.walk(&mut nodes);
        for n in nodes {
            names.push(("ui/pages", "node", format!("{}#{}", p.id, n.id)));
        }
    }
    for (file, what, name) in names {
        if let Some((d, v)) = m.targets.named_in(&name.replace('#', ".")) {
            return Err(err(
                file,
                format!(
                    "{TARGET_IN_NAME}: {what} {name} names the {} value {v}: use one {what} with applies_when",
                    d.as_str()
                ),
            ));
        }
    }
    Ok(())
}

/// Routes, pages and overlays: declared pages and nodes, fields of the page's entity, conditions in the
/// vocabulary, one default per route, overlays that never widen a page, and no ambiguous slot.
fn ui(m: &Manifest) -> Result<(), ManifestError> {
    let u = &m.ui;
    for p in u.pages.values() {
        let f = "ui/pages";
        if !code(&p.id) {
            return Err(err(f, format!("page id {} is malformed", p.id)));
        }
        let b = m
            .blueprint(&p.entity)
            .ok_or_else(|| err(f, format!("{}: entity {} is not declared", p.id, p.entity)))?;
        let mut nodes = vec![];
        p.root.walk(&mut nodes);
        let mut ids = BTreeSet::new();
        for n in nodes {
            if !ident(&n.id) || !ids.insert(n.id.as_str()) || !ident(&n.block) {
                return Err(err(
                    f,
                    format!("{}: node {} malformed or repeated", p.id, n.id),
                ));
            }
            if let Some(x) = n.fields.iter().find(|x| b.field(x).is_none()) {
                return Err(err(
                    f,
                    format!(
                        "{} {}: field {x} is not a field of {}",
                        p.id, n.id, p.entity
                    ),
                ));
            }
        }
    }
    for (route, r) in &u.routes {
        let f = "ui/screens.yaml";
        if !code(route) {
            return Err(err(f, format!("route {route} is malformed")));
        }
        if r.variants
            .iter()
            .filter(|v| v.applies_when.is_empty())
            .count()
            != 1
        {
            return Err(err(
                f,
                format!("route {route}: exactly one variant without applies_when (the default)"),
            ));
        }
        if let Some(v) = r.variants.iter().find(|v| !u.pages.contains_key(&v.page)) {
            return Err(err(
                f,
                format!("route {route}: page {} is not declared", v.page),
            ));
        }
        let entries: Vec<Entry<'_, String>> = r
            .variants
            .iter()
            .map(|v| Entry {
                when: &v.applies_when,
                value: &v.page,
            })
            .collect();
        check_slot(
            &m.targets,
            Audiences::Roles,
            &format!("route {route}"),
            &entries,
        )
        .map_err(|e| err(f, e))?;
    }
    let f = "ui/overlays.yaml";
    let mut slots: BTreeSet<(&str, &str)> = BTreeSet::new();
    for o in &u.overlays {
        let n = overlay_node(m, o)?;
        let set = &o.set;
        if *set == Default::default() {
            return Err(err(
                f,
                format!("{} {}: the overlay sets nothing", o.page, o.node),
            ));
        }
        if let Some(fs) = &set.fields {
            let mut seen = BTreeSet::new();
            if let Some(x) = fs
                .iter()
                .find(|x| !n.fields.contains(x) || !seen.insert(*x))
            {
                return Err(err(
                    f,
                    format!(
                        "{} {}: field {x} is not one of the node's own (an overlay never widens a page) or repeated",
                        o.page, o.node
                    ),
                ));
            }
        }
        if let Some(order) = &set.order {
            let mut want: Vec<&str> = n.children.iter().map(|c| c.id.as_str()).collect();
            let mut got: Vec<&str> = order.iter().map(String::as_str).collect();
            want.sort_unstable();
            got.sort_unstable();
            if want != got {
                return Err(err(
                    f,
                    format!("{} {}: order must list every child once", o.page, o.node),
                ));
            }
        }
        if let Some(v) = &set.variant
            && !ident(v)
        {
            return Err(err(f, format!("{} {}: variant {v}", o.page, o.node)));
        }
        if set.hidden == Some(false) {
            return Err(err(
                f,
                format!(
                    "{} {}: hidden: false is the page itself; omit it",
                    o.page, o.node
                ),
            ));
        }
        if o.applies_when.is_empty() {
            return Err(err(
                f,
                format!(
                    "{} {}: an overlay needs applies_when (else edit the page)",
                    o.page, o.node
                ),
            ));
        }
        slots.insert((o.page.as_str(), o.node.as_str()));
    }
    for (page, node) in slots {
        let at = format!("overlay {page} {node}");
        let ov = &u.overlays;
        check_slot(
            &m.targets,
            Audiences::Roles,
            &format!("{at} hidden"),
            &property_entries(ov, page, node, |p| p.hidden.as_ref()),
        )
        .map_err(|e| err(f, e))?;
        check_slot(
            &m.targets,
            Audiences::Roles,
            &format!("{at} variant"),
            &property_entries(ov, page, node, |p| p.variant.as_ref()),
        )
        .map_err(|e| err(f, e))?;
        check_slot(
            &m.targets,
            Audiences::Roles,
            &format!("{at} fields"),
            &property_entries(ov, page, node, |p| p.fields.as_ref()),
        )
        .map_err(|e| err(f, e))?;
        check_slot(
            &m.targets,
            Audiences::Roles,
            &format!("{at} order"),
            &property_entries(ov, page, node, |p| p.order.as_ref()),
        )
        .map_err(|e| err(f, e))?;
    }
    Ok(())
}

fn overlay_node<'a>(m: &'a Manifest, o: &Overlay) -> Result<&'a Node, ManifestError> {
    let f = "ui/overlays.yaml";
    let p =
        m.ui.pages
            .get(&o.page)
            .ok_or_else(|| err(f, format!("page {} is not declared", o.page)))?;
    let mut nodes = vec![];
    p.root.walk(&mut nodes);
    nodes
        .into_iter()
        .find(|n| n.id == o.node)
        .ok_or_else(|| err(f, format!("{}: node {} is not declared", o.page, o.node)))
}

/// Route methods a module may declare.
const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/// Module manifests (gap 4): every item a module provides exists and belongs to one module only, every command
/// of a provided entity is listed, ranges and versions parse, bindings name a command of a provided entity, and
/// every `module_set` value the pack (or the registry default) sets resolves.
fn modules(
    m: &Manifest,
    label: &dyn Fn(&str, &str) -> Result<(), ManifestError>,
) -> Result<(), ManifestError> {
    let mut owner: BTreeMap<(&str, String), String> = BTreeMap::new();
    let mut claim = |f: &str, kind: &'static str, item: String| match owner
        .insert((kind, item.clone()), f.to_string())
    {
        Some(other) => Err(err(
            f,
            format!("{kind} {item} is also provided by module {other}"),
        )),
        None => Ok(()),
    };
    for md in &m.modules {
        let f = md.id.as_str();
        if !ident(&md.id) {
            return Err(err(f, "module id must be an identifier"));
        }
        if semver::Version::parse(&md.version).is_err() {
            return Err(err(f, format!("version {} is not semver", md.version)));
        }
        label(f, &md.label)?;
        let p = &md.provides;
        for e in &p.entities {
            let b = m
                .blueprint(e)
                .ok_or_else(|| err(f, format!("entity {e} is not a blueprint")))?;
            claim(f, "entity", e.clone())?;
            for c in b.commands.keys() {
                if !p.commands.contains(&format!("{e}.{c}")) {
                    return Err(err(f, format!("command {e}.{c} is not listed")));
                }
            }
        }
        for c in &p.commands {
            let ok = c.split_once('.').is_some_and(|(e, cmd)| {
                p.entities.iter().any(|x| x == e)
                    && m.blueprint(e).is_some_and(|b| b.commands.contains_key(cmd))
            });
            if !ok {
                return Err(err(
                    f,
                    format!("command {c} is not a command of a provided entity"),
                ));
            }
        }
        for r in &p.routes {
            if !METHODS.contains(&r.method.as_str()) || !r.path.starts_with('/') {
                return Err(err(
                    f,
                    format!("route {} {} is malformed", r.method, r.path),
                ));
            }
            claim(f, "route", format!("{} {}", r.method, r.path))?;
        }
        for k in &p.config_keys {
            if m.key(k).is_none() {
                return Err(err(f, format!("config key {k} is not declared")));
            }
            claim(f, "config key", k.clone())?;
        }
        for r in &p.reasons {
            if m.reason(r).is_none() {
                return Err(err(f, format!("reason {r} is not declared")));
            }
            claim(f, "reason", r.clone())?;
        }
        for b in &p.blocks {
            if !code(&b.replace(['@', '-'], "_")) {
                return Err(err(f, format!("block {b} is malformed")));
            }
            claim(f, "block", b.clone())?;
        }
        for j in &p.jobs {
            if !code(j.strip_suffix('.').unwrap_or(j)) {
                return Err(err(f, format!("job kind {j} is malformed")));
            }
            claim(f, "job kind", j.clone())?;
        }
        for (dep, range) in &md.needs.modules {
            if dep == &md.id {
                return Err(err(f, "a module cannot need itself"));
            }
            if m.module(dep).is_none() {
                return Err(err(f, format!("needs module {dep}, which is not declared")));
            }
            if semver::VersionReq::parse(range).is_err() {
                return Err(err(f, format!("{dep}: range {range} does not parse")));
            }
        }
        for (cap, range) in &md.needs.capabilities {
            if !ident(cap) || semver::VersionReq::parse(range).is_err() {
                return Err(err(f, format!("capability {cap} {range} is malformed")));
            }
        }
        for (slot, b) in &md.bindings {
            let ok = ident(slot) && p.commands.contains(&format!("{}.{}", b.entity, b.command));
            if !ok {
                return Err(err(
                    f,
                    format!(
                        "binding {slot}: {}.{} is not a command the module provides",
                        b.entity, b.command
                    ),
                ));
            }
        }
    }
    for k in m.registry.iter().filter(|k| k.ty == KeyType::ModuleSet) {
        let sets = [
            ("config-registry.yaml", Some(&k.default)),
            ("config.yaml", m.pack_config.get(&k.key)),
        ];
        for (f, v) in sets {
            let Some(v) = v else { continue };
            let ids: Vec<String> = v
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str().map(String::from))
                .collect();
            if let Err(r) = m.resolve_modules(&ids, &kernel_api::CAPABILITIES) {
                return Err(err(f, format!("{}: {r}", k.key)));
            }
        }
    }
    Ok(())
}

/// A relation read with the kernel's rights must be the record's fixed link to one parent: one record by its id,
/// through a `ref` field that a plain update cannot write and no command sets or takes as a field. Otherwise a
/// caller could point the link at a record they may not see and read it through a rule.
fn kernel_read_is_a_fixed_parent_link(
    b: &Blueprint,
    name: &str,
    r: &RelationDecl,
) -> Result<(), String> {
    let why = |m: &str| Err(format!("relation {name}: read: kernel needs {m}"));
    if r.many || r.to != "id" {
        return why("one record by its id (not many, to: id)");
    }
    if b.field(&r.on).and_then(|x| x.ref_to.as_deref()) != Some(r.entity.as_str()) {
        return why(&format!("{} to be a ref to {}", r.on, r.entity));
    }
    match &b.update {
        Some(UpdateDecl {
            fields: Some(f), ..
        }) if !f.contains(&r.on) => {}
        _ => return why(&format!("an update list without {}", r.on)),
    }
    if let Some((c, _)) = b
        .commands
        .iter()
        .find(|(_, c)| c.fields.contains(&r.on) || c.set.contains_key(&r.on))
    {
        return why(&format!("{} not written by command {c}", r.on));
    }
    Ok(())
}
