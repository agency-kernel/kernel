// ---- begin: holidays close days (k-holidays-close-days) ----
// The scheduling module reads which holidays cover a site as the declared principal `calendar`: the periods, the units
// above the site and the site's zone. It writes nothing, and what it reads reaches nobody but as a day that is closed.
@id("calendar-holidays")
permit (principal in Role::"system_calendar", action == Action::"view", resource is Period)
when { resource.tenant == principal.tenant };

@id("calendar-units")
permit (principal in Role::"system_calendar", action == Action::"view", resource is OrgUnitRecord)
when { resource.tenant == principal.tenant };

@id("calendar-zones")
permit (principal in Role::"system_calendar", action == Action::"view", resource is SiteProfile)
when { resource.tenant == principal.tenant };

@id("calendar-no-inbox")
forbid (principal in Role::"system_calendar", action, resource is Inbox);
// ---- end: holidays close days ----
