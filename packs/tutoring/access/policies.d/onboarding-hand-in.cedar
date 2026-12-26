// ---- begin: weekly windows seen by the onboarding profile checks (#120) ----
// A tutor's hand-in and its validation count every current slot of theirs, not only the caller's view: a reviewer
// may not read every slot, and the answer must not depend on who asks. The onboarding module reads them as the flow
// principal and writes nothing through this file. No person gains a view from it.
@id("system-flow-read-availability")
permit (principal in Role::"system_flow", action == Action::"view", resource is Availability)
when { resource.tenant == principal.tenant };
// ---- end: weekly windows seen by the onboarding profile checks ----
