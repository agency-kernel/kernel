// ---- begin: classes of schools (k-school-classes) ----
// Managers keep the classes of the units they manage, as they keep the profiles of the schools there; coordinators those of
// their sites, as they keep the pupil groups and the rooms; remote coordinators read them, as they do the profiles.
// Nobody else reads one (deny by default), but the system timer, which reads every record: a class names no person.
@id("manager-school-classes")
permit (principal in Role::"manager", action in [Action::"view", Action::"edit", Action::"create"], resource is SchoolClass)
when { resource.tenant == principal.tenant && resource.site in Role::"manager".scope };

@id("coordinator-school-classes")
permit (principal in Role::"coordinator", action in [Action::"view", Action::"edit", Action::"create"], resource is SchoolClass)
when { resource.tenant == principal.tenant && resource.site in Role::"coordinator".scope };

@id("remote-coordinator-sees-school-classes")
permit (principal in Role::"remote_coordinator", action == Action::"view", resource is SchoolClass)
when { resource.tenant == principal.tenant };
// ---- end: classes of schools ----
