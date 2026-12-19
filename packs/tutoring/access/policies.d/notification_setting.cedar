// ---- begin: notification settings (G35, lane KG-READ) ----
// A member's own notification settings: every member of the agency (any role) creates, reads and changes the record
// that names them, and only that one. No other grant exists, so another member's record, staff's included, answers
// like an unknown id, and a create naming another user is refused.
@id("member-own-notification-settings")
permit (principal, action in [Action::"view", Action::"edit", Action::"create"], resource is NotificationSetting)
when { resource.tenant == principal.tenant && resource.actor == principal };

// The system timer has no job on them yet: it reads none, past system-timer-read.
@id("no-system-reads-notification-settings")
forbid (principal in Role::"system_timer", action, resource is NotificationSetting);
// ---- end: notification settings (G35) ----
