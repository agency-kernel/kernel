//! Popups (ADR 036): what a pack puts in front of some people at some moment, declared in `packs/<pack>/popups.yaml`.
//! This module holds the declaration and its load checks. Who sees one, when it comes back and what is stored about
//! it are the kernel's (`kernel::popups`); only the server evaluates a condition here.
use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;
use kernel_api::{ConfigKey, Uuid};
use serde::{Deserialize, Serialize};

use crate::ManifestError;
use crate::cel;
use crate::model::{Blueprint, Json, Manifest};
use crate::targets::{AppliesWhen, Audiences, Dimension};

pub const FORMAT: &str = "popups/1";

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PopupsFile {
    pub format: String,
    /// The entity holding the caller's own person record (`person` in a condition or a text).
    pub person: Option<String>,
    #[serde(default)]
    pub popups: Vec<Popup>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    Dialog,
    Sheet,
    Banner,
    Screen,
}

/// When a popup comes back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Show {
    /// Not again once closed or done.
    Once,
    /// At every moment.
    EveryTime,
    /// Not again on the tenant's day it was closed.
    Daily,
    /// Until `done` is set or the condition stops holding.
    UntilDone,
}

/// The moment a client says it is at. It only chooses among the popups already meant for the caller.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(try_from = "MomentDecl")]
pub enum Moment {
    SignIn,
    /// A page is opened.
    Page(String),
    /// A command (`<entity>.<command>`) succeeded.
    After(String),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum MomentDecl {
    Name(String),
    Page(PageDecl),
    After(AfterDecl),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageDecl {
    page: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AfterDecl {
    after: String,
}

impl TryFrom<MomentDecl> for Moment {
    type Error = String;
    fn try_from(d: MomentDecl) -> Result<Self, String> {
        match d {
            MomentDecl::Name(n) if n == "sign_in" => Ok(Moment::SignIn),
            MomentDecl::Name(n) => Err(format!("{n} is no moment (sign_in, page, after)")),
            MomentDecl::Page(p) => Ok(Moment::Page(p.page)),
            MomentDecl::After(a) => Ok(Moment::After(a.after)),
        }
    }
}

impl Moment {
    /// The moment as a request names it: `sign_in`, `page:<route>` or `after:<entity>.<command>`.
    pub fn parse(s: &str) -> Option<Self> {
        match s.split_once(':') {
            None if s == "sign_in" => Some(Moment::SignIn),
            Some(("page", p)) if !p.is_empty() => Some(Moment::Page(p.into())),
            Some(("after", c)) if !c.is_empty() => Some(Moment::After(c.into())),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CountDecl {
    pub entity: String,
    /// A typed list filter (docs/filters.md).
    pub filter: Option<Json>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Snooze {
    pub hours: u32,
    pub max: u32,
}

/// One button: exactly one of `route`, `acknowledge` (sets `done`) and `close`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PopupAction {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub acknowledge: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub close: bool,
    /// An i18n key; a close button may leave it to the renderer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

fn first() -> u32 {
    1
}
fn middle() -> u8 {
    50
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Popup {
    pub id: String,
    /// Raised to ask everyone again.
    #[serde(default = "first")]
    pub revision: u32,
    #[serde(rename = "as")]
    pub shape: Shape,
    #[serde(default)]
    pub blocking: bool,
    /// 0 to 100, higher first.
    #[serde(default = "middle")]
    pub priority: u8,
    pub on: Vec<Moment>,
    /// Any of them must hold. The caller's roles; `platform` is the client's word and only picks a presentation.
    #[serde(rename = "for")]
    pub audience: Vec<AppliesWhen>,
    #[serde(default)]
    pub counts: BTreeMap<String, CountDecl>,
    /// CEL over `person`, `counts`, `now` and `today`; one that fails counts as false.
    pub when: Option<String>,
    /// First and last day, in the tenant's time zone.
    pub from: Option<NaiveDate>,
    pub until: Option<NaiveDate>,
    pub show: Show,
    pub snooze: Option<Snooze>,
    pub title: String,
    pub text: Option<String>,
    #[serde(default)]
    pub actions: Vec<PopupAction>,
    /// In a tenant's popup only (a pack knows no ids): the caller belongs to one of these org units or to a unit under
    /// it. It narrows `for`, never widens it.
    #[serde(default)]
    pub units: Vec<Uuid>,
    /// In a tenant's popup only: the caller is one of these people. It narrows `for` too.
    #[serde(default)]
    pub people: Vec<Uuid>,
    /// A tenant may not switch it off.
    #[serde(default)]
    pub locked: bool,
}

impl Popup {
    /// The pages this popup's own buttons lead to: a blocking one is not shown there.
    pub fn leads_to(&self, route: &str) -> bool {
        self.actions
            .iter()
            .any(|a| a.route.as_deref() == Some(route))
    }

    /// The fields of `person` the condition reads.
    pub fn person_reads(&self) -> BTreeSet<String> {
        self.when
            .as_deref()
            .map(|w| cel::selected(w, "person"))
            .unwrap_or_default()
    }
}

/// The `{name}` placeholders of a text.
pub fn placeholders(text: &str) -> BTreeSet<String> {
    text.split('{')
        .skip(1)
        .filter_map(|p| p.split_once('}').map(|(n, _)| n.to_string()))
        .collect()
}

/// Every field a typed filter names.
fn filter_fields(f: &Json, out: &mut BTreeSet<String>) {
    match f {
        Json::Object(o) => {
            if let Some(Json::String(n)) = o.get("field") {
                out.insert(n.clone());
            }
            o.values().for_each(|v| filter_fields(v, out));
        }
        Json::Array(a) => a.iter().for_each(|v| filter_fields(v, out)),
        _ => {}
    }
}

/// A pack's own route, or a page of the app (`page.<id>`): the app's configuration is not the server's, so its
/// validator knows whether that page exists.
fn route(m: &Manifest, r: &str) -> Result<(), String> {
    let page = r.strip_prefix("page.").is_some_and(|p| {
        !p.is_empty()
            && p.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
    });
    if page || m.ui.routes.contains_key(r) {
        Ok(())
    } else {
        Err(format!("unknown route {r}"))
    }
}

fn command(m: &Manifest, c: &str) -> Result<(), String> {
    let known = c.split_once('.').is_some_and(|(e, n)| {
        m.blueprint(e)
            .is_some_and(|b| ["create", "update"].contains(&n) || b.commands.contains_key(n))
    });
    if known {
        Ok(())
    } else {
        Err(format!("unknown command {c}"))
    }
}

/// A popup reads what the person themself may read of their own record: an internal field their `self_view` does not
/// show would hide the popup from them without a word (ADR 004, ADR 036).
fn own_field(b: &Blueprint, f: &str) -> Result<(), String> {
    if b.field(f).is_none() {
        return Err(format!("person.{f} is no field of the person"));
    }
    let hidden = b.access.as_ref().is_some_and(|a| {
        let own = a
            .self_view
            .as_ref()
            .is_some_and(|v| v.fields.iter().any(|x| x == f));
        !own && a.internal.iter().any(|x| x == f)
    });
    if hidden {
        return Err(format!(
            "person.{f} is internal: the person does not read it"
        ));
    }
    Ok(())
}

fn condition(m: &Manifest, p: &Popup, person: Option<&Blueprint>) -> Result<(), String> {
    let Some(src) = &p.when else { return Ok(()) };
    // Before anything parses it: a tenant writes one too.
    let max = m.limit(ConfigKey("popups.condition_max_length"))?;
    cel::bounded(src, max).map_err(|e| format!("when: {e}"))?;
    if cel::used_whole(src, "person") {
        return Err(
            "when: person is read as person.<field>, or the condition does not parse".into(),
        );
    }
    if let Some(b) = person {
        for f in p.person_reads() {
            own_field(b, &f).map_err(|e| format!("when: {e}"))?;
        }
    }
    let counts = p.counts.keys().map(|k| (k.clone(), cel::Ty::Int)).collect();
    let mut env = cel::Env::from([
        ("counts".into(), cel::Ty::Object("counts".into(), counts)),
        ("now".into(), cel::Ty::Timestamp),
        ("today".into(), cel::Ty::String),
    ]);
    if let Some(b) = person {
        env.insert("person".into(), cel::record_ty("person", b));
    }
    cel::check_bool(src, &env).map_err(|e| format!("when: {e}"))
}

fn check_counts(m: &Manifest, p: &Popup) -> Result<(), String> {
    let max = m.limit(ConfigKey("popups.counts_max"))?;
    if p.counts.len() > max {
        return Err(format!("more than {max} counts"));
    }
    for (name, c) in &p.counts {
        let b = m
            .blueprint(&c.entity)
            .filter(|b| b.generic_api)
            .ok_or_else(|| format!("counts.{name}: {} is not a list of the API", c.entity))?;
        let mut fields = BTreeSet::new();
        if let Some(f) = &c.filter {
            filter_fields(f, &mut fields);
        }
        if let Some(f) = fields
            .iter()
            .find(|f| !b.list.filter.contains(f) && !b.list.search.contains(f))
        {
            return Err(format!("counts.{name}: {f} is no filter of {}", c.entity));
        }
    }
    Ok(())
}

fn check_actions(m: &Manifest, p: &Popup) -> Result<(), String> {
    for a in &p.actions {
        let kinds =
            usize::from(a.route.is_some()) + usize::from(a.acknowledge) + usize::from(a.close);
        if kinds != 1 {
            return Err("an action does exactly one thing".into());
        }
        if a.label.is_none() && !a.close {
            return Err("an action needs its label".into());
        }
        if let Some(r) = &a.route {
            route(m, r)?;
        }
    }
    let acknowledged = p.actions.iter().any(|a| a.acknowledge);
    if p.blocking {
        let resolved = p.when.is_some() && p.actions.iter().any(|a| a.route.is_some());
        if !acknowledged && !resolved {
            return Err(
                "a blocking popup needs a way out: acknowledge, or a route where `when` stops holding"
                    .into(),
            );
        }
        if p.shape == Shape::Banner {
            return Err("a banner cannot block".into());
        }
        if p.snooze.is_some() || p.actions.iter().any(|a| a.close) {
            return Err("a blocking popup cannot be dismissed or put off".into());
        }
        // Taken, its action must end it: this one would come back at once, for ever.
        if p.show == Show::EveryTime {
            return Err("a blocking popup ends by its action: not every_time".into());
        }
    }
    if p.show == Show::UntilDone && !acknowledged && p.when.is_none() {
        return Err("until_done needs acknowledge or a condition that stops holding".into());
    }
    Ok(())
}

/// Checks one popup against the pack, except its texts (a tenant's are in its own document).
pub fn check_one(m: &Manifest, p: &Popup) -> Result<(), String> {
    let id_ok = !p.id.is_empty()
        && p.id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_');
    if !id_ok {
        return Err("an id is lowercase letters, digits and _".into());
    }
    if p.revision == 0 || p.priority > 100 {
        return Err("revision starts at 1, priority goes from 0 to 100".into());
    }
    if p.on.is_empty() || p.audience.is_empty() {
        return Err("needs a moment (`on`) and an audience (`for`)".into());
    }
    for o in &p.on {
        match o {
            Moment::SignIn => {}
            Moment::Page(r) => route(m, r)?,
            Moment::After(c) => command(m, c)?,
        }
    }
    for w in &p.audience {
        if let Some((d, _)) = w
            .conditions()
            .find(|(d, _)| !matches!(d, Dimension::Audience | Dimension::Platform))
        {
            return Err(format!("for: {} is the client's word", d.as_str()));
        }
        if !w.conditions().any(|(d, _)| d == Dimension::Audience) {
            return Err("for: each entry names a role".into());
        }
        m.targets.check(w, Audiences::Roles)?;
    }
    if let (Some(f), Some(u)) = (p.from, p.until)
        && u < f
    {
        return Err("until is before from".into());
    }
    if p.snooze.is_some_and(|s| s.hours == 0 || s.max == 0) {
        return Err("a snooze has hours and a max above 0".into());
    }
    let person = m.popups.person.as_deref().and_then(|e| m.blueprint(e));
    check_counts(m, p)?;
    condition(m, p, person)?;
    check_actions(m, p)
}

/// The names a text of `p` may hold: its counts and the person's fields.
pub fn check_text(m: &Manifest, p: &Popup, text: &str) -> Result<(), String> {
    let person = m.popups.person.as_deref().and_then(|e| m.blueprint(e));
    for n in placeholders(text) {
        if p.counts.contains_key(&n) {
            continue;
        }
        let known = person.filter(|b| b.field(&n).is_some());
        let b = known.ok_or(format!(
            "{{{n}}} is neither a count nor a field of the person"
        ))?;
        own_field(b, &n)?;
    }
    Ok(())
}

/// Every i18n key a popup shows.
pub fn keys(p: &Popup) -> impl Iterator<Item = &String> {
    std::iter::once(&p.title)
        .chain(&p.text)
        .chain(p.actions.iter().filter_map(|a| a.label.as_ref()))
}

/// Checks the pack's `popups.yaml` (ADR 036).
pub(crate) fn check(m: &Manifest) -> Result<(), ManifestError> {
    let f = &m.popups;
    let refuse = |e: String| crate::err("popups.yaml", e);
    if let Some(e) = &f.person {
        let b = m
            .blueprint(e)
            .filter(|b| b.generic_api)
            .ok_or_else(|| refuse(format!("person: unknown entity {e}")))?;
        let own = |a: &crate::model::AccessDecl| a.self_view.is_some() || a.self_update.is_some();
        if !b.access.as_ref().is_some_and(own) {
            return Err(refuse(format!(
                "person: {e} has no self_view or self_update, so nobody's own record"
            )));
        }
    }
    let max = m.limit(ConfigKey("popups.declared_max")).map_err(refuse)?;
    if f.popups.len() > max {
        return Err(refuse(format!("more than {max} popups")));
    }
    let mut ids = BTreeSet::new();
    for p in &f.popups {
        let at = |e: String| refuse(format!("{}: {e}", p.id));
        if !ids.insert(&p.id) {
            return Err(at("declared twice".into()));
        }
        if !p.units.is_empty() || !p.people.is_empty() {
            return Err(at("units and people are for a tenant's popup".into()));
        }
        check_one(m, p).map_err(at)?;
        for k in keys(p) {
            let langs = std::iter::once(&m.labels).chain(m.translations.values());
            if !m.labels.contains_key(k) {
                return Err(at(format!("no text for {k}")));
            }
            for t in langs.filter_map(|l| l.get(k)) {
                check_text(m, p, t).map_err(at)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Sources, tutoring_sources};

    const FILE: &str = "format: popups/1
person: individual
popups:
  - id: to_complete
    as: dialog
    on: [sign_in, { page: route.sessions }, { after: occurrence.cancel }]
    for: [{ audience: tutor }, { audience: coordinator, platform: web }]
    counts: { open: { entity: occurrence, filter: { field: status, op: eq, value: to_complete } } }
    when: \"counts.open > 0 && person.status == 'active'\"
    from: 2026-09-01
    until: 2026-12-31
    show: until_done
    snooze: { hours: 24, max: 3 }
    title: popup.test.title
    actions: [{ route: route.sessions, label: popup.test.go }, { close: true }]
  - id: rules
    as: screen
    blocking: true
    on: [sign_in]
    for: [{ audience: tutor }]
    show: until_done
    title: popup.test.title2
    actions: [{ acknowledge: true, label: popup.test.go }]
";
    const TEXTS: &str = "popup.test.title: \"{first_name}, {open} to complete\"\npopup.test.title2: Rules\npopup.test.go: Open\n";

    fn load(file: &str, texts: &str) -> Result<Manifest, ManifestError> {
        let en = tutoring_sources()
            .files
            .iter()
            .find(|(p, _)| *p == "packs/tutoring/i18n/en.yaml")
            .map(|(_, t)| format!("{}\n{texts}", t.trim_end()))
            .unwrap();
        let mut files: Vec<(&str, &str)> = tutoring_sources()
            .files
            .into_iter()
            .filter(|(p, _)| *p != "packs/tutoring/i18n/en.yaml" && !p.ends_with("popups.yaml"))
            .collect();
        files.push(("packs/tutoring/i18n/en.yaml", &en));
        files.push(("packs/tutoring/popups.yaml", file));
        Manifest::from_sources(&Sources { files })
    }

    #[test]
    fn popups_are_checked_at_load() {
        let m = load(FILE, TEXTS).expect("the popups load");
        let p = &m.popups.popups[0];
        assert_eq!((p.revision, p.priority, p.blocking), (1, 50, false));
        assert_eq!(p.on[1], Moment::parse("page:route.sessions").unwrap());
        assert_eq!(p.on[2], Moment::parse("after:occurrence.cancel").unwrap());
        assert!(p.leads_to("route.sessions") && !p.leads_to("route.learners"));
        assert!(Moment::parse("page:").is_none() && Moment::parse("other").is_none());
        let long = format!("counts.open > {}1", "0".repeat(500));
        let many: String = ["a", "b", "c"]
            .map(|n| format!("{n}: {{ entity: occurrence }}, "))
            .concat();
        let many = format!("counts: {{ {many}open:");
        for (from, to, why) in [
            (
                "page: route.sessions",
                "page: route.nowhere",
                "unknown route",
            ),
            (
                "route: route.sessions",
                "route: \"https://x.test\"",
                "unknown route",
            ),
            (
                "after: occurrence.cancel",
                "after: occurrence.fly",
                "unknown command",
            ),
            (
                "for: [{ audience: tutor }, ",
                "for: [{ audience: pilot }, ",
                "unknown_target",
            ),
            ("platform: web", "org_unit: x", "client's word"),
            (
                "{ audience: coordinator, platform: web }",
                "{ platform: web }",
                "names a role",
            ),
            ("entity: occurrence", "entity: nothing", "not a list"),
            ("field: status, op", "field: nowhere, op", "no filter of"),
            ("counts.open > 0", "counts.closed > 0", "when:"),
            ("person.status ==", "person.nowhere ==", "when:"),
            ("person.status ==", "person.notes ==", "is internal"),
            ("person.status ==", "record.status ==", "when:"),
            ("person.status ==", "person['notes'] ==", "read as person"),
            ("person.status ==", "[person][0].notes ==", "read as person"),
            (
                "person.status ==",
                "{'a': person}.a.notes ==",
                "read as person",
            ),
            ("until: 2026-12-31", "until: 2026-08-31", "before from"),
            ("hours: 24", "hours: 0", "snooze"),
            ("id: rules", "id: to_complete", "declared twice"),
            ("id: rules", "id: tenant.rules", "an id is"),
            ("acknowledge: true, label", "close: true, label", "way out"),
            ("as: screen", "as: banner", "cannot block"),
            (
                "title: popup.test.title2",
                "snooze: { hours: 1, max: 1 }\n    title: popup.test.title2",
                "put off",
            ),
            (
                "title: popup.test.title2",
                "title: popup.test.none",
                "no text",
            ),
            ("person: individual", "person: nobody", "unknown entity"),
            (
                "person: individual",
                "person: occurrence",
                "nobody's own record",
            ),
            ("on: [sign_in]", "on: []", "needs a moment"),
            ("id: rules", "id: rules\n    revision: 0", "revision starts"),
            (
                "id: rules",
                "id: rules\n    priority: 101",
                "revision starts",
            ),
            ("hours: 24, max: 3", "hours: 24, max: 0", "a snooze has"),
            (
                "{ close: true }",
                "{ close: true, acknowledge: true }",
                "exactly one thing",
            ),
            (
                "{ acknowledge: true, label: popup.test.go }",
                "{ acknowledge: true }",
                "needs its label",
            ),
            (
                "when: \"counts.open > 0 && person.status == 'active'\"\n    ",
                "",
                "until_done needs",
            ),
            ("counts.open > 0", long.as_str(), "longer than"),
            ("counts: { open:", many.as_str(), "more than 3 counts"),
            (
                "[{ acknowledge: true, label: popup.test.go }",
                "[{ close: true }, { acknowledge: true, label: popup.test.go }",
                "dismissed",
            ),
            ("on: [sign_in]", "on: [idle]", "no moment"),
            ("as: screen", "as: screen\n    colour: red", "unknown field"),
        ] {
            assert!(FILE.contains(from), "{from}");
            match load(&FILE.replacen(from, to, 1), TEXTS) {
                Ok(_) => panic!("POPUP LOAD: no refusal: {from} -> {to}"),
                Err(e) => assert!(e.message.contains(why), "{from} -> {to}: {}", e.message),
            }
        }
        let more: String = (0..100)
            .map(|i| {
                format!("  - {{ id: p{i}, as: banner, on: [sign_in], for: [{{ audience: tutor }}], show: once, title: popup.test.go }}\n")
            })
            .collect();
        match load(&format!("{FILE}{more}"), TEXTS) {
            Ok(_) => panic!("POPUP LOAD: no refusal: 102 popups"),
            Err(e) => assert!(e.message.contains("more than 100 popups"), "{}", e.message),
        }
        let e = load(FILE, &TEXTS.replace("{open}", "{secret}"))
            .err()
            .map(|e| e.message)
            .unwrap_or_default();
        assert!(e.contains("{secret} is neither"), "POPUP TEXT: {e}");
        let e = load(FILE, &TEXTS.replace("{first_name}", "{notes}"))
            .err()
            .map(|e| e.message)
            .unwrap_or_default();
        assert!(e.contains("person.notes is internal"), "POPUP TEXT: {e}");
    }
}
