// ---- begin: naming a pair's referent (k-pair-lifecycle) ----
// Naming a pair's referent makes them the follow-up manager of its two people (blueprints/engagement.yaml `cascades`),
// written by the declared principal `pair_referent` in the same unit of work and never on its own. No person gains a
// right on those records from it, but the manager reads whom they follow, as when staff name one by hand.
@id("pair-referent-people")
permit (principal in Role::"system_pair_referent", action in [Action::"view", Action::"edit"], resource is Individual)
when { resource.tenant == principal.tenant };

@id("pair-referent-no-inbox")
forbid (principal in Role::"system_pair_referent", action, resource is Inbox);
// ---- end: naming a pair's referent ----
