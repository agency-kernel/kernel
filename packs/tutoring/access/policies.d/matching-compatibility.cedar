// ---- begin: persons read by the matching principal (ADR 022 amendment 4, k-match-compatibility) ----
// The matcher's compatibility rules (packs/tutoring/matching.yaml) read both persons of a pair, internal fields
// included (gender), for whoever asks: a coordinator who cannot see gender must still never get a pair that breaks
// the rule. The matching module reads them as the principal `matching`, in the caller's tenant only, and returns
// only the parties that fit: no field, no rule name, no count of who was left out. It writes nothing as this
// principal and reads nothing else through this file. No person gains a view from it (users never hold `system_`).
@id("system-matching-reads-persons")
permit (principal in Role::"system_matching", action in [Action::"view", Action::"view_internal"], resource is Individual)
when { resource.tenant == principal.tenant };
// ---- end: persons read by the matching principal ----
