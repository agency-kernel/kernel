# 022. Matching produces proposals, people decide

- **Status:** accepted (ranking cost checked by spike S5, 26 Nov 2026)
- **Date:** 2026-11-26

## Context

Pairing providers with beneficiaries (and drafting group sessions) is central in the audited product: constraints
(level, subject, slot, programme, zone, qualification, gender preference), ranking, remaining capacity, accept/refuse.

## Decision

A core **Matching** module: candidate query from CEL constraints compiled to SQL (the same path as Cedar residuals,
so access filtering applies), scoring rules declared in the pack, **Proposals** with reasons, expiry and an
accept/refuse workflow (Restate), and a capacity ledger. Group drafts use the same engine and are not saved until
confirmed. A plugin may supply a scoring function (WASM, ADR 009), never the candidate set.

**S5 result:** a plugin scoring function over 10,000 candidates costs about 0.7 ms in one batched call (10× native,
negligible against the candidate query). Rules: the scoring hook is batched, receives only the features the core
selects, has no imports; built-in pack scoring stays native. The cost to watch is the candidate query (CEL → SQL plus
the Cedar filter), measured in slice work.

**As built (27 Nov 2026, branch `feat/matching`, crate `mod-matching`):**
- A pack declares matchers in `packs/<pack>/matching.yaml` (format `matching/1`): typed request fields, candidate
  windows and a capacity ledger (each an entity with a party field), scoring rules with weights, the proposal's and the
  outcome's field mappings, the module-only commands that accept and take, and an optional group gate. The module
  names nothing of the pack; limits and each rule's weight are registry keys (`matching.*`, `weight_key`), so a
  pack or tenant tunes them. Proposals are created by the module only (`create.module_only`): a client cannot forge
  one on the generic edge.
- Constraints are a **closed CEL subset** with an exact typed-filter form (comparisons of `candidate.<field>` with a
  literal or a required request field, `&&`, `||`, `== null`, `in [literals]`), compiled at load. The candidate query
  is two lists through the record port, each a typed `ListFilter` (records 1.1) the kernel compiles inside the
  caller's view residual: the ledger rows with room for what is asked, then their windows (`party in [...]`). Nothing
  is filtered in memory; the candidate cap is reported (`truncated`).
- The accept/refuse workflow is the kernel's unit of work, not Restate: an accept is one batch (the outcome, the
  ledger's module-only take, the proposal's module-only accept with its version). Expiry is a guard on the accept;
  moving stale proposals to an expired state waits for module timer kinds. The take locks the ledger row and the
  blueprint rule `remaining >= 0` holds on the row as written, so concurrent accepts cannot overbook.
- Group drafts run the same candidate query with the group's size as the need and write nothing; a confirm checks
  the chosen party again under the caller's view and writes one accepted proposal and one outcome per member.
- What parties already hold (21 Dec, `holds:` of a matcher): each party's status on one side, writing nothing
  (`/v1/matching/status`): its live outcomes against its places (a fixed number or a ledger field), `unassigned`,
  `partial` or `assigned` and how many are left. The lists are the caller's own, so a hidden pair is not counted;
  on a ledger side what is left is capped by the ledger's `remaining`, so the status agrees with what an accept
  allows. At most `matching.candidates_max` parties per call. The same grade on the person list (27 Dec,
  G-PCW-41): `matching_status` is a read-model fill (`fills:` of a blueprint: one count against another, capped by
  a third, 0, 1 or 2 with a label each), the pairs that hold a place against the active ledger's `slots`, capped
  by its `remaining`, one place with no ledger. It sorts and filters like a count and reads under the reader's view
  like the counts it is made of, so the list and the matching page agree for one reader.
- The slot check (`holds.slot`, `/v1/matching/slot-check`): a party's agreed proposals whose slot overlaps the one
  asked (the pair does not carry the slot, its proposal does), kept while their linked outcome is live (a second
  typed list, `id in [...]`), so an ended pair frees its slot. The caller's own lists only.
- Both perspectives (`/v1/matching/candidates`, `/v1/matching/counterparts`): the candidates a proposal would name,
  ranked, writing nothing; and the people of one side whose window fits a slot (a side's `find:`: its windows, kept
  when the party is in the side's pool), each with its status, split into unmatched (a place left) and matched.
  Pupils for a provider's slot and providers for a pupil's are the same code over two declarations.
- An accept or a group confirm naming a party that already holds all its places on a side with fixed places (a
  beneficiary with a live pair) is refused (`matching.already_held`, naming only the side) before anything is
  written. Unlike the status, it counts every live pair of the tenant, read as the flow principal (the pack's
  `system-flow-read-engagement`, view on pairs only): a pupil is matched once, whoever can see the first pair. Two
  concurrent accepts for the same beneficiary are not serialised (no row to lock): see lessons kmod-bundle-1.
- Compatibility rules (22 Dec, `compatibility:` of a matcher; amendment 4, k-match-compatibility): who may be paired
  with whom, whoever asks. Each rule is CEL over one variable per side of `holds:` (that side's person record) and
  has a bool registry key (`matching.rule.*`, on by default), so a pack or tenant turns it off. The tutoring pack
  declares a gender rule (a male provider only for a male beneficiary; no recorded gender counts as not male) and a
  level rule (a provider who lists levels takes only those; a beneficiary with no level goes to one who lists none).
  - **Read as a declared principal.** A rule reads fields the caller may not see (gender is internal), so the person
    records are read as the matcher's `principal` (declared in `automations.yaml`, role `system_<id>`, through
    `Manifest::principal_ctx`), whose one policy file grants view and view_internal on persons of the tenant only.
    The caller gets the parties that fit and nothing else: no field, no rule name, one refusal for every rule
    (`matching.incompatible`). A caller who cannot read gender gets the same list as one who can.
  - **Over a set the caller already reached.** The rules narrow the parties of the candidate query after its ledger
    list (one typed list of their persons by party, `party in [...]`) and before the windows, so the result is what
    a SQL filter on that set would give, and a rule never reaches a party the caller's own lists did not. This is
    the one in-memory step of the candidate query: the persons are not joined to ledgers in SQL, and the rules use
    CEL the typed filter cannot express (list membership of a scalar, "no value"). The candidate cap and
    `truncated` are unchanged.
  - **Which record a rule reads.** A party is an actor; `actor_id` is not unique on persons, so one actor can have
    two (a provider who is also a parent). Every record of a party is judged, and the pair fits only when every
    combination fits, so the answer never depends on row order. A rule may say `of: any` instead: it then needs one
    fitting combination, for a state a person has on one record at least (an active record beside an archived one,
    RULE-CORE2-004); the answer still does not depend on row order. Such a rule names the kind of record it is about
    (`provider.kind == 'tutor'`), so a record of the party's other kind (the parent's) never stands in for it. A party with no person record reads as one record
    of nulls: it fits a rule that treats an unknown value as allowed (a provider with no gender, no levels) and fails
    one that needs a value (a beneficiary with no level for a provider who lists levels). The persons are read in
    one list of at most two records a party; a full page is refused rather than judged on part of the records.
  - **What the answer still tells.** The rules are about hidden fields, so their effect is visible: a caller
    without `view_internal` who sees every male provider missing from a pupil's list, or an accept of a known male
    provider refused, learns that the pupil is not recorded as male (and the like for levels). ADR 004 counts such a
    refusal as telling the hidden value. Here it is the price of the rule itself, and no form of the rule hides it;
    the rule is a setting a tenant can turn off. The owner accepted this on 23 Dec 2026 ("Yes, accept it", asked
    with k-match-compatibility part 1b).
  - **Only what the caller may know.** The searched side's parties come from the caller's own ledger list. The
    fixed parties come from the request body, so they are first listed as the caller: one the caller does not see
    is judged as a party with no person record. Asking about a pupil the caller gets 404 on tells nothing of its
    gender or level. A group is checked for every member (the draft and the confirm), whatever the order of the
    list. The persons are read below `kernel.list_limit_max`, so a clamped read cannot pass for a whole one.
  - An accept's pair is judged again when it is written, so a proposal made while a rule was off, or before a
    person's record changed, is refused once the pair breaks a rule that is on. Since 27 Dec this is the module's
    write check on the outcome's create (below), not a second check in the accept: the two judged the same pair
    with the same principal and refusal, so no test could tell them apart. A matcher with compatibility rules loads
    only when its module declares a write check on the outcome entity. The accept's other refusals before its write
    (`matching.already_held`, which names only the side) may now answer before an incompatible pair's; capacity,
    expiry and a decided proposal still come after it. The check runs as the
    accepter: one who cannot see the pupil judges it unknown, so a valid pair of a male or level-bound provider is
    refused. In tutoring every accepter sees the pupil (managers; coordinators, on the proposals of their sites;
    remote coordinators, who view every person); a pack whose accepters may not must keep that in mind.
  - **Both directions** (26 Dec): `/v1/matching/counterparts` takes `of`, a party of the other side, and keeps only
    the people found who pair with it, by the same rules read as the same principal: pupils for a male provider's
    slot are the boys, as providers for a girl are not the male ones. Either side of `holds:` may be the searched
    one; `of` the other one is judged as a fixed party (one the caller does not see reads as unknown). Without `of`
    the search pairs nobody and keeps everyone. A matcher whose searched side has not exactly one other side refuses
    `of` (`matching.of_needs_one_other_side`).
  - **Subjects** (26 Dec): a matcher's `person.items` reads lists a person's json field names (`subjects`: the ref
    items of `subject_ids`) with the person, as the same principal and under the same cap, and `params` passes text
    settings into the rules. The tutoring rule `matching.rule.subject` (off by default: until an agency's subjects
    carry their kinds a pupil with none would get nobody): all of the beneficiary's subjects' kinds together are among
    the provider's (both needs both); when a subject of either side has no kind, kinds are not compared and one shared
    subject (the same, or one the parent of the other) is enough for the pair; a beneficiary with no subject fits
    nobody; a provider with none follows
    `matching.provider_without_subject` (compatible or excluded). A subject's kinds are its ref item's `kinds`.
- Not built: the WASM scoring hook (packs score natively), availability exceptions as a negative constraint (needs
  an `exists` term over a relation).
- A pair made by hand (26 Dec, the orchestrator's choice b of two): a matcher's compatibility rules also judge an
  outcome written without a proposal (an engagement created on the records route, by a command, by an import or by
  a cascade, or one whose provider or beneficiary changes). The rules stay in one place, `compatibility:` with its
  settings and principal: the matching module judges those writes through a kernel write check
  (`kernel_api::write_check`, kernel `write_checks`) rather than the pack repeating the CEL as record rules. The
  kernel part names no matching word: a module declares `provides.write_checks` (entities), the host registers its
  `WriteCheck`, and the kernel calls it on its one create and its one update, in the write's own transaction, with
  reads in that transaction as the writer or a declared principal. While the module is on, a write with no check
  registered is refused (fail closed); an error of the check refuses the write. A pair already stored is not judged
  again until a write changes it. The matching module's check (`mod_matching::write_check`) judges a matcher's
  outcome on its create and on a change of a side's party, once every side has one, with `compatible` itself (the
  same principal, settings and refusal as an accept), reading through the write check's reads; it skips nothing
  else of the pair. The tutoring pack declares `write_checks: [engagement]`; its parties are not updatable, so only
  the create is reachable there. The server registers the check at start and in `app`; any other host or test
  that builds a kernel on the tutoring pack calls `server::register_write_checks`, or every create of an engagement
  is refused (500). Unlike a proposal's
  candidates (found from the caller's own ledgers), the provider of a pair made by hand is the writer's pick, read
  by the rules as the matching principal: on a create the write checks run last, after the kernel's own refusals
  (record rules, which refuse a party the writer does not see), so the answer tells nothing of a person out of
  their sight. At start a kernel whose modules declare write
  checks nobody registered stops (`Kernel::check_write_checks`).
- Ending a pair gives the provider's place back (22 Dec 2026, planning T7): a cascade of `end_pair` runs the ledger's
  `release_places` as the `pair_end` principal, bounded by the commitment less the pairs still live.

## Alternatives considered

- Matching as an optimisation service (solver): later, behind a port, for scheduling-heavy packs.

## Consequences

- Every proposal is explainable (which rules, which scores): needed for fairness questions.

## How it is enforced or revisited

`crates/server/tests/matching.rs`: no proposal names a candidate the requesting user may not see
(`proposals_name_only_candidates_the_caller_may_see`), capacity never goes negative under concurrent accepts
(`concurrent_agreements_cannot_overbook`, five rounds behind a barrier), a group confirm re-checks its choice, and
the module-only commands are refused on the generic edges; each protection has a mutation (`matching-*` in
`tests/mutations.d/`). Constraint compilation is checked at load (`manifest::matching`). A generated property test
over random requests and policies is still to do.
