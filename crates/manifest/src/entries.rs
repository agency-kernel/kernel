//! One message in one file, `packs/<pack>/messaging.d/<id>.yaml`: its rule, who gets it, on which channels, and its
//! texts in each language. [`expand`] writes it out as what the rest of the platform reads (an automation, its
//! templates, their labels), so an entry has no rule of its own: every check of those applies to it.
use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_yaml_ng::{Mapping, Value as Y};

use crate::validate::placeholders;
use crate::{
    Action, AutomationDecl, AutomationsFile, Blueprint, ManifestError, MessagingFile, Notify,
    RecipientSet, TemplateDecl, VarType, Variant, err, i18n,
};

const FORMAT: &str = "message/1";
/// Channels that reach a person's own contact point: a child's is their family's.
const CONTACT: [&str; 2] = ["email", "sms"];

/// By language.
type Texts = BTreeMap<String, String>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    format: String,
    /// The file's name; an older version, kept until its jobs have run, is in `<id>.v<version>.yaml`.
    id: String,
    version: i64,
    /// What staff read as the name of the rule, and of a message that has no `name`. An older version has the names and
    /// the texts of the one in use, and none of its own.
    #[serde(default)]
    name: Option<Texts>,
    run_as: String,
    trigger: Y,
    /// The other fields of an automation, as it has them (`when`, `mode`, `settings`...).
    #[serde(default)]
    rule: Mapping,
    /// What every message of `send` has unless it says otherwise: fields of a step. Of `payload`, `names` and
    /// `settings`, a message takes the variables its text uses.
    #[serde(default)]
    each: Mapping,
    send: Vec<Send>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Send {
    id: String,
    /// Audiences of the record (`messaging.yaml`).
    to: Vec<String>,
    /// On which it goes out as shipped.
    #[serde(default)]
    channels: Vec<String>,
    /// On which it goes out once an agency asks.
    #[serde(default)]
    offered: Vec<String>,
    /// Its key in the agency's settings; `message.<entry>.<id>` when it has none. Without `text`, one declared elsewhere.
    #[serde(default)]
    template: Option<String>,
    #[serde(default)]
    name: Option<Texts>,
    #[serde(default)]
    text: Option<Texts>,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    shows: Vec<String>,
    /// The other fields of a step.
    #[serde(default)]
    step: Mapping,
}

impl Send {
    fn template(&self, entry: &str) -> String {
        let own = || format!("message.{entry}.{}", self.id);
        self.template.clone().unwrap_or_else(own)
    }
}

#[derive(Default)]
pub(crate) struct Seen {
    /// By template, the variables its words use.
    words: BTreeMap<String, BTreeSet<String>>,
    /// The audiences messages go to, by entity and name.
    used: BTreeSet<(String, String)>,
}

fn declared(t: &TemplateDecl) -> (String, BTreeSet<String>) {
    (t.key.clone(), t.variables.keys().cloned().collect())
}

/// The parts of a manifest entries add to.
pub(crate) struct Into<'a> {
    pub messaging: &'a mut MessagingFile,
    pub automations: &'a mut AutomationsFile,
    pub labels: &'a mut BTreeMap<String, String>,
    pub translations: &'a mut BTreeMap<String, BTreeMap<String, String>>,
    pub seen: Seen,
    /// The type a field of an entity gives a variable.
    pub field: &'a dyn Fn(&str, &str) -> Option<VarType>,
}

/// Adds the entries of `files` (path, text), in order.
pub(crate) fn expand(files: &[(&str, &str)], into: &mut Into<'_>) -> Result<(), ManifestError> {
    let mut entries = vec![];
    // The variables each template's words use: a message may name one that another file declares, in any order.
    into.seen.words = into.messaging.templates.iter().map(declared).collect();
    for (path, text) in files {
        let e: Entry = crate::yaml(path, text)?;
        for s in &e.send {
            let Some(texts) = &s.text else { continue };
            let uses = texts.values().flat_map(|t| placeholders(t)).collect();
            let template = s.template(&e.id);
            if into.seen.words.insert(template.clone(), uses).is_some() {
                return Err(err(path, format!("template {template} is declared twice")));
            }
        }
        entries.push((*path, e));
    }
    for (path, e) in entries {
        one(path, e, into).map_err(|m| err(path, m))?;
    }
    for (entity, named) in &into.messaging.audiences {
        if let Some(a) = named
            .keys()
            .find(|a| !into.seen.used.contains(&(entity.clone(), (*a).clone())))
        {
            let m = format!("audience {a} of {entity} is used by no message");
            return Err(err("messaging.yaml", m));
        }
    }
    Ok(())
}

fn one(path: &str, e: Entry, into: &mut Into<'_>) -> Result<(), String> {
    if e.format != FORMAT {
        return Err(format!("format {}", e.format));
    }
    let file = match e.name {
        Some(_) => format!("{}.yaml", e.id),
        None => format!("{}.v{}.yaml", e.id, e.version),
    };
    if !path.ends_with(&format!("/{file}")) {
        return Err(format!("message {} is in {file}", e.id));
    }
    let label = format!("automation.{}", e.id);
    let mut rule = e.rule;
    for (key, value) in [
        ("id", Y::from(e.id.as_str())),
        ("version", Y::from(e.version)),
        ("label", Y::from(label.as_str())),
        ("run_as", Y::from(e.run_as.as_str())),
        ("trigger", e.trigger),
        ("actions", Y::Sequence(vec![])),
    ] {
        if rule.insert(key.into(), value).is_some() {
            return Err(format!("rule: {key} is not set there"));
        }
    }
    let mut rule: AutomationDecl =
        serde_yaml_ng::from_value(Y::Mapping(rule)).map_err(|x| x.to_string())?;
    let entity = rule.trigger.entity().to_string();
    if let Some(name) = &e.name {
        add(into, path, &label, name)?;
    }
    for s in e.send {
        let at = s.id.clone();
        let n = send(path, &e.id, e.name.as_ref(), &entity, &e.each, s, into);
        let n = n.map_err(|m| format!("send {at}: {m}"))?;
        rule.actions.push(Action::Notify(Box::new(n)));
    }
    into.automations.automations.push(rule);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn send(
    path: &str,
    entry: &str,
    entry_name: Option<&Texts>,
    entity: &str,
    each: &Mapping,
    s: Send,
    into: &mut Into<'_>,
) -> Result<Notify, String> {
    let recipients = audiences(entity, &s, into)?;
    let template = s.template(entry);
    let mut on = s.channels.iter().chain(&s.offered);
    let channel = on.next().ok_or("it goes out on no channel")?.clone();
    let also: Vec<String> = on.cloned().collect();

    let mut step = s.step;
    for (key, value) in each {
        match (step.get_mut(key), value) {
            (Some(Y::Mapping(own)), Y::Mapping(all)) => {
                for (k, v) in all {
                    own.entry(k.clone()).or_insert_with(|| v.clone());
                }
            }
            (Some(_), _) => {}
            (None, _) => {
                step.insert(key.clone(), value.clone());
            }
        }
    }
    for (key, value) in [
        ("id", &s.id),
        ("channel", &channel),
        ("template", &template),
    ] {
        if step.insert(key.into(), Y::from(value.as_str())).is_some() {
            return Err(format!("{key} is not set in `step` or `each`"));
        }
    }
    for key in ["to", "recipients", "also", "offered"] {
        if step.contains_key(key) {
            return Err(format!("{key} is not set in `step` or `each`"));
        }
    }
    let mut n: Notify = serde_yaml_ng::from_value(Y::Mapping(step)).map_err(|x| x.to_string())?;
    (n.recipients, n.also, n.offered) = (recipients, also, s.offered);

    let uses = into.seen.words.get(&template).cloned();
    let uses = uses.ok_or_else(|| format!("template {template} has no text"))?;
    keep(&mut n, &uses);
    let Some(texts) = &s.text else { return Ok(n) };
    let label = template.replacen("message.", "message_name.", 1);
    let name = s.name.as_ref().or(entry_name);
    add(
        into,
        path,
        &label,
        name.ok_or("an older version has no texts of its own")?,
    )?;
    add(into, path, &template, texts)?;
    let variables = variables(entity, &n, &uses, into)?;
    into.messaging.templates.push(TemplateDecl {
        key: template.clone(),
        label: Some(label),
        required: s.required,
        variables,
        shows: s.shows,
        variants: vec![Variant {
            id: "default".into(),
            applies_when: Default::default(),
            text: template,
        }],
    });
    Ok(n)
}

/// Leaves the step only the variables its text uses.
fn keep(n: &mut Notify, uses: &BTreeSet<String>) {
    for vars in [&mut n.payload, &mut n.names, &mut n.settings] {
        vars.retain(|v, _| uses.contains(v));
    }
}

fn audiences(entity: &str, s: &Send, into: &mut Into<'_>) -> Result<Vec<RecipientSet>, String> {
    let mut out = vec![];
    for name in &s.to {
        let sets = into
            .messaging
            .audiences
            .get(entity)
            .and_then(|a| a.get(name));
        let sets = sets.ok_or_else(|| format!("{entity} has no audience {name}"))?;
        out.extend(sets.iter().cloned());
        into.seen.used.insert((entity.to_string(), name.clone()));
    }
    // Someone with guardians is written to through them (`family_of`), never at an address of their own beside theirs.
    let contact = |c: &&String| CONTACT.contains(&c.as_str());
    if let Some(c) = s.channels.iter().chain(&s.offered).find(contact) {
        let child = |set: &RecipientSet| match set {
            RecipientSet::GuardiansOf(f) if out.contains(&RecipientSet::Field(f.clone())) => {
                Some(f.clone())
            }
            _ => None,
        };
        if let Some(f) = out.iter().find_map(child) {
            return Err(format!(
                "{c} would reach {f} beside their guardians: use family_of"
            ));
        }
    }
    Ok(out)
}

/// The types of what the step gives its text.
fn variables(
    entity: &str,
    n: &Notify,
    uses: &BTreeSet<String>,
    into: &Into<'_>,
) -> Result<BTreeMap<String, VarType>, String> {
    let mut out = BTreeMap::new();
    for (var, field) in &n.payload {
        let ty = (into.field)(entity, field);
        let ty = ty.ok_or_else(|| format!("payload {var}: {field} gives no variable"))?;
        out.insert(var.clone(), ty);
    }
    for var in n.names.keys().chain(n.settings.keys()) {
        if out.insert(var.clone(), VarType::Text).is_some() {
            return Err(format!("{var} is given twice"));
        }
    }
    let mut left = uses.iter().filter(|v| !out.contains_key(*v));
    let link = left.next().cloned();
    if let Some(other) = left.next() {
        return Err(format!("nothing gives {{{other}}}"));
    }
    match (link, &n.link) {
        (None, _) => {}
        (Some(var), Some(_)) => {
            out.insert(var, VarType::Link);
        }
        (Some(var), None) => return Err(format!("nothing gives {{{var}}}")),
    }
    Ok(out)
}

fn add(into: &mut Into<'_>, path: &str, key: &str, texts: &Texts) -> Result<(), String> {
    if !texts.contains_key(i18n::ENGLISH) {
        return Err(format!("{key} has no text in English"));
    }
    for (lang, text) in texts {
        if !i18n::is_language_tag(lang) {
            return Err(format!("{key}: {lang} is no language"));
        }
        let table = match lang.as_str() {
            i18n::ENGLISH => &mut *into.labels,
            _ => into.translations.entry(lang.clone()).or_default(),
        };
        let one = BTreeMap::from([(key.to_string(), text.clone())]);
        i18n::add(table, path, one).map_err(|e| e.message)?;
    }
    Ok(())
}

/// The variable a payload's `field` or `<relation>.<field>` of `entity` gives.
pub(crate) fn variable(all: &[Blueprint], entity: &str, field: &str) -> Option<VarType> {
    let of = |e: &str| all.iter().find(|b| b.entity == e);
    let b = of(entity)?;
    let (b, field) = match field.split_once('.') {
        Some((parent, field)) => (of(&b.relations.get(parent)?.entity)?, field),
        None => (b, field),
    };
    VarType::of(b.field(field)?.ty)
}
