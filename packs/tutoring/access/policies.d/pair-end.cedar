// ---- begin: ending a pair (planning T7) ----
// What the end of a pair does to other records (blueprints/engagement.yaml `cascades`) is written by the declared
// principal `pair_end`, in the unit of work of the command and never on its own: it cancels sessions, gives places
// back and clears the two people's follow-up manager. It reads pairs to count those still live, creates nothing and
// reads nothing else. No person gains a right from it.
@id("pair-end-writes")
permit (principal in Role::"system_pair_end", action in [Action::"view", Action::"edit"], resource is Occurrence)
when { resource.tenant == principal.tenant };

@id("pair-end-places")
permit (principal in Role::"system_pair_end", action in [Action::"view", Action::"edit"], resource is Capacity)
when { resource.tenant == principal.tenant };

@id("pair-end-people")
permit (principal in Role::"system_pair_end", action in [Action::"view", Action::"edit"], resource is Individual)
when { resource.tenant == principal.tenant };

@id("pair-end-counts-pairs")
permit (principal in Role::"system_pair_end", action == Action::"view", resource is Engagement)
when { resource.tenant == principal.tenant };

@id("pair-end-no-inbox")
forbid (principal in Role::"system_pair_end", action, resource is Inbox);

// The reminders principal reads the pair whose end it announces.
@id("automation-reminders-engagement")
permit (principal in Role::"system_reminders", action == Action::"view", resource is Engagement)
when { resource.tenant == principal.tenant };
// ---- end: ending a pair ----
