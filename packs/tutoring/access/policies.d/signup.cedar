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
