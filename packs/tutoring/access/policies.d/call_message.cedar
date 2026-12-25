// ---- begin: call messages (row k-call-chat-files) ----
// The chat of a session's call: the module's flow principal writes a message when a person in the call sends it, and
// reads them for the people the chat route lets read. Never changed; no person sees one directly (deny by default).
@id("flow-call-messages")
permit (principal in Role::"system_flow", action in [Action::"view", Action::"create"], resource is CallMessage)
when { resource.tenant == principal.tenant };

// The system timer has no job on messages: it reads none, past system-timer-read.
@id("no-system-timer-reads-call-messages")
forbid (principal in Role::"system_timer", action, resource is CallMessage);
// ---- end: call messages (row k-call-chat-files) ----
