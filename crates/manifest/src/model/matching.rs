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

impl Manifest {
    pub fn matcher(&self, id: &str) -> Option<&MatcherDecl> {
        self.matching.matchers.iter().find(|m| m.id == id)
    }
}
