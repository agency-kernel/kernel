//! Matching declarations (ADR 022, `packs/<pack>/matching.yaml`): what a person asks for, which records are
//! candidates and under which constraints, how candidates are scored, what a proposal and its accepted outcome
//! write, and how a group draft is allowed. The matching module (`mod-matching`) reads these and names no entity,
//! field, state or command of the pack itself.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct MatchingFile {
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub matchers: Vec<MatcherDecl>,
}

/// One matcher: a request, candidate windows, a capacity ledger, scoring rules, proposals and their outcome.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MatcherDecl {
    pub id: String,
    pub label: String,
    /// The module whose routes run this matcher (its entities are gated with it).
    pub module: String,
    /// What a person asks for: typed like command inputs (blueprint field types, `required`, `min`/`max`,
    /// `options`). Unknown request fields are refused.
    pub request: Vec<InputDecl>,
    /// Candidate windows: rows of `entity`, each naming one party (`party`). Every constraint is CEL over
    /// `candidate` (the row) and `request`, compiled at load to the kernel's typed filter, so it runs as SQL inside
    /// the caller's view residual.
    pub windows: SourceDecl,
    /// The capacity ledger: one row per party with what it can still take (`remaining`), lowered by the
    /// module-only command `take` (input `count`) in the accept's unit of work. Constraints as for windows; a
    /// candidate needs `remaining` at least the size of what is asked (one, or the group's size).
    pub capacity: CapacityDecl,
    /// Scoring rules: CEL over `request`, `window` and `ledger` (the candidate's two rows); a rule that holds adds
    /// its weight, read from its declared config key (`weight_key`). Every proposal keeps the rules that held (explainable, ADR 022).
    #[serde(default)]
    pub scoring: Vec<ScoreDecl>,
    pub proposal: ProposalDecl,
    pub outcome: OutcomeDecl,
    /// Group drafts: absent, the matcher drafts no groups.
    pub group: Option<GroupDecl>,
    /// What each party already holds (its live outcomes): read by the matching status.
    /// Absent, the matcher answers neither.
    pub holds: Option<HoldsDecl>,
    /// Compatibility rules over both parties' person records (ADR 022, amendment 4). Absent, any pair fits.
    pub compatibility: Option<CompatDecl>,
}

/// Rules a pair must meet, whoever asks: CEL over one variable per side of `holds` (that side's person record).
/// The records are read as the declared `principal`, so a rule may read fields the caller cannot see; the caller
/// only gets the parties that fit, never which rule kept one out.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompatDecl {
    /// A principal of `automations.yaml`; its policies are all it reads.
    pub principal: String,
    /// The person entity and its field naming the party (the parties of windows, ledgers and proposals).
    pub person: PersonDecl,
    /// The request field naming each side's party, for every side but the one searched (the proposal's party).
    pub request: std::collections::BTreeMap<String, String>,
    pub rules: Vec<CompatRule>,
    /// Declared keys the rules read as `params.<name>` (the tenant's value), for rules a bool cannot say.
    #[serde(default)]
    pub params: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonDecl {
    pub entity: String,
    pub party: String,
    /// Records a person names in a list field, read with it: each side's map then holds `<name>`, the list of
    /// those records (in the field's order; one the principal cannot read is left out).
    #[serde(default)]
    pub items: std::collections::BTreeMap<String, ItemsDecl>,
}

/// A list field of the person (uuids, as JSON) and the entity its ids name.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemsDecl {
    pub field: String,
    pub entity: String,
}

/// One rule: applied while its declared bool key (`setting`) is on.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompatRule {
    pub name: String,
    pub setting: String,
    pub when: String,
    /// Over which records of the sides the rule must hold, when a party has several (one actor, two persons):
    /// `every` combination (the default), or `any` one of them.
    #[serde(default)]
    pub of: RuleOf,
}

/// How a rule reads a party with several person records. `every`: each record must fit, so one old record with
/// another gender or level keeps the pair out. `any`: one fitting combination is enough, for a rule about a state a
/// person has on one record at least (an active record beside an archived one).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleOf {
    #[default]
    Every,
    Any,
}

/// What parties already hold: the live outcomes of a party on each side, counted against its places (the matching
/// status). A read through the caller's view: a hold the caller may not see is not counted.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HoldsDecl {
    /// Constraints over the outcome entity that make an outcome live (an active pair, not an ended one). Literals
    /// only: no request is at hand.
    pub live: Vec<ConstraintDecl>,
    /// The sides a party can be on, each with the outcome's and the proposal's field naming it.
    pub sides: Vec<SideDecl>,
    /// The slot check: request fields it takes (a subset of the matcher's request) and constraints over the
    /// proposal entity that say a proposal's slot overlaps the one asked. Absent, no slot check.
    pub slot: Option<SlotDecl>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SideDecl {
    pub name: String,
    /// The outcome's uuid field naming the party on this side.
    pub outcome: String,
    /// The proposal's uuid field naming the party on this side.
    pub proposal: String,
    /// How many live outcomes the party can hold: a fixed number, or a field of its capacity ledger row.
    pub places: Places,
    /// Who can be on this side for a slot (the other side's perspective). Absent, the side is not searched.
    pub find: Option<FindDecl>,
}

/// The parties of a side that fit a slot: their windows that fit (constraints over `candidate` and the request
/// fields named in `request`, a subset of the matcher's), kept when the party is in the pool (rows of `pool.entity`
/// naming it, literal constraints). Both are typed lists in the caller's view.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindDecl {
    pub request: Vec<String>,
    pub windows: SourceDecl,
    pub pool: SourceDecl,
}

/// A side's places: `places: 1`, or `places: slots` (an int field of the capacity ledger, read under the caller's
/// view; no visible ledger row is no place).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Places {
    Fixed(i64),
    Ledger(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceDecl {
    pub entity: String,
    pub party: String,
    #[serde(default)]
    pub constraints: Vec<ConstraintDecl>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapacityDecl {
    pub entity: String,
    pub party: String,
    /// The int field holding what the party can still take.
    pub remaining: String,
    /// The module-only command that takes `count` (an int input) from `remaining`.
    pub take: String,
    pub count: String,
    /// A uuid input of `take` that records which match the places were taken for (kept in the trail).
    pub reference: Option<String>,
    #[serde(default)]
    pub constraints: Vec<ConstraintDecl>,
}

/// A named constraint (the name explains an empty result and labels the rule).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConstraintDecl {
    pub name: String,
    pub when: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScoreDecl {
    pub name: String,
    /// The declared int config key holding the rule's weight (registry default, pack and tenant values).
    pub weight_key: String,
    pub when: String,
}

/// What a proposal record holds. `fields` are CEL over `request`, `party` (the candidate's party id), `window`,
/// `ledger`, `score` (int), `reasons` (the rules that held, `[{rule, weight}]`) and `expires_at`. `accept` is the
/// module-only command that accepts it and writes the outcome's id into `link`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProposalDecl {
    pub entity: String,
    pub fields: BTreeMap<String, String>,
    /// The proposal's party field (who is proposed): the capacity taken on accept is that party's.
    pub party: String,
    pub accept: String,
    pub link: String,
}

/// The record an accepted proposal creates; `fields` are CEL over `offer` (the proposal as stored).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutcomeDecl {
    pub entity: String,
    pub fields: BTreeMap<String, String>,
}

/// Group drafts: the request field `member` takes each member's value in turn (one proposal and one outcome per
/// member, one capacity take of the group's size). `allowed` gates the draft on a record the request names.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroupDecl {
    pub member: String,
    pub allowed: Option<GateDecl>,
}

/// A record read under the caller's view (`entity`, id from the request field `id`) and a CEL condition over it
/// (`record`); a hidden record refuses like a missing one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GateDecl {
    pub entity: String,
    pub id: String,
    pub require: String,
    /// Declared reason code (409) when `require` does not hold.
    pub refused: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotDecl {
    pub request: Vec<String>,
    pub constraints: Vec<ConstraintDecl>,
}

impl MatcherDecl {
    /// The matcher's request fields named in `names`, as declared.
    pub fn request_subset(&self, names: &[String]) -> Vec<InputDecl> {
        self.request
            .iter()
            .filter(|r| names.contains(&r.name))
            .cloned()
            .collect()
    }

    /// The request fields the slot check takes, as declared in the matcher's request.
    pub fn slot_request(&self) -> Vec<InputDecl> {
        match self.holds.as_ref().and_then(|h| h.slot.as_ref()) {
            Some(s) => self.request_subset(&s.request),
            None => vec![],
        }
    }
}

impl Manifest {
    pub fn matcher(&self, id: &str) -> Option<&MatcherDecl> {
        self.matching.matchers.iter().find(|m| m.id == id)
    }
}
