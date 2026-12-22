// What each operator role may do on the platform (ADR 029 item 1). Deny by default: an action no rule permits is refused.

@id("operators-view")
permit (principal, action == Action::"view", resource is Operators)
when {
  principal.role == OperatorRole::"platform_admin" ||
  principal.role == OperatorRole::"support" ||
  principal.role == OperatorRole::"read_only"
};
