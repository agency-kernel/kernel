// k-user-prefs: the signed-in person's own preferences (kernel entity `Prefs`, crates/kernel/src/user_prefs.rs), such
// as light or dark: every person reads and changes their own, and only their own. The kernel sets the owner from the
// session's actor (never from the request), binds every query to it, and refuses a caller acting for someone.
@id("own-prefs")
permit (principal, action in [Action::"view", Action::"edit"], resource is Prefs)
when { resource.owner == principal && resource.tenant == principal.tenant };
