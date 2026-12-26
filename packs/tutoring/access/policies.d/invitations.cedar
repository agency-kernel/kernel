// ---- begin: invitations by message (f-invites-email) ----
// The declared principal `invitations` (automations.yaml) reads the invitation it writes about. Nobody gains a right.
@id("automation-invitations")
permit (principal in Role::"system_invitations", action == Action::"view", resource is Invitation)
when { resource.tenant == principal.tenant };
// ---- end: invitations by message ----
