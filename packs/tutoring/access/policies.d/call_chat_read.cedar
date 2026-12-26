// ---- begin: call chat reads (row k-call-chat-trace) ----
// The trace of staff reading a session's call chat: the module's flow principal writes one (at most one a reader,
// session and hour) before the messages are returned, and reads them for staff who may watch the session. Never
// changed; no person sees one directly (deny by default).
@id("flow-call-chat-reads")
permit (principal in Role::"system_flow", action in [Action::"view", Action::"create"], resource is CallChatRead)
when { resource.tenant == principal.tenant };

// The system timer has no job on chat reads: it reads none, past system-timer-read.
@id("no-system-timer-reads-call-chat-reads")
forbid (principal in Role::"system_timer", action, resource is CallChatRead);
// ---- end: call chat reads (row k-call-chat-trace) ----
