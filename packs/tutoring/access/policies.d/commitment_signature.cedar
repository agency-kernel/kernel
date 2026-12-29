// ---- begin: signatures of the commitments (ADR 050) ----
// A tutor or a guardian reads their own signatures and adds one through the onboarding module's sign step (the entity is created
// by a module alone and never changed). Staff read those in their scope; nobody signs for someone else.
@id("tutor-own-commitment-signatures")
permit (principal in Role::"tutor", action in [Action::"view", Action::"create"], resource is CommitmentSignature)
when { resource.tenant == principal.tenant && resource.person == principal };

@id("parent-own-commitment-signatures")
permit (principal in Role::"parent", action in [Action::"view", Action::"create"], resource is CommitmentSignature)
when { resource.tenant == principal.tenant && resource.person == principal };

@id("coordinator-commitment-signatures")
permit (principal in Role::"coordinator", action == Action::"view", resource is CommitmentSignature)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("remote-coordinator-commitment-signatures")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is CommitmentSignature)
when { resource.tenant == principal.tenant && resource.site in Role::"remote_coordinator".scope };

@id("manager-commitment-signatures")
permit (principal in Role::"manager", action == Action::"view", resource is CommitmentSignature)
when { resource.tenant == principal.tenant };

// The system timer has no job on them.
@id("no-system-reads-commitment-signatures")
forbid (principal in Role::"system_timer", action, resource is CommitmentSignature);
// ---- end: signatures ----
