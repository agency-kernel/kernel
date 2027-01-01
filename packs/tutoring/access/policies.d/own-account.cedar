// ADR 048: the signed-in person's own account (kernel entity `Account`, crates/kernel/src/erase/own.rs): every person sees
// whether its erase was asked for, and calls it off. Who may ask is the agency's setting `people.erase_self_roles`. The
// kernel sets the owner from the session's actor, and refuses a caller acting for someone.
@id("own-account")
permit (principal, action in [Action::"view", Action::"edit"], resource is Account)
when { resource.owner == principal && resource.tenant == principal.tenant };
