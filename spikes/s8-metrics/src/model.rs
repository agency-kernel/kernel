//! The metric definition (ADR 025) and the analytics view of the pack's entities, as read from YAML.
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntitiesFile {
    pub entities: BTreeMap<String, EntityDecl>,
    pub synthetic: SyntheticDecl,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SyntheticDecl {
    pub table: String,
    pub flag: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntityDecl {
    pub table: String,
    /// Uuid fields that name a party: the synthetic exclusion looks at all of them.
    pub party_fields: Vec<String>,
    /// Many-to-one: `name -> (entity, local field holding its id)`. A metric may read `name.<field>`.
    #[serde(default)]
    pub refs: BTreeMap<String, RefDecl>,
    /// One-to-many: `name -> (entity, its field holding our id)`. A metric may test `name.exists(x, ...)`.
    #[serde(default)]
    pub relations: BTreeMap<String, RelationDecl>,
    /// Closed value lists for text fields that are not the lifecycle field.
    #[serde(default)]
    pub closed: BTreeMap<String, ClosedFrom>,
    /// A table the slice-1 schema does not have yet.
    pub local: Option<LocalDecl>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RefDecl {
    pub entity: String,
    pub field: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelationDecl {
    pub entity: String,
    pub fk: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClosedFrom {
    pub participants_of: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalDecl {
    pub lifecycle: LocalLifecycle,
    pub columns: Vec<LocalColumn>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalLifecycle {
    pub field: String,
    pub states: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalColumn {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    #[serde(default)]
    pub nullable: bool,
    #[serde(default)]
    pub allowed: Vec<String>,
}

/// One metric, one version. Everything except `owner` and `description` is part of the fingerprint, together with
/// the compiled SQL and the pack metadata it reads (only what it reads, `crate::fingerprint`): changing any of it
/// without a new version is refused (`metric.changed_without_version`).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MetricDef {
    pub id: String,
    pub version: u32,
    pub owner: String,
    pub label: String,
    pub description: String,
    pub population: Population,
    pub measure: Measure,
    /// Counted once per value of this field, inside each bucket (for "per tutor" metrics).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub per: Option<String>,
    /// Absent for snapshot metrics (grain `total` only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<TimeBasis>,
    pub grains: Vec<Grain>,
    #[serde(default)]
    pub dimensions: Vec<String>,
    #[serde(default)]
    pub exclusions: Exclusions,
    pub access: Access,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Population {
    pub entity: String,
    /// CEL over the entity's fields, its refs (`occurrence.status`) and relations (`reports.exists(...)`).
    pub filter: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Measure {
    Count,
    Distinct {
        field: String,
    },
    /// Integer sum of a CEL expression (timestamps read as epoch seconds). `display_scale` divides for display only.
    Sum {
        expr: String,
        unit: String,
        display_scale: u32,
    },
    /// Population rows matching `numerator` over all population rows. Both counts are kept; the ratio is derived.
    Ratio {
        numerator: String,
    },
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TimeBasis {
    /// A timestamp field of the entity or of one of its refs.
    pub field: String,
    pub zone: ZoneRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ZoneRule {
    /// The tenant's `tenant.time_zone` config value (overlays: tenant, pack, platform default).
    Tenant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Grain {
    Day,
    Week,
    Month,
    Total,
}

impl Grain {
    pub fn as_str(self) -> &'static str {
        match self {
            Grain::Day => "day",
            Grain::Week => "week",
            Grain::Month => "month",
            Grain::Total => "total",
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Exclusions {
    /// Lifecycle states dropped from the population (ids, validated against the blueprint).
    #[serde(default)]
    pub states: Vec<String>,
    /// `true` only with a written reason (QA and test metrics). Default: synthetic parties are excluded.
    #[serde(default)]
    pub include_synthetic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub include_synthetic_reason: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Access {
    /// Roles that may see the metric at all.
    pub roles: Vec<String>,
    /// Cedar entity type whose `view` policies scope the population (app: residual; BI: its closure column).
    pub policy_entity: String,
    /// Required when the policy entity's table is not the population's: policy attribute -> population column.
    /// A residual reading an attribute not listed here refuses the metric (fail closed).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub attrs: BTreeMap<String, String>,
}
