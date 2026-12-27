// ---- begin: weekly windows seen by the onboarding profile checks (#120) ----
// A tutor's hand-in and its validation check every current slot of theirs and every window of the programmes they
// chose, not only the caller's view: a tutor reads no programme's windows, a reviewer may not read every slot, and
// the answer must not depend on who asks. The onboarding module reads them as the flow principal, names a slot only
// when the caller may read it and never names a window; it writes nothing through this file. No person gains a view
// from it.
@id("system-flow-read-availability")
permit (principal in Role::"system_flow", action == Action::"view", resource is Availability)
when { resource.tenant == principal.tenant };
// ---- end: weekly windows seen by the onboarding profile checks ----
