// ADR 045: the signed-in person's own push devices (kernel entity `Devices`, crates/kernel/src/push_devices.rs):
// every person lists, registers and removes their own, and only their own. The kernel sets the owner from the
// session's actor (never from the request), binds every query to it, and refuses a caller acting for someone.
@id("own-devices")
permit (principal, action in [Action::"view", Action::"edit"], resource is Devices)
when { resource.owner == principal && resource.tenant == principal.tenant };
