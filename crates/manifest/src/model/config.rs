//! Declared config keys (`registry.yaml`) and reason codes (`reasons.yaml`).
use std::collections::BTreeSet;

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyType {
    Int,
    Bool,
    Text,
    TextList,
    /// An IANA zone name (`Europe/Paris`).
    TimeZone,
    /// A wall-clock time `HH:MM`.
    TimeOfDay,
    /// An absolute `https://` address with a host, or empty (none): a link people follow, never another scheme.
    HttpsUrl,
    /// A set of module ids: the modules switched on. Besides its shape, a value must resolve (every module
    /// declared, its dependencies on, versions in range, no cycle) when it is loaded or published.
    ModuleSet,
    /// A set of automation ids (`automations.yaml`, any version). Additive: the effective value is the platform
    /// value together with the tenant's, so a tenant can add a flow, never remove one the platform listed (a
    /// platform pause holds every tenant's work). Every id must be declared when the value is set.
    FlowSet,
    /// Per automation id, the timing a tenant chose (ADR 008 amendment of 22 Dec): `{ offset }` or `{ at, days }`
    /// ([`crate::TenantTiming`]). The shape is checked here; that the flow's live version declares each field
    /// tunable and the value inside its range is checked when the value is set.
    FlowTiming,
    /// Named parts of a year, `{ name, starts: MM-DD, ends: MM-DD }`, at most `max` of them, in order and never
    /// overlapping (an agency's school terms).
    SpanSet,
    /// A list of local dates (`YYYY-MM-DD`), at most `max` of them (a calendar's closed days).
    DateList,
    /// An agency's own measures (ADR 025), at most `max` of them, written like a pack's `metrics.yaml` entries with
    /// `labels` for `label`. Each must fit its entity when it is set.
    MetricSet,
    /// `{ measure: { value, warn, better } }`: what an agency wants figures to reach, at most `max` of them. Each
    /// names a measure of the pack when it is set.
    MetricGoals,
    /// An agency's own message texts: `{ template: { variant: { channel: { language: text } } } }`. What each entry
    /// names is checked when the value is set (`kernel::messaging::texts`).
    MessageTexts,
    /// `{ template: { channel: channel } }`: the channel an agency sends a message on instead of the pack's.
    MessageChannels,
    /// A set of message templates, at most `max` of them, each once. Each must be declared and not `required` when the
    /// value is set (`kernel::messaging::switch`).
    MessageSet,
    /// An agency's own colours (`crate::theme::Palette`). What they name, and whether every text stays readable, is
    /// checked when the value is set (`kernel::theme`).
    Palette,
    /// An agency's own logos and tab icon, by the digest of an uploaded picture (`crate::theme::Pictures`). That each
    /// was uploaded is checked when the value is set (`kernel::brand`).
    Pictures,
    /// The form rules an agency writes (ADR 033 decision 14): read and checked whole by `form_rules_agency`.
    FormRuleSet,
}

impl KeyType {
    /// The type's name as the registry spells it (`type:`).
    pub fn as_str(self) -> &'static str {
        match self {
            KeyType::Int => "int",
            KeyType::Bool => "bool",
            KeyType::Text => "text",
            KeyType::TextList => "text_list",
            KeyType::TimeZone => "time_zone",
            KeyType::TimeOfDay => "time_of_day",
            KeyType::HttpsUrl => "https_url",
            KeyType::ModuleSet => "module_set",
            KeyType::FlowSet => "flow_set",
            KeyType::FlowTiming => "flow_timing",
            KeyType::SpanSet => "span_set",
            KeyType::DateList => "date_list",
            KeyType::MetricSet => "metric_set",
            KeyType::MetricGoals => "metric_goals",
            KeyType::MessageTexts => "message_texts",
            KeyType::MessageChannels => "message_channels",
            KeyType::MessageSet => "message_set",
            KeyType::Palette => "palette",
            KeyType::Pictures => "pictures",
            KeyType::FormRuleSet => "form_rule_set",
        }
    }
}

/// Which direction of an `int` key is the stricter one (ADR 011, groups of 26 Dec): the value read is the strictest
/// of every value that applies, and no tenant, group or unit value may be weaker than the platform's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Safety {
    Lower,
    Higher,
}

impl Safety {
    /// The stricter of two values.
    pub fn stricter(self, a: i64, b: i64) -> i64 {
        match self {
            Safety::Lower => a.min(b),
            Safety::Higher => a.max(b),
        }
    }
}

/// How a value set at several org units of one branch of the tree is combined (ADR 011, org-unit level).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Inherit {
    /// The value set nearest to the unit asked for (itself, then its parent, ...) answers; none set: the
    /// tenant level and below.
    #[default]
    Nearest,
    /// A list key: every level's list is combined (default, platform, pack, tenant, and each unit from the root
    /// down to the unit asked for). A unit adds to what it inherits and never removes from it.
    Union,
}

/// The unit an `int` key's value counts in, when it is a duration (G-PCL-30): a reader is shown and enters the value
/// in a unit they read (7 days, not 10080), and the stored value stays in this unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DurationUnit {
    Seconds,
    Minutes,
    Hours,
    Days,
}

impl DurationUnit {
    /// The unit's name as the registry spells it (`unit:`), also the suffix a key named for it ends with.
    pub fn as_str(self) -> &'static str {
        match self {
            DurationUnit::Seconds => "seconds",
            DurationUnit::Minutes => "minutes",
            DurationUnit::Hours => "hours",
            DurationUnit::Days => "days",
        }
    }
    pub const ALL: [DurationUnit; 4] = [
        DurationUnit::Seconds,
        DurationUnit::Minutes,
        DurationUnit::Hours,
        DurationUnit::Days,
    ];
}

/// Levels a value may be set at (ADR 011). The user level comes later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    Platform,
    Pack,
    Tenant,
    /// A unit of the tenant's org tree (network, site): read for a unit with `Settings::setting_at`, inherited
    /// down the tree (`inherit`).
    OrgUnit,
}

impl Scope {
    /// The level's name as the registry spells it (`scopes:`).
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::Platform => "platform",
            Scope::Pack => "pack",
            Scope::Tenant => "tenant",
            Scope::OrgUnit => "org_unit",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyDecl {
    pub key: String,
    pub owner: String,
    #[serde(rename = "type")]
    pub ty: KeyType,
    pub default: Json,
    #[serde(default)]
    pub allowed: Vec<String>,
    pub scopes: Vec<Scope>,
    pub consumers: Vec<String>,
    pub label: String,
    #[serde(default)]
    pub secret: bool,
    /// Bounds of an `int` key (H11, lesson C47): every int key declares both; a value outside them is refused
    /// at load (default, pack value) and at write (platform, tenant value). A `date_list`, `metric_set` or `span_set` key
    /// declares `max`, the most entries a value may hold.
    pub min: Option<i64>,
    pub max: Option<i64>,
    /// The platform value (or the default) is a ceiling: a pack or tenant value can lower it, never raise it.
    #[serde(default)]
    pub ceiling: bool,
    /// Dimensions a value of this key may be targeted by (none by default: a key read by access code, such as
    /// a role list, never varies by target unless it says so).
    #[serde(default)]
    pub targets: Vec<String>,
    /// How values set at org units combine (`nearest` by default; `union` for list keys).
    #[serde(default)]
    pub inherit: Inherit,
    /// A `text_list` whose every new value a tenant's admin confirms by name (ADR 041): set by the tenant only, empty
    /// by default.
    #[serde(default)]
    pub confirm: bool,
    /// The pack fills `allowed` (ADR 041): a pack that lists no choice leaves none, never any.
    #[serde(default)]
    pub pack_choices: bool,
    /// A `text_list` of `choice=name` pairs: each `allowed` choice at most once, each name at most once and of at
    /// most `max` bytes, and of the key's `format` when it declares one.
    #[serde(default)]
    pub pairs: bool,
    /// A `text` key whose value must be one of this `text_list` key's values while that list is set (an agency's
    /// default language among those it offers); checked at load and on every tenant write.
    #[serde(default)]
    pub member_of: Option<String>,
    /// An `int` key whose value stays strictly below this other `int` key's (a second reminder goes after the first):
    /// checked at load over the defaults and the pack's values, and by the kernel on every tenant write, over the
    /// values the write leaves. It only refuses: it never moves either value.
    #[serde(default)]
    pub below: Option<String>,
    /// Several choices of a `pairs` key may have the same name (two classes open one page).
    #[serde(default)]
    pub shared_names: bool,
    /// A named format of the core list (`FORMATS`) a free `text` value must match (the empty text, not set, always
    /// fits), or each value of a free `text_list`. With `role_id`, `allowed` names the roles an entry may start with.
    #[serde(default)]
    pub format: Option<String>,
    /// An `int` key that is a duration: the unit its value counts in (G-PCL-30). A key whose name ends in
    /// `_seconds`, `_minutes`, `_hours` or `_days` declares that unit.
    #[serde(default)]
    pub unit: Option<DurationUnit>,
    /// A safety key (`int` only), ADR 011 groups: every read takes the strictest value that applies, never weaker
    /// than the platform's, and no stored value may be weaker than the platform's.
    #[serde(default)]
    pub safety: Option<Safety>,
}

/// Maps `depth` deep with a text at each end.
fn texts(v: &Json, depth: u8) -> bool {
    match depth {
        0 => v.is_string(),
        _ => v
            .as_object()
            .is_some_and(|o| o.values().all(|x| texts(x, depth - 1))),
    }
}

/// Is `v` the value of a `message_channels` key: by template, one channel to another or to a list, none twice?
fn channels(v: &Json) -> bool {
    let one = |x: &Json| {
        let names = x.as_array().map(|a| a.iter().map(Json::as_str).collect());
        let names: Option<Vec<Option<&str>>> = names;
        x.is_string()
            || names.is_some_and(|a| {
                let known: BTreeSet<&str> = a.iter().flatten().copied().collect();
                known.len() == a.len()
            })
    };
    let all = |o: &Json| o.as_object().is_some_and(|o| o.values().all(one));
    v.as_object().is_some_and(|o| o.values().all(all))
}

impl KeyDecl {
    /// Its entries are `role:id`: the roles of `allowed` are no choices of a list, which offers none.
    pub fn role_entries(&self) -> bool {
        self.format.as_deref() == Some(crate::validate::ROLE_ID)
    }

    /// Any value of its type: no choices are declared and none are awaited from the pack.
    fn open(&self) -> bool {
        self.allowed.is_empty() && !self.pack_choices
    }

    /// Is `v` a list of `choice=name` pairs of this key?
    fn accepts_pairs(&self, v: &Json) -> bool {
        let (mut choices, mut names) = (BTreeSet::new(), BTreeSet::new());
        v.as_array().is_some_and(|a| {
            a.iter().all(|x| {
                let pair = x.as_str().and_then(|s| s.split_once('='));
                pair.is_some_and(|(choice, name)| {
                    (self.open() || self.allowed.iter().any(|a| a == choice))
                        && !name.is_empty()
                        && self
                            .max
                            .is_some_and(|m| i64::try_from(name.len()).is_ok_and(|n| n <= m))
                        && !name.contains(|c: char| c == '=' || c.is_control() || c.is_whitespace())
                        && self.format.as_deref().is_none_or(|f| formatted(f, name))
                        && choices.insert(choice)
                        && (names.insert(name) || self.shared_names)
                })
            })
        })
    }

    /// `v` held to the ceiling `top` when the key declares one (both ints); a `flow_set` value joined with `top`
    /// (additive); otherwise `v`.
    pub fn capped(&self, v: Json, top: &Json) -> Json {
        if self.ty == KeyType::FlowSet {
            let mut out: Vec<Json> = top.as_array().cloned().unwrap_or_default();
            for x in v.as_array().into_iter().flatten() {
                if !out.contains(x) {
                    out.push(x.clone());
                }
            }
            return Json::Array(out);
        }
        match (self.ceiling, v.as_i64(), top.as_i64()) {
            (true, Some(x), Some(t)) if x > t => Json::from(t),
            _ => v,
        }
    }

    /// Is `v` a valid value for this key?
    pub fn accepts(&self, v: &Json) -> bool {
        if self.pairs {
            return self.accepts_pairs(v);
        }
        let typed = match self.ty {
            KeyType::Int => v.as_i64().is_some_and(|x| {
                self.min.is_none_or(|lo| x >= lo) && self.max.is_none_or(|hi| x <= hi)
            }),
            KeyType::Bool => v.is_boolean(),
            KeyType::Text => v.as_str().is_some_and(|s| {
                s.is_empty() || self.format.as_deref().is_none_or(|f| formatted(f, s))
            }),
            KeyType::TextList => v.as_array().is_some_and(|a| {
                a.iter().all(|x| {
                    x.as_str()
                        .is_some_and(|s| self.format.as_deref().is_none_or(|f| formatted(f, s)))
                })
            }),
            KeyType::TimeZone => v
                .as_str()
                .is_some_and(|s| s.parse::<chrono_tz::Tz>().is_ok()),
            KeyType::TimeOfDay => v
                .as_str()
                .is_some_and(|s| chrono::NaiveTime::parse_from_str(s, "%H:%M").is_ok()),
            KeyType::HttpsUrl => v.as_str().is_some_and(|s| s.is_empty() || https_url(s)),
            KeyType::SpanSet => YearSpan::set_of(v).is_some_and(|a| {
                self.max
                    .is_some_and(|m| i64::try_from(a.len()).is_ok_and(|n| n <= m))
            }),
            KeyType::DateList => v.as_array().is_some_and(|a| {
                self.max
                    .is_some_and(|m| i64::try_from(a.len()).is_ok_and(|n| n <= m))
                    && a.iter().all(|x| {
                        x.as_str()
                            .is_some_and(|s| s.parse::<chrono::NaiveDate>().is_ok())
                    })
            }),
            KeyType::FlowTiming => crate::TenantTiming::set_of(v).is_some(),
            KeyType::MetricSet => MetricDecl::own_set(v).is_some_and(|a| {
                self.max
                    .is_some_and(|m| i64::try_from(a.len()).is_ok_and(|n| n <= m))
            }),
            KeyType::MetricGoals => crate::Goal::set(v).is_some_and(|a| {
                self.max
                    .is_some_and(|m| i64::try_from(a.len()).is_ok_and(|n| n <= m))
            }),
            KeyType::MessageTexts => texts(v, 4),
            KeyType::MessageChannels => channels(v),
            KeyType::Palette => crate::theme::Palette::of(v).is_some(),
            KeyType::Pictures => crate::theme::Pictures::of(v).is_some(),
            KeyType::MessageSet => v.as_array().is_some_and(|a| {
                let keys: std::collections::BTreeSet<&str> =
                    a.iter().filter_map(|x| x.as_str()).collect();
                keys.len() == a.len()
                    && self
                        .max
                        .is_some_and(|m| i64::try_from(a.len()).is_ok_and(|n| n <= m))
            }),
            // Its refusals name the rule and the field: the kernel's own check of the value gives them.
            KeyType::FormRuleSet => v.is_array(),
            KeyType::ModuleSet | KeyType::FlowSet => v.as_array().is_some_and(|a| {
                a.iter().all(|x| x.is_string())
                    && a.iter()
                        .filter_map(|x| x.as_str())
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        == a.len()
            }),
        };
        // `allowed` holds a text value, or each value of a text list (a list of choices, G66); the role of a `role_id`.
        let role = self.format.as_deref() == Some(crate::validate::ROLE_ID);
        let allowed = |s: &str| {
            let s = if role { s.split(':').next() } else { Some(s) };
            self.allowed.iter().any(|a| Some(a.as_str()) == s)
        };
        typed
            && (self.open()
                || match self.ty {
                    KeyType::TextList => v
                        .as_array()
                        .is_some_and(|a| a.iter().all(|x| x.as_str().is_some_and(allowed))),
                    _ => v.as_str().is_some_and(allowed),
                })
    }
}

/// `s` matches the core format `name` (`FORMATS`); an unknown name matches nothing.
fn formatted(name: &str, s: &str) -> bool {
    static RES: std::sync::OnceLock<std::collections::BTreeMap<&'static str, regex::Regex>> =
        std::sync::OnceLock::new();
    RES.get_or_init(|| {
        crate::FORMATS
            .iter()
            .filter_map(|(n, p)| regex::Regex::new(p).ok().map(|r| (*n, r)))
            .collect()
    })
    .get(name)
    .is_some_and(|r| r.is_match(s))
        && !crate::kept_word(name, s)
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReasonDecl {
    pub code: String,
    #[serde(default)]
    pub params: Vec<String>,
    /// HTTP status the edge answers with.
    pub status: u16,
    /// The same request may succeed when sent again unchanged (the edge says so in the problem body).
    #[serde(default)]
    pub retryable: bool,
    /// A durable job refused with this code may succeed when it runs again: it re-reads the records and recomputes
    /// (a concurrent write overtook it). The runner retries it with backoff instead of dead-lettering it. Distinct
    /// from `retryable`, which tells an HTTP client that resending the *same* request can help (lesson
    /// auto-jobs-11).
    #[serde(default)]
    pub rerun_cures: bool,
}

impl ReasonDecl {
    pub fn label(&self) -> String {
        format!("reason.{}", self.code)
    }
}

/// `https://host[/rest]`: a host of dot-separated labels, each of letters, digits and dashes that starts and ends with a
/// letter or digit (an optional port), then nothing or a path, with no space, control character, quote or angle bracket
/// anywhere and at most 2000 bytes.
fn https_url(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("https://") else {
        return false;
    };
    let (host, _) = rest.split_once(['/', '?', '#']).unwrap_or((rest, ""));
    let host = host.split_once(':').map_or(host, |(h, p)| {
        if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) {
            h
        } else {
            ""
        }
    });
    s.len() <= 2000
        && host.split('.').all(|l| {
            l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && l.starts_with(|c: char| c.is_ascii_alphanumeric())
                && l.ends_with(|c: char| c.is_ascii_alphanumeric())
        })
        && !s
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '\\'))
}

#[cfg(test)]
mod tests {
    use super::formatted;

    /// ADR 038: a setting of the format `name` holds to the words a field refuses, not to the shape alone.
    #[test]
    fn a_setting_refuses_the_words_a_name_may_not_be() {
        assert!(formatted("name", "badge"));
        assert!(!formatted("name", "in"), "A KEPT WORD IN A SETTING");
        assert!(formatted("code", "in"), "another format takes it");
    }
}
