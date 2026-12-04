// ---- begin: a provider reads the beneficiaries of their own pairs (lane KD3, G3) ----
// A tutor delivering an active pair (engagement.yaml `access.pairs`: the caller is its provider, its status is
// active) reads its beneficiary's learner record: the name, the level and the other plain fields, never the internal
// ones (learner.yaml `access.internal`: contacts, birth date, notes), which only staff read. Once the pair is paused
// or ended, or for another provider's pair, the record answers like an unknown id. `Role::"tutor".paired` is
// read per request from the engagements, inside the caller's tenant, and only under the tutor head (access::roles).
@id("provider-reads-beneficiary")
permit (principal in Role::"tutor", action == Action::"view", resource is Learner)
when { resource.tenant == principal.tenant && resource has person && Role::"tutor".paired.contains(resource.person) };

// Staff keep reading a learner's contacts, birth date and notes where they read the learner (manager-learners,
// coordinator-learners).
@id("manager-learner-internal")
permit (principal in Role::"manager", action == Action::"view_internal", resource is Learner)
when { resource.tenant == principal.tenant };

@id("coordinator-learner-internal")
permit (principal in Role::"coordinator", action == Action::"view_internal", resource is Learner)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };
// ---- end: a provider reads the beneficiaries of their own pairs ----
