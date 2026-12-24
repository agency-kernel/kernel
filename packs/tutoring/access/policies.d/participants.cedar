// ---- begin: whoever takes part in a session may see it (k-participant-view-session) ----
// A group session or a meeting has more people than its provider and its beneficiary: a pupil or a tutor on its roster, a
// referent who observes. Each sees the session they are on (their own participation, in their own agency), and with it
// receives the messages sent about it. Seeing is all: they change nothing, and the people it names keep their own
// policies (another participant's row, a name). A field event stays with its staff and its provider: its record holds
// its budget. An archived session stays hidden (`hide-archived`).
@id("participant-learner-session")
permit (principal in Role::"learner", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant && resource.participants in principal && resource.kind != "field_event" };

@id("participant-tutor-session")
permit (principal in Role::"tutor", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant && resource.participants in principal && resource.kind != "field_event" };

@id("participant-referent-session")
permit (principal in Role::"referent", action == Action::"view", resource is Occurrence)
when { resource.tenant == principal.tenant && resource.participants in principal && resource.kind != "field_event" };
// ---- end: whoever takes part in a session may see it ----
