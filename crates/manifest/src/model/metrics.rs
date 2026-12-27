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
    /// The sum of `of` over the sum of `over`, both whole numbers (places taken over places offered). A record missing
    /// either adds to neither.
    Ratio,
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
            MeasureKind::Ratio => "ratio",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MetricDecl {
    /// Stable id: a figure whose meaning changes gets a new one.
    pub id: String,
    /// i18n key of its name (a pack's measure).
    #[serde(default)]
    pub label: String,
    /// Its name per language, English at least (an agency's own measure, which has no `label`).
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    /// The blueprint it counts, one the generic list serves.
    pub entity: String,
    pub measure: MeasureKind,
    /// The measured field: a `list.measure` name (sum, average, median, ratio) or a filterable field (distinct).
    #[serde(default)]
    pub of: Option<String>,
    /// Ratio only: the `list.measure` name it is divided by.
    #[serde(default)]
    pub over: Option<String>,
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
    /// What it should reach. An agency sets its own for a pack's measure in `metrics.goals`.
    #[serde(default)]
    pub goal: Option<Goal>,
}

/// What a figure should reach, in the figure's own unit (a share or a ratio: 0.8 is 80 %).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Goal {
    pub value: f64,
    /// Short of the goal but still acceptable up to here; beyond it is a warning.
    #[serde(default)]
    pub warn: Option<f64>,
    pub better: Better,
}

/// Which side of its goal a figure should be on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Better {
    More,
    Less,
}

impl Better {
    pub fn as_str(self) -> &'static str {
        match self {
            Better::More => "more",
            Better::Less => "less",
        }
    }
}

impl Goal {
    /// Above any figure of an agency, and small enough to stay exact.
    const MOST: f64 = 1e12;

    /// Its numbers make sense: none negative or out of bounds, the warning on the worse side of the goal.
    pub fn fits(&self) -> bool {
        let ok = |n: f64| (0.0..=Goal::MOST).contains(&n);
        ok(self.value)
            && self.warn.is_none_or(|w| {
                ok(w)
                    && match self.better {
                        Better::More => w <= self.value,
                        Better::Less => w >= self.value,
                    }
            })
    }

    /// The goals of a `metric_goals` value by measure id, or nothing when its shape is wrong. Whether each measure
    /// exists is the kernel's check.
    pub fn set(v: &Json) -> Option<BTreeMap<String, Goal>> {
        let set: BTreeMap<String, Goal> = BTreeMap::deserialize(v).ok()?;
        set.iter()
            .all(|(id, g)| crate::validate::ident(id) && g.fits())
            .then_some(set)
    }
}

impl MetricDecl {
    /// The part that does not go with its kind: a missing one it needs, or one it does not take.
    pub fn misfit(&self) -> Option<&'static str> {
        use MeasureKind::*;
        let counts = matches!(self.measure, Count | Share);
        if self.of.is_some() == counts {
            Some("of")
        } else if self.over.is_some() != (self.measure == Ratio) {
            Some("over")
        } else if self.once_per.is_some() && !counts {
            Some("once_per")
        } else if self.part.is_some() != (self.measure == Share) {
            Some("part")
        } else if self.goal.is_some_and(|g| !g.fits()) {
            Some("goal")
        } else {
            None
        }
    }

    /// The measures of a `metric_set` value, or nothing when its shape is wrong: each complete, under an id of its own,
    /// and named in English at least. How long a name may be and whether each
    /// fits its entity are the kernel's checks.
    pub fn own_set(v: &Json) -> Option<Vec<MetricDecl>> {
        let set: Vec<MetricDecl> = Vec::deserialize(v).ok()?;
        let mut ids = BTreeSet::new();
        set.iter()
            .all(|d| {
                crate::validate::ident(&d.id)
                    && ids.insert(d.id.as_str())
                    && d.label.is_empty()
                    && d.labels.contains_key("en")
                    && d.labels.iter().all(|(lang, name)| {
                        crate::i18n::canonical_tag(lang).as_ref() == Some(lang)
                            && !name.trim().is_empty()
                    })
            })
            .then_some(set)
    }

    /// An agency's own name for it in `locale`, by the fallback of the pack's labels: `fr-CA`, `fr`, English.
    pub fn own_label(&self, locale: Option<&str>) -> Option<&str> {
        let mut tag = locale.and_then(crate::i18n::canonical_tag);
        while let Some(t) = tag {
            if let Some(v) = self.labels.get(&t) {
                return Some(v);
            }
            tag = t.rsplit_once('-').map(|(rest, _)| rest.to_string());
        }
        self.labels.get("en").map(String::as_str)
    }
}

/// One entry of a blueprint's `list.measure`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum MeasureField {
    Field(String),
    Span(SpanDecl),
}

/// From one field to another of the same type: a time in `unit` (days only between two dates), or `number` between two
/// whole numbers. A record missing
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
    /// The difference of two whole numbers (`from` the smaller): places offered less places left.
    Number,
}

impl SpanUnit {
    pub fn as_str(self) -> &'static str {
        match self {
            SpanUnit::Minutes => "minutes",
            SpanUnit::Hours => "hours",
            SpanUnit::Days => "days",
            SpanUnit::Number => "number",
        }
    }

    /// Seconds in one unit of time.
    pub fn seconds(self) -> Option<i64> {
        match self {
            SpanUnit::Minutes => Some(60),
            SpanUnit::Hours => Some(3_600),
            SpanUnit::Days => Some(86_400),
            SpanUnit::Number => None,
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
