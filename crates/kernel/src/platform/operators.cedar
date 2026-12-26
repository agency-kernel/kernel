// What each operator role may do on the platform (ADR 029 item 1). Deny by default: an action no rule permits is refused.

@id("operators-view")
permit (principal, action == Action::"view", resource is Operators)
when {
  principal.role == OperatorRole::"platform_admin" ||
  principal.role == OperatorRole::"support" ||
  principal.role == OperatorRole::"read_only"
};

// Who runs the platform: the platform admins' decision alone, and two of them for a new operator or an admin's removal.
@id("operators-change")
permit (principal, action in [Action::"request", Action::"countersign", Action::"end"], resource is Operators)
when { principal.role == OperatorRole::"platform_admin" };

// Every operator reads the log: it is how the platform's own people are held to account.
@id("audit-view")
permit (principal, action == Action::"view", resource is Audit)
when {
  principal.role == OperatorRole::"platform_admin" ||
  principal.role == OperatorRole::"support" ||
  principal.role == OperatorRole::"read_only"
};

// Metadata only: name, environment, placement, suspended or not.
@id("tenants-view")
permit (principal, action == Action::"view", resource is Tenants)
when {
  principal.role == OperatorRole::"platform_admin" ||
  principal.role == OperatorRole::"support" ||
  principal.role == OperatorRole::"read_only"
};

// Closes a tenant to all its people: the platform admins' decision alone.
@id("tenants-set-status")
permit (principal, action == Action::"set_status", resource is Tenants)
when { principal.role == OperatorRole::"platform_admin" };

// Makes the first administrator of a new tenant: the platform admins' decision alone.
@id("tenants-create")
permit (principal, action == Action::"create", resource is Tenants)
when { principal.role == OperatorRole::"platform_admin" };

@id("values-view")
permit (principal, action == Action::"view", resource is Values)
when {
  principal.role == OperatorRole::"platform_admin" ||
  principal.role == OperatorRole::"support" ||
  principal.role == OperatorRole::"read_only"
};

// Which packs run, their candidates, and what a candidate would change in one tenant's config: read only.
@id("packs-view")
permit (principal, action == Action::"view", resource is Packs)
when {
  principal.role == OperatorRole::"platform_admin" ||
  principal.role == OperatorRole::"support" ||
  principal.role == OperatorRole::"read_only"
};

// A platform value holds for every tenant: the platform admins' decision alone.
@id("values-edit")
permit (principal, action == Action::"edit", resource is Values)
when { principal.role == OperatorRole::"platform_admin" };

@id("grants-view")
permit (principal, action == Action::"view", resource is Grants)
when {
  principal.role == OperatorRole::"platform_admin" ||
  principal.role == OperatorRole::"support" ||
  principal.role == OperatorRole::"read_only"
};

// Whoever may ask may decide for a colleague; that nobody decides for themself is the kernel's and the database's rule.
@id("grants-use")
permit (principal, action in [Action::"request", Action::"countersign", Action::"end", Action::"read"], resource is Grants)
when {
  principal.role == OperatorRole::"platform_admin" ||
  principal.role == OperatorRole::"support"
};

// Which provider works for which tenant: a state and a coded reason, no setting and no secret.
@id("health-view")
permit (principal, action == Action::"view", resource is Health)
when {
  principal.role == OperatorRole::"platform_admin" ||
  principal.role == OperatorRole::"support" ||
  principal.role == OperatorRole::"read_only"
};
