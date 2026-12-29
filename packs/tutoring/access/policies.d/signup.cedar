// Self sign-ups (f-self-signup): the kernel's sign-up route files a request as the identity callback
// (`system_webhook`); coordinators see and decline the requests of their scope. Approving runs the module-only
// `approve` through the kernel's approve route, which also checks the chosen person is in the coordinator's reach.
@id("signup-files-requests")
permit (principal in Role::"system_webhook", action in [Action::"view", Action::"create"], resource is Signup)
when { resource.tenant == principal.tenant };

@id("coordinator-signups")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit"], resource is Signup)
when { resource.tenant == principal.tenant && resource.org_unit in Role::"coordinator".scope };

// The system timer reads every record of the agency (`system-timer-read`); no timed job needs a request, which holds the
// provider subject and email of someone who is not a member yet, so it reads none (as for private reports).
@id("no-system-timer-reads-signups")
forbid (principal in Role::"system_timer", action, resource is Signup);

// A request of a type the agency opens at once (`identity.signup_opens`, kernel `identity::signup_open`) runs as the
// opening's own principal (`open.run_as`), never as the identity callback, which other webhooks share. It creates the
// requester's person with their verified email (an internal field), only pre-registered (their onboarding starts) and
// only a guardian or a tutor, as the sign-up blueprint's `open` declares; it reads the request's unit, which the
// person's site names, and approves the request for that person. Only the kernel's opening runs as it.
@id("signup-opens-person")
permit (
  principal in Role::"system_signup_open",
  action in [Action::"create", Action::"view", Action::"view_internal"],
  resource is Individual
)
when {
  resource.tenant == principal.tenant && resource.status == "pre_registered" &&
  (resource.kind == "guardian" || resource.kind == "tutor")
};

// The person's rules read their memberships at their site (`site_memberships_seen`): those of the opened roles only.
@id("signup-opens-member")
permit (principal in Role::"system_signup_open", action == Action::"view", resource is Membership)
when { resource.tenant == principal.tenant && (resource.role == "parent" || resource.role == "tutor") };

@id("signup-opens-site")
permit (principal in Role::"system_signup_open", action == Action::"view", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant };

@id("signup-opens-request")
permit (principal in Role::"system_signup_open", action in [Action::"view", Action::"edit"], resource is Signup)
when { resource.tenant == principal.tenant };
