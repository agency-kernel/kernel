//! Pack manifests (ADR 011, 018, 019, 024): blueprints (entities, fields, lifecycles with causes, derived statuses,
//! timers, access attributes), the config registry, pack config overlays, reason codes and translations.
//!
//! The kernel compiles blueprints into its table catalog and generates migrations from them; modules read the
//! lifecycle, derived rules and timers. Nothing here touches a database. Loading validates everything it can
//! without a tenant: unknown states and causes, unparseable CEL, missing labels, config values of the wrong type or
//! scope, undeclared reason codes are all load errors.
pub mod action_inputs;
pub mod ai_features;
mod automation_tuning;
mod below;
pub mod calendar;
pub mod cel;
mod config_unit;
pub mod connections;
pub mod content;
mod counting;
pub mod crm;
mod entries;
pub mod erase;
pub mod expr;
mod facts;
pub mod fanout;
pub mod follows;
pub mod form_rules;
pub mod form_rules_agency;
pub mod form_rules_inputs;
pub mod grants;
pub mod i18n;
pub mod look;
pub mod matching;
mod member_of;
mod model;
pub mod modules;
pub mod onboarding;
mod pack_files;
mod pack_folders;
pub mod packs;
pub mod popups;
mod read_model;
mod recipients;
pub mod registry_ui;
mod related;
mod sources;
mod sources_fill;
pub mod targets;
pub mod tenant_fields;
pub mod theme;
pub mod training;
mod tree;
pub mod ui;
pub mod usage;
mod validate;
mod variants;
mod visible;
pub use validate::{
    CEL_WORDS, CLOSURES, FORMATS, KERNEL_COLUMNS, KERNEL_TABLES, LOCKED, REF_TYPES, VERSION,
    base_type, cel_parses, column_type, format_pattern, kept_word, placeholders,
};

use std::collections::BTreeMap;

pub use ai_features::AiFeature;
pub use calendar::{CalendarFile, JoinedPeople, TakesPart};
pub use connections::ConnectionKind;
pub use content::ContentFile;
pub use crm::{CrmField, CrmLeft, CrmPeople};
pub use model::*;
pub use modules::{Binding, Module, ModuleRefusal, Needs, Provides, RouteDecl, in_range};
pub use packs::{LoadedPack, PackOrigin, load_candidates, load_packs};
pub use sources::{Connector, DependsDecl, ROLES, SearchDecl, SourceDecl, WhenEmpty};
pub use sources_fill::{DISPLAY, FillDecl, writable};
pub use targets::TargetedValue;
pub use training::{Among, TrainingPeople};
pub use variants::opened_by;

/// The key whose choices are the pack's messages.
const PROVIDER_TEMPLATES: &str = "email.provider_templates";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("manifest {file}: {message}")]
pub struct ManifestError {
    pub file: String,
    pub message: String,
}

pub(crate) fn err(file: &str, message: impl Into<String>) -> ManifestError {
    ManifestError {
        file: file.to_string(),
        message: message.into(),
    }
}

/// The sources of one pack plus the core files, as (relative path, text).
pub struct Sources<'a> {
    pub files: Vec<(&'a str, &'a str)>,
}

fn yaml<T: serde::de::DeserializeOwned>(file: &str, text: &str) -> Result<T, ManifestError> {
    serde_yaml_ng::from_str(text).map_err(|e| err(file, e.to_string()))
}

impl Manifest {
    /// Parses and validates a pack from its files. Paths decide what a file is: `packs/core/config-registry.yaml`,
    /// `packs/core/config-registry.ui.yaml` and its help texts `packs/core/i18n/registry.<lang>.yaml` (ADR 029),
    /// `packs/core/reasons.yaml`, `packs/core/connections.yaml` (ADR 037), `packs/core/ai-features.yaml`, `packs/core/i18n/<lang>.yaml`, `packs/<pack>/pack.yaml`,
    /// `packs/<pack>/blueprints/<entity>.yaml`, `packs/<pack>/config.yaml`, `packs/<pack>/i18n/<lang>.yaml`,
    /// `packs/<pack>/access/policies.cedar` (then `access/policies.d/*.cedar`, joined by `join_policies`, and the permits of `access/grants.d/*.yaml`, `grants`),
    /// `packs/<pack>/messaging.yaml`, `packs/<pack>/messaging.d/<message>.yaml`, `packs/<pack>/targets.yaml`,
    /// `packs/<pack>/ui/screens.yaml`, `packs/<pack>/ui/overlays.yaml`, `packs/<pack>/ui/pages/<page>.yaml`,
    /// `packs/<pack>/modules/<id>.yaml`, `packs/<pack>/matching.yaml`, `packs/<pack>/metrics.yaml`,
    /// `packs/<pack>/onboarding.yaml`, `packs/<pack>/popups.yaml`, `packs/<pack>/calendar.yaml`, `packs/<pack>/crm.yaml`,
    /// `packs/<pack>/training.yaml`, `packs/<pack>/content.yaml`. Beside the shared files, their folders
    /// (`pack_folders`): `automations.d/`, `messaging.d/`, `packs/core/reasons.d/` and `i18n/<language>/`.
    pub fn from_sources(src: &Sources<'_>) -> Result<Self, ManifestError> {
        let mut pack: Option<PackFile> = None;
        let mut blueprints = BTreeMap::new();
        let mut registry: Option<RegistryFile> = None;
        let mut reasons: Option<ReasonsFile> = None;
        let mut connection_kinds: Option<connections::ConnectionsFile> = None;
        let mut ai: Option<ai_features::AiFeaturesFile> = None;
        let mut registry_ui: Option<registry_ui::RegistryUi> = None;
        let mut overlay: Option<OverlayFile> = None;
        let mut labels: BTreeMap<String, String> = BTreeMap::new();
        let mut translations: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        let mut policies = String::new();
        let mut policy_blocks: BTreeMap<String, String> = BTreeMap::new();
        let mut grant_files: BTreeMap<String, grants::GrantsFile> = BTreeMap::new();
        let mut offer_files: BTreeMap<String, grants::OffersFile> = BTreeMap::new();
        let mut schemas = BTreeMap::new();
        let mut messaging: Option<MessagingFile> = None;
        let mut entries = vec![];
        let mut modules: BTreeMap<String, Module> = BTreeMap::new();
        let mut automations: Option<AutomationsFile> = None;
        let mut matching = MatchingFile::default();
        let mut metrics = MetricsFile::default();
        let mut onboarding = OnboardingFile::default();
        let mut popups = popups::PopupsFile::default();
        let mut crm: Option<crm::CrmFile> = None;
        let mut trained: Option<training::TrainingFile> = None;
        let mut content: Option<ContentFile> = None;
        let mut calendar: Option<CalendarFile> = None;
        let mut targeting = targets::Sources::default();
        let mut automations_d = pack_folders::Folder::new();
        let mut messaging_d = pack_folders::Folder::new();
        let mut reasons_d = pack_folders::Folder::new();
        for (path, text) in &src.files {
            let parts: Vec<&str> = path.split('/').collect();
            match parts.as_slice() {
                ["packs", "core", "config-registry.yaml"] => registry = Some(yaml(path, text)?),
                ["packs", "core", "reasons.yaml"] => reasons = Some(yaml(path, text)?),
                ["packs", "core", "reasons.d", f] => {
                    pack_folders::add(&mut reasons_d, path, f, text)?
                }
                // One folder per language beside `<language>.yaml`, core or pack: its files' labels join that language.
                ["packs", _, "i18n", lang, f] => {
                    let lang = Some(*lang)
                        .filter(|l| i18n::is_language_tag(l) && f.ends_with(".yaml"))
                        .ok_or_else(|| {
                            err(
                                path,
                                "unknown file: i18n folders are <language>/<name>.yaml (BCP-47)",
                            )
                        })?;
                    match lang {
                        i18n::ENGLISH => i18n::add(&mut labels, path, yaml(path, text)?)?,
                        lang => i18n::add(
                            translations.entry(lang.to_string()).or_default(),
                            path,
                            yaml(path, text)?,
                        )?,
                    }
                }
                ["packs", "core", "connections.yaml"] => connection_kinds = Some(yaml(path, text)?),
                ["packs", "core", "ai-features.yaml"] => ai = Some(yaml(path, text)?),
                ["packs", "core", "config-registry.ui.yaml"] => {
                    registry_ui = Some(yaml(path, text)?)
                }
                // The registry's console help texts (ADR 029), the access page's wording (bo-roles-access) and the
                // public pages' texts (ADR 030 decision 13), in their own files beside the core labels.
                ["packs", "core", "i18n", f]
                    if f.starts_with("registry.")
                        || f.starts_with("access.")
                        || f.starts_with("public.") =>
                {
                    let lang = registry_ui::language_of_help_file(f)
                        .or_else(|| i18n::language_of_file(f.strip_prefix("access.")?))
                        .or_else(|| i18n::language_of_file(f.strip_prefix("public.")?));
                    match lang {
                        Some(i18n::ENGLISH) => i18n::add(&mut labels, path, yaml(path, text)?)?,
                        Some(lang) => i18n::add(
                            translations.entry(lang.to_string()).or_default(),
                            path,
                            yaml(path, text)?,
                        )?,
                        None => {
                            return Err(err(
                                path,
                                "unknown file: registry help files are registry.<language>.yaml, access wording access.<language>.yaml, public pages public.<language>.yaml",
                            ));
                        }
                    }
                }
                ["packs", _, "i18n", f] => match i18n::language_of_file(f) {
                    Some(i18n::ENGLISH) => i18n::add(&mut labels, path, yaml(path, text)?)?,
                    Some(lang) => i18n::add(
                        translations.entry(lang.to_string()).or_default(),
                        path,
                        yaml(path, text)?,
                    )?,
                    None => {
                        return Err(err(
                            path,
                            "unknown file: i18n files are <language>.yaml (BCP-47)",
                        ));
                    }
                },
                ["packs", "core", ..] => return Err(err(path, "unknown core file")),
                [_, _, "pack.yaml"] => pack = Some(yaml(path, text)?),
                [_, _, "config.yaml"] => overlay = Some(yaml(path, text)?),
                [_, _, "access", "policies.cedar"] => policies = text.to_string(),
                // One file per rules block: a branch that adds an entity adds its own file, never a line in a
                // file another branch also appends to (no merge conflicts between parallel lanes).
                [_, _, "access", "policies.d", f] if f.ends_with(".cedar") => {
                    policy_blocks.insert((*f).to_string(), text.to_string());
                }
                // The rights that need no condition of their own, one file per area.
                [_, _, "access", "grants.d", f] if f.ends_with(".yaml") => {
                    let g: grants::GrantsFile = yaml(path, text)?;
                    if g.format != grants::FORMAT {
                        return Err(err(path, format!("format {}", g.format)));
                    }
                    grant_files.insert((*f).to_string(), g);
                }
                // The most an agency may give away, one file per area.
                [_, _, "access", "offers.d", f] if f.ends_with(".yaml") => {
                    let o: grants::OffersFile = yaml(path, text)?;
                    if o.format != grants::OFFERS_FORMAT {
                        return Err(err(path, format!("format {}", o.format)));
                    }
                    offer_files.insert((*f).to_string(), o);
                }
                [_, _, "schemas.yaml"] => {
                    let f: SchemasFile = yaml(path, text)?;
                    if f.format != "schemas/1" {
                        return Err(err(path, format!("format {}", f.format)));
                    }
                    schemas = f.schemas;
                }
                // A message entry (kmsg, `entries.rs`) or a part of messaging.yaml, by its format line.
                [_, _, "messaging.d", f]
                    if f.ends_with(".yaml") && pack_folders::is_message_entry(text) =>
                {
                    entries.push((*path, *text))
                }
                [_, _, "messaging.d", f] => pack_folders::add(&mut messaging_d, path, f, text)?,
                [_, _, "automations.d", f] => pack_folders::add(&mut automations_d, path, f, text)?,
                [_, _, "messaging.yaml"] => {
                    let mf: MessagingFile = yaml(path, text)?;
                    if mf.format != "messaging/1" {
                        return Err(err(path, format!("format {}", mf.format)));
                    }
                    messaging = Some(mf);
                }
                [_, _, "modules", f] if f.ends_with(".yaml") => {
                    let md: Module = yaml(path, text)?;
                    if md.format != "module/1" {
                        return Err(err(path, format!("format {}", md.format)));
                    }
                    if modules.insert(md.id.clone(), md).is_some() {
                        return Err(err(path, "module defined twice"));
                    }
                }
                [_, _, "automations.yaml"] => {
                    let af: AutomationsFile = yaml(path, text)?;
                    if af.format != "automations/1" {
                        return Err(err(path, format!("format {}", af.format)));
                    }
                    automations = Some(af);
                }
                [_, _, "matching.yaml"] => {
                    matching = yaml(path, text)?;
                    if matching.format != "matching/1" {
                        return Err(err(path, format!("format {}", matching.format)));
                    }
                }
                [_, _, "metrics.yaml"] => {
                    metrics = yaml(path, text)?;
                    if metrics.format != "metrics/1" {
                        return Err(err(path, format!("format {}", metrics.format)));
                    }
                }
                [_, _, "onboarding.yaml"] => {
                    onboarding = yaml(path, text)?;
                    if onboarding.format != "onboarding/1" {
                        return Err(err(path, format!("format {}", onboarding.format)));
                    }
                }
                [_, _, "popups.yaml"] => {
                    popups = yaml(path, text)?;
                    if popups.format != popups::FORMAT {
                        return Err(err(path, format!("format {}", popups.format)));
                    }
                }
                [_, _, "calendar.yaml"] => calendar = Some(yaml(path, text)?),
                [_, _, "crm.yaml"] => crm = Some(yaml(path, text)?),
                [_, _, "training.yaml"] => trained = Some(yaml(path, text)?),
                [_, _, "content.yaml"] => content = Some(yaml(path, text)?),
                // Read by the lock check (tests), not part of the manifest.
                [_, _, "automations.lock"] => {}
                [_, _, "targets.yaml"] | [_, _, "ui", ..] => {
                    targeting.load(&parts[2..], path, text)?;
                }
                [_, _, "blueprints", f] if f.ends_with(".yaml") => {
                    let b: Blueprint = yaml(path, text)?;
                    if b.format != "blueprint/1" {
                        return Err(err(path, format!("format {}", b.format)));
                    }
                    if blueprints.insert(b.entity.clone(), b).is_some() {
                        return Err(err(path, "entity defined twice"));
                    }
                }
                _ => return Err(err(path, "unknown file")),
            }
        }
        let policies = join_policies(policies, &policy_blocks);
        let automations = pack_folders::automations(automations, &automations_d)?;
        let messaging = pack_folders::messaging(messaging, &messaging_d)?;
        let reasons = pack_folders::reasons(reasons, &reasons_d)?;
        let pack = pack.ok_or_else(|| err("pack.yaml", "missing"))?;
        let registry = registry.ok_or_else(|| err("config-registry.yaml", "missing"))?;
        let reasons = reasons.ok_or_else(|| err("reasons.yaml", "missing"))?;
        let overlay = overlay.unwrap_or(OverlayFile {
            format: "config-overlay/1".into(),
            level: "pack".into(),
            values: BTreeMap::new(),
            targeted: vec![],
        });
        let mut ordered = vec![];
        for e in &pack.blueprints {
            let b = blueprints
                .remove(e)
                .ok_or_else(|| err("pack.yaml", format!("blueprint {e} not found")))?;
            ordered.push(b);
        }
        if let Some(extra) = blueprints.keys().next() {
            return Err(err("pack.yaml", format!("blueprint {extra} is not listed")));
        }
        let mut ordered_modules = vec![];
        for id in &pack.modules {
            let md = modules
                .remove(id)
                .ok_or_else(|| err("pack.yaml", format!("module {id} not found")))?;
            ordered_modules.push(md);
        }
        if let Some(extra) = modules.keys().next() {
            return Err(err("pack.yaml", format!("module {extra} is not listed")));
        }
        let mut registry = registry.keys;
        let crm = match crm {
            Some(f) => crm::people(f, &ordered, &mut registry)?,
            None => CrmPeople::default(),
        };
        let training = match trained {
            Some(f) => training::people(f, &ordered, &onboarding, &mut registry)?,
            None => TrainingPeople::default(),
        };
        if let Some(c) = &content {
            c.check(&ordered)?;
        }
        let mut messaging = messaging.unwrap_or_default();
        let mut automations = automations.unwrap_or_default();
        let field = |entity: &str, field: &str| entries::variable(&ordered, entity, field);
        entries::expand(
            &entries,
            &mut entries::Into {
                messaging: &mut messaging,
                automations: &mut automations,
                labels: &mut labels,
                translations: &mut translations,
                seen: Default::default(),
                field: &field,
            },
        )?;
        // The messages an agency names a provider's template for are the pack's.
        if let Some(k) = registry.iter_mut().find(|k| k.key == PROVIDER_TEMPLATES) {
            k.allowed = messaging.templates.iter().map(|t| t.key.clone()).collect();
        }
        let m = Manifest {
            pack: pack.id,
            pack_label: pack.label,
            blueprints: ordered,
            registry,
            registry_ui,
            pack_config: overlay.values,
            reasons: reasons.reasons,
            connection_kinds: match connection_kinds {
                Some(f) => connections::kinds(f, &labels)?,
                None => vec![],
            },
            ai_features: match ai {
                Some(f) => ai_features::features(f, &labels)?,
                None => vec![],
            },
            labels,
            translations,
            policies,
            offers: vec![],
            schemas,
            messaging,
            modules: ordered_modules,
            terms: pack.terms,
            automations,
            targets: targets::Vocabulary {
                sources: validate::dimension_sources(targeting.targets)?,
                values: BTreeMap::new(),
            },
            targeted_config: overlay.targeted,
            ui: targeting.ui,
            theme: targeting.theme,
            matching,
            metrics: metrics.metrics,
            onboarding,
            popups,
            crm,
            training,
            content,
            calendar,
        };
        let mut m = m;
        m.targets.values = validate::dimension_values(&m)?;
        validate::manifest(&m)?;
        // After the blueprints are checked: a row stands on their access maps.
        let roles = m.pack_config.get("access.role_order");
        let roles = roles.and_then(|v| v.as_array()).into_iter().flatten();
        let roles: Vec<&str> = roles.filter_map(|r| r.as_str()).collect();
        let rows = grants::compile(&grant_files, &m.blueprints, &roles)?;
        m.policies.push_str(&rows);
        m.offers = grants::offers(offer_files, &m.blueprints, &roles)?;
        crm::check(&m)?;
        calendar::check(&m)?;
        i18n::check(&m)?;
        popups::check(&m)?;
        if let Some(ui) = &m.registry_ui {
            registry_ui::check(ui, &m.registry, &m.labels)?;
        }
        Ok(m)
    }

    pub fn blueprint(&self, entity: &str) -> Option<&Blueprint> {
        self.blueprints.iter().find(|b| b.entity == entity)
    }

    pub fn blueprint_for_table(&self, table: &str) -> Option<&Blueprint> {
        self.blueprints.iter().find(|b| b.table == table)
    }

    pub fn key(&self, key: &str) -> Option<&KeyDecl> {
        self.registry.iter().find(|k| k.key == key)
    }

    /// A declared limit a load check applies: the pack's value of an int key, else its default.
    pub(crate) fn limit(&self, key: kernel_api::ConfigKey) -> Result<usize, String> {
        let key = key.0;
        let decl = self.key(key).ok_or(format!("{key} is not declared"))?;
        let v = self.pack_config.get(key).unwrap_or(&decl.default);
        v.as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or(format!("{key} is no limit"))
    }

    pub fn reason(&self, code: &str) -> Option<&ReasonDecl> {
        self.reasons.iter().find(|r| r.code == code)
    }

    pub fn template(&self, key: &str) -> Option<&TemplateDecl> {
        self.messaging.templates.iter().find(|t| t.key == key)
    }

    /// Every flow step that sends a message: blueprint timers' `notify` and every listed automation version's
    /// `notify` actions.
    pub fn flow_steps(&self) -> Vec<FlowStep<'_>> {
        let mut out = vec![];
        for b in &self.blueprints {
            for t in &b.timers {
                for n in &t.notify {
                    out.push(FlowStep {
                        blueprint: b,
                        flow: b.entity.clone(),
                        step: format!("{}.{}", t.id, n.id),
                        notify: n,
                    });
                }
            }
        }
        for a in &self.automations.automations {
            let Some(b) = self.blueprint(a.trigger.entity()) else {
                continue;
            };
            for act in &a.actions {
                if let Action::Notify(n) = act {
                    out.push(FlowStep {
                        blueprint: b,
                        flow: a.flow(),
                        step: a.step(&n.id),
                        notify: n,
                    });
                }
            }
        }
        out
    }

    pub fn principal(&self, id: &str) -> Option<&PrincipalDecl> {
        self.automations.principals.iter().find(|p| p.id == id)
    }

    /// One listed version of an automation.
    pub fn automation(&self, id: &str, version: i64) -> Option<&AutomationDecl> {
        self.automations
            .automations
            .iter()
            .find(|a| a.id == id && a.version == version)
    }

    /// The live version of every automation (the highest listed one), in file order of first appearance.
    /// The ids of the automations no setting may pause or shadow (`always_runs` on the live version).
    pub fn always_running(&self) -> impl Iterator<Item = &str> {
        let live = self.live_automations().into_iter();
        live.filter(|a| a.always_runs).map(|a| a.id.as_str())
    }

    pub fn live_automations(&self) -> Vec<&AutomationDecl> {
        let mut out: Vec<&AutomationDecl> = vec![];
        for a in &self.automations.automations {
            match out.iter_mut().find(|x| x.id == a.id) {
                Some(x) if x.version < a.version => *x = a,
                Some(_) => {}
                None => out.push(a),
            }
        }
        out
    }
    /// Checks a value against a declared schema or scalar kind; `Err` holds the JSON path of the first mismatch.
    pub fn check_json(&self, shape: &str, v: &Json) -> Result<(), String> {
        check_json(&self.schemas, shape, v)
    }
}

/// Checks a value against a schema of `schemas` or a scalar kind; `Err` holds the JSON path of the first mismatch.
pub fn check_json(
    schemas: &BTreeMap<String, JsonSchema>,
    shape: &str,
    v: &Json,
) -> Result<(), String> {
    Checker(schemas).at(shape, v, "$")
}

struct Checker<'a>(&'a BTreeMap<String, JsonSchema>);

impl Checker<'_> {
    fn at(&self, shape: &str, v: &Json, at: &str) -> Result<(), String> {
        let ok = match shape {
            "uuid" => v.as_str().is_some_and(uuid_like),
            "text" => v.is_string(),
            "int" => v.is_i64(),
            "bool" => v.is_boolean(),
            "date" => v
                .as_str()
                .is_some_and(|s| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").is_ok()),
            "timestamp" => v
                .as_str()
                .is_some_and(|s| chrono::DateTime::parse_from_rfc3339(s).is_ok()),
            name => {
                return match (self.0.get(name), v) {
                    (Some(JsonSchema::List { items }), Json::Array(a)) => a
                        .iter()
                        .enumerate()
                        .try_for_each(|(i, x)| self.at(items, x, &format!("{at}[{i}]"))),
                    (
                        Some(JsonSchema::Object {
                            properties,
                            optional,
                            additional,
                        }),
                        Json::Object(o),
                    ) => {
                        for (k, sh) in properties {
                            match o.get(k) {
                                Some(x) => self.at(sh, x, &format!("{at}.{k}"))?,
                                None if optional.contains(k) => {}
                                None => return Err(format!("{at}.{k}")),
                            }
                        }
                        for (k, x) in o.iter().filter(|(k, _)| !properties.contains_key(*k)) {
                            match additional {
                                Some(sh) => self.at(sh, x, &format!("{at}.{k}"))?,
                                None => return Err(format!("{at}.{k}")),
                            }
                        }
                        Ok(())
                    }
                    (Some(JsonSchema::Languages { max_len }), Json::Object(o)) => {
                        o.iter().try_for_each(|(tag, x)| {
                            let text = x.as_str().map_or(0, |s| s.trim().chars().count());
                            let fits = x
                                .as_str()
                                .is_some_and(|s| s.chars().count() <= usize::from(*max_len));
                            if text > 0 && fits && i18n::canonical_tag(tag).as_deref() == Some(tag)
                            {
                                Ok(())
                            } else {
                                Err(format!("{at}.{tag}"))
                            }
                        })
                    }
                    _ => Err(at.to_string()),
                };
            }
        };
        if ok { Ok(()) } else { Err(at.to_string()) }
    }
}

fn uuid_like(s: &str) -> bool {
    s.len() == 36
        && s.char_indices().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) {
                c == '-'
            } else {
                c.is_ascii_hexdigit()
            }
        })
}

/// A pack's policy text: `access/policies.cedar`, then each `access/policies.d/<name>.cedar` in file-name order,
/// each starting on a line of its own. With no `policies.d` file it is `policies.cedar` byte for byte, so the
/// policy set the kernel compiles is the same whichever file a rules block lives in.
pub(crate) fn join_policies(base: String, blocks: &BTreeMap<String, String>) -> String {
    let mut out = base;
    for text in blocks.values() {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(text);
    }
    out
}

/// The tutoring pack, embedded at build time.
pub fn tutoring_sources() -> Sources<'static> {
    // Every YAML and Cedar file under packs/core and packs/tutoring, listed by build.rs.
    const FILES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/pack_files.rs"));
    Sources {
        files: FILES.to_vec(),
    }
}

/// The tutoring pack, parsed and validated once per process.
pub fn tutoring() -> &'static Manifest {
    static M: std::sync::OnceLock<Manifest> = std::sync::OnceLock::new();
    M.get_or_init(|| {
        Manifest::from_sources(&tutoring_sources()).unwrap_or_else(|e| panic!("tutoring pack: {e}"))
    })
}

/// The platform's config registry alone (defaults for a kernel started without a pack).
pub fn core_registry() -> &'static [KeyDecl] {
    static R: std::sync::OnceLock<Vec<KeyDecl>> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let path = "packs/core/config-registry.yaml";
        let f: RegistryFile = yaml(
            path,
            include_str!("../../../packs/core/config-registry.yaml"),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        f.keys
    })
}

/// Checks a pack's automation versions against its lock file (`<id> <version> <fingerprint>` per line): a listed
/// version must be locked, and a locked version that is still listed keeps its fingerprint, so a definition
/// cannot change under the same version (ADR 008: published versions are immutable). Returns the lines to add
/// for versions not yet locked.
pub fn check_automation_lock(m: &Manifest, lock: &str) -> Result<Vec<String>, String> {
    let mut locked = BTreeMap::new();
    for l in lock.lines().map(str::trim) {
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let parts: Vec<&str> = l.split_whitespace().collect();
        let [id, v, fp] = parts.as_slice() else {
            return Err(format!(
                "lock line {l:?}: want `<id> <version> <fingerprint>`"
            ));
        };
        let v: i64 = v.parse().map_err(|_| format!("lock line {l:?}: version"))?;
        // One line per id and version: a second one, in a folder's lock file, would let a version change without a
        // new one, the edit hidden in a new file (rev8 #721).
        if locked.insert((id.to_string(), v), fp.to_string()).is_some() {
            return Err(format!("automation {id} version {v} locked twice"));
        }
    }
    let mut missing = vec![];
    for a in &m.automations.automations {
        let fp = a.fingerprint();
        match locked.get(&(a.id.clone(), a.version)) {
            Some(want) if *want == fp => {}
            Some(_) => {
                return Err(format!(
                    "automation {} version {} changed without a new version",
                    a.id, a.version
                ));
            }
            None => missing.push(format!("{} {} {fp}", a.id, a.version)),
        }
    }
    Ok(missing)
}

#[cfg(test)]
mod tests;
