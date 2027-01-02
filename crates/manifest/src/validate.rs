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
pub const REF_TYPES: [&str; 4] = ["Tenant", "OrgUnit", "User", "Group"];
/// The `https://` address of `https_or_asset` and `https` (one text, so the two never drift apart).
macro_rules! https_address {
    () => {
        r"https://[a-z0-9-]+(\.[a-z0-9-]+)*\.[a-z][a-z0-9-]*(/[A-Za-z0-9._~%!$&*+,;=:/?#-]*)?"
    };
}

/// The characters a line shown to people never holds, as a set of a pattern (`short_line`).
macro_rules! hidden {
    () => {
        r"\x00-\x1F\x7F-\x9F\xAD\u180E\u200B-\u200F\u2028-\u202E\u2060-\u2069\uFEFF"
    };
}

/// The words CEL keeps for itself or reserves: none may follow a dot in an expression.
pub const CEL_WORDS: [&str; 21] = [
    "as",
    "break",
    "const",
    "continue",
    "else",
    "false",
    "for",
    "function",
    "if",
    "import",
    "in",
    "let",
    "loop",
    "namespace",
    "null",
    "package",
    "return",
    "true",
    "var",
    "void",
    "while",
];

/// `s` has the shape of the format `name` and is still refused: a word a condition could not name.
pub fn kept_word(name: &str, s: &str) -> bool {
    name == "name" && CEL_WORDS.contains(&s)
}

/// The format of a setting's `role:id` entries: its key's `allowed` names the roles that read it.
pub(crate) const ROLE_ID: &str = "role_id";

/// Named value formats a field rule may use (checked by the kernel, mirrored by clients).
/// Named value formats and their pattern: the one source for the kernel's check and the clients' (served in the
/// entity metadata). The pattern uses the syntax shared by Rust `regex` and JavaScript `RegExp`.
pub const FORMATS: [(&str, &str); 15] = [
    // A stable key other data names: lowercase words of letters and digits joined by single `_` or `-`.
    ("code", r"^[a-z0-9]+([_-][a-z0-9]+)*$"),
    // A stable key a condition reads as a member (`record.x.<name>`): a letter first, then lowercase letters and digits
    // joined by single `_`. The kernel also refuses the words CEL keeps ([`CEL_WORDS`]).
    ("name", r"^[a-z][a-z0-9]*(_[a-z0-9]+)*$"),
    // A role and the id of a record: `coordinator:<uuid>`.
    (
        ROLE_ID,
        r"^[a-z][a-z_]*:[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$",
    ),
    ("email", r"^[^@\s]+@[^@\s.][^@\s]*\.[^@\s]*[^@\s.]$"),
    // An IANA time zone name, such as `America/New_York` or `UTC` (k-reader-time-zone). The pattern is its shape; the
    // kernel also refuses a name of that shape that is no zone it knows.
    (
        "time_zone",
        r"^[A-Za-z][A-Za-z0-9_+-]*(/[A-Za-z0-9_+-]+){0,2}$",
    ),
    // An address a page loads (an image, a video, a CSS background): `https://` and a lowercase DNS name whose last
    // label starts with a letter, as every top-level domain does (never an IP literal, `0x` hex forms included, which
    // browsers read as IPv4; never a bare `localhost`, a port, user info or a trailing dot; no overlapping repeats, so
    // a client's backtracking engine stays linear), then a path
    // without `@`, whitespace, quotes, parentheses or backslashes; or a pack asset, `asset:` and a relative path of
    // `[a-z0-9_-]` names joined by single dots and slashes (never `..`, a leading `/`, a scheme or a host). The same
    // pattern runs in the kernel and in clients (`format_pattern`).
    (
        "https_or_asset",
        concat!(
            "^(",
            https_address!(),
            r"|asset:[a-z0-9_-]+(\.[a-z0-9_-]+)*(/[a-z0-9_-]+(\.[a-z0-9_-]+)*)*)$"
        ),
    ),
    // A link a person opens (a help page): the `https://` half of `https_or_asset`, never a pack asset.
    ("https", concat!("^", https_address!(), "$")),
    // A phone number a person dials: an optional `+`, then 4 to 24 digits, spaces, dots or dashes, starting and
    // ending with a digit.
    ("phone", r"^\+?[0-9][0-9 .-]{2,22}[0-9]$"),
    // Where a member lands (k-landing-by-state): a role (`*` for any), their state and a page id, `tutor:pre_registered=
    // page.onboarding`. A page id only, never an address: the app opens a page of its own.
    (
        "landing_pair",
        r"^(\*|[a-z][a-z_]*):[a-z][a-z0-9_]*=page\.[a-z][a-z0-9_]*$",
    ),
    // An app version, `MAJOR.MINOR.PATCH` (k-deploy-refresh): three numbers of at most four digits, without a leading
    // zero, nothing before or after (no `v`, no pre-release tag), so versions compare number by number.
    (
        "version",
        r"^(0|[1-9][0-9]{0,3})\.(0|[1-9][0-9]{0,3})\.(0|[1-9][0-9]{0,3})$",
    ),
    // A country's calling code, without the `+`.
    ("calling_code", r"^[1-9][0-9]{0,2}$"),
    // How international numbers start: a `+`, then digits without spaces.
    ("phone_prefix", r"^\+[1-9][0-9]{0,14}$"),
    // A day that comes every year, `MM-DD`: 29 February does not.
    (
        "month_day",
        r"^((0[13578]|1[02])-(0[1-9]|[12][0-9]|3[01])|(0[469]|11)-(0[1-9]|[12][0-9]|30)|02-(0[1-9]|1[0-9]|2[0-8]))$",
    ),
    // One line people read in a message or its header (a sender name): 1 to 60 characters, no space at either end, no
    // line break, control character, or character that is invisible or turns the text around.
    (
        "short_line",
        concat!(
            "^[^\\s",
            hidden!(),
            "]([^",
            hidden!(),
            "]{0,58}[^\\s",
            hidden!(),
            "])?$"
        ),
    ),
    // The same, up to 200 characters (a name and a postal address).
    (
        "long_line",
        concat!(
            "^[^\\s",
            hidden!(),
            "]([^",
            hidden!(),
            "]{0,198}[^\\s",
            hidden!(),
            "])?$"
        ),
    ),
];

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
/// `kernel_tables_are_the_ones_packs_may_not_declare` keeps this list equal to the tables the kernel creates. A slice,
/// not a counted array: two branches that each add a table then merge without a conflict and still compile.
pub const KERNEL_TABLES: &[&str] = &[
    "assisted_requests",
    "accounts",
    "platform_operators",
    "operator_requests",
    "platform_values",
    "audit_log",
    "support_grants",
    "account_links",
    "tenants",
    "org_closure",
    "trail",
    "config_values",
    "config_versions",
    "config_drafts",
    "config_snapshots",
    "org_unit_config_values",
    "config_groups",
    "config_group_values",
    "contact_points",
    "client_diagnostics",
    "sign_ins",
    "signup_codes",
    "family_codes",
    "family_code_tries",
    "deliveries",
    "saved_views",
    "popup_marks",
    "popups",
    "user_prefs",
    "jobs",
    "command_replays",
    "access_policies",
    "ui_overlays",
    "tenant_field_values",
    "tenant_secrets",
    "inbound_messages",
    "tenant_connections",
    "files",
    "ai_calls",
    "crm_people",
    "crm_runs",
    "erasures",
    "automation_days",
    "training_people",
];

pub(crate) fn ident(s: &str) -> bool {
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

/// A lifecycle field's values are its states (a partial index on an open state: one open request per person).
fn lifecycle_state(b: &Blueprint, field: &str, state: &str) -> bool {
    b.lifecycle
        .as_ref()
        .is_some_and(|lc| lc.field == field && lc.has_state(state))
}

/// A person's update grant (`access.self_update`): a person attribute (type User) and
/// plain-update fields that are neither an access attribute's field nor internal unless `view` shows them to the same
/// person. `until` names a field of the record outside the grant, some of its fields, and a `text_list` key that
/// allows only those.
fn person_update(
    m: &Manifest,
    f: &str,
    b: &Blueprint,
    a: &AccessDecl,
    name: &str,
    su: Option<&SelfView>,
    view: Option<&SelfView>,
) -> Result<(), ManifestError> {
    let Some(su) = su else { return Ok(()) };
    let person = matches!(a.attrs.get(&su.by), Some(x) if x.ref_type.as_deref() == Some("User"));
    if !person {
        return Err(err(
            f,
            format!(
                "{name}: by {} is not an access attribute of type User",
                su.by
            ),
        ));
    }
    if su.fields.is_empty() {
        return Err(err(f, format!("{name}: names no field")));
    }
    // A module-only command writes as the person themself (ADR 032), never as their guardian; `until` closes the
    // person's own answers only.
    if name == "guardian_update" && !su.module_fields.is_empty() {
        return Err(err(
            f,
            "guardian_update: module_fields is for self_update only".to_string(),
        ));
    }
    if name == "guardian_update" && su.until.is_some() {
        return Err(err(
            f,
            "guardian_update: until is for self_update only".to_string(),
        ));
    }
    let lifecycle = b.lifecycle.as_ref().map(|l| l.field.as_str());
    let plain = |x: &str| {
        b.field(x).is_some_and(|fd| !fd.kernel_owned())
            && Some(x) != lifecycle
            && b.update
                .as_ref()
                .and_then(|u| u.edge_list())
                .is_none_or(|l| l.iter().any(|y| y == x))
            && !b.update.as_ref().is_some_and(|u| u.module_only)
    };
    for x in &su.fields {
        if !plain(x) {
            return Err(err(
                f,
                format!("{name}: {x} is not a field a plain update sets"),
            ));
        }
    }
    for x in su.fields.iter().chain(&su.module_fields) {
        if a.attrs.values().any(|at| &at.field == x) {
            return Err(err(
                f,
                format!("{name}: {x} is an access attribute's field (who sees or owns the record)"),
            ));
        }
        let shown = view.is_some_and(|sv| sv.by == su.by && sv.fields.contains(x));
        // A guardian writes only what they read: their child's `guardian_view` fields or its summary.
        if name == "guardian_update" && !shown && !a.summary.contains(x) {
            return Err(err(
                f,
                format!("guardian_update: {x} is neither in guardian_view nor in summary"),
            ));
        }
        if a.internal.contains(x) && !shown {
            let v = if name == "self_update" {
                "self_view"
            } else {
                "guardian_view"
            };
            return Err(err(
                f,
                format!("{name}: {x} is internal and not in {v} for the same person"),
            ));
        }
    }
    if let Some(u) = &su.until {
        let ours = su
            .fields
            .iter()
            .chain(&su.module_fields)
            .any(|x| *x == u.set);
        if b.field(&u.set).is_none() || ours {
            return Err(err(
                f,
                format!(
                    "{name}: until.set {} is not a field of the record outside the grant",
                    u.set
                ),
            ));
        }
        if u.fields.is_empty() || !u.fields.iter().all(|x| su.fields.contains(x)) {
            return Err(err(
                f,
                format!("{name}: until.fields are some of its fields"),
            ));
        }
        // A field only its person sets (`own_only`) and that closes would be nobody's to change.
        if let Some(x) = u.fields.iter().find(|x| a.own_only.contains(x)) {
            return Err(err(
                f,
                format!(
                    "{name}: until field {x} is own_only: after until.set nobody could change it"
                ),
            ));
        }
        if let Some(key) = &u.open {
            let fits = m.key(key).is_some_and(|k| {
                k.ty == KeyType::TextList
                    && !k.allowed.is_empty()
                    && k.allowed.iter().all(|v| u.fields.contains(v))
            });
            if !fits {
                return Err(err(
                    f,
                    format!(
                        "{name}: until key {key} is not a text_list key that allows only until.fields"
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// A person view (`access.self_view`, `access.guardian_view`): a person attribute of type User and internal fields
/// that no list sorts (it would order rows by values the reader sees masked). A list may filter on one or search it: the
/// term, or the search, matches only where the reader reads the field unmasked (owner decision V, ADR 004).
fn person_view(
    f: &str,
    b: &Blueprint,
    a: &AccessDecl,
    name: &str,
    sv: Option<&SelfView>,
) -> Result<(), ManifestError> {
    let Some(sv) = sv else { return Ok(()) };
    if !sv.module_fields.is_empty() || sv.until.is_some() {
        return Err(err(
            f,
            format!("{name}: module_fields and until are for self_update only"),
        ));
    }
    let person = a
        .attrs
        .get(&sv.by)
        .is_some_and(|x| x.ref_type.as_deref() == Some("User"));
    if !person || sv.fields.is_empty() {
        return Err(err(
            f,
            format!(
                "{name}: by {} is not an access attribute of type User (or no fields)",
                sv.by
            ),
        ));
    }
    unlisted(f, b, a, name, &sv.fields, true)
}

/// The fields a view opens to more readers are internal, and no list filters, sorts or searches them.
fn unlisted_internal(
    f: &str,
    b: &Blueprint,
    a: &AccessDecl,
    name: &str,
    fields: &[String],
) -> Result<(), ManifestError> {
    unlisted(f, b, a, name, fields, false)
}

/// Internal fields that no list sorts, nor filters or searches unless `filtered`: a person view's may be, the match
/// holding only where the reader reads the field unmasked (owner decision V, ADR 004).
fn unlisted(
    f: &str,
    b: &Blueprint,
    a: &AccessDecl,
    name: &str,
    fields: &[String],
    filtered: bool,
) -> Result<(), ManifestError> {
    for x in fields {
        let listed = (!filtered && b.list.filter.contains(x))
            || b.list.sort.contains(x)
            || (!filtered && b.list.search.contains(x));
        if !a.internal.contains(x) || listed {
            let how = if filtered {
                "sorts"
            } else {
                "filters, sorts or searches"
            };
            return Err(err(
                f,
                format!("{name}: {x} is not an internal field, or a list {how} it"),
            ));
        }
        // The name of an internal reference tells what the reference holds: a reader gets both or neither.
        let of = b.read_model.named(x).map(str::to_string);
        if let Some(of) = of.filter(|of| a.internal.contains(of) && !fields.contains(of)) {
            return Err(err(
                f,
                format!("{name}: {x} names {of}, which is internal and not in it"),
            ));
        }
    }
    Ok(())
}

/// A partial unique index (`where` + `refused`): each condition a bool field equal to true or false, or a text field
/// with options equal to one of them (the literal goes into the index's SQL), and a declared 409 for the refusal.
fn partial_index(m: &Manifest, b: &Blueprint, ix: &IndexDecl) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    let what = format!("index {}", ix.name);
    if ix.where_eq.is_empty() {
        return match ix.refused {
            Some(_) => Err(err(f, format!("{what}: refused needs where"))),
            None => Ok(()),
        };
    }
    let Some(code) = ix.refused.as_deref().filter(|_| ix.unique) else {
        return Err(err(
            f,
            format!("{what}: a where index is unique and names its refused reason"),
        ));
    };
    for (c, lit) in &ix.where_eq {
        let ok = match b.field(c) {
            Some(fd) if fd.ty == FieldType::Bool => lit == "true" || lit == "false",
            Some(fd) if fd.ty == FieldType::Text && !fd.rules.multiple => {
                fd.rules.options.iter().any(|o| o == lit) || lifecycle_state(b, c, lit)
            }
            _ => false,
        };
        if !ok {
            return Err(err(
                f,
                format!(
                    "{what}: where {c}: {lit:?} is not true/false of a bool field, an option of a text field or a state of the lifecycle field"
                ),
            ));
        }
    }
    conflict_code(m, f, &what, code)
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
    // ADR 004 field masks: an overlap answers from the other rows' values, which a writer without `view_internal`
    // may not see there (a conflict on a hidden author tells who it is): no field the rule reads may be internal.
    let internal = b
        .access
        .as_ref()
        .map(|a| a.internal.as_slice())
        .unwrap_or_default();
    for name in [&c.starts, &c.ends]
        .into_iter()
        .chain(&c.over)
        .chain(c.group.iter())
    {
        if internal.contains(name) {
            return Err(err(
                f,
                format!(
                    "conflicts: {name} is internal (an overlap would answer from hidden values)"
                ),
            ));
        }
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
    if let Some(r) = &c.roster {
        conflict_roster(m, b, c, r)?;
    }
    conflict_code(m, f, "conflicts", &c.refused)
}

/// The roster of an overlap rule: typed, visible fields on both sides, and fixed once created. The rule runs when a
/// roster row is created, so a row that could change its person, role or record later would escape it.
fn conflict_roster(
    m: &Manifest,
    b: &Blueprint,
    c: &ConflictDecl,
    r: &ConflictRoster,
) -> Result<(), ManifestError> {
    let bad = |d: String| Err(err(&b.entity, format!("conflicts: roster {d}")));
    let Some(e) = m.blueprint(&r.entity) else {
        return bad(format!("entity {} is unknown", r.entity));
    };
    let hidden =
        |x: &Blueprint, n: &String| x.access.as_ref().is_some_and(|a| a.internal.contains(n));
    let is = |x: &Blueprint, n: &str, ty: FieldType| x.field(n).is_some_and(|d| d.ty == ty);
    if !is(e, &r.by, FieldType::Uuid)
        || e.field(&r.by).and_then(|d| d.ref_to.as_deref()) != Some(b.entity.as_str())
    {
        return bad(format!("by {} is not a reference to {}", r.by, b.entity));
    }
    if !is(e, &r.party, FieldType::Uuid) || !is(e, &r.field, FieldType::Text) {
        return bad(format!("needs a uuid {} and a text {}", r.party, r.field));
    }
    if r.values.is_empty() {
        return bad("names no value".into());
    }
    let fixed = e.update.as_ref().and_then(|u| u.fields.as_ref());
    for n in [&r.by, &r.party, &r.field] {
        if hidden(e, n) {
            return bad(format!("reads internal field {n}"));
        }
        if fixed.is_none_or(|w| w.contains(n)) {
            return bad(format!("field {n} may change after the create"));
        }
    }
    for n in &r.with {
        if !is(b, n, FieldType::Uuid) || hidden(b, n) {
            return bad(format!("with {n} is not a visible uuid field"));
        }
    }
    let states = e.lifecycle.as_ref();
    if let Some(n) = r
        .ignore_states
        .iter()
        .find(|n| !states.is_some_and(|l| l.has_state(n)))
    {
        return bad(format!("ignores unknown state {n}"));
    }
    if c.over.contains(&r.entity) {
        return bad(format!("entity {} is also an `over` field", r.entity));
    }
    Ok(())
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
        // Command inputs read decimals in part B (x-decimal-field).
        if i.ty == FieldType::Decimal {
            return Err(err(
                f,
                format!("{what}: a decimal input is not offered yet"),
            ));
        }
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
        if let Some(ch) = &i.choices {
            ch.check(m, b, i)
                .map_err(|e| err(f, format!("{what}: {e}")))?;
        }
        if let Some(w) = &i.required_when {
            if i.required {
                return Err(err(f, format!("{what}: required and required_when")));
            }
            crate::cel::check_bool(w, &crate::cel::inputs_env(c))
                .map_err(|e| err(f, format!("{what}: required_when: {e}")))?;
        }
    }
    crate::form_rules_inputs::check(m, b, c)
        .map_err(|e| err(f, format!("command {name}: form_rules: {e}")))?;
    let env = crate::cel::guard_env(m, b, c);
    for g in &c.guards {
        let what = format!("command {name}: guard `{}`", g.require);
        crate::cel::check_bool(&g.require, &env).map_err(|e| err(f, format!("{what}: {e}")))?;
        conflict_code(m, f, &what, &g.refused)?;
    }
    let mut env = crate::cel::command_env(m, b, c);
    if !c.settings.is_empty() {
        let read =
            tenant_settings(m, &c.settings).map_err(|e| err(f, format!("command {name}: {e}")))?;
        env.insert("settings".into(), read);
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
        let counted = matches!(
            k.ty,
            KeyType::DateList
                | KeyType::MetricSet
                | KeyType::MetricGoals
                | KeyType::SpanSet
                | KeyType::MessageSet
        ) || k.pairs;
        if counted && (k.min.is_some() || k.max.is_none_or(|m| m < 1)) {
            return Err(err(
                f,
                format!(
                    "{}: a {} key declares max >= 1 (and no min)",
                    k.key,
                    if k.pairs { "pairs" } else { k.ty.as_str() }
                ),
            ));
        }
        // A pair's format is that of its name (after `=`); its choices are `allowed`, so never `role_id`.
        if let Some(x) = &k.format
            && (!matches!(k.ty, KeyType::Text | KeyType::TextList)
                || (!k.pairs && k.allowed.is_empty() == (x == ROLE_ID))
                || (x == ROLE_ID && (k.ty != KeyType::TextList || k.pairs))
                || format_pattern(x).is_none())
        {
            return Err(err(
                f,
                format!(
                    "{}: format {x} needs a known format on a free text key or pairs",
                    k.key
                ),
            ));
        }
        let bounded = counted || k.ty == KeyType::Int;
        if (!bounded && (k.min.is_some() || k.max.is_some())) || (k.ty != KeyType::Int && k.ceiling)
        {
            return Err(err(
                f,
                format!("{}: bounds and ceiling are for int keys", k.key),
            ));
        }
        if k.safety.is_some() && k.ty != KeyType::Int {
            return Err(err(f, format!("{}: safety is for int keys", k.key)));
        }
        // A ceiling holds values at or under the platform's, `higher` at or over it: together only the platform's
        // value would be left, and a read would cap the strictest value back down (3c pre-review).
        if k.ceiling && k.safety == Some(Safety::Higher) {
            return Err(err(
                f,
                format!("{}: a ceiling key cannot be safety: higher", k.key),
            ));
        }
        // A key varies by site in one way only: the unit level (scope) or groups of sites (targets), ADR 011.
        let sites = Dimension::OrgUnit.as_str();
        if k.scopes.contains(&Scope::OrgUnit) && k.targets.iter().any(|t| t == sites) {
            return Err(err(
                f,
                format!(
                    "{}: a key of the unit scope does not also take groups of sites",
                    k.key
                ),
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
        if k.shared_names && !k.pairs {
            return Err(err(f, format!("{}: shared_names is for pairs", k.key)));
        }
        if (k.confirm || k.pairs) && k.ty != KeyType::TextList {
            return Err(err(
                f,
                format!("{}: confirm and pairs are for text_list keys", k.key),
            ));
        }
        // No other level may hold a value nobody of the tenant confirmed.
        let empty = k.default.as_array().is_some_and(Vec::is_empty);
        if k.confirm && !(empty && k.scopes == [Scope::Tenant]) {
            return Err(err(
                f,
                format!(
                    "{}: a confirmed key is empty and set by the tenant only",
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
    crate::member_of::member_of(m)?;
    crate::below::below(m)?;
    crate::config_unit::units(m)?;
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
    help_texts(m)?;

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
            JsonSchema::Languages { max_len: 0 } => {
                return Err(err(f, format!("{name}: max_len is at least 1")));
            }
            JsonSchema::Languages { .. } => vec![],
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
    for b in &m.blueprints {
        through_attrs(m, b)?;
    }
    check_feeds(m).map_err(|e| err("blueprints", e))?;
    lookups(m, &label)?;
    list_labels(m, &label)?;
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
    crate::variants::opens(m)?;
    metrics(m, &label)?;
    crate::matching::validate(m).map_err(|e| err("matching.yaml", e))?;
    for j in &m.onboarding.journeys {
        label("onboarding.yaml", &j.label)?;
        for x in &j.steps {
            label("onboarding.yaml", &x.label)?;
        }
        for x in &j.status {
            label("onboarding.yaml", &x.label)?;
        }
    }
    crate::onboarding::validate(m).map_err(|e| err("onboarding.yaml", e))?;
    Ok(())
}

/// `access.attrs.<name>.through`: rows of another entity that name this record (`on`, a reference to it) and a person
/// (`to`, an access attribute of type User there, never a masked one: it decides who sees this record). Or the row a
/// field of this record names (`on: id`): the account behind the person it points to.
fn through_attrs(m: &Manifest, b: &Blueprint) -> Result<(), ManifestError> {
    for (name, at) in b.access.iter().flat_map(|a| &a.attrs) {
        let Some(t) = &at.through else { continue };
        let states = m.blueprint(&t.entity).and_then(|o| o.lifecycle.as_ref());
        let unknown = |n: &&String| !states.is_some_and(|l| l.has_state(n));
        if let Some(n) = t.ignore_states.iter().find(unknown) {
            let detail = format!("access attr {name}: through ignores unknown state {n}");
            return Err(err(&b.entity, detail));
        }
        let ok = m.blueprint(&t.entity).is_some_and(|o| {
            let linked = if at.field == "id" {
                o.field(&t.on)
                    .is_some_and(|f| f.ref_to.as_deref() == Some(b.entity.as_str()))
            } else {
                let from = b.field(&at.field).and_then(|f| f.single_ref());
                t.on == "id" && from == Some(t.entity.as_str())
            };
            linked
                && o.access.as_ref().is_some_and(|a| {
                    !a.internal.contains(&t.to)
                        && a.attrs
                            .values()
                            .any(|x| x.field == t.to && x.ref_type.as_deref() == Some("User"))
                })
        });
        if !ok {
            return Err(err(
                &b.entity,
                format!(
                    "access attr {name}: through needs {}.{} to name a {}, or {} to name a {} by its id, and {}.{} to be an unmasked attribute of type User",
                    t.entity, t.on, b.entity, at.field, t.entity, t.entity, t.to
                ),
            ));
        }
    }
    Ok(())
}

/// Measures (`metrics.yaml`): a new id, a translated label, an entity the generic list serves and the parts its kind
/// takes. The fields and filters each one names are for the kernel that computes it to check.
fn metrics(
    m: &Manifest,
    label: &dyn Fn(&str, &str) -> Result<(), ManifestError>,
) -> Result<(), ManifestError> {
    let f = "metrics.yaml";
    let mut ids = BTreeSet::new();
    for d in &m.metrics {
        if !ident(&d.id) || !ids.insert(d.id.as_str()) {
            return Err(err(f, format!("{}: not a new lower-case id", d.id)));
        }
        if !d.labels.is_empty() {
            return Err(err(f, format!("{}: labels go in i18n, by its label", d.id)));
        }
        label(f, &d.label)?;
        if let Some(at) = d.misfit() {
            return Err(err(f, format!("{}: {at} does not go with its kind", d.id)));
        }
        if !m.blueprint(&d.entity).is_some_and(|b| b.generic_api) {
            return Err(err(
                f,
                format!("{}: {} is not an entity the lists serve", d.id, d.entity),
            ));
        }
    }
    Ok(())
}

/// `list.measure`: number fields of the blueprint, its counts, ratios and ages (never a fill, a level), and spans between two of its dates, instants (days only between
/// dates) or whole numbers, under a name no field has.
fn measures(b: &Blueprint) -> Result<(), String> {
    let mut names = BTreeSet::new();
    for x in &b.list.measure {
        let ok = names.insert(x.name())
            && match x {
                MeasureField::Field(n) => match b.field(n) {
                    Some(fd) => matches!(fd.ty, FieldType::Int | FieldType::Decimal),
                    None => b.read_model.measured_label(n).is_some(),
                },
                MeasureField::Span(s) => {
                    let ty = |n: &str| b.field(n).map(|fd| fd.ty);
                    ident(&s.name)
                        && column_type(b, &s.name).is_none()
                        && ty(&s.from) == ty(&s.to)
                        && match ty(&s.from) {
                            Some(FieldType::Timestamp) => s.unit != SpanUnit::Number,
                            Some(FieldType::Date) => s.unit == SpanUnit::Days,
                            Some(FieldType::Int) => s.unit == SpanUnit::Number,
                            _ => false,
                        }
                }
            };
        if !ok {
            return Err(format!("list.measure: {} cannot be measured", x.name()));
        }
    }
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
        condition_settings(m, a).map_err(|e| err(f, format!("{what}: {e}")))?;
        let command = |x: &crate::model::Action| matches!(x, crate::model::Action::Command(_));
        if a.always_runs && !(a.mode.is_live() && a.actions.iter().all(command)) {
            return Err(err(
                f,
                format!("{what}: always_runs is for a live version that runs commands only"),
            ));
        }
        // A duty no setting stops is none an agency turns off either.
        if a.always_runs && a.tenant.can_turn_off {
            return Err(err(
                f,
                format!(
                    "{what}: always_runs cannot be turned off by an agency (tenant.can_turn_off)"
                ),
            ));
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
        // `where` is read when a job is planned, never again: a value that could change would leave a record without its
        // job.
        let fixed_values = |where_in: &BTreeMap<String, Vec<String>>| -> Result<(), ManifestError> {
            for (name, values) in where_in {
                field(name, Some(FieldType::Text))?;
                let locked = |l: &LockDecl| l.when == "true" && !l.later && l.fields.contains(name);
                let fixed = b.locks.iter().any(locked)
                    || b.variants.iter().any(|v| v.by.values().any(|f| f == name));
                if !fixed || values.is_empty() {
                    return Err(err(
                        f,
                        format!("{what}: where {name} is no list of values of a fixed field"),
                    ));
                }
            }
            Ok(())
        };
        match &a.trigger {
            Trigger::RecordCreated { where_in, .. } => fixed_values(where_in)?,
            Trigger::EraseAsked { .. } => {
                let status = b.access.as_ref().and_then(|a| a.person_status.as_ref());
                if status.is_none() {
                    return Err(err(
                        f,
                        format!("{what}: {entity} is no person with an erase"),
                    ));
                }
            }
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
                field: fd,
                offset,
                where_in,
                ..
            } => {
                field(fd, Some(FieldType::Timestamp))?;
                fixed_values(where_in)?;
                let keys = [&offset.before, &offset.after];
                let given = [offset.minutes.is_some(), offset.days.is_some()];
                let given = given.into_iter().chain(keys.map(Option::is_some));
                if given.filter(|x| *x).count() != 1 {
                    return Err(err(
                        f,
                        format!(
                            "{what}: offset needs exactly one of minutes, days, before or after"
                        ),
                    ));
                }
                if let Some(k) = offset.key() {
                    // The side is the pack's: a setting never turns "before" into "after".
                    let fits = |d: &KeyDecl| d.ty == KeyType::Int && d.min.is_some_and(|m| m >= 0);
                    if !m.key(k).is_some_and(fits) {
                        return Err(err(
                            f,
                            format!("{what}: offset {k} is no int key with a min of 0 or more"),
                        ));
                    }
                    // f-files: the offset counts in the key's unit (G-PCL-30), so a period in days stays calendar days.
                    // A key with no unit says nothing of what it counts; seconds are finer than a timer.
                    let counted = |d: &KeyDecl| {
                        matches!(d.unit, Some(DurationUnit::Minutes | DurationUnit::Days))
                    };
                    if !m.key(k).is_some_and(counted) {
                        return Err(err(
                            f,
                            format!("{what}: offset {k} counts in neither minutes nor days"),
                        ));
                    }
                }
            }
            Trigger::Schedule {
                at,
                days,
                filter,
                settings,
                ..
            } => {
                if chrono::NaiveTime::parse_from_str(at, "%H:%M").is_err() {
                    return Err(err(f, format!("{what}: at {at} is not HH:MM")));
                }
                let uniq: BTreeSet<_> = days.iter().collect();
                if uniq.len() != days.len() {
                    return Err(err(f, format!("{what}: repeated day")));
                }
                if filter.is_none() && !settings.is_empty() {
                    return Err(err(f, format!("{what}: settings are read by a filter")));
                }
                if let Some(src) = filter {
                    fanout_filter(m, b, src, settings)
                        .map_err(|e| err(f, format!("{what}: filter: {e}")))?;
                }
            }
        }
        hidden_run(m, b, a).map_err(|e| err(f, format!("{what}: {e}")))?;
        crate::automation_tuning::check(a).map_err(|e| err(f, format!("{what}: {e}")))?;
        if let Some(r) = &a.repeated {
            repeated(m, b, r).map_err(|e| err(f, format!("{what}: repeated: {e}")))?;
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
                    crate::recipients::check(m, b, n, Some(&a.trigger))
                        .map_err(|e| err(f, format!("{what}: notify {}: {e}", n.id)))?;
                    if matches!(a.trigger, Trigger::EraseAsked { .. }) && !of_the_erased(b, n) {
                        return Err(err(
                            f,
                            format!(
                                "{what}: notify {} tells somebody else, or more than the day",
                                n.id
                            ),
                        ));
                    }
                    notify_step(
                        m,
                        b,
                        &format!("{}/{}", a.flow(), a.step(&n.id)),
                        n,
                        Some(&a.trigger),
                    )?;
                }
            }
        }
    }
    Ok(())
}

/// What an automation counts: declared fields of their types, none internal (a message would tell what they hold), and
/// two keys that give whole numbers.
fn repeated(m: &Manifest, b: &Blueprint, r: &crate::model::Repeated) -> Result<(), String> {
    let internal = internal_of(b);
    let field = |name: &str, ty: FieldType| match b.field(name) {
        Some(x) if x.ty == ty && !internal.iter().any(|x| x == name) => Ok(()),
        _ => Err(format!("{name} is no visible {ty:?} field")),
    };
    field(&r.by, FieldType::Uuid)?;
    field(&r.at, FieldType::Timestamp)?;
    if let Some(x) = &r.except {
        let copied = b.read_model.labels.iter().any(|l| l.name == x.field);
        if !copied {
            field(&x.field, FieldType::Text)?;
        }
        if internal.contains(&x.field) {
            return Err(format!("{} is internal", x.field));
        }
        if !m.key(&x.key).is_some_and(|d| d.ty == KeyType::TextList) {
            return Err(format!("{} is no text_list key", x.key));
        }
    }
    for (key, least) in [(&r.count, 0), (&r.days, 1)] {
        let fits = |d: &KeyDecl| d.ty == KeyType::Int && d.min.is_some_and(|x| x >= least);
        if !m.key(key).is_some_and(fits) {
            return Err(format!("{key} is no int key with a min of {least} or more"));
        }
    }
    Ok(())
}

/// All that a step of `erase_asked` may hold.
const ERASE_STEP: [&str; 7] = [
    "id", "to", "channel", "template", "purpose", "fallback", "payload",
];

/// Whether a step of `erase_asked` reaches the person themself and says the day alone. It is sent whatever they may view
/// (the kernel's `viewers_only`): who lost their access is told too, and a guardian of a pupil without an address. So
/// every field of a step is decided here, and all but what it needs stay empty: a reply address would give away whose.
fn of_the_erased(b: &Blueprint, n: &Notify) -> bool {
    let access = b.access.as_ref();
    let attr = access.and_then(|a| a.attrs.get(&a.person_status.as_ref()?.by));
    let them = attr.is_some_and(|x| n.to.as_ref() == Some(&x.field));
    // As the step is written: a field added to steps later is refused here until it is named in the list.
    let written = serde_json::to_value(n).unwrap_or_default();
    let needed = written.as_object().is_some_and(|held| {
        held.keys()
            .all(|field| ERASE_STEP.contains(&field.as_str()))
    });
    them && needed && n.payload.values().all(|source| source == ERASE_DUE)
}

/// A schedule's fan-out filter: a boolean over `record`, `now` and the declared `settings` (type-checked like every expression), in the
/// subset that compiles to a list filter, on fields the entity's `list.filter` declares. Value kinds (closed lists,
/// references) are checked again by the kernel's filter checker at start (`Kernel::check_fanout_filters`).
fn fanout_filter(
    m: &Manifest,
    b: &Blueprint,
    src: &str,
    settings: &BTreeMap<String, String>,
) -> Result<(), String> {
    use crate::cel::Ty;
    // A list filters on its counts too (attendances, open pairs): under the principal's own view of what is counted.
    let mut fields = crate::cel::record_fields(b);
    fields.extend(
        b.read_model
            .counts
            .iter()
            .map(|c| (c.name.clone(), Ty::Int)),
    );
    let mut given = BTreeMap::new();
    for (name, key) in settings {
        let int = |d: &&KeyDecl| d.ty == KeyType::Int && d.scopes.contains(&crate::Scope::Tenant);
        let Some(d) = m.key(key).filter(int) else {
            return Err(format!("settings.{name}: {key} is no int key of a tenant"));
        };
        if !crate::cel::selected(src, "settings").contains(name) {
            return Err(format!("settings.{name}: the filter does not read it"));
        }
        given.insert(name.clone(), d.min.unwrap_or_default());
    }
    let read = given.keys().map(|n| (n.clone(), Ty::Int)).collect();
    let env = crate::cel::Env::from([
        ("record".to_string(), Ty::Object("record".into(), fields)),
        ("now".to_string(), Ty::Timestamp),
        ("settings".to_string(), Ty::Object("settings".into(), read)),
    ]);
    crate::cel::check_bool(src, &env)?;
    crate::fanout::to_filter(src, chrono::DateTime::UNIX_EPOCH, &given)?;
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
        // H9: a json field names its declared schema; other types never carry one. A multi-select's schema is its
        // option list (`rules.multiple`: a list of those options, checked on every write and by the database).
        match (fd.ty, &fd.schema) {
            (FieldType::Json, None) if fd.rules.multiple => {}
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
        file_decl(m, f, b, fd)?;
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
        ref_list(m, f, fd)?;
        if fd.ref_edit && fd.single_ref().is_none() {
            return Err(err(f, format!("{}: ref_edit needs a ref", fd.name)));
        }
        if fd.ref_member
            && (fd.ref_edit
                || !fd.ref_where.is_empty()
                || !fd.single_ref().is_some_and(|t| is_unit(m, t)))
        {
            return Err(err(
                f,
                format!(
                    "{}: ref_member needs a ref to a unit of the org tree, without ref_edit or ref_where",
                    fd.name
                ),
            ));
        }
        if let Some(c) = &fd.ref_covers {
            ref_covers(m, b, fd, c).map_err(|e| err(f, format!("{}: ref_covers {e}", fd.name)))?;
        }
        if let Some(target) = &fd.ref_to {
            // The target's view decides what the caller may link: it needs an access map (fail closed). A list of
            // references (G79) is a json field with `multiple` (`ref_list`).
            let known = m
                .blueprints
                .iter()
                .any(|x| &x.entity == target && x.access.is_some());
            if (fd.ty != FieldType::Uuid && fd.ref_list().is_none()) || !known {
                return Err(err(
                    f,
                    format!(
                        "{}: ref {target} must be a uuid field (or a json list with multiple) to a known entity with access",
                        fd.name
                    ),
                ));
            }
        }
    }
    crate::sources::check(m, b).map_err(|e| err(f, e))?;
    crate::tenant_fields::check(m, b).map_err(|e| err(f, format!("fields a tenant adds: {e}")))?;
    crate::tree::check(m, b)?;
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
            .is_some_and(|u| u.fields.is_none() && !u.module_only && u.edge_fields.is_none())
        {
            return Err(err(
                f,
                format!("{what}: give `fields`, `edge_fields` or `module_only: true`"),
            ));
        }
        // The edge's own list: an update the edge offers (not `module_only`), within `fields` where they are closed.
        if let Some(u) = decl.as_ref().filter(|u| u.edge_fields.is_some()) {
            if what == "create" || u.module_only {
                return Err(err(
                    f,
                    format!(
                        "{what}: `edge_fields` is an update the edge offers (not with module_only)"
                    ),
                ));
            }
            if let (Some(all), Some(edge)) = (&u.fields, &u.edge_fields)
                && let Some(x) = edge.iter().find(|x| !all.contains(x))
            {
                return Err(err(f, format!("{what}: edge field {x} is not in `fields`")));
            }
            if u.edge_fields.as_ref().is_some_and(Vec::is_empty) {
                return Err(err(f, format!("{what}: `edge_fields` names no field")));
            }
        }
        for name in decl.iter().flat_map(|u| {
            u.fields
                .iter()
                .flatten()
                .chain(u.edge_fields.iter().flatten())
        }) {
            if what == "create" && b.field(name).is_some_and(|fd| fd.ty == FieldType::File) {
                return Err(err(
                    f,
                    format!("create: {name} is a file, uploaded once the record exists (ADR 031)"),
                ));
            }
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
    let has = |c: &str| {
        let computed = || b.read_model.computed.iter().any(|x| x.name == c);
        c == "tenant_id" || b.field(c).is_some() || computed()
    };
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
        partial_index(m, b, ix)?;
    }

    // `self_view` and `guardian_view`: a person attribute (type User) and internal fields that no list sorts (a filter
    // and a search read them through the reader's mask).
    if let Some(a) = &b.access {
        if let Some(x) = a.sensitive.iter().find(|x| b.field(x).is_none()) {
            return Err(err(f, format!("access.sensitive: unknown field {x}")));
        }
        person_view(f, b, a, "self_view", a.self_view.as_ref())?;
        person_view(f, b, a, "guardian_view", a.guardian_view.as_ref())?;
        unlisted_internal(f, b, a, "contact_view", &a.contact_view)?;
    }

    if let Some(a) = &b.access
        && let Some(ps) = &a.person_status
    {
        person_status(f, b, a, ps, &crate::recipients::declared_roles(m))?;
        person_erase(m, ps).map_err(|e| err(f, format!("person_status: erase: {e}")))?;
    }
    if let Some(a) = &b.access {
        check_person_rights(b, a, &a.person_rights).map_err(|e| err(f, e))?;
        check_same_person(b, a).map_err(|e| err(f, e))?;
    }

    // `summary` (G41): stored fields, labels or computed columns of the blueprint, never internal fields (those stay
    // with `view_internal`; a computed column reading one is refused at load already).
    if let Some(a) = &b.access {
        if a.summary_beside && a.summary.is_empty() {
            return Err(err(f, "summary_beside without a summary"));
        }
        for x in &a.summary {
            let known = b.field(x).is_some()
                || b.read_model.labels.iter().any(|l| &l.name == x)
                || b.read_model.computed.iter().any(|c| &c.name == x);
            if !known || a.internal.contains(x) {
                return Err(err(
                    f,
                    format!(
                        "summary: {x} is not a field, label or computed column of the blueprint, or is internal"
                    ),
                ));
            }
            // A computed column is stored by the database, not masked per reader: in the summary, it reads summary
            // columns only (an age of a birth date would tell the date).
            if let Some(c) = b.read_model.computed.iter().find(|c| &c.name == x) {
                let open = |n: &str| {
                    if a.summary.iter().any(|y| y == n) {
                        base_type(b, n)
                    } else {
                        None
                    }
                };
                let outside = crate::expr::compile(&c.expr, &open).is_err();
                if outside {
                    return Err(err(
                        f,
                        format!("summary: computed {x} reads a column outside the summary"),
                    ));
                }
            }
        }
    }

    // `pairs` (G3): two person attributes (type User) and live states of the blueprint's lifecycle.
    if let Some(a) = &b.access
        && let Some(pr) = &a.pairs
    {
        let person =
            |x: &str| matches!(a.attrs.get(x), Some(at) if at.ref_type.as_deref() == Some("User"));
        if !person(&pr.by) || !person(&pr.to) || pr.by == pr.to {
            return Err(err(
                f,
                format!(
                    "pairs: by {} and to {} must be two access attributes of type User",
                    pr.by, pr.to
                ),
            ));
        }
        let states = b.lifecycle.as_ref().map(|l| &l.states);
        let known = |x: &str| states.is_some_and(|ss| ss.iter().any(|st| st.id == x));
        if pr.states.is_empty() || pr.role.is_empty() || !pr.states.iter().all(|x| known(x)) {
            return Err(err(
                f,
                "pairs: needs a role and live states of the blueprint's lifecycle".to_string(),
            ));
        }
    }

    // `self_update` (G6 self edit) and `guardian_update` (f-guardian-child): the person's own fields, and those their
    // guardian sets, each against the view that shows that reader the internal ones.
    if let Some(a) = &b.access {
        let su = a.self_update.as_ref();
        person_update(m, f, b, a, "self_update", su, a.self_view.as_ref())?;
        let gu = a.guardian_update.as_ref();
        person_update(m, f, b, a, "guardian_update", gu, a.guardian_view.as_ref())?;
    }

    for (name, r) in &b.relations {
        let target = m
            .blueprint(&r.entity)
            .ok_or_else(|| err(f, format!("relation {name}: unknown entity {}", r.entity)))?;
        if !ident(name) {
            return Err(err(f, format!("relation {name} is not an identifier")));
        }
        // `on` holds one id, or a list of references: then the records of each of them.
        if b.field(&r.on).and_then(Field::ref_list).is_some() {
            crate::visible::list_relation(b, name, r).map_err(|e| err(f, e))?;
        } else {
            field_of(&r.on, FieldType::Uuid, &format!("relation {name}"))?;
        }
        match target.field(&r.to) {
            Some(fd) if fd.ty == FieldType::Uuid => {}
            _ => {
                return Err(err(
                    f,
                    format!("relation {name}: {}.{} is not a uuid field", r.entity, r.to),
                ));
            }
        }
        // ADR 004 field masks: a relation finds its records by `to`, so every check through it reads that field of
        // theirs, never masked for the writer: it may not be internal there.
        if target
            .access
            .as_ref()
            .is_some_and(|a| a.internal.contains(&r.to))
        {
            return Err(err(
                f,
                format!("relation {name}: {}.{} is internal", r.entity, r.to),
            ));
        }
        // Narrowing conditions: fields of the target (never internal, like `to`), a text literal within the
        // field's options, or a field of this record of the same type.
        let internal = |tf: &str| {
            target
                .access
                .as_ref()
                .is_some_and(|a| a.internal.iter().any(|x| x == tf))
        };
        for (tf, lit) in &r.where_eq {
            let ok = target.field(tf).is_some_and(|fd| {
                fd.ty == FieldType::Text
                    && (fd.rules.options.is_empty() || fd.rules.options.iter().any(|x| x == lit))
            });
            if !ok || internal(tf) {
                return Err(err(
                    f,
                    format!(
                        "relation {name}: where {tf}: {} has no such text field (or {lit:?} is not one of its options, or it is internal)",
                        r.entity
                    ),
                ));
            }
        }
        for (tf, own) in &r.also {
            let ok = match (target.field(tf), b.field(own)) {
                (Some(a), Some(o)) => a.ty == o.ty && a.ty != FieldType::Json,
                _ => false,
            };
            let own_internal = b
                .access
                .as_ref()
                .is_some_and(|a| a.internal.iter().any(|x| x == own));
            if !ok || internal(tf) || own_internal {
                return Err(err(
                    f,
                    format!(
                        "relation {name}: also {tf}: {own}: not two fields of one type (or one is internal)"
                    ),
                ));
            }
        }
        // `through` (G78): a hop through a list on an entity with access, its `by` a uuid and its `list` a list of
        // uuids, neither internal, `where` on its text fields; read with the caller's rights only, many, no `also`,
        // never a cascade's relation (a cascade finds its records by `on` alone).
        if let Some(th) = &r.through {
            let via = m.blueprint(&th.entity);
            let hidden = |x: &Blueprint, fl: &str| {
                x.access
                    .as_ref()
                    .is_some_and(|a| a.internal.iter().any(|i| i == fl))
            };
            let ok = via.is_some_and(|x| {
                x.access.is_some()
                    && x.field(&th.by).is_some_and(|fd| fd.ty == FieldType::Uuid)
                    && x.field(&th.list).is_some_and(|fd| {
                        fd.ty == FieldType::Json
                            && fd.schema.as_deref().and_then(|s| m.schemas.get(s)).is_some_and(
                                |s| matches!(s, crate::model::JsonSchema::List { items } if items == "uuid"),
                            )
                    })
                    && !hidden(x, &th.by)
                    && !hidden(x, &th.list)
                    && th.where_eq.iter().all(|(tf, lit)| {
                        !hidden(x, tf)
                            && x.field(tf).is_some_and(|fd| {
                                fd.ty == FieldType::Text
                                    && (fd.rules.options.is_empty()
                                        || fd.rules.options.iter().any(|o| o == lit))
                            })
                    })
            }) && r.many
                && r.read == RelationRead::Caller
                && r.also.is_empty()
                && !b.cascades.iter().any(|c| c.follows(name));
            if !ok {
                return Err(err(
                    f,
                    format!(
                        "relation {name}: through {}: {} must be a uuid and {} a list of uuids on an entity with access, neither internal, where on its text fields; the relation many, read by the caller, without also, no cascade's",
                        th.entity, th.by, th.list
                    ),
                ));
            }
        }
        // Cascades find their records by `on` alone (a rederive keys its jobs by it): no narrowed relation there.
        if (!r.where_eq.is_empty() || !r.also.is_empty())
            && b.cascades.iter().any(|c| c.follows(name))
        {
            return Err(err(
                f,
                format!("relation {name}: a cascade's relation takes no where or also"),
            ));
        }
        // One record at most: the target's id, or a unique index on exactly (tenant_id, to).
        let unique = r.to == "id"
            || target.indexes.iter().any(|ix| {
                ix.unique && ix.where_eq.is_empty() && ix.columns == ["tenant_id", r.to.as_str()]
            });
        if r.read == RelationRead::Kernel {
            kernel_read_is_a_fixed_parent_link(b, name, r).map_err(|e| err(f, e))?;
        }
        if r.read == RelationRead::Visible {
            crate::visible::check(b, name).map_err(|e| err(f, e))?;
        }
        if r.read == RelationRead::Facts {
            crate::facts::check(b, target, name, r).map_err(|e| err(f, e))?;
        } else if !r.shows.is_empty() {
            return Err(err(f, format!("relation {name}: shows is for read: facts")));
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

    if let Some(c) = &b.calendar {
        c.check(b).map_err(|e| err(f, e))?;
        if m.blueprints
            .iter()
            .any(|x| x.calendar.is_some() && x.entity != b.entity)
        {
            return Err(err(f, "calendar: another blueprint has one".to_string()));
        }
    }
    for (n, key) in b.access.iter().flat_map(|a| &a.set_by) {
        let command = |c: &CommandDecl| c.fields.contains(n) || c.set.contains_key(n);
        if b.field(n).is_none()
            || b.lifecycle.as_ref().is_some_and(|l| l.field == *n)
            || b.commands.values().any(command)
            || m.key(key).map(|k| k.ty) != Some(KeyType::TextList)
        {
            return Err(err(
                f,
                format!("access.set_by {n}: a field no command sets, and a text_list key of roles"),
            ));
        }
    }
    for n in b.access.iter().flat_map(|a| &a.own_only) {
        let command = |c: &CommandDecl| c.fields.contains(n) || c.set.contains_key(n);
        let own = b.access.as_ref().and_then(|a| a.self_update.as_ref());
        // Without a list a create sets every field.
        let created =
            (b.create.as_ref()).is_some_and(|c| c.fields.as_ref().is_none_or(|v| v.contains(n)));
        if !own.is_some_and(|s| s.fields.contains(n)) || created || b.commands.values().any(command)
        {
            return Err(err(
                f,
                format!("access.own_only {n}: a self_update field no create and no command sets"),
            ));
        }
    }
    for (n, key) in b.access.iter().flat_map(|a| &a.values_from) {
        let command = |c: &CommandDecl| c.fields.contains(n) || c.set.contains_key(n);
        let options = b
            .field(n)
            .filter(|x| x.rules.multiple)
            .map(|x| &x.rules.options);
        let fits = m.key(key).is_some_and(|k| {
            k.ty == KeyType::TextList
                && !k.allowed.is_empty()
                && k.allowed
                    .iter()
                    .all(|v| options.is_some_and(|o| o.contains(v)))
        });
        if !fits || b.commands.values().any(command) {
            return Err(err(
                f,
                format!(
                    "access.values_from {n}: a multi-select no command sets, and a text_list key that allows only its options"
                ),
            ));
        }
    }
    if b.update.as_ref().is_some_and(|u| !u.as_caller.is_empty()) {
        return Err(err(
            f,
            "update.as_caller: the caller is set at create only".to_string(),
        ));
    }
    let not_caller = |u: &UpdateDecl| !u.not_caller.is_empty();
    if b.update.as_ref().is_some_and(not_caller) {
        return Err(err(
            f,
            "update.not_caller: the caller is refused at create only".to_string(),
        ));
    }
    for n in b.create.iter().flat_map(|c| &c.not_caller) {
        let person = b.field(n).is_some_and(|fd| fd.ty == FieldType::Uuid);
        // Changed later, it would name the caller after all.
        let fixed =
            (b.update.as_ref()).is_some_and(|u| u.fields.as_ref().is_some_and(|v| !v.contains(n)));
        if !person || !fixed {
            return Err(err(
                f,
                format!(
                    "create.not_caller {n}: a uuid field of the blueprint, not in update.fields"
                ),
            ));
        }
    }
    for (c, n) in b
        .create
        .iter()
        .flat_map(|c| c.as_caller.iter().map(move |n| (c, n)))
    {
        // Written at create (so filled or checked there), never changed after.
        let fixed = c.fields.as_ref().is_none_or(|v| v.contains(n))
            && b.update
                .as_ref()
                .is_none_or(|u| u.fields.as_ref().is_some_and(|v| !v.contains(n)));
        if !fixed
            || !b
                .field(n)
                .is_some_and(|fd| fd.ty == FieldType::Uuid && fd.ref_to.is_none())
        {
            return Err(err(
                f,
                format!(
                    "create.as_caller {n}: a uuid field of the blueprint, not a reference, in create.fields and not in update.fields"
                ),
            ));
        }
    }
    if b.update
        .as_ref()
        .is_some_and(|u| !u.from_settings.is_empty())
    {
        return Err(err(
            f,
            "update.from_settings: a setting is stamped at create only".to_string(),
        ));
    }
    for (c, n, k) in b
        .create
        .iter()
        .flat_map(|c| c.from_settings.iter().map(move |(n, k)| (c, n, k)))
    {
        let closed = |u: &UpdateDecl| u.fields.as_ref().is_some_and(|v| !v.contains(n));
        // Its only rule may be a closed list, of exactly what the setting may hold: a stamp is never refused as a value.
        let options = b.field(n).map(|fd| fd.rules.options.clone());
        let options = options.unwrap_or_default();
        let text = b.field(n).is_some_and(|fd| {
            let only = crate::model::FieldRules {
                options: options.clone(),
                ..Default::default()
            };
            fd.ty == FieldType::Text && fd.nullable && fd.rules == only
        });
        let setting = m.key(k).is_some_and(|d| {
            d.ty == KeyType::Text
                && d.scopes.contains(&Scope::Tenant)
                && !d.scopes.contains(&Scope::OrgUnit)
                && (options.is_empty() || d.allowed == options)
        });
        if !text || !closed(c) || !b.update.as_ref().is_none_or(closed) || !setting {
            return Err(err(
                f,
                format!(
                    "create.from_settings {n}: a nullable text field without rules but the options the setting allows, in no create.fields or update.fields, from a tenant's text setting"
                ),
            ));
        }
    }
    if b.update.as_ref().is_some_and(|u| !u.copy.is_empty()) {
        return Err(err(
            f,
            "update.copy: a copy is made at create only".to_string(),
        ));
    }
    // `create.with`: one-to-one children created in the same step, each through its own generic create. The child
    // is a generic-API entity a client may create, `by` its fixed uuid `ref` to this entity (written at create,
    // never updated), no child nests another, and its key in the body is no field of this record.
    if b.update.as_ref().is_some_and(|u| !u.with.is_empty()) {
        return Err(err(
            f,
            "update.with: children are created at create only".to_string(),
        ));
    }
    let with = b.create.as_ref().map_or(&[][..], |c| &c.with[..]);
    for (i, w) in with.iter().enumerate() {
        let bad = |why: &str| err(f, format!("create.with {}: {why}", w.entity));
        let c = m
            .blueprint(&w.entity)
            .ok_or_else(|| bad("no such entity"))?;
        if !b.generic_api || !c.generic_api || w.entity == b.entity {
            return Err(bad(
                "both entities must be on the generic API, and the child another entity",
            ));
        }
        let Some(cc) = c.create.as_ref().filter(|cc| !cc.module_only) else {
            return Err(bad("the child has no create a client may make"));
        };
        if !cc.with.is_empty()
            || with[..i].iter().any(|x| x.entity == w.entity)
            || b.field(&w.entity).is_some()
        {
            return Err(bad(
                "no nesting, no repeat, and no field of the record by that name",
            ));
        }
        let fixed = cc.fields.as_ref().is_none_or(|v| v.contains(&w.by))
            && c.update
                .as_ref()
                .is_none_or(|u| u.fields.as_ref().is_some_and(|v| !v.contains(&w.by)));
        let is_ref = c.field(&w.by).is_some_and(|fd| {
            fd.ty == FieldType::Uuid
                && fd.ref_to.as_deref() == Some(b.entity.as_str())
                && !fd.rules.multiple
        });
        if !fixed || !is_ref {
            return Err(bad(&format!(
                "{} must be a uuid ref to {}, in the child's create fields and not in its update fields",
                w.by, b.entity
            )));
        }
    }
    // `create.copy` (G30): from a single `read: kernel` relation (a fixed parent link through a `ref`), into a
    // non-kernel-owned field of this blueprint with the parent field's type. A parent that has no value gives none: the
    // create is then refused for the field, where it needs one.
    for (to, from) in b.create.iter().flat_map(|c| &c.copy) {
        let bad = |why: &str| err(f, format!("create.copy {to}: {why}"));
        let (rel, field) = from
            .split_once('.')
            .ok_or_else(|| bad("names relation.field"))?;
        let r = b
            .relations
            .get(rel)
            .filter(|r| r.read == RelationRead::Kernel && !r.many)
            .ok_or_else(|| bad("its relation is not a single read: kernel link"))?;
        // Never an internal field of the parent: the copy would show a masked value where its readers see it.
        let parent = m.blueprint(&r.entity);
        let internal = parent
            .and_then(|t| t.access.as_ref())
            .is_some_and(|a| a.internal.iter().any(|x| x == field));
        let source = parent.and_then(|t| t.field(field)).filter(|_| !internal);
        let target = b.field(to).filter(|x| !x.kernel_owned() && x.name != "id");
        // The copy is the kernel's own write, made after the caller's fields are checked.
        if b.access.as_ref().is_some_and(|a| a.set_by.contains_key(to)) {
            return Err(bad("only some roles set it"));
        }
        if (b.access.iter()).any(|a| a.own_only.iter().any(|n| n == to)) {
            return Err(bad("only its own person sets it"));
        }
        match (source, target) {
            (Some(s), Some(t)) if s.ty == t.ty => {}
            _ => return Err(bad("is not a field of the linked record's type")),
        }
    }

    for c in &b.cascades {
        hidden_cascade(m, b, c).map_err(|e| err(f, e))?;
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
        match &c.to {
            // A command that moves no state: a module's own step on a record without a lifecycle, writing only its
            // `fields` and `set` (so it does write something).
            None => {
                let why = if b.lifecycle.is_some() {
                    Some("on a blueprint with a lifecycle, a command gives `from` and `to`")
                } else if !c.from.is_empty() {
                    Some("`from` needs `to`")
                } else if !c.module_only {
                    Some("a command without `to` is module_only")
                } else if c.fields.is_empty() && c.set.is_empty() {
                    Some("a command without `to` writes `fields` or `set`")
                } else if c.by.is_empty() {
                    Some("no cause")
                } else {
                    None
                };
                if let Some(why) = why {
                    return Err(err(f, format!("command {name}: {why}")));
                }
            }
            Some(to) => {
                if b.lifecycle.is_none()
                    || !states.contains(to.as_str())
                    || c.from.iter().any(|s| !states.contains(s.as_str()))
                    || c.by.is_empty()
                {
                    return Err(err(f, format!("command {name}: unknown state or no cause")));
                }
            }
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
    module_fields(f, b)?;
    for lk in &b.locks {
        let what = format!("lock `{}`", lk.when);
        for fd in &lk.fields {
            match b.field(fd) {
                None => return Err(err(f, format!("{what}: unknown field {fd}"))),
                Some(d)
                    if lk.later
                        && !matches!(
                            d.ty,
                            FieldType::Date | FieldType::Timestamp | FieldType::Int
                        ) =>
                {
                    return Err(err(
                        f,
                        format!("{what}: later needs date, timestamp or int fields, not {fd}"),
                    ));
                }
                Some(_) => {}
            }
        }
        if let Some(c) = lk.except.iter().find(|c| !b.commands.contains_key(*c)) {
            return Err(err(f, format!("{what}: except names no command {c}")));
        }
        if lk.later && lk.fields.is_empty() {
            return Err(err(f, format!("{what}: later names its fields")));
        }
        crate::cel::check_bool(&lk.when, &crate::cel::lock_env(m, b))
            .map_err(|e| err(f, format!("{what}: {e}")))?;
        conflict_code(m, f, &what, lk.refused.as_deref().unwrap_or(LOCKED))?;
    }
    crate::form_rules::check(m, b).map_err(|e| err(f, format!("form_rules: {e}")))?;
    crate::form_rules_agency::may_open(b).map_err(|e| err(f, format!("agency_rules: {e}")))?;
    crate::follows::check(m, b).map_err(|e| err(f, format!("follows: {e}")))?;
    crate::erase::check(m, b).map_err(|e| err(f, format!("erase: {e}")))?;
    for r in &b.rules {
        let what = format!("rule `{}`", r.require);
        if let Some(fd) = r.on_set.iter().find(|fd| b.field(fd).is_none()) {
            return Err(err(f, format!("{what}: on_set names no field {fd}")));
        }
        let mut env = crate::cel::rule_env(m, b);
        env.insert(
            "settings".into(),
            rule_settings(m, b, r).map_err(|e| err(f, format!("{what}: {e}")))?,
        );
        crate::cel::check_bool(&r.require, &env).map_err(|e| err(f, format!("{what}: {e}")))?;
        rule_when(b, r, &env).map_err(|e| err(f, format!("{what}: when: {e}")))?;
        rule_also_on(m, b, r).map_err(|e| err(f, format!("{what}: also_on {e}")))?;
        crate::sources::check_rule(b, r).map_err(|e| err(f, format!("{what}: {e}")))?;
        // An invariant (no `on_set`) is checked again when a related record changes, found by the relation's `to`;
        // a relation through a list (G78) has no such key: only a rule checked on its own writes reads one.
        if r.on_set.is_empty()
            && let Some((rel, _)) = crate::cel::selected_paths(&r.require, "related")
                .into_iter()
                .find(|(rel, _)| b.relations.get(rel).is_some_and(|x| x.through.is_some()))
        {
            return Err(err(
                f,
                format!("{what}: reads relation {rel} through a list, so it needs on_set"),
            ));
        }
        rule_reason(m, &r.refused).map_err(|e| err(f, format!("{what}: {e}")))?;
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
            crate::recipients::check(m, b, n, None)
                .map_err(|e| err(f, format!("timer {}: notify {}: {e}", t.id, n.id)))?;
            notify_step(m, b, &format!("{}.{}", t.id, n.id), n, None)?;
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
    if let Some(v) = &b.video {
        for role in &v.screen_share {
            if !b.participants.contains_key(role) {
                return Err(err(
                    f,
                    format!("video.screen_share: {role} is not a participant role"),
                ));
            }
        }
        for role in &v.guardians {
            if !b.participants.contains_key(role) {
                return Err(err(
                    f,
                    format!("video.guardians: {role} is not a participant role"),
                ));
            }
        }
        // A field with options, and values among them.
        let selects = |of: &str, field: &str, values: &[String]| {
            let options = b
                .fields
                .iter()
                .find(|fd| fd.name == field && fd.ty == FieldType::Text)
                .map(|fd| fd.rules.options.clone())
                .unwrap_or_default();
            if options.is_empty() {
                return Err(err(
                    f,
                    format!("video.{of}.field: {field} is not a text field with options"),
                ));
            }
            match values.iter().find(|x| !options.contains(x)) {
                Some(x) => Err(err(
                    f,
                    format!("video.{of}.values: {x} is not an option of {field}"),
                )),
                None => Ok(()),
            }
        };
        if let Some(st) = &v.seats {
            if st.values.is_empty() {
                return Err(err(f, "video.seats: values may not be empty"));
            }
            selects("seats", &st.field, &st.values)?;
        }
        if let Some(st) = &v.staff {
            selects("staff", &st.field, &st.values)?;
            if st.values.is_empty() || st.roles.is_empty() {
                return Err(err(f, "video.staff: values and roles may not be empty"));
            }
            for r in &st.roles {
                if !ident(r) {
                    return Err(err(f, format!("video.staff.roles: {r}")));
                }
            }
        }
    }
    hidden_derived(m, b).map_err(|e| err(f, e))?;
    hidden_set(m, b).map_err(|e| err(f, e))?;
    for (name, c) in &b.commands {
        // `requires`: fields of the record, never its id or its lifecycle field (always set).
        for x in &c.requires {
            if b.field(x).is_none()
                || x == "id"
                || b.lifecycle.as_ref().is_some_and(|l| &l.field == x)
            {
                return Err(err(
                    f,
                    format!("command {name}: requires {x}, which is not a field it can require"),
                ));
            }
        }
        // Each once; and never a field the caller gives with the command (it would be required of the caller's
        // input as of the stored row at once: the flag, which reads the row, could not tell).
        let mut seen = BTreeSet::new();
        for x in &c.requires {
            if !seen.insert(x.as_str()) {
                return Err(err(f, format!("command {name}: requires {x} twice")));
            }
            if c.fields.contains(x) {
                return Err(err(
                    f,
                    format!("command {name}: {x} is both required and given with the command"),
                ));
            }
        }
        if let Some(key) = &c.roles_key {
            let list = m.key(key).is_some_and(|k| k.ty == KeyType::TextList);
            if !list || c.by != [CauseName::User] {
                return Err(err(
                    f,
                    format!(
                        "command {name}: roles_key {key}: not a text_list key on a command run by users alone"
                    ),
                ));
            }
        }
        requires_when(m, b, c)
            .map_err(|e| err(f, format!("command {name}: requires_when: {e}")))?;
        given_by(b, c).map_err(|e| err(f, format!("command {name}: given_by: {e}")))?;
        let internal = |x: &String| b.access.iter().any(|a| a.internal.contains(x));
        for x in &c.clears_files {
            if b.field(x).is_none_or(|fd| fd.ty != FieldType::File) || internal(x) {
                return Err(err(
                    f,
                    format!("command {name}: clears_files {x}: a file field that is not internal"),
                ));
            }
            // A file written once stays (`file.once`): no command clears it.
            if b.field(x)
                .and_then(|fd| fd.file.as_ref())
                .is_some_and(|d| d.once)
            {
                return Err(err(
                    f,
                    format!(
                        "command {name}: clears_files {x}: a file written once is never cleared"
                    ),
                ));
            }
        }
        if let Some(h) = &c.honours {
            let what = format!("command {name}: honours");
            conflict_code(m, f, &what, &h.refused)?;
            if b.field(&h.who).is_none_or(|fd| fd.ty != FieldType::Uuid) {
                return Err(err(f, format!("{what}: {} is no uuid field", h.who)));
            }
            crate::recipients::honours(m, &h.choice).map_err(|e| err(f, format!("{what}: {e}")))?;
        }
        if let Some(p) = &c.not_again {
            let what = format!("command {name}: not_again");
            conflict_code(m, f, &what, &p.refused)?;
            // Its own stamp, or the pause would follow another write; `now` in it is checked with `set`.
            if c.set.get(&p.since).map(String::as_str) != Some("now") {
                return Err(err(
                    f,
                    format!("{what}: {} is not set to now by it", p.since),
                ));
            }
            if !m.key(&p.within_key).is_some_and(|k| {
                (k.ty, k.unit) == (KeyType::Int, Some(DurationUnit::Minutes))
                    && k.min >= Some(0.into())
            }) {
                return Err(err(
                    f,
                    format!("{what}: {} is no key of 0 minutes or more", p.within_key),
                ));
            }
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
    // G108: the audience fields are filterable closed lists, roles a multi-select, mode a single value.
    if let Some(a) = &l.audience {
        let closed = |n: &Option<String>, multi: bool| {
            n.as_ref().is_none_or(|n| {
                l.filter.contains(n)
                    && b.field(n).is_some_and(|fd| {
                        !fd.rules.options.is_empty() && fd.rules.multiple == multi
                    })
            })
        };
        if (a.roles.is_none() && a.mode.is_none())
            || !closed(&a.roles, true)
            || !closed(&a.mode, false)
        {
            return Err(err(
                f,
                "list.audience: roles must be a filterable multi-select and mode a filterable single choice (at least one)".to_string(),
            ));
        }
        // Its terms filter every row a reader lists, summary rows too (G41): a field outside the summary would let a
        // summary-only reader narrow them by a hidden value.
        let summary = b
            .access
            .as_ref()
            .map(|x| &x.summary)
            .filter(|s| !s.is_empty());
        if let Some(s) = summary
            && let Some(n) = a.roles.iter().chain(&a.mode).find(|n| !s.contains(n))
        {
            return Err(err(
                f,
                format!(
                    "list.audience: {n} is not in access.summary, which a summary-only reader filters on"
                ),
            ));
        }
    }
    for (what, xs) in [
        ("search", &l.search),
        ("filter", &l.filter),
        ("sort", &l.sort),
    ] {
        for x in xs {
            if what == "search" && x.contains('.') {
                crate::related::searched(m, b, x)
                    .map_err(|e| err(f, format!("list.search {x}: {e}")))?;
                continue;
            }
            // A json field has no filter operator (docs/filters.md) unless it is a multi-select or a list of references
            // (`contains_any`), and
            // search is over text. Read-model labels sort only (a label is masked per reader, S66); a count sorts and
            // filters (rendered as the list's own count under the reader's view); a computed column filters and
            // searches like a field of its type. A lookup sorts and filters (G-PCC-PW1): the kernel renders the list's
            // own lookup under the reader's view of its target, so a hidden target reads null and matches nothing. A text
            // one is searched the same way (G-PCC-SEARCH-SOURCES).
            let base = b.field(x).is_some() || b.read_model.computed.iter().any(|c| &c.name == x);
            let multi = b.field(x).is_some_and(|fd| {
                fd.rules.multiple && (!fd.rules.options.is_empty() || fd.ref_to.is_some())
            });
            // A count filters too (`eq`, `range`): the kernel renders the list's own count under the reader's view.
            let count = b.is_count_like(x);
            // List labels (G-PCA-6) are only read: a JSON list of names, nothing to order by.
            let names = b.read_model.list_labels.iter().any(|c| &c.name == x);
            let lookup = b.read_model.lookups.iter().find(|c| &c.name == x);
            // What a lookup shows of its target: its name, or the field it says.
            let text = lookup.is_some_and(|c| {
                let of = |n: &String| m.blueprint(&c.entity).and_then(|t| Some(t.field(n)?.ty));
                let shown = c.field.as_ref();
                shown.is_none_or(|n| of(n) == Some(FieldType::Text))
            });
            // G-PCW-8: a lookup of an internal field is shown only. The kernel renders every term and sort on the masked
            // value, so this is caution on top: no list searches, filters or sorts on a value most readers see as null.
            let hidden = lookup.is_some_and(|c| {
                let t = m.blueprint(&c.entity).and_then(|t| t.access.as_ref());
                c.field
                    .as_ref()
                    .is_some_and(|n| t.is_some_and(|a| a.internal.contains(n)))
            });
            if hidden {
                return Err(err(
                    f,
                    format!("list.{what}: {x} shows an internal field, which is shown only"),
                ));
            }
            let lookup = lookup.is_some();
            let ok = match column_type(b, x) {
                Some(t) if what == "search" => (base || text) && t == FieldType::Text,
                Some(t) if what == "filter" => {
                    (base && (t != FieldType::Json || multi)) || count || lookup
                }
                Some(_) => !names,
                None => false,
            };
            if !ok {
                return Err(err(f, format!("list.{what}: {x} is not a usable field")));
            }
        }
    }
    measures(b).map_err(|e| err(f, e))?;
    crate::related::related(m, b).map_err(|e| err(f, e))?;
    for x in &l.measure {
        if let MeasureField::Span(s) = x {
            label(f, &s.label)?;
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
            // A label copying another record's text is a column of its own, kept in step in the same transaction: a
            // policy may follow the state of a parent. Never a display, nor a field its reader may not see.
            // A list (k-programme-window-site): a copied multi-select, as a parent's audience its children follow.
            let copied = b.read_model.labels.iter().any(|l| {
                l.name == at.field
                    && l.field.is_some()
                    && match at.kind {
                        Some(AttrKind::String) => l.column_type() == FieldType::Text,
                        Some(AttrKind::List) => l.column_type() == FieldType::Json,
                        _ => false,
                    }
            });
            if !ident(name) || !(has(&at.field) || copied) {
                return Err(err(
                    f,
                    format!("access attr {name}: unknown field {}", at.field),
                ));
            }
            match (&at.ref_type, at.kind) {
                (None, None) if at.through.is_some() && at.closure.is_none() => {}
                _ if at.through.is_some() => {
                    return Err(err(
                        f,
                        format!("access attr {name}: through is with no ref, kind or closure"),
                    ));
                }
                (Some(r), None) if REF_TYPES.contains(&r.as_str()) => {}
                (None, Some(_)) => {}
                _ => {
                    return Err(err(
                        f,
                        format!("access attr {name}: exactly one of ref or kind"),
                    ));
                }
            }
            // A list of a closed set only: a policy names its values, so a free or a reference list has none to name.
            if at.kind == Some(AttrKind::List)
                && !b.field(&at.field).is_some_and(closed_multi)
                && !copied
            {
                return Err(err(
                    f,
                    format!(
                        "access attr {name}: kind list needs a multi-select field with options"
                    ),
                ));
            }
            if let Some(c) = &at.closure
                && !CLOSURES.contains(&c.as_str())
            {
                return Err(err(f, format!("access attr {name}: unknown closure {c}")));
            }
        }
        for name in &a.internal {
            // The names of an internal reference or ref list are internal with it, and declared so.
            let names = b
                .read_model
                .named(name)
                .is_some_and(|of| a.internal.iter().any(|i| i == of));
            if !(has(name) || names) || name == "id" || name == "version" || name == "tenant_id" {
                return Err(err(
                    f,
                    format!("access internal: {name} is not a field that can be masked"),
                ));
            }
            // Read in every answer about the record (a state in a refusal, a variant, a label others copy, a
            // stored computed value): none of them can be masked per reader, so none may be internal.
            let shown_everywhere = b.lifecycle.as_ref().is_some_and(|l| &l.field == name)
                || b.variants
                    .as_ref()
                    .is_some_and(|v| v.by.values().any(|x| x == name))
                || b.display_fields().contains(&name.as_str());
            if shown_everywhere {
                return Err(err(
                    f,
                    format!(
                        "access internal: {name} is the lifecycle field, a variant field or in the display"
                    ),
                ));
            }
        }
        for c in &b.read_model.computed {
            let open = |n: &str| {
                if a.internal.iter().any(|i| i == n) {
                    None
                } else {
                    base_type(b, n)
                }
            };
            if crate::expr::compile(&c.expr, &open).is_err() {
                return Err(err(
                    f,
                    format!(
                        "computed {}: reads an internal field (a stored value is not masked per reader)",
                        c.name
                    ),
                ));
            }
        }
    }
    for sh in &b.shorten {
        sh.check(m, b)
            .map_err(|e| err(f, format!("shorten {}: {e}", sh.field)))?;
    }
    for d in &b.feed {
        label(f, &format!("feed.{}", d.kind))?;
        d.check(m, b)
            .map_err(|e| err(f, format!("feed {}: {e}", d.kind)))?;
    }
    for c in &b.coded {
        c.check(m, b)
            .map_err(|e| err(f, format!("coded {}: {e}", c.field)))?;
    }
    for g in &b.goes_last {
        g.check(b).map_err(|e| err(f, format!("goes_last: {e}")))?;
    }
    for a in &b.at_most {
        a.check(m, b).map_err(|e| err(f, format!("at_most: {e}")))?;
    }
    for c in &b.clears {
        c.check(m, b).map_err(|e| err(f, format!("clears: {e}")))?;
    }
    for l in &b.lands {
        l.check(m, b).map_err(|e| err(f, format!("lands: {e}")))?;
        if let Some(u) = &l.unless {
            fanout_filter(m, b, &u.filter, &u.settings)
                .map_err(|e| err(f, format!("lands: unless: {e}")))?;
        }
    }
    if let Some(u) = &b.unique_contacts {
        u.check(m, b)
            .map_err(|e| err(f, format!("unique_contacts: {e}")))?;
    }
    if let Some(o) = &b.open {
        o.check(m, b)
            .map_err(|e| err(f, format!("let in at once: {e}")))?;
    }
    if let Some(h) = &b.history {
        h.check(m, b).map_err(|e| err(f, format!("history: {e}")))?;
    }
    if let Some(i) = &b.import {
        i.check(m, b).map_err(|e| err(f, format!("import: {e}")))?;
    }
    if let Some(by) = b.create.as_ref().and_then(|c| c.by_role.as_ref()) {
        by.check(m, b)
            .map_err(|e| err(f, format!("create.by_role: {e}")))?;
    }
    if let Some(d) = b.access.as_ref().and_then(|a| a.doers.as_ref()) {
        d.check(m, b)
            .map_err(|e| err(f, format!("access.doers: {e}")))?;
    }
    if let Some(r) = b.access.as_ref().and_then(|a| a.readers.as_ref()) {
        r.check(m, b)
            .map_err(|e| err(f, format!("access.readers: {e}")))?;
    }
    if b.update
        .as_ref()
        .is_some_and(|u| u.by_role.is_some() || u.beside.is_some())
    {
        return Err(err(
            f,
            "update.by_role, update.beside: only a create has it",
        ));
    }
    if let Some(x) = b.create.as_ref().and_then(|c| c.beside.as_ref())
        && b.field(&x.field).is_none_or(|d| d.ref_to.is_none())
    {
        let e = format!("create.beside: {} refers to no record", x.field);
        return Err(err(f, e));
    }
    Ok(())
}

/// Type of a readable column of `b`: a field, or a read-model column (labels are text or the type of the field
/// they copy, lookups text, counts int, computed columns the type of their expression).
pub fn column_type(b: &Blueprint, name: &str) -> Option<FieldType> {
    if let Some(fd) = b.field(name) {
        return Some(fd.ty);
    }
    let r = &b.read_model;
    if let Some(l) = r.labels.iter().find(|l| l.name == name) {
        return Some(l.column_type());
    }
    if b.is_count_like(name) {
        return Some(FieldType::Int);
    }
    if r.lookups.iter().any(|c| c.name == name) {
        return Some(FieldType::Text);
    }
    if r.list_labels.iter().any(|c| c.name == name) {
        return Some(FieldType::Json);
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

/// A multi-select of a closed set: a json field with `rules.multiple` and `options`.
fn closed_multi(x: &crate::model::Field) -> bool {
    x.ty == FieldType::Json && x.rules.multiple && !x.rules.options.is_empty()
}

/// Display templates, reference labels, computed columns, counts and lookups (H8: every copy is declared).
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
    let internal = |x: &Blueprint, n: &str| {
        x.access
            .as_ref()
            .is_some_and(|a| a.internal.iter().any(|i| i == n))
    };
    for l in &r.labels {
        label(f, &l.label)?;
        // ADR 004 field masks: a label of an internal reference tells which record it points at, so it is internal
        // too and takes both masks, its target's view and this row's `view_internal`.
        if internal(b, &l.of) && !internal(b, &l.name) {
            return Err(err(
                f,
                format!(
                    "label {}: {} is internal, so the label must be in access.internal too (it would show it)",
                    l.name, l.of
                ),
            ));
        }
        let target = b
            .field(&l.of)
            .and_then(|fd| fd.single_ref())
            .and_then(|t| m.blueprints.iter().find(|x| x.entity == t));
        // `read: kernel` (G-PCB-17): the display only, and only a display the target shows to its least reader (every
        // placeholder in `access.summary`), as for a lookup (G-PCB-15).
        if l.read == crate::model::LookupRead::Kernel {
            if l.field.is_some() {
                return Err(err(
                    f,
                    format!(
                        "label {}: read: kernel shows the target's display only, never a field",
                        l.name
                    ),
                ));
            }
            if let Some(t) = target {
                let summary = t.access.as_ref().map(|a| &a.summary);
                let in_summary = |p: &str| summary.is_some_and(|s| s.iter().any(|f| f == p));
                if let Some(out) = t.display_fields().into_iter().find(|d| !in_summary(d)) {
                    return Err(err(
                        f,
                        format!(
                            "label {}: read: kernel needs every field of {}'s display in its access.summary ({out} is not)",
                            l.name, t.entity
                        ),
                    ));
                }
            }
        }
        match (target, &l.field) {
            // A copied field (G61): one the target's readers see whole (never internal: the label is masked by the
            // target's view, not its `view_internal`), of the declared type.
            (Some(t), Some(tf)) => {
                // A decimal's copy would need its scale on the label's column (x-decimal-field, part B). A json field
                // only as a multi-select of a closed set (k-programme-window-site): a policy may name its values.
                let fd = t.field(tf).filter(|fd| match fd.ty {
                    FieldType::Decimal => false,
                    FieldType::Json => closed_multi(fd),
                    _ => true,
                });
                if fd.is_none() || internal(t, tf) {
                    return Err(err(
                        f,
                        format!(
                            "label {}: {tf} is not a visible field of {}",
                            l.name, t.entity
                        ),
                    ));
                }
                if fd.map(|fd| fd.ty) != l.ty {
                    return Err(err(
                        f,
                        format!("label {}: type must be {tf}'s own type", l.name),
                    ));
                }
            }
            (Some(_), None) if l.ty.is_some_and(|t| t != FieldType::Text) => {
                return Err(err(f, format!("label {}: a display label is text", l.name)));
            }
            (Some(t), None) if t.display.is_some() => {}
            (Some(t), None) => {
                return Err(err(
                    f,
                    format!("label {}: {} declares no display", l.name, t.entity),
                ));
            }
            (None, _) => {
                return Err(err(
                    f,
                    format!("label {}: {} is not a ref field", l.name, l.of),
                ));
            }
        }
    }
    // Ratios (G-PCA2-1): of two plain counts of this blueprint (not sums: a percentage of minutes over rows means
    // nothing), read under the reader's view like them.
    for c in &r.ratios {
        label(f, &c.label)?;
        let plain = |n: &str| {
            r.counts
                .iter()
                .any(|x| x.name == n && x.sum.is_none() && x.days_to_first.is_none())
        };
        if !plain(&c.of) || !plain(&c.over) {
            return Err(err(
                f,
                format!(
                    "ratio {}: of and over must be counts of {} (not sums)",
                    c.name, b.entity
                ),
            ));
        }
    }
    // Fills (G-PCW-41): a plain count of this blueprint against a count of it (plain or summed), capped by another, an
    // over of 0 read as a default of at least 1 (a fill over 0 would always read full), each level labelled.
    for c in &r.fills {
        label(f, &c.label)?;
        for l in &c.levels {
            label(f, l)?;
        }
        let plain = (r.counts.iter())
            .any(|x| x.name == c.of && x.sum.is_none() && x.days_to_first.is_none());
        let count = |n: &str| (r.counts.iter()).any(|x| x.name == n && x.days_to_first.is_none());
        let room = c.room.as_deref().is_none_or(count);
        if !plain || !count(&c.over) || !room || c.over_default == 0 {
            return Err(err(
                f,
                format!(
                    "fill {}: of must be a plain count of {}, over and room counts of it, over_default at least 1",
                    c.name, b.entity
                ),
            ));
        }
    }
    // Ages (G-PCA2-1): from a date field of this record, never internal (the age would tell what it holds).
    for c in &r.ages {
        label(f, &c.label)?;
        if !b.field(&c.of).is_some_and(|fd| fd.ty == FieldType::Date) || internal(b, &c.of) {
            return Err(err(
                f,
                format!(
                    "age {}: {} is not a visible date field of {}",
                    c.name, c.of, b.entity
                ),
            ));
        }
    }
    for c in &r.computed {
        label(f, &c.label)?;
        crate::expr::compile(&c.expr, &|n| base_type(b, n))
            .map_err(|e| err(f, format!("computed {}: {e}", c.name)))?;
    }
    for c in &r.counts {
        label(f, &c.label)?;
        let target = m.blueprints.iter().find(|x| x.entity == c.entity);
        let ok = match &c.on {
            // Through a list (G24): `by` holds an item of the list, checked with `through` below.
            _ if c.through.is_some() || c.within.is_some() => {
                target.is_some_and(|x| x.access.is_some())
            }
            // By default `by` points at this record: a ref to this entity.
            None => target.is_some_and(|x| {
                x.access.is_some()
                    && x.field(&c.by)
                        .is_some_and(|fd| fd.single_ref() == Some(b.entity.as_str()))
            }),
            // With `on`, a uuid `by` of the target holds it.
            Some(_) => target.is_some_and(|x| {
                x.access.is_some() && x.field(&c.by).is_some_and(|fd| fd.ty == FieldType::Uuid)
            }),
        };
        if !ok {
            return Err(err(
                f,
                format!(
                    "count {}: {}.{} must be a ref to {} (with `on`, a uuid) on an entity with access",
                    c.name, c.entity, c.by, b.entity
                ),
            ));
        }
        // `on`: a uuid field of this record, never internal (which rows match would tell what it holds).
        if let Some(on) = &c.on
            && (!b.field(on).is_some_and(|fd| fd.ty == FieldType::Uuid) || internal(b, on))
        {
            return Err(err(
                f,
                format!(
                    "count {}: on {on} is not a uuid field of {} (or it is internal)",
                    c.name, b.entity
                ),
            ));
        }
        // The kernel counts the people of a `meets` on their own (`count_expr`): it would leave `belongs_to` out.
        if c.belongs_to.is_some() && c.meets.is_some() {
            let n = &c.name;
            return Err(err(f, format!("count {n}: belongs_to and meets together")));
        }
        // `belongs_to`: a visible reference of the counted entity to one record of an entity with access.
        let inside = match (&c.belongs_to, target) {
            (Some(w), Some(x)) => {
                let one = x.field(&w.on).and_then(|fd| fd.single_ref());
                let of = m.blueprints.iter().find(|y| Some(y.entity.as_str()) == one);
                let of = of.filter(|y| y.access.is_some() && !internal(x, &w.on));
                if of.is_none() || w.where_in.is_empty() {
                    return Err(err(
                        f,
                        format!(
                            "count {}: belongs_to: {} is not a visible reference of {} to one record with access, or no where",
                            c.name, w.on, c.entity
                        ),
                    ));
                }
                of.map(|y| (y, &w.where_in))
            }
            _ => None,
        };
        // `where`: a field of the target with declared values (options or the lifecycle's states), each listed value
        // one of them or `null` (no value: only on a field that may hold none), never internal. A field that holds
        // several counts the rows that hold one of them.
        for (x, listed_in) in target.map(|x| (x, &c.where_in)).into_iter().chain(inside) {
            for (wf, listed) in listed_in {
                let vals: Vec<&String> = listed.iter().flatten().collect();
                let declared: Vec<&str> = match x.field(wf) {
                    Some(fd) if !fd.rules.options.is_empty() => {
                        fd.rules.options.iter().map(String::as_str).collect()
                    }
                    Some(_) if x.lifecycle.as_ref().is_some_and(|lc| &lc.field == wf) => x
                        .lifecycle
                        .as_ref()
                        .map(|lc| lc.states.iter().map(|st| st.id.as_str()).collect())
                        .unwrap_or_default(),
                    _ => vec![],
                };
                if declared.is_empty()
                    || listed.is_empty()
                    || internal(x, wf)
                    || vals.iter().any(|v| !declared.contains(&v.as_str()))
                {
                    return Err(err(
                        f,
                        format!(
                            "count {}: where {wf}: not a field with declared values of {} (or a value is not one of them, or it is internal)",
                            c.name, x.entity
                        ),
                    ));
                }
                // A field of several says "none" in two ways (null, an empty list), so it takes no `null`.
                let one = |fd: &Field| fd.nullable && !fd.rules.multiple;
                if listed.contains(&None) && !x.field(wf).is_some_and(one) {
                    return Err(err(
                        f,
                        format!(
                            "count {}: where {wf}: null on a field of {} that always holds a value, or holds several",
                            c.name, x.entity
                        ),
                    ));
                }
            }
        }
        // `within`: a visible list of units of this record, and a unit of the counted entity.
        if let Some(n) = &c.within {
            let unit = |x: &Blueprint, f: &str, many: bool| {
                x.field(f).is_some_and(|fd| {
                    fd.ref_to.as_deref().is_some_and(|e| is_unit(m, e)) && fd.rules.multiple == many
                }) && !internal(x, f)
            };
            let alone = c.on.is_none() && c.through.is_none() && c.distinct.is_none();
            if !alone || !unit(b, n, true) || !target.is_some_and(|x| unit(x, &c.by, false)) {
                return Err(err(
                    f,
                    format!(
                        "count {}: within {n}: it must be a visible list of units of {}, {} a visible unit of {}, on a count without on, through or distinct",
                        c.name, b.entity, c.by, c.entity
                    ),
                ));
            }
        }
        // `at_least`: visible whole numbers of the counted entity.
        for n in c.at_least.keys() {
            let whole = |x: &Blueprint| {
                x.field(n).is_some_and(|fd| fd.ty == FieldType::Int) && !internal(x, n)
            };
            if !target.is_some_and(whole) {
                return Err(err(
                    f,
                    format!(
                        "count {}: at_least: {n} is not a visible whole number of {}",
                        c.name, c.entity
                    ),
                ));
            }
        }
        // `meets`: windows of an entity with access, every field of them visible, named by a person on both sides.
        if let Some(w) = &c.meets {
            let of = |x: &Blueprint, n: &str, ty: FieldType| {
                x.field(n).is_some_and(|fd| fd.ty == ty) && !internal(x, n)
            };
            let among = |x: &Blueprint, n: &str, vals: &[String]| {
                let states = x.lifecycle.as_ref().filter(|lc| lc.field == *n);
                let known = |v: &String| {
                    states.is_some_and(|lc| lc.states.iter().any(|s| s.id == *v))
                        || x.field(n).is_some_and(|fd| fd.rules.options.contains(v))
                };
                of(x, n, FieldType::Text) && !vals.is_empty() && vals.iter().all(known)
            };
            let direct =
                c.on.is_some() && c.through.is_none() && c.distinct.is_none() && c.sum.is_none();
            let whose = w.person.as_ref().is_none_or(|p| {
                m.blueprints.iter().any(|x| {
                    x.entity == p.entity
                        && x.access.is_some()
                        && of(x, &p.by, FieldType::Uuid)
                        && !p.where_in.is_empty()
                        && p.where_in.iter().all(|(n, vals)| among(x, n, vals))
                })
            });
            let ok = whose
                && m.blueprints.iter().any(|x| {
                    x.entity == w.entity
                        && x.access.is_some()
                        && of(x, &w.by, FieldType::Uuid)
                        && w.where_in.iter().all(|(n, vals)| among(x, n, vals))
                        && !w.same.is_empty()
                        && w.same.iter().all(|n| of(x, n, FieldType::Text))
                        && w.holds.iter().all(|n| of(x, n, FieldType::Int))
                        && w.days.iter().all(|n| of(x, n, FieldType::Date))
                });
            if !direct || !ok {
                return Err(err(
                    f,
                    format!(
                        "count {}: meets {}: a uuid `by`, declared values, texts `same`, whole numbers `holds`, dates `days` and a `person` of declared values, all visible, on a count with on, without through, distinct or sum",
                        c.name, w.entity
                    ),
                ));
            }
        }
        // `in_span`: a date or an instant of the counted entity, as `from_today`, and a span the pack's calendar gives.
        if let Some(s) = &c.in_span {
            let field = target.is_some_and(|x| {
                let ty = x.field(&s.field).map(|fd| fd.ty);
                matches!(ty, Some(FieldType::Date | FieldType::Timestamp)) && !internal(x, &s.field)
            });
            let given = (m.blueprints.iter())
                .filter_map(|x| x.calendar.as_ref())
                .any(|x| x.spans.contains_key(&s.span));
            if !field || !given {
                return Err(err(
                    f,
                    format!(
                        "count {}: in_span: {} must be a visible date or timestamp field of {} and {} a span of the pack's calendar",
                        c.name, s.field, c.entity, s.span
                    ),
                ));
            }
        }
        // `from_today`: a date or an instant of the counted entity, never internal (the count would tell it).
        if let Some(n) = &c.from_today
            && !target.is_some_and(|x| {
                let ty = x.field(n).map(|fd| fd.ty);
                let dated = matches!(ty, Some(FieldType::Date | FieldType::Timestamp));
                dated && !internal(x, n)
            })
        {
            return Err(err(
                f,
                format!(
                    "count {}: from_today: {n} is not a visible date or timestamp field of {}",
                    c.name, c.entity
                ),
            ));
        }
        // `through` (G24): a uuid `by` and a list of uuids (a json field whose schema is a list of uuid items) on an
        // entity with access, neither internal (which rows match would tell what they hold); the count then needs
        // `on` or matches the record's id, and its own `by` is a uuid (checked above with `on`).
        if let Some(th) = &c.through {
            let via = m.blueprints.iter().find(|x| x.entity == th.entity);
            let uuid_list = |x: &Blueprint| {
                x.field(&th.list).is_some_and(|fd| {
                    fd.ty == FieldType::Json
                        && fd.schema.as_deref().and_then(|s| m.schemas.get(s)).is_some_and(
                            |s| matches!(s, crate::model::JsonSchema::List { items } if items == "uuid"),
                        )
                })
            };
            let ok = via.is_some_and(|x| {
                x.access.is_some()
                    && x.field(&th.by).is_some_and(|fd| fd.ty == FieldType::Uuid)
                    && uuid_list(x)
                    && !internal(x, &th.by)
                    && !internal(x, &th.list)
            }) && target
                .is_some_and(|x| x.field(&c.by).is_some_and(|fd| fd.ty == FieldType::Uuid));
            if !ok {
                return Err(err(
                    f,
                    format!(
                        "count {}: through {}: {} must be a uuid and {} a list of uuids on an entity with access, neither internal ({}.{} a uuid)",
                        c.name, th.entity, th.by, th.list, c.entity, c.by
                    ),
                ));
            }
        }
        // `sum` (G-PCA2-1): two timestamp fields of the counted entity, neither internal (the sum would tell what
        // they hold), on a direct count (a count through a list counts distinct people, nothing to sum).
        if let Some(sum) = &c.sum {
            let visible = |n: &str, ty: FieldType| {
                target.is_some_and(|x| x.field(n).is_some_and(|fd| fd.ty == ty) && !internal(x, n))
            };
            let ok = c.through.is_none()
                && match (&sum.minutes_between, &sum.of) {
                    (Some(m), None) => m.iter().all(|n| visible(n, FieldType::Timestamp)),
                    // G-PCW-41: a whole-number field of the counted entity, never internal either.
                    (None, Some(n)) => visible(n, FieldType::Int),
                    _ => false,
                };
            if !ok {
                return Err(err(
                    f,
                    format!(
                        "count {}: sum: minutes_between must name two visible timestamp fields of {}, or of one visible int field, on a count without through",
                        c.name, c.entity
                    ),
                ));
            }
        }
        // `distinct` (G-PCB-19): a uuid field of the counted entity and uuid fields of this record, none internal (the
        // count would tell whether two of them hold the same person), on a direct count of rows (not a sum, not
        // through a list, which counts distinct people already).
        if let Some(d) = &c.distinct {
            let uuid = |x: &Blueprint, n: &str| {
                x.field(n).is_some_and(|fd| fd.ty == FieldType::Uuid) && !internal(x, n)
            };
            let ok = c.through.is_none()
                && c.sum.is_none()
                && target.is_some_and(|x| uuid(x, &d.of))
                && d.with.iter().all(|n| uuid(b, n));
            if !ok {
                return Err(err(
                    f,
                    format!(
                        "count {}: distinct: of must be a visible uuid field of {} and with visible uuid fields of {}, on a count without through or sum",
                        c.name, c.entity, b.entity
                    ),
                ));
            }
        }
        // `days_to_first`: a date of each side, neither internal (the days would tell it), on a direct count of rows.
        if let Some(d) = &c.days_to_first {
            let date = |x: &Blueprint, n: &str| {
                x.field(n).is_some_and(|fd| fd.ty == FieldType::Date) && !internal(x, n)
            };
            let direct = c.through.is_none()
                && c.within.is_none()
                && c.meets.is_none()
                && c.sum.is_none()
                && c.distinct.is_none();
            if !direct || !date(b, &d.from) || !target.is_some_and(|x| date(x, &d.to)) {
                return Err(err(
                    f,
                    format!(
                        "count {}: days_to_first: from must be a visible date field of {} and to one of {}, on a count without through, within, meets, sum or distinct",
                        c.name, b.entity, c.entity
                    ),
                ));
            }
        }
        // ADR 004 field masks: the count matches rows by `by`, which a reader without `view_internal` there may not
        // see: it would tell which record a hidden reference points at.
        if m.blueprints
            .iter()
            .find(|x| x.entity == c.entity)
            .is_some_and(|x| internal(x, &c.by))
        {
            return Err(err(
                f,
                format!("count {}: {}.{} is internal", c.name, c.entity, c.by),
            ));
        }
    }
    Ok(())
}

/// Lookups (G73), checked once every blueprint is (a target's own refusals come first): the target exists with an
/// access map and a display rendered as plain text; `by` and `on` are uuid fields, neither internal.
fn lookups(
    m: &Manifest,
    label: &dyn Fn(&str, &str) -> Result<(), ManifestError>,
) -> Result<(), ManifestError> {
    let internal = |x: &Blueprint, n: &str| {
        x.access
            .as_ref()
            .is_some_and(|a| a.internal.iter().any(|i| i == n))
    };
    for (b, k) in m
        .blueprints
        .iter()
        .flat_map(|b| b.read_model.lookups.iter().map(move |k| (b, k)))
    {
        let f = b.entity.as_str();
        label(f, &k.label)?;
        let bad = |why: &str| err(f, format!("lookup {}: {why}", k.name));
        // A lookup naming its `field` shows that field, never the target's display (G-PCC-PW1: a profile's city).
        let x = shown(m, &k.entity, &bad, k.field.is_none())?;
        // `by`: a uuid of the target, never internal (which row matches would tell what it holds).
        if !x.field(&k.by).is_some_and(|fd| fd.ty == FieldType::Uuid) || internal(x, &k.by) {
            return Err(bad(&format!(
                "{}.{} is not a uuid field (or it is internal)",
                k.entity, k.by
            )));
        }
        shared(b, k, x).map_err(|why| bad(&why))?;
        // `read: kernel` (G-PCB-15): the display only, and only a display the target shows to its least reader
        // (every placeholder in `access.summary`), so it never shows what a summary reader would not see. The same for
        // `shown_to`, whose readers are people the record names.
        let wide = match (k.read, k.shown_to.as_slice()) {
            (crate::model::LookupRead::Kernel, []) => Some("read: kernel"),
            (crate::model::LookupRead::Kernel, _) => {
                return Err(bad(
                    "read: kernel already shows it to every reader: no shown_to",
                ));
            }
            (_, []) => None,
            (_, _) => Some("shown_to"),
        };
        // `field`: shown in place of the display, a plain field of the target. An internal one shows under the reader's
        // own view alone (G-PCW-8: on the rows whose target they may `view_internal`, the kernel masks it there), never
        // read as the kernel or by the people a row names, unless its person shares it.
        if let Some(fl) = &k.field
            && ((internal(x, fl) && k.shared_by.is_none()) && wide.is_some()
                || !x.field(fl).is_some_and(|fd| fd.ty != FieldType::Json))
        {
            return Err(bad(&format!(
                "field {}.{fl} is not a plain field (or it is internal)",
                k.entity
            )));
        }
        for s in &k.shown_to {
            let (who, roles) = match (&s.field, &s.guardians_of) {
                (Some(f), None) => (f, crate::recipients::declared_roles(m)),
                (None, Some(f)) => (f, crate::recipients::children_roles(m)),
                _ => return Err(bad("shown_to gives either field or guardians_of")),
            };
            if !roles.contains(&s.role) {
                return Err(bad(&format!("shown_to {who}: no role {} for it", s.role)));
            }
            // A person of the record: a field its access map reads as a user.
            let user = |a: &AttrDecl| a.field == *who && a.ref_type.as_deref() == Some("User");
            let person = b.access.iter().flat_map(|a| a.attrs.values()).any(user);
            if internal(b, who) || !person {
                return Err(bad(&format!(
                    "shown_to {who} is not a person of {} (or it is internal)",
                    b.entity
                )));
            }
            let people = m.messaging.person_names.as_ref().map(|p| &p.entity);
            if people != Some(&k.entity) {
                return Err(bad("shown_to is for a person's name only"));
            }
            if let Some(l) = &s.setting {
                let listed =
                    |d: &KeyDecl| d.ty == KeyType::TextList && d.allowed.contains(&l.value);
                if !m.key(&l.key).is_some_and(listed) {
                    return Err(bad(&format!(
                        "shown_to {who}: {} is no list setting that may hold {}",
                        l.key, l.value
                    )));
                }
            }
            for e in s.from.iter().chain(&s.until) {
                let time = b
                    .field(&e.field)
                    .is_some_and(|fd| fd.ty == FieldType::Timestamp);
                if !time || internal(b, &e.field) {
                    return Err(bad(&format!(
                        "shown_to {who}: {} is not a visible time of {}",
                        e.field, b.entity
                    )));
                }
                if !m.key(&e.key).is_some_and(|d| d.ty == KeyType::Int) {
                    return Err(bad(&format!("shown_to {who}: {} is no int setting", e.key)));
                }
            }
            if let Some(o) = &s.over {
                let shown = |f: &str, ty: FieldType| {
                    b.field(f).is_some_and(|fd| fd.ty == ty) && !internal(b, f)
                };
                let state = b.lifecycle.as_ref().map_or("", |l| l.field.as_str());
                let fits = shown(&o.last_day, FieldType::Date)
                    && shown(&o.zone, FieldType::Text)
                    && shown(state, FieldType::Text)
                    && lifecycle_state(b, state, &o.state);
                if s.until.is_none() || !fits {
                    return Err(bad(&format!(
                        "shown_to {who}: over needs until, a visible date, a visible zone and a state of {}",
                        b.entity
                    )));
                }
            }
        }
        // A shared field has its own checks (`shared`): its person chose to show it.
        if let Some(how) = wide.filter(|_| k.shared_by.is_none()) {
            let summary = x.access.as_ref().map(|a| &a.summary);
            let in_summary = |p: &str| summary.is_some_and(|s| s.iter().any(|f| f == p));
            if k.field.is_some() {
                return Err(bad(&format!(
                    "{how} shows the target's display only, never a field"
                )));
            }
            if let Some(p) = x.display_fields().into_iter().find(|p| !in_summary(p)) {
                return Err(bad(&format!(
                    "{how} needs every field of {}'s display in its access.summary ({p} is not)",
                    k.entity
                )));
            }
        }
        // `on`: a uuid field of this record, never internal.
        if let Some(on) = &k.on
            && (internal(b, on) || !b.field(on).is_some_and(|fd| fd.ty == FieldType::Uuid))
        {
            return Err(bad(&format!(
                "on {on} is not a uuid field of {} (or it is internal)",
                b.entity
            )));
        }
    }
    Ok(())
}

/// A lookup's `shared_by` and `states`: a field shown to people the record names, by a bool only its person sets, in
/// states the record has.
fn shared(b: &Blueprint, k: &crate::model::LookupDecl, x: &Blueprint) -> Result<(), String> {
    let Some(by) = &k.shared_by else {
        return match (k.states.is_empty(), k.where_in.is_empty()) {
            (true, true) => Ok(()),
            (false, _) => Err("states goes with shared_by".into()),
            _ => Err("where goes with shared_by".into()),
        };
    };
    if k.field.is_none() || k.shown_to.is_empty() {
        return Err("shared_by shares a field with the people of shown_to: give both".into());
    }
    let own = (x.access.iter()).any(|a| a.own_only.contains(by));
    if !own || !x.field(by).is_some_and(|f| f.ty == FieldType::Bool) {
        return Err(format!(
            "shared_by {}.{by} is not a bool field its own person alone sets (access.own_only)",
            x.entity
        ));
    }
    let has = |s: &String| b.lifecycle.as_ref().is_some_and(|l| l.has_state(s));
    if k.states.is_empty() || !k.states.iter().all(has) {
        return Err(format!("states: one state of {} or more", b.entity));
    }
    for (f, listed) in &k.where_in {
        let one_of = x
            .field(f)
            .filter(|fd| !fd.rules.multiple && !crate::form_rules::internal(x, f));
        let known = |v: &String| one_of.is_some_and(|fd| fd.rules.options.contains(v));
        if listed.is_empty() || !listed.iter().all(known) {
            return Err(format!(
                "where {f}: one option or more of a visible field of {}",
                x.entity
            ));
        }
    }
    Ok(())
}

/// The target of a lookup or list labels (`entity`), read at read time under the reader's view: it exists, has an
/// access map, and (`display`: when its display is what is shown) a display rendered in SQL as plain text.
fn shown<'m>(
    m: &'m Manifest,
    entity: &str,
    bad: &dyn Fn(&str) -> ManifestError,
    display: bool,
) -> Result<&'m Blueprint, ManifestError> {
    let Some(x) = m.blueprints.iter().find(|x| x.entity == entity) else {
        return Err(bad(&format!("{entity} is not an entity")));
    };
    // Read under the reader's view of the target: it needs an access map, and a display to show.
    if x.access.is_none() {
        return Err(bad(&format!("{} has no access map", entity)));
    }
    if !display {
        return Ok(x);
    }
    let Some(d) = &x.display else {
        return Err(bad(&format!("{} declares no display", entity)));
    };
    // The display is rendered in SQL as text: every placeholder a plain field, not a timestamp (whose text form
    // would differ from the display elsewhere). An internal field is never in a display (`access internal`).
    for p in crate::read_model::template_fields(d) {
        if !x
            .field(p)
            .is_some_and(|fd| fd.ty != FieldType::Timestamp && fd.ty != FieldType::Json)
        {
            return Err(bad(&format!(
                "{}'s display field {p} is not a plain field (a timestamp, json or read-model column)",
                entity
            )));
        }
    }
    Ok(x)
}

/// A rule asked again when a related record changes (`also_on`): of that one record by its id, which the rule reads, and
/// with nothing in it that only the row's own write has (`when`, `before`) or that is read as the writer (`visible`).
pub(crate) fn rule_also_on(m: &Manifest, b: &Blueprint, r: &RuleDecl) -> Result<(), String> {
    if r.also_on.is_empty() {
        return Ok(());
    }
    if r.on_set.is_empty() || r.when.is_some() || crate::cel::idents(&r.require).contains("before")
    {
        return Err("goes with on_set, without when or before".into());
    }
    let read = crate::cel::selected(&r.require, "related");
    if let Some(v) = read.iter().find(|x| {
        b.relations
            .get(*x)
            .is_some_and(|d| d.read == RelationRead::Visible)
    }) {
        return Err(format!("the rule reads {v} as the writer sees it"));
    }
    for (rel, a) in &r.also_on {
        let target = b
            .relations
            .get(rel)
            .filter(|d| {
                d.to == "id"
                    && !d.many
                    && d.where_eq.is_empty()
                    && d.also.is_empty()
                    && read.contains(rel)
            })
            .and_then(|d| m.blueprint(&d.entity))
            .ok_or_else(|| {
                format!("{rel}: a relation to one record by its id, read by the rule")
            })?;
        if a.fields.is_empty() || a.fields.iter().any(|x| target.field(x).is_none()) {
            return Err(format!("{rel}: names fields of {}", target.entity));
        }
        let text = |c: &String, lit: &String| {
            b.field(c).is_some_and(|x| {
                x.ty == FieldType::Text
                    && (x.rules.options.is_empty() || x.rules.options.contains(lit))
            })
        };
        if !a.where_eq.iter().all(|(c, lit)| text(c, lit)) {
            return Err(format!("{rel}: where is on text fields of {}", b.entity));
        }
    }
    Ok(())
}

/// A rule's `when`: it reads the row's own visible fields, so that who is refused `field.hidden` tells nothing, and the
/// rule reads no related record, whose hidden fields are judged before the write for every row.
fn rule_when(b: &Blueprint, r: &RuleDecl, env: &crate::cel::Env) -> Result<(), String> {
    let Some(w) = &r.when else {
        return Ok(());
    };
    if r.on_set.is_empty() {
        return Err("needs on_set".into());
    }
    crate::cel::check_bool(w, env).map_err(|e| e.to_string())?;
    if [w, &r.require]
        .iter()
        .any(|src| crate::cel::idents(src).contains("related"))
    {
        return Err("the rule reads a related record".into());
    }
    // `record['x']`, a list of it or a comparison may read any field, the hidden ones too, and names none.
    for (part, src) in [("the condition", w), ("require", &r.require)] {
        for root in ["record", "before"] {
            if crate::cel::used_whole(src, root) {
                return Err(format!("{part} uses {root} other than as {root}.<field>"));
            }
        }
    }
    let mut read = crate::cel::selected(w, "record");
    read.extend(crate::cel::selected(w, "before"));
    match read.iter().find(|x| crate::sources::internal(b, x)) {
        Some(x) => Err(format!("reads internal field {x}")),
        None => Ok(()),
    }
}

/// List labels (G-PCA-6): `of` is a ref list of the blueprint (G79), into a target read as a lookup's is (`shown`).
/// The labels of an internal list are internal too (they would show what it holds).
fn list_labels(
    m: &Manifest,
    label: &dyn Fn(&str, &str) -> Result<(), ManifestError>,
) -> Result<(), ManifestError> {
    for b in &m.blueprints {
        let f = b.entity.as_str();
        for k in &b.read_model.list_labels {
            label(f, &k.label)?;
            let bad = |why: &str| err(f, format!("list_labels {}: {why}", k.name));
            let internal = |n: &String| b.access.as_ref().is_some_and(|a| a.internal.contains(n));
            let Some(target) = b.field(&k.of).and_then(|fd| fd.ref_list()) else {
                return Err(bad(&format!("{} is not a ref list", k.of)));
            };
            if internal(&k.of) && !internal(&k.name) {
                return Err(bad(&format!(
                    "{} is internal, so the labels must be in access.internal too",
                    k.of
                )));
            }
            shown(m, target, &bad, true)?;
        }
    }
    Ok(())
}

/// Every declaration of a blueprint that reaches another entity's records, with that entity: reference fields,
/// relations (read by command guards and locks) and counts (records of `entity` pointing here). A reference label
/// copies the display of its `of` field's target, and `of` must be a ref field (`read_model`), so the label is
/// gated exactly when its field is. Computed columns and the display template read only the blueprint's own
/// fields (`base_type`, `display_fields`), so they reach no other entity.
fn reaches(b: &Blueprint) -> Vec<(&str, &str, bool)> {
    let refs = b
        .fields
        .iter()
        .filter_map(|fd| fd.ref_to.as_deref().map(|t| (fd.name.as_str(), t, false)));
    // A relation to many is gated at read time like a count (G78): the kernel reads no record through it for a
    // tenant with the target's module off (`Kernel::related_one`), so a rule sees an empty list. A cascade over it
    // is gated the same way (`Kernel::cascade` skips it) when it runs as a declared principal; one that runs as the
    // caller is not, so it stays inside its modules.
    let relations = b.relations.iter().map(|(n, r)| {
        let gated = r.many
            && !b
                .cascades
                .iter()
                .any(|c| c.follows(n) && c.run_as.is_none());
        (n.as_str(), r.entity.as_str(), gated)
    });
    // A relation through a list reaches the list's entity too, gated alike (a relation through is many).
    let relations = relations.chain(b.relations.iter().filter_map(|(n, r)| {
        r.through
            .as_ref()
            .map(|th| (n.as_str(), th.entity.as_str(), true))
    }));
    let counts = b
        .read_model
        .counts
        .iter()
        .map(|c| (c.name.as_str(), c.entity.as_str(), true));
    // A count through a list reaches the list's entity too, gated alike (G24).
    let counts = counts.chain(b.read_model.counts.iter().filter_map(|c| {
        c.through
            .as_ref()
            .map(|th| (c.name.as_str(), th.entity.as_str(), true))
    }));
    // So does a count of people whose windows meet.
    let counts = counts.chain(b.read_model.counts.iter().filter_map(|c| {
        let w = c.meets.as_ref()?;
        Some((c.name.as_str(), w.entity.as_str(), true))
    }));
    let counts = counts.chain(b.read_model.counts.iter().filter_map(|c| {
        let p = c.meets.as_ref()?.person.as_ref()?;
        Some((c.name.as_str(), p.entity.as_str(), true))
    }));
    // A lookup is gated at read time like a count (null for a tenant with the target's module off).
    let counts = counts.chain(
        b.read_model
            .lookups
            .iter()
            .map(|c| (c.name.as_str(), c.entity.as_str(), true)),
    );
    refs.chain(relations).chain(counts).collect()
}

/// Is `relation` written through by a cascade that runs as a declared principal?
fn handed_over(b: &Blueprint, relation: &str) -> bool {
    b.cascades
        .iter()
        .any(|c| c.relation == relation && c.run_as.is_some())
}

/// Do marks read `relation`, and nothing else? What a guard, a lock or a record rule reads must be there.
fn marked(b: &Blueprint, relation: &str) -> bool {
    let reads = |x: &str| crate::cel::selected(x, "related").contains(relation);
    let rules = b.rules.iter();
    let ruled = rules.flat_map(|r| std::iter::once(&r.require).chain(&r.when));
    let mut by_marks = false;
    for (place, x) in crate::visible::other_expressions(b) {
        if reads(x) {
            if !place.starts_with("mark ") {
                return false;
            }
            by_marks = true;
        }
    }
    by_marks && !ruled.into_iter().any(|x| reads(x))
}

/// A declaration that reaches a module's entity is gated by that module: it belongs to an entity the same module
/// provides, or to one of a module that needs it (resolution then keeps the target's module on whenever the
/// declaring one is). A platform entity is always on, so it may reach no module's entity by a reference or a
/// single relation: for a tenant with that module off, the kernel would check or copy records that are not there
/// for it. Its counts, lookups and relations to many may: the kernel gates each at read time and reads nothing when
/// the target's module is off.
fn module_reach(m: &Manifest) -> Result<(), ManifestError> {
    for b in &m.blueprints {
        let own = m.module_of_entity(&b.entity);
        for (name, target, count) in reaches(b) {
            let Some(other) = m.module_of_entity(target) else {
                continue;
            };
            let e = &b.entity;
            match own {
                Some(md) if md.id == other.id || md.needs.modules.contains_key(&other.id) => {}
                // A platform entity's count into a module's entity: the kernel counts nothing for a tenant with that
                // module off (`browse`, the count's view is then never), so no record that is not there is read.
                None if count => {}
                // A cascade handed to a declared principal is skipped for a tenant with the target's module off
                // (`Kernel::cascade`), so ending a pair needs no matching module.
                Some(_) if count && handed_over(b, name) => {}
                // What a mark reads, the derivation finds empty for a tenant with the target's module off.
                Some(_) if count && marked(b, name) => {}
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
/// A decimal (x-decimal-field): a scale of 0 to 6 decimals, on a decimal field only, and no reference. A default is
/// refused with every type it does not fit (no decimal default until part B).
fn decimal(fd: &Field) -> Result<(), String> {
    match (fd.ty, fd.rules.scale) {
        (FieldType::Decimal, None) => Err("a decimal needs rules.scale (0 to 6)".into()),
        (FieldType::Decimal, Some(s)) if s > 6 => Err(format!("scale {s} is over 6")),
        (FieldType::Decimal, Some(_)) => Ok(()),
        (_, Some(_)) => Err("scale applies to decimal fields only".into()),
        (_, None) => Ok(()),
    }
}

fn rules(
    b: &Blueprint,
    fd: &Field,
    label: &dyn Fn(&str, &str) -> Result<(), ManifestError>,
) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    let r = &fd.rules;
    let texty = r.min_len.is_some() || r.max_len.is_some() || r.format.is_some() || r.trim;
    if (texty || (!r.options.is_empty() && !r.multiple)) && fd.ty != FieldType::Text {
        return Err(err(
            f,
            format!(
                "{}: length, format and options apply to text fields only",
                fd.name
            ),
        ));
    }
    // A multi-select: a json list of options (the options say which values, `multiple` that several may be chosen).
    // A list of references (G79) is a json field with `multiple` and a `ref` instead of options.
    let listed = !r.options.is_empty() != fd.ref_to.is_some();
    if r.multiple && (fd.ty != FieldType::Json || !listed || fd.schema.is_some()) {
        return Err(err(
            f,
            format!(
                "{}: multiple needs a json field with options or a ref (not both) and no schema",
                fd.name
            ),
        ));
    }
    let options = u32::try_from(r.options.len()).unwrap_or(u32::MAX);
    if r.max_count
        .is_some_and(|n| !r.multiple || n == 0 || (!r.options.is_empty() && n >= options))
    {
        return Err(err(
            f,
            format!(
                "{}: max_count is 1 or more, on a multiple field, below the number of its options",
                fd.name
            ),
        ));
    }
    // A multi-select's default is a list of its options, each once.
    if r.multiple
        && let Some(d) = &fd.default
    {
        let items: Option<Vec<String>> = match d {
            serde_yaml_ng::Value::Sequence(xs) => {
                xs.iter().map(|x| x.as_str().map(String::from)).collect()
            }
            serde_yaml_ng::Value::String(text) => serde_json::from_str(text).ok(),
            _ => None,
        };
        let ok = items.is_some_and(|xs| {
            let mut seen = BTreeSet::new();
            xs.iter()
                .all(|x| r.options.contains(x) && seen.insert(x.as_str()))
                && r.max_count.is_none_or(|n| xs.len() <= n as usize)
        });
        if !ok {
            return Err(err(
                f,
                format!(
                    "{}: default is not a list of its options, each once",
                    fd.name
                ),
            ));
        }
    }
    if (r.min.is_some() || r.max.is_some()) && !matches!(fd.ty, FieldType::Int | FieldType::Decimal)
    {
        return Err(err(
            f,
            format!(
                "{}: min and max apply to int and decimal fields only",
                fd.name
            ),
        ));
    }
    decimal(fd).map_err(|e| err(f, format!("{}: {e}", fd.name)))?;
    if let (Some(a), Some(z)) = (r.min, r.max)
        && a > z
    {
        return Err(err(f, format!("{}: min > max", fd.name)));
    }
    if let Some(serde_yaml_ng::Value::Number(n)) = &fd.default
        && let Some(d) = n.as_i64()
        && (r.min.is_some_and(|m| d < m) || r.max.is_some_and(|m| d > m))
    {
        return Err(err(
            f,
            format!("{}: default is outside min and max", fd.name),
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
    // Value labels (G106): names for known values of an open text field; never also a closed list.
    if !r.value_labels.is_empty() && (fd.ty != FieldType::Text || !r.options.is_empty()) {
        return Err(err(
            f,
            format!(
                "{}: value_labels is for a text field without options",
                fd.name
            ),
        ));
    }
    let mut labelled: BTreeSet<&str> = BTreeSet::new();
    for v in &r.value_labels {
        if !ident(v) || !labelled.insert(v.as_str()) {
            return Err(err(
                f,
                format!(
                    "{}: value label {v} is not an identifier, or listed twice",
                    fd.name
                ),
            ));
        }
        label(f, &format!("option.{}.{}.{v}", b.entity, fd.name))?;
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
        if let Some(l) = &t.label {
            label(f, l)?;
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
            let used = placeholders(&m.labels[&v.text]);
            // What the message is of no use without is in the pack's own texts too.
            if let Some(s) = t.shows.iter().find(|s| !used.contains(*s)) {
                return Err(err(
                    f,
                    format!(
                        "template {} variant {}: it does not show {{{s}}}",
                        t.key, v.id
                    ),
                ));
            }
            // GM6: every placeholder is a declared, typed variable.
            for p in used {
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
    if let Some(rl) = &mf.recipient_locale {
        party_field(m, "recipient_locale", rl).map_err(|e| err(f, e))?;
    }
    if let Some(rz) = &mf.recipient_time_zone {
        party_field(m, "recipient_time_zone", rz).map_err(|e| err(f, e))?;
    }
    if let Some(p) = &mf.person_names {
        crate::recipients::person_names(m, p).map_err(|e| err(f, format!("person_names: {e}")))?;
    }
    Ok(())
}

/// `recipient_locale` and `recipient_time_zone` name a declared entity, its uuid field holding the Party and its text
/// field holding the value; anything else is refused at load, so the dispatcher never reads a column that is not there.
fn party_field(m: &Manifest, key: &str, rl: &RecipientLocale) -> Result<(), String> {
    let b = m
        .blueprint(&rl.entity)
        .ok_or_else(|| format!("{key}: unknown entity {}", rl.entity))?;
    let typed = |name: &str, ty: FieldType, what: &str| match b.field(name) {
        Some(fd) if fd.ty == ty => Ok(()),
        Some(_) => Err(format!("{key}: {}.{name} is not a {what} field", rl.entity)),
        None => Err(format!("{key}: unknown field {}.{name}", rl.entity)),
    };
    typed(&rl.party, FieldType::Uuid, "uuid")?;
    typed(&rl.field, FieldType::Text, "text")
}

/// The internal fields of `b`.
fn internal_of(b: &Blueprint) -> &[String] {
    b.access
        .as_ref()
        .map(|a| a.internal.as_slice())
        .unwrap_or_default()
}

/// The first internal field `src` reads through a relation, as `<rel>.<field>`: a related record's internal field
/// (`related.<rel>.<field>`, or a relation used whole), or, as the relation's key, an internal field of `b` itself
/// (which record the relation finds tells what the key holds).
fn related_internal(m: &Manifest, b: &Blueprint, src: &str) -> Option<String> {
    let mine = internal_of(b);
    crate::cel::selected_paths(src, "related")
        .into_iter()
        .find_map(|(rel, f)| {
            let r = b.relations.get(&rel)?;
            if mine.contains(&r.on) {
                return Some(r.on.clone());
            }
            let t = m.blueprint(&r.entity)?;
            let theirs = internal_of(t);
            match f {
                Some(f) if theirs.contains(&f) => Some(format!("{rel}.{f}")),
                None => theirs.first().map(|x| format!("{rel}.{x}")),
                _ => None,
            }
        })
}

/// The first internal field `src` reads as `record.<field>` (or `before.<field>`), or of a related record.
fn record_internal(m: &Manifest, b: &Blueprint, src: &str) -> Option<String> {
    let internal = internal_of(b);
    crate::cel::selected(src, "record")
        .into_iter()
        .chain(crate::cel::selected(src, "before"))
        .find(|n| internal.contains(n))
        .or_else(|| related_internal(m, b, src))
}

/// ADR 004 field masks: derived status, instants, timers and participations are computed by the kernel from stored
/// values and shown to every reader (a state, a timer's message, a presence), so none of them may read an internal
/// field: a derived rule's condition (fields by name, or a related record's), a derived `at`, an instant's field, a
/// timer's field or condition, a participation's field.
fn hidden_derived(m: &Manifest, b: &Blueprint) -> Result<(), String> {
    let internal = internal_of(b);
    // Derived rules and timers read the record's fields by name.
    let reads = |src: &str| {
        crate::cel::idents(src)
            .into_iter()
            .find(|n| internal.contains(n))
            .or_else(|| related_internal(m, b, src))
    };
    let derived = b.derived.iter().chain(
        b.variants
            .iter()
            .flat_map(|v| v.list.iter().filter_map(|x| x.derived.as_ref())),
    );
    for d in derived {
        if let Some(f) = d.at.iter().find(|f| internal.contains(f)) {
            return Err(format!("derived at {f} is internal"));
        }
        for r in &d.rules {
            if let Some(f) = reads(&r.when) {
                return Err(format!(
                    "derived rule for {} reads internal field {f}",
                    r.state
                ));
            }
        }
    }
    for r in b.marks.iter().flat_map(|k| &k.rules) {
        if let Some(f) = r.expressions().find_map(&reads) {
            return Err(format!("mark {} reads internal field {f}", r.value));
        }
    }
    if let Some(i) = b.instants.iter().find(|i| internal.contains(&i.field)) {
        return Err(format!(
            "instant {} is on internal field {}",
            i.name, i.field
        ));
    }
    for t in &b.timers {
        if internal.contains(&t.field) {
            return Err(format!("timer {} is on internal field {}", t.id, t.field));
        }
        if let Some(f) = reads(&t.when) {
            return Err(format!("timer {} reads internal field {f}", t.id));
        }
    }
    for (role, fields) in &b.participants {
        if let Some(f) = fields.iter().find(|f| internal.contains(f)) {
            return Err(format!("participant role {role} names internal field {f}"));
        }
    }
    Ok(())
}

/// ADR 004 field masks: a command's `set` writes a visible field from an expression; one reading an internal field
/// (of the record or a related one) would copy a hidden value where every reader sees it. A `set` of an internal
/// field may read them.
fn hidden_set(m: &Manifest, b: &Blueprint) -> Result<(), String> {
    let internal = internal_of(b);
    for (name, c) in &b.commands {
        for (target, expr) in &c.set {
            if internal.contains(target) {
                continue;
            }
            if let Some(f) = record_internal(m, b, expr) {
                return Err(format!(
                    "command {name}: set {target} reads internal field {f} (it would show it)"
                ));
            }
        }
    }
    Ok(())
}

/// A command's `given_by`: each entry names a field the command requires and another one that may hold no value,
/// not asked for beside it (another form may ask for it), nor given or set by the command (the flag reads the current
/// row).
fn given_by(b: &Blueprint, c: &CommandDecl) -> Result<(), String> {
    let asked =
        |f: &String| c.requires.contains(f) || c.requires_when.iter().any(|w| w.fields.contains(f));
    for (f, other) in &c.given_by {
        if !asked(f) {
            return Err(format!("{f} is not a field the command requires"));
        }
        let beside = c.requires.contains(f) && asked(other)
            || c.requires.contains(other)
            || c.requires_when
                .iter()
                .any(|w| w.fields.contains(f) && w.fields.contains(other));
        let free = b.field(other).is_some_and(|fd| fd.nullable);
        if !free || beside || c.fields.contains(other) || c.set.contains_key(other) {
            return Err(format!("{other} cannot answer for {f}"));
        }
    }
    Ok(())
}

/// A command's `requires_when` entries: each `when` names fields of the record with declared values (options, not a
/// multi-select; or a reference, only to ask that it holds none), never one the caller gives with the command or one the command sets (the flag, which reads the
/// stored row, could not tell), each listed value one of them or `null` on a field that may hold none; each entry
/// requires at least one field, each a field `requires` could name, not already required, listed once; a `fields_key`
/// is a list setting that allows exactly those fields.
fn requires_when(m: &Manifest, b: &Blueprint, c: &CommandDecl) -> Result<(), String> {
    for w in &c.requires_when {
        if let Some(key) = &w.fields_key {
            let k = m
                .key(key)
                .filter(|k| k.ty == KeyType::TextList && !k.allowed.is_empty())
                .ok_or_else(|| format!("{key} is no text_list key with allowed values"))?;
            // Either way a field the agency lists would be silently left optional, or one it may never list declared.
            let same = |a: &[String], b: &[String]| a.iter().all(|x| b.contains(x));
            if !same(&k.allowed, &w.fields) || !same(&w.fields, &k.allowed) {
                return Err(format!("{key} does not allow exactly the entry's fields"));
            }
        }
        if let Some(src) = &w.only_if {
            crate::cel::check_bool(src, &crate::cel::guard_env(m, b, c))
                .map_err(|e| format!("only_if: {e}"))?;
            // The row's flag tells it before anything is sent, and an instant is a guard's to read.
            let word = |v: &str| {
                src.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .any(|x| x == v)
            };
            if word("inputs") || word("instants") {
                return Err("only_if reads inputs or instants".into());
            }
        }
        if w.when_in.is_empty() || w.fields.is_empty() {
            return Err("an entry needs a `when` and `fields`".into());
        }
        for (wf, listed) in &w.when_in {
            let fd = b
                .field(wf)
                .filter(|fd| {
                    (!fd.rules.options.is_empty() && !fd.rules.multiple)
                        || (fd.ref_to.is_some() && listed.iter().all(Option::is_none))
                })
                .ok_or_else(|| format!("when {wf}: not a field with declared values"))?;
            if c.fields.contains(wf) || c.set.contains_key(wf) {
                return Err(format!("when {wf}: the command gives or sets it"));
            }
            if listed.is_empty() {
                return Err(format!("when {wf}: no value listed"));
            }
            for v in listed {
                match v {
                    None if !fd.nullable => {
                        return Err(format!(
                            "when {wf}: null on a field that always holds a value"
                        ));
                    }
                    Some(v) if !fd.rules.options.contains(v) => {
                        return Err(format!("when {wf}: {v} is not one of its options"));
                    }
                    _ => {}
                }
            }
        }
        let mut seen = BTreeSet::new();
        for x in &w.fields {
            if b.field(x).is_none()
                || x == "id"
                || b.lifecycle.as_ref().is_some_and(|l| &l.field == x)
            {
                return Err(format!("{x} is not a field it can require"));
            }
            if c.requires.contains(x) || !seen.insert(x.as_str()) {
                return Err(format!("{x} is required twice"));
            }
            if c.fields.iter().any(|g| g == x) {
                return Err(format!("{x} is both required and given with the command"));
            }
        }
    }
    Ok(())
}

/// What command `c` of `t` sets or checks among internal fields, as the kernel's `command_touches` counts it on a
/// write: its `set` and `fields`, its subject field, what its guards, `set` expressions, the locks and the record
/// rules read (a field, a relation keyed by one, a related record's internal field).
fn command_touches(m: &Manifest, t: &Blueprint, c: &CommandDecl) -> Option<String> {
    let internal = internal_of(t);
    // The form rules (ADR 033) its own writes decide again: what they read, clear or refuse.
    let decided = crate::form_rules::FormRules::of(t).touched(&command_writes(t, c));
    if let Some(f) = decided.iter().find(|f| internal.contains(f)) {
        return Some(f.clone());
    }
    if let Some(f) = c
        .set
        .keys()
        .chain(c.fields.iter())
        .chain(c.subject_field.iter())
        .chain(c.requires.iter())
        .chain(
            c.requires_when
                .iter()
                .flat_map(|w| w.fields.iter().chain(w.when_in.keys())),
        )
        .chain(c.given_by.values())
        .find(|f| internal.contains(f))
    {
        return Some(f.clone());
    }
    // A rule with `on_set` is judged only by a write that changes one of those fields.
    let state = t.lifecycle.as_ref().map(|l| &l.field);
    let writes = |f: &String| c.set.contains_key(f) || c.fields.contains(f) || state == Some(f);
    let srcs = c
        .guards
        .iter()
        .map(|g| g.require.as_str())
        .chain(c.requires_when.iter().filter_map(|w| w.only_if.as_deref()))
        .chain(c.set.values().map(String::as_str))
        .chain(t.locks.iter().map(|l| l.when.as_str()))
        .chain(
            t.rules
                .iter()
                .filter(|r| r.on_set.is_empty() || r.on_set.iter().any(writes))
                .map(|r| r.require.as_str()),
        );
    // `record_internal` counts a relation keyed by an internal field too (`related_internal`).
    srcs.into_iter().find_map(|src| record_internal(m, t, src))
}

/// The fields a run of `c` writes: its `set`, the caller's `fields`, the state.
fn command_writes<'a>(b: &'a Blueprint, c: &'a CommandDecl) -> BTreeSet<&'a str> {
    let state = b.lifecycle.iter().map(|l| l.field.as_str());
    let given = c.set.keys().chain(c.fields.iter()).map(String::as_str);
    given.chain(state).collect()
}

/// Is `entity` the org tree's own: its record is a unit (an access attribute on its `id` with a closure)?
fn is_unit(m: &Manifest, entity: &str) -> bool {
    let b = m.blueprints.iter().find(|b| b.entity == entity);
    b.and_then(|b| b.access.as_ref()).is_some_and(|a| {
        a.attrs
            .values()
            .any(|x| x.field == "id" && x.closure.is_some())
    })
}

/// ... and the fields a form rule or `clears` may empty with them.
fn may_write(b: &Blueprint, writes: &BTreeSet<&str>) -> BTreeSet<String> {
    let rules = crate::form_rules::FormRules::of(b);
    let mut out = rules.may_write(&writes.iter().copied().collect());
    // What `clears` empties with them. No condition reads a field its own list empties (`ClearsDecl::check`).
    let emptied: Vec<String> = (b.clears.iter())
        .flat_map(|c| c.emptied_by(|f| out.contains(f)))
        .cloned()
        .collect();
    out.extend(emptied);
    out
}

/// ADR 004 field masks: may command `c` of `b` set an internal field (its `set` or the caller's `fields`), or clear
/// one by a form rule?
fn sets_internal(b: &Blueprint, c: &CommandDecl) -> bool {
    let internal = internal_of(b);
    let writes = may_write(b, &command_writes(b, c));
    internal.iter().any(|f| writes.contains(f))
}

/// Who writes field `n` of `b` in a write that may also set an internal field (a hidden write, left out of a
/// reader's history): a command that may set one writes its `set`, its `fields` and the lifecycle field; an update
/// whose list names one, or is open, writes its list; each also what a form rule clears with them. `None` when no
/// hidden write writes `n`.
pub(crate) fn hidden_writer(b: &Blueprint, n: &str) -> Option<String> {
    let internal = b
        .access
        .as_ref()
        .map(|x| x.internal.as_slice())
        .unwrap_or_default();
    if internal.is_empty() {
        return None;
    }
    for (name, c) in b.commands.iter().filter(|(_, c)| sets_internal(b, c)) {
        if may_write(b, &command_writes(b, c)).contains(n) {
            return Some(name.clone());
        }
    }
    let update = b.update.as_ref().and_then(|u| u.fields.as_ref());
    let update = update.map(|fs| may_write(b, &fs.iter().map(String::as_str).collect()));
    let update = update.as_ref();
    let hidden_update = update.is_none_or(|fs| fs.iter().any(|f| internal.contains(f)));
    if hidden_update && update.is_none_or(|fs| fs.contains(n)) {
        return Some("an update".into());
    }
    // The source's write sets every copy of an entry together (ADR 046).
    let mixed = |e: &&crate::follows::FollowDecl| {
        e.fields.contains_key(n) && e.fields.keys().any(|f| internal.contains(f))
    };
    b.follows
        .iter()
        .find(mixed)
        .map(|e| format!("follows {}", e.id))
}

/// ADR 004 field masks: a cascade writes the records its relation links, whose histories other readers see, and it
/// runs in the source's write, whose history the source's readers see. Refused at load:
/// - on the source side (a blueprint with internal fields), one that follows a hidden write: a command cascade on a
///   command that may set an internal field, a fields cascade copying an internal field or a field a hidden write
///   sets, a rederive where a command may set an internal field;
/// - on the target side, one that writes a hidden field there: a command cascade whose `run` may set an internal
///   field of the target (the source's history shows the inputs it passes and when), a fields cascade onto a field
///   internal on the target (a copy of a visible value) or written there by a hidden write;
/// - and one whose `when` reads an internal field of the target: which records it writes would tell that field.
fn hidden_cascade(
    m: &Manifest,
    b: &Blueprint,
    c: &crate::model::CascadeDecl,
) -> Result<(), String> {
    let what = format!("cascade over {}", c.relation);
    let internal_of = |x: &Blueprint| {
        x.access
            .as_ref()
            .map(|a| a.internal.clone())
            .unwrap_or_default()
    };
    if let Some(target) = b
        .relations
        .get(&c.relation)
        .and_then(|r| m.blueprint(&r.entity))
    {
        let theirs = internal_of(target);
        // A child's checks fail the source's write: a run that sets or checks a hidden field of the target would
        // tell, in the source's visible history, what every child holds there.
        if let Some(run) = &c.run
            && let Some(f) = target
                .commands
                .get(run)
                .and_then(|x| command_touches(m, target, x))
        {
            return Err(format!(
                "{what}: {run} sets or checks internal field {f} of {}",
                target.entity
            ));
        }
        // A cleared field carries no value over, so only a field hidden on the target itself is refused: its trail
        // would show when it was set.
        if let Some(n) = c.clear.iter().find(|n| theirs.contains(n)) {
            return Err(format!("{what}: {n} is internal on {}", target.entity));
        }
        // A condition decides which records are written, and its answer shows in the visible field, state or trail it
        // leaves there: reading a hidden field, it would tell that field to every reader of the record.
        for (rel, w) in c.conditions() {
            let of = b.relations.get(rel).and_then(|r| m.blueprint(&r.entity));
            let Some(of) = of else { continue };
            let theirs = internal_of(of);
            for f in crate::cel::fields_of(w, "record") {
                // The record used whole may read any of them.
                let hit = match &f {
                    Some(f) => theirs.iter().find(|n| *n == f),
                    None => theirs.first(),
                };
                if let Some(n) = hit {
                    return Err(format!(
                        "{what}: when reads internal field {n} of {}",
                        of.entity
                    ));
                }
            }
        }
        // An assigned field follows the source's `on_set` fields: hidden on the target, its trail would tell them.
        if let Some(a) = c.assign.as_ref().filter(|a| theirs.contains(&a.field)) {
            return Err(format!(
                "{what}: {} is internal on {}",
                a.field, target.entity
            ));
        }
        for n in &c.fields {
            if theirs.contains(n) {
                return Err(format!("{what}: {n} is internal on {}", target.entity));
            }
            if let Some(w) = hidden_writer(target, n) {
                return Err(format!(
                    "{what}: {n} is written on {} by {w}, which may set an internal field",
                    target.entity
                ));
            }
        }
    }
    let internal = internal_of(b);
    if let Some(x) = &c.create {
        let theirs = b
            .relations
            .get(&c.relation)
            .and_then(|r| m.blueprint(&r.entity))
            .map(internal_of)
            .unwrap_or_default();
        let named = [&x.name, &x.from, &x.to];
        if let Some(n) = (x.copy.iter().chain(x.set.keys()).chain(x.when.keys()))
            .chain(named)
            .find(|n| internal.contains(n) || theirs.contains(n))
        {
            return Err(format!("{what}: {n} is internal"));
        }
    }
    if internal.is_empty() {
        return Ok(());
    }
    if let Some(cmd) = &c.command
        && b.commands.get(cmd).is_some_and(|x| sets_internal(b, x))
    {
        return Err(format!("{what}: {cmd} may set an internal field"));
    }
    for n in &c.fields {
        if internal.contains(n) {
            return Err(format!("{what}: {n} is internal"));
        }
        if let Some(w) = hidden_writer(b, n) {
            return Err(format!(
                "{what}: {n} is written by {w}, which may set an internal field"
            ));
        }
    }
    if let Some(n) = c.on_set.iter().find(|n| internal.contains(n)) {
        return Err(format!("{what}: on_set {n} is internal"));
    }
    // With `on_set` it follows those fields alone, each one visible (above) to whoever may read this record. A reader of
    // the related record alone learns of the change from what the pack derives there: that is the pack's to declare.
    if c.rederive
        && c.on_set.is_empty()
        && let Some((name, _)) = b.commands.iter().find(|(_, x)| sets_internal(b, x))
    {
        return Err(format!(
            "{what}: rederive follows state changes, and {name} may set an internal field"
        ));
    }
    Ok(())
}

/// The settings an automation's condition reads: each name it uses is declared, and is a key a tenant may set.
fn condition_settings(m: &Manifest, a: &crate::model::AutomationDecl) -> Result<(), String> {
    let w = a.when.as_deref().unwrap_or("true");
    if crate::cel::used_whole(w, "settings") {
        return Err("when uses settings other than as settings.<name>".into());
    }
    let read = crate::cel::selected(w, "settings");
    if let Some(n) = read.iter().find(|n| !a.settings.contains_key(*n)) {
        return Err(format!("when reads settings.{n}, which is not declared"));
    }
    for (name, key) in &a.settings {
        if !read.contains(name) {
            return Err(format!("settings.{name} is read by no condition"));
        }
        setting_read(m, name, key)?;
    }
    Ok(())
}

/// The type of a key read as `settings.<name>`.
fn setting_read(m: &Manifest, name: &str, key: &str) -> Result<crate::cel::Ty, String> {
    m.key(key)
        .filter(|d| d.scopes.contains(&crate::Scope::Tenant))
        .and_then(|d| crate::cel::setting_ty(d.ty))
        .ok_or(format!(
            "settings.{name}: {key} is no int, bool, text or text_list key of a tenant"
        ))
}

/// ADR 004 field masks: an automation's run is on its record's trail (`<flow>@v<n>`), read by anyone who may see the
/// record. A run that follows an internal field (fires on its change, at an instant from it, after a write that may
/// set one, or by a condition or a fan-out filter reading it) would time or reveal what a reader without
/// `view_internal` may not see, so such a shape is refused at load (as a payload carrying one is). Two shapes are kept
/// off that reader's trail instead (`Kernel::history`): a run that follows a hidden command and only tells people the
/// record itself hides; and an `internal` automation, whose condition may read its record's own internal fields: its
/// messages reach only who may read the field, and it runs no command, whose write everyone would see.
fn hidden_run(m: &Manifest, b: &Blueprint, a: &crate::model::AutomationDecl) -> Result<(), String> {
    // A condition may read a parent of the record through a fixed link only (`read: kernel`), so its answer never
    // depends on what the principal may see, and none of the parent's internal fields.
    if let Some(w) = &a.when {
        for name in crate::cel::selected(w, "related") {
            let kernel = |r: &RelationDecl| r.read == RelationRead::Kernel && !r.many;
            if !b.relations.get(&name).is_some_and(kernel) {
                return Err(format!("when: {name} is no single read: kernel relation"));
            }
        }
        for (name, field) in crate::cel::selected_paths(w, "related") {
            let target = b.relations.get(&name).and_then(|r| m.blueprint(&r.entity));
            let known = |x: &Blueprint| field.as_ref().is_some_and(|f| x.field(f).is_some());
            if !target.is_some_and(known) {
                let f = field.as_deref().unwrap_or("the whole record");
                return Err(format!("when: {f} is not a field of {name}"));
            }
        }
        if let Some(n) = related_internal(m, b, w) {
            return Err(format!("when reads internal field {n}"));
        }
    }
    let Some(internal) = b
        .access
        .as_ref()
        .map(|x| &x.internal)
        .filter(|i| !i.is_empty())
    else {
        return match a.internal {
            true => Err(format!("internal, but {} has no internal field", b.entity)),
            false => Ok(()),
        };
    };
    let is_internal = |n: &str| internal.iter().any(|i| i == n);
    let reads = |src: &str| {
        crate::cel::selected(src, "record")
            .into_iter()
            .find(|n| is_internal(n))
    };
    let sets_internal = |c: &CommandDecl| sets_internal(b, c);
    let hidden = a.when.as_deref().and_then(reads);
    match (&hidden, a.internal) {
        (Some(n), false) => return Err(format!("when reads internal field {n}")),
        (None, true) => return Err("internal, but its condition reads no internal field".into()),
        _ => {}
    }
    // `record['x']` may read any field, the internal ones too, and names none.
    if (a.when.as_deref()).is_some_and(|w| crate::cel::used_whole(w, "record")) {
        return Err("when uses record other than as record.<field>".into());
    }
    let command = |x: &crate::model::Action| matches!(x, crate::model::Action::Command(_));
    if a.internal && a.actions.iter().any(command) {
        return Err("internal, so it runs no command: everyone would see what it wrote".into());
    }
    let own_address = |x: &crate::model::Action| matches!(x, crate::model::Action::Notify(n) if n.address.is_some());
    if a.internal && a.actions.iter().any(own_address) {
        return Err(
            "internal, so it writes to no address of its record: whoever has it may read nothing"
                .into(),
        );
    }
    // Its runs and messages are hidden from whoever may not read those fields, whatever starts them.
    if a.internal {
        return Ok(());
    }
    // A condition on the write's changed fields can tell whether an internal one was written (a create lists the
    // fields it sets): on an entity with internal fields, no condition reads them.
    if a.when
        .as_deref()
        .is_some_and(|w| crate::cel::selected(w, "event").contains("fields"))
    {
        return Err("when reads event.fields, which may name internal fields".into());
    }
    match &a.trigger {
        Trigger::RecordChanged { fields, .. } if fields.is_empty() => {
            Err("record_changed on any field follows the internal ones; name the fields".into())
        }
        Trigger::RecordChanged { fields, .. } => {
            if let Some(n) = fields.iter().find(|n| is_internal(n)) {
                return Err(format!("record_changed on internal field {n}"));
            }
            // A write's changed fields are what it sets: a named field written by a hidden write (one that may
            // set an internal field) fires the run after it.
            match fields
                .iter()
                .find_map(|n| hidden_writer(b, n).map(|w| (n, w)))
            {
                Some((n, w)) => Err(format!(
                    "record_changed on {n}, written by {w}, which may set an internal field"
                )),
                None => Ok(()),
            }
        }
        Trigger::StateEntered { states, .. } => {
            match b.commands.iter().find_map(|(name, c)| {
                let to = c.to.as_ref().filter(|to| states.contains(to))?;
                sets_internal(c).then_some((name, to))
            }) {
                Some((name, to)) => Err(format!(
                    "state_entered {to} is entered by {name}, which may set an internal field"
                )),
                None => Ok(()),
            }
        }
        Trigger::CommandRun { .. } if only_tells_hidden_people(a, internal) => Ok(()),
        Trigger::CommandRun { commands, .. } => {
            match commands
                .iter()
                .find(|c| b.commands.get(*c).is_some_and(sets_internal))
            {
                Some(c) => Err(format!(
                    "command_run on {c}, which may set an internal field"
                )),
                None => Ok(()),
            }
        }
        Trigger::RelativeTime {
            field, where_in, ..
        } => match where_in.keys().chain([field]).find(|n| is_internal(n)) {
            Some(n) => Err(format!("relative_time on internal field {n}")),
            None => Ok(()),
        },
        Trigger::RecordCreated { where_in, .. } => match where_in.keys().find(|n| is_internal(n)) {
            Some(n) => Err(format!("record_created where internal field {n}")),
            None => Ok(()),
        },
        Trigger::Schedule {
            filter: Some(src), ..
        } => match reads(src) {
            Some(n) => Err(format!("filter reads internal field {n}")),
            None => Ok(()),
        },
        _ => Ok(()),
    }
}

/// The field a payload variable reads, with its type.
fn payload_field(
    m: &Manifest,
    b: &Blueprint,
    step: &str,
    (var, source): (&String, &String),
    automation: bool,
) -> Result<(String, FieldType), ManifestError> {
    let f = b.entity.as_str();
    let (b, field) = match source.split_once('.') {
        None => (b, source.clone()),
        Some((name, field)) => {
            let kernel = |r: &&RelationDecl| r.read == RelationRead::Kernel && !r.many;
            let parent = (b.relations.get(name).filter(kernel))
                .filter(|_| automation)
                .and_then(|r| m.blueprint(&r.entity));
            let parent = parent.ok_or_else(|| {
                let why = "is no single read: kernel relation of an automation's record";
                err(f, format!("step {step}: payload {var}: {name} {why}"))
            })?;
            (parent, field.to_string())
        }
    };
    let field = &field;
    // ADR 004 field masks: a message carries the value to its recipient, whose `view_internal` on the record
    // the loader cannot prove (Cedar decides it per principal at run time): no payload reads an internal field.
    if b.access
        .as_ref()
        .is_some_and(|a| a.internal.contains(field))
    {
        return Err(err(
            f,
            format!("step {step}: payload {var} reads internal field {field}"),
        ));
    }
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
    Ok((field.clone(), fd.ty))
}

/// Does the automation only send messages, each to one person named by an internal field of the record?
fn only_tells_hidden_people(a: &crate::model::AutomationDecl, internal: &[String]) -> bool {
    a.actions.iter().all(|x| match x {
        Action::Notify(n) => {
            n.to.as_ref().is_some_and(|to| internal.contains(to))
                && n.recipients.is_empty()
                && n.reply_to.is_none()
                && n.address.is_none()
        }
        Action::Command(_) => false,
    })
}

/// A sending step: declared channel, purpose and template, and a payload whose types equal the template's
/// variables (publish-time check, GM6). An automation's payload may also read a field of a parent of its record
/// (`<relation>.<field>`), through a fixed `read: kernel` link as a condition does; a blueprint timer's may not. One that
/// `erase_asked` starts may read [`ERASE_DUE`].
fn notify_step(
    m: &Manifest,
    b: &Blueprint,
    step: &str,
    n: &Notify,
    trigger: Option<&Trigger>,
) -> Result<(), ManifestError> {
    let f = b.entity.as_str();
    let mf = &m.messaging;
    let mut on = BTreeSet::new();
    for c in std::iter::once(&n.channel).chain(&n.also) {
        if !mf.channels.contains(c) {
            return Err(err(f, format!("step {step}: channel {c} is not declared")));
        }
        if !on.insert(c) {
            return Err(err(f, format!("step {step}: channel {c} is named twice")));
        }
    }
    if let Some(c) = n.offered.iter().find(|c| !on.remove(c)) {
        let why = "is offered and is no other channel of the step";
        return Err(err(f, format!("step {step}: channel {c} {why}")));
    }
    let always = m.template(&n.template).is_some_and(|t| t.required);
    if on.is_empty() && (always || n.address.is_some()) {
        let why = "is always sent, and every channel of it is only offered";
        return Err(err(
            f,
            format!("step {step}: template {} {why}", n.template),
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
    for (var, source) in &n.payload {
        let of_erase = source == ERASE_DUE && matches!(trigger, Some(Trigger::EraseAsked { .. }));
        let (field, of) = if of_erase {
            (source.clone(), FieldType::Timestamp)
        } else {
            payload_field(m, b, step, (var, source), trigger.is_some())?
        };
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
            Some(ty) if ty.field_type() != Some(of) => {
                return Err(err(
                    f,
                    format!(
                        "step {step}: variable {var} is {ty:?} in template {} but field {field} is {:?}",
                        t.key, of
                    ),
                ));
            }
            Some(_) => {}
        }
    }
    crate::recipients::link(b, t, n).map_err(|e| err(f, format!("step {step}: {e}")))?;
    crate::recipients::names(m, b, t, n).map_err(|e| err(f, format!("step {step}: {e}")))?;
    crate::recipients::settings(m, t, n).map_err(|e| err(f, format!("step {step}: {e}")))?;
    for (var, ty) in &t.variables {
        if *ty != VarType::Link
            && !n.payload.contains_key(var)
            && !n.names.contains_key(var)
            && !n.settings.contains_key(var)
        {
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
        // A tenant key reads its site as a unit of the tenant's own tree, never as a pack's word (ADR 011,
        // 26 Dec): a pack value for a site would load and never apply.
        if d.scopes.contains(&Scope::Tenant) && t.applies_when.get(Dimension::OrgUnit).is_some() {
            return Err(err(
                f,
                format!(
                    "{}: a pack value of a key the agency sets may not name a site (the agency's groups do)",
                    t.key
                ),
            ));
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

/// The help text labels (`help.text.<audience>`, `GET /v1/help`): each names an audience the targets declare, so no
/// text waits for an audience nobody holds.
fn help_texts(m: &Manifest) -> Result<(), ManifestError> {
    let audiences = m.targets.values.get(&Dimension::Audience);
    for key in m.labels.keys() {
        if let Some(a) = key.strip_prefix("help.text.")
            && !audiences.is_some_and(|v| v.iter().any(|x| x == a))
        {
            return Err(err(
                "i18n",
                format!("{key}: help.text.<audience> names no declared audience"),
            ));
        }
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
        for c in &p.checks {
            if !code(&c.name) || !c.name.starts_with(&format!("{}.", md.id)) {
                return Err(err(
                    f,
                    format!("check {}: a name `{}.<check>`", c.name, md.id),
                ));
            }
            if m.principal(&c.principal).is_none() {
                return Err(err(
                    f,
                    format!(
                        "MANIFEST CHECK PRINCIPAL: principal {} is not declared",
                        c.principal
                    ),
                ));
            }
            claim(f, "check", c.name.clone())?;
        }
        // Several modules may check the same entity: each check judges the write, and any one refuses it.
        for e in &p.write_checks {
            if m.blueprint(e).is_none() {
                return Err(err(
                    f,
                    format!("write check on {e}, which is not a blueprint"),
                ));
            }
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
    // A command names only checks of the module that provides its entity: off with the module, it never runs.
    for b in &m.blueprints {
        for (name, c) in &b.commands {
            let theirs = m.module_of_entity(&b.entity).map(|md| &md.provides.checks);
            for check in &c.checks {
                let known = theirs.is_some_and(|cs| cs.iter().any(|d| &d.name == check));
                if !known || c.checks.iter().filter(|x| *x == check).count() > 1 {
                    return Err(err(
                        &b.entity,
                        format!(
                            "command {name}: check {check} is not provided by the module of {}, or repeated",
                            b.entity
                        ),
                    ));
                }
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

/// `ref_covers` (blueprint `Field`): on a `ref`, and both sides name an org-unit field: a uuid field that is an access
/// attribute with a closure, on the target (`target`) and on this blueprint (`unit`).
fn ref_covers(m: &Manifest, b: &Blueprint, fd: &Field, c: &RefCovers) -> Result<(), String> {
    // The runtime check reads the field as one uuid: on a list of references (G79) it would not hold for each id.
    if fd.ref_list().is_some() {
        return Err(
            "is not for a list of references (ref with multiple): it checks one uuid".into(),
        );
    }
    let Some(target) = fd.single_ref() else {
        return Err("needs a ref".into());
    };
    let Some(tb) = m.blueprints.iter().find(|x| x.entity == target) else {
        return Err(format!("needs a known ref target, not {target}"));
    };
    for (bp, field, side) in [(tb, &c.target, "target"), (b, &c.unit, "unit")] {
        let uuid = bp.field(field).is_some_and(|x| x.ty == FieldType::Uuid);
        let unit = bp.access.as_ref().is_some_and(|a| {
            a.attrs
                .values()
                .any(|x| &x.field == field && x.closure.is_some())
        });
        if !uuid || !unit {
            return Err(format!(
                "{side} {field} must name a unit of the org tree on {} (a uuid access attribute with a closure)",
                bp.entity
            ));
        }
    }
    Ok(())
}

/// `ref_where` on a reference (one, G88, or a list, G79): text fields of the target entity, each with a value its
/// closed list allows (when it has one); every target written must hold them (a level is a reference item of kind
/// level).
fn ref_list(m: &Manifest, f: &str, fd: &Field) -> Result<(), ManifestError> {
    if fd.ref_where.is_empty() {
        return Ok(());
    }
    let Some(target) = fd.ref_list().or(fd.single_ref()) else {
        return Err(err(
            f,
            format!("{}: ref_where needs a reference (ref)", fd.name),
        ));
    };
    let Some(tb) = m.blueprints.iter().find(|x| x.entity == target) else {
        return Ok(()); // the ref check names an unknown target
    };
    for (k, v) in &fd.ref_where {
        let ok = tb.fields.iter().any(|x| {
            &x.name == k
                && x.ty == FieldType::Text
                && (x.rules.options.is_empty() || x.rules.options.contains(v))
        });
        if !ok {
            return Err(err(
                f,
                format!(
                    "{}: ref_where {k}: {v} is not a text field of {target} holding that value",
                    fd.name
                ),
            ));
        }
    }
    Ok(())
}

/// ADR 031: a `file` field declares the types and size it takes, holds no value before its upload (nullable), and
/// carries no default, reference or value rules; no other field type takes a `file` declaration.
fn file_decl(m: &Manifest, f: &str, b: &Blueprint, fd: &crate::Field) -> Result<(), ManifestError> {
    // The declared max of `files.max_bytes`, in MiB (a field only lowers the key).
    let most = m
        .key(FILES_MAX_BYTES.0)
        .and_then(|k| k.max)
        .map_or(0, |b| b >> 20);
    let bad = |why: &str| Err(err(f, format!("{}: {why}", fd.name)));
    match (fd.ty, &fd.file) {
        (FieldType::File, None) => bad("a file field declares its file types (file.types)"),
        (FieldType::File, Some(d)) => {
            if d.types.is_empty() {
                return bad("a file field takes at least one file type");
            }
            if d.max_mb.is_some_and(|mb| mb == 0 || i64::from(mb) > most) {
                return bad(&format!("file.max_mb is between 1 and {most}"));
            }
            if !fd.nullable {
                return bad(
                    "a file field is nullable: a record exists before its file is uploaded",
                );
            }
            if fd.default.is_some()
                || fd.ref_to.is_some()
                || fd.rules != crate::FieldRules::default()
            {
                return bad("a file field takes no default, ref or rules");
            }
            if let Some(s) = &d.stamp {
                let others = |o: &&crate::Field| o.file.iter().any(|x| x.stamp.as_ref() == Some(s));
                if !b.stamp_only(s) || b.fields.iter().filter(others).count() > 1 {
                    return bad(&format!(
                        "file.stamp {s}: a nullable timestamp of this file alone, which no create, update or command sets"
                    ));
                }
            }
            if let Some(r) = &d.reads {
                let date = b.field(&r.into).is_some_and(|x| x.ty == FieldType::Date);
                let made =
                    (b.create.iter()).any(|c| c.fields.iter().flatten().any(|f| *f == r.into));
                if !date || !made || !d.types.contains(&crate::FileKind::Pdf) {
                    return bad(&format!(
                        "file.reads {}: a pdf fills in a date its record is made with",
                        r.into
                    ));
                }
                if r.after.is_empty() || r.after.iter().any(|w| w.trim().chars().count() < 3) {
                    return bad("file.reads: at least one word, of three letters or more");
                }
            }
            Ok(())
        }
        (_, Some(_)) => bad("only file fields take a file declaration"),
        (_, None) => Ok(()),
    }
}

/// The size limit of one file (ADR 031): its declared max bounds a field's `file.max_mb`.
const FILES_MAX_BYTES: kernel_api::ConfigKey = kernel_api::ConfigKey("files.max_bytes");

/// `self_update.module_fields` (ADR 032): a field the person sets themself through a module-only command alone. Checked
/// after the commands, which it reads.
fn module_fields(f: &str, b: &Blueprint) -> Result<(), ManifestError> {
    let Some(su) = b.access.as_ref().and_then(|a| a.self_update.as_ref()) else {
        return Ok(());
    };
    let lifecycle = b.lifecycle.as_ref().map(|l| l.field.as_str());
    // A module's own field (ADR 032): only a module-only command writes it, so no generic create, update or
    // edge list names it (an open list would; a plain self-edit field is in the edge list), nor an ordinary command.
    let closed_without = |l: Option<&Vec<String>>, x: &String| l.is_some_and(|l| !l.contains(x));
    for x in &su.module_fields {
        let field =
            b.field(x).is_some_and(|fd| !fd.kernel_owned()) && Some(x.as_str()) != lifecycle;
        let by_module = b
            .commands
            .values()
            .any(|c| c.module_only && c.fields.contains(x));
        if !field || !by_module {
            return Err(err(
                f,
                format!("self_update: module field {x} is not a field a module-only command sets"),
            ));
        }
        let create = b.create.as_ref().and_then(|c| c.fields.as_ref());
        let update = b.update.as_ref().and_then(|u| u.fields.as_ref());
        let edge = b.update.as_ref().and_then(|u| u.edge_list());
        let off = closed_without(create, x) && closed_without(update, x) && closed_without(edge, x);
        if !off {
            return Err(err(
                f,
                format!("self_update: module field {x} is also set through the edge"),
            ));
        }
        // Nor does an ordinary command, from the caller's input or its own `set`: the generic command route would
        // set it past the module's checks.
        let ordinary = |by: fn(&CommandDecl, &String) -> bool| {
            b.commands.values().any(|c| !c.module_only && by(c, x))
        };
        if ordinary(|c, x| c.fields.contains(x)) {
            return Err(err(
                f,
                format!("self_update: module field {x} is also set by an ordinary command"),
            ));
        }
        if ordinary(|c, x| c.set.contains_key(x)) {
            return Err(err(
                f,
                format!("self_update: module field {x} is also set by an ordinary command's `set`"),
            ));
        }
    }
    Ok(())
}

/// `access.person_status` (k-access-end): a person attribute (type User), a text field of the blueprint, and closed
/// values that field's options list (a value it can never hold would close nobody).
fn person_status(
    f: &str,
    b: &Blueprint,
    a: &AccessDecl,
    ps: &PersonStatus,
    order: &[String],
) -> Result<(), ManifestError> {
    if !a
        .attrs
        .get(&ps.by)
        .is_some_and(|x| x.ref_type.as_deref() == Some("User"))
    {
        return Err(err(
            f,
            format!(
                "person_status: by {} is not an access attribute of type User",
                ps.by
            ),
        ));
    }
    let options = b
        .field(&ps.field)
        .filter(|x| x.ty == FieldType::Text && !x.rules.options.is_empty())
        .map(|x| &x.rules.options);
    let Some(options) = options else {
        return Err(err(
            f,
            format!(
                "person_status: {} is not a text field with options",
                ps.field
            ),
        ));
    };
    if ps.closed.is_empty() || ps.closed.iter().any(|c| !options.contains(c)) {
        return Err(err(
            f,
            format!(
                "person_status: each value it lists must be an option of {}",
                ps.field
            ),
        ));
    }
    // Every kind carries roles, and only kinds do: a kind left out would never lose its roles.
    let kinds = b
        .field(&ps.kind)
        .filter(|x| x.ty == FieldType::Text && !x.rules.options.is_empty())
        .map(|x| &x.rules.options);
    let Some(kinds) = kinds else {
        return Err(err(
            f,
            format!(
                "person_status: kind {} is not a text field with options",
                ps.kind
            ),
        ));
    };
    for k in kinds {
        if !ps
            .roles
            .get(k)
            .is_some_and(|r| !r.is_empty() && r.iter().all(|x| !x.is_empty()))
        {
            return Err(err(
                f,
                format!(
                    "person_status: the kind {k} carries no role (roles lists each option of {})",
                    ps.kind
                ),
            ));
        }
    }
    if let Some(k) = ps.roles.keys().find(|k| !kinds.contains(k)) {
        return Err(err(
            f,
            format!(
                "person_status: roles names {k}, which is no option of {}",
                ps.kind
            ),
        ));
    }
    // Each role named is one of the agency's, and each of the agency's roles goes with some kind: a misspelt or
    // forgotten role would stay open when the person's record closes.
    for (k, rs) in &ps.roles {
        if let Some(r) = rs.iter().find(|r| !order.contains(r)) {
            return Err(err(
                f,
                format!(
                    "person_status: the kind {k} names {r}, which is no role of access.role_order"
                ),
            ));
        }
    }
    if let Some(r) = order
        .iter()
        .find(|r| !ps.roles.values().any(|rs| rs.contains(r)))
    {
        return Err(err(
            f,
            format!("person_status: the role {r} of access.role_order goes with no kind"),
        ));
    }
    Ok(())
}

/// The code a record rule refuses with: a conflict or an invalid value.
fn rule_reason(m: &Manifest, refused: &str) -> Result<(), String> {
    match m.reason(refused) {
        Some(d) if d.status == 409 || d.status == 422 => Ok(()),
        Some(d) => Err(format!(
            "reason {} has status {}, not 409 or 422",
            refused, d.status
        )),
        None => Err(format!("reason {} is not declared", refused)),
    }
}

/// What an erase does to the record of a person: a closed value, and what still to come refuses it.
fn person_erase(m: &Manifest, ps: &PersonStatus) -> Result<(), String> {
    if !ps.closed.contains(&ps.erase.to) {
        return Err(format!("{} does not take the access away", ps.erase.to));
    }
    ps.erase
        .to_come
        .iter()
        .chain(&ps.open)
        .try_for_each(|c| person_to_come(m, c))
}

fn person_to_come(m: &Manifest, c: &ToCome) -> Result<(), String> {
    let b = person_erase_of(m, &c.entity, c.by.iter(), &c.where_eq)?;
    if let Some(at) = &c.starts
        && (b.field(at)).is_none_or(|f| f.ty != FieldType::Timestamp)
    {
        return Err(format!("to_come: {at} is no timestamp of {}", c.entity));
    }
    if let Some(j) = &c.joined {
        person_erase_of(m, &j.entity, [&j.of, &j.by].into_iter(), &j.where_eq)?;
    }
    if c.by.is_empty() {
        return Err("to_come: by names what holds the person".into());
    }
    rule_reason(m, &c.refused).map_err(|e| format!("to_come: {e}"))
}

/// The blueprint of `entity`, with `ids` among its uuid fields and each value of `where_eq` one its field can hold.
fn person_erase_of<'a>(
    m: &'a Manifest,
    entity: &str,
    ids: impl Iterator<Item = &'a String>,
    where_eq: &BTreeMap<String, String>,
) -> Result<&'a Blueprint, String> {
    let b = (m.blueprint(entity)).ok_or_else(|| format!("to_come: unknown entity {entity}"))?;
    for f in ids {
        if (b.field(f)).is_none_or(|x| x.ty != FieldType::Uuid) {
            return Err(format!("to_come: {f} is no uuid field of {entity}"));
        }
    }
    for (f, v) in where_eq {
        let state = b.lifecycle.as_ref().filter(|l| l.field == *f);
        let known = match state {
            Some(l) => l.states.iter().any(|s| s.id == *v),
            None => (b.field(f)).is_some_and(|x| x.rules.options.iter().any(|o| o == v)),
        };
        if !known {
            return Err(format!("to_come: {f} of {entity} is never {v}"));
        }
    }
    Ok(b)
}

/// `settings` of a record rule (`RuleDecl::settings`): declared keys a tenant may set, of a type a condition reads. Only
/// with `on_set` (a changed setting is no write to refuse), and one name means one key in the whole blueprint: the
/// kernel hands every rule of a write the same `settings`.
fn rule_settings(m: &Manifest, b: &Blueprint, r: &RuleDecl) -> Result<crate::cel::Ty, String> {
    if !r.settings.is_empty() && r.on_set.is_empty() {
        return Err("reads settings, so it needs on_set".into());
    }
    for (name, key) in &r.settings {
        if b.rules
            .iter()
            .any(|o| o.settings.get(name).is_some_and(|k| k != key))
        {
            return Err(format!("settings.{name}: names two keys in this blueprint"));
        }
    }
    tenant_settings(m, &r.settings)
}

/// What `settings.<name>` holds for `names`: declared keys a tenant may set, of a type an expression reads.
fn tenant_settings(
    m: &Manifest,
    names: &BTreeMap<String, String>,
) -> Result<crate::cel::Ty, String> {
    let mut out = BTreeMap::new();
    for (name, key) in names {
        let ty = setting_read(m, name, key)?;
        out.insert(name.clone(), ty);
    }
    Ok(crate::cel::Ty::Object("settings".into(), out))
}
