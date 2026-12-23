//! Measures (ADR 025): one definition per figure, declared by a pack (`metrics.yaml`) and computed by the kernel under
//! the reader's own list access.
use super::*;

/// `packs/<pack>/metrics.yaml`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricsFile {
    pub format: String,
    pub metrics: Vec<MetricDecl>,
}

/// What a measure computes over the records its reader may see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeasureKind {
    /// The records, or with `once_per` each value of that field once (a series counted once).
    Count,
    /// The distinct values of `of`.
    Distinct,
    Sum,
    Average,
    Median,
    /// The counted records that also match `part`, over all of them.
    Share,
}

impl MeasureKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MeasureKind::Count => "count",
            MeasureKind::Distinct => "distinct",
            MeasureKind::Sum => "sum",
            MeasureKind::Average => "average",
            MeasureKind::Median => "median",
            MeasureKind::Share => "share",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricDecl {
    /// Stable id: a figure whose meaning changes gets a new one.
    pub id: String,
    /// i18n key of its name.
    pub label: String,
    /// The blueprint it counts, one the generic list serves.
    pub entity: String,
    pub measure: MeasureKind,
    /// The measured field: a `list.measure` name (sum, average, median) or a filterable field (distinct).
    #[serde(default)]
    pub of: Option<String>,
    /// Count and share only: records with the same value of this filterable field count once, a record without one
    /// counts for itself.
    #[serde(default)]
    pub once_per: Option<String>,
    /// Which records it covers: a typed list filter (docs/filters.md).
    #[serde(default)]
    pub filter: Option<Json>,
    /// Share only: which of them are the part.
    #[serde(default)]
    pub part: Option<Json>,
    /// The filterable date or instant a period applies to.
    #[serde(default)]
    pub time: Option<String>,
    /// The fields it may be cut by.
    #[serde(default)]
    pub by: Vec<String>,
}

impl MetricDecl {
    /// The part that does not go with its kind: a missing one it needs, or one it does not take.
    pub fn misfit(&self) -> Option<&'static str> {
        use MeasureKind::*;
        let counts = matches!(self.measure, Count | Share);
        if self.of.is_some() == counts {
            Some("of")
        } else if self.once_per.is_some() && !counts {
            Some("once_per")
        } else if self.part.is_some() != (self.measure == Share) {
            Some("part")
        } else {
            None
        }
    }
}

/// One entry of a blueprint's `list.measure`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum MeasureField {
    Field(String),
    Span(SpanDecl),
}

/// The time from one field to another of the same type, in `unit` (days only between two dates). A record missing
/// either adds nothing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpanDecl {
    pub name: String,
    pub from: String,
    pub to: String,
    pub unit: SpanUnit,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpanUnit {
    Minutes,
    Hours,
    Days,
}

impl SpanUnit {
    pub fn as_str(self) -> &'static str {
        match self {
            SpanUnit::Minutes => "minutes",
            SpanUnit::Hours => "hours",
            SpanUnit::Days => "days",
        }
    }

    pub fn seconds(self) -> i64 {
        match self {
            SpanUnit::Minutes => 60,
            SpanUnit::Hours => 3_600,
            SpanUnit::Days => 86_400,
        }
    }
}

impl MeasureField {
    pub fn name(&self) -> &str {
        match self {
            MeasureField::Field(f) => f,
            MeasureField::Span(s) => &s.name,
        }
    }
}
