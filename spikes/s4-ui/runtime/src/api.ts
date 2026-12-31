// Stub of the kernel API door for the spike. In production: Cedar point decisions + residual → SQL + RLS
// (S2), field stripping and command checks. Here: decisions come from a JSON fixture of mock Cedar answers.
// The API never reads the UI config: its only inputs are the principal, the action and the resource.
import type { ReasonCode } from '@s4/schema';
import type { Dossier } from './onboarding.ts';
import type { AppLanguages } from './languages.ts';

export type CedarFixture = {
  roles: Record<string, { queries: string[]; commands: string[]; plugins?: string[]; calls?: string[]; attributes: { capabilities: string[]; org_units?: string[] } }>;
};
export type TenantData = {
  tenant: string;
  commands: string[];
  cedar: CedarFixture;
  rows: Record<string, Record<string, unknown>[]>;
  /** f-app-language: the agency's languages as `GET /v1/languages` serves them; none: no choice. */
  languages?: AppLanguages;
};
export type Row = Record<string, any> & { can: Record<string, boolean> };
/** `groups`: a count query's grouped counts as served (`by[field][value]`), for blocks that read every value. */
export type QueryResult = { rows: Row[]; can: Record<string, boolean>; error?: ReasonCode; groups?: Record<string, Record<string, number>>; dossier?: Dossier };
export type CommandResult = { ok: true } | { ok: false; error: ReasonCode };

/** One message of the signed-in person's inbox, as `GET /v1/inbox` serves it (kernel `InboxItem`): the template key
 * and its parameters (rendered in the reader's language by the client), the agency's own finished words when it has
 * some (`text`, plain text, shown in place of the template), the record it is about, when it was sent and
 * when its owner marked it read. */
export type InboxMessage = { id: string; entity: string; record_id: string; template: string; params: Record<string, string>; text?: string; sent_at: string | null; read_at: string | null; read: boolean };
/** `refresh_seconds`: when to read again (the agency's `messaging.inbox_refresh_seconds`). */
export type Inbox = { items: InboxMessage[]; more: boolean; refresh_seconds?: number };
/** One drop-in session as `GET /v1/drop-ins` serves it (f-permanences): `places`, the most visitors it takes (none:
 *  no cap); `audience`, the pack's audience key; `time_zone`, the agency's zone for its times. */
export type DropIn = { id: string; title: string; audience: string | null; starts_at: string; ends_at: string; time_zone: string | null; places: number | null };
/** The drop-ins the signed-in person is offered: those under way, soonest first, and the next one to come. The kernel
 *  picks them (the audiences the caller belongs to, the staff who follow them, the agency's kinds); the page shows. */
export type DropIns = { current: DropIn[]; next: DropIn | null };
/** Where the signed-in person gets help, as `GET /v1/help` serves it: the agency's link and phone (empty: not set) and
 *  the help text of each of the caller's own audiences (the server picks them from the caller's roles). */
/** `chat`: the agency offers the help chat (`POST /v1/help/chat`, f-ai-help-chat). */
export type Help = { link: string; phone: string; texts: Record<string, string>; chat?: boolean };
/** One message of the help chat: the person's or the assistant's. The page keeps the conversation; the server none. */
export type HelpSaid = { from: 'person' | 'assistant'; text: string };
/** The help assistant's answer; `cut_short`: it stopped at the longest answer allowed. */
export type HelpAnswer = { text: string; cut_short: boolean };
export type Principal = { roles: string[]; capabilities: string[]; org_units: string[] };

export function principalFor(cedar: CedarFixture, roles: string[]): Principal {
  const caps = new Set<string>();
  const units = new Set<string>();
  for (const r of roles) {
    for (const c of cedar.roles[r]?.attributes.capabilities ?? []) caps.add(c);
    for (const u of cedar.roles[r]?.attributes.org_units ?? []) units.add(u);
  }
  return { roles: [...roles].sort(), capabilities: [...caps].sort(), org_units: [...units].sort() };
}

/** Mock Cedar: "can this principal run <action> for any resource?" (TPE answer, S2). */
export type DecisionKind = 'query' | 'command' | 'plugin' | 'call';
export function decide(cedar: CedarFixture, roles: string[], kind: DecisionKind, id: string): boolean {
  const list = (r: string) => (kind === 'query' ? cedar.roles[r]?.queries : kind === 'command' ? cedar.roles[r]?.commands : kind === 'call' ? cedar.roles[r]?.calls : cedar.roles[r]?.plugins);
  return roles.some((r) => list(r)?.includes(id));
}

/** A mock inbox row as the kernel's read model serves a message (`read_at` overridden by a mark made here). */
function mockMessage(r: Record<string, any>, marks: Map<string, string | null>): InboxMessage {
  const readAt = marks.has(String(r.id)) ? marks.get(String(r.id))! : typeof r.read_at === 'string' ? r.read_at : null;
  const params = r.params && typeof r.params === 'object' ? Object.fromEntries(Object.entries(r.params as object).map(([k, v]) => [k, String(v)])) : {};
  return { id: String(r.id), entity: String(r.entity ?? ''), record_id: String(r.record_id ?? ''), template: String(r.template ?? ''), params, sent_at: typeof r.sent_at === 'string' ? r.sent_at : null, read_at: readAt, read: readAt !== null };
}

export function createMockApi(data: TenantData, roles: string[]) {
  const marks = new Map<string, string | null>();
  const can = (cmd: string) => decide(data.cedar, roles, 'command', cmd);
  const pageCan = Object.fromEntries(data.commands.map((c) => [c, can(c)]));
  return {
    kind: 'mock' as const,
    principal: principalFor(data.cedar, roles),
    decide: (kind: DecisionKind, id: string) => decide(data.cedar, roles, kind, id),
    query(id: string, args: Record<string, string> = {}): QueryResult {
      if (!decide(data.cedar, roles, 'query', id)) return { rows: [], can: {}, error: { code: 'access.query_denied', params: { query: id } } };
      let rows = data.rows[id] ?? [];
      // an onboarding query's mock rows: the one marked `_dossier` is the dossier's head, the others its steps
      const head = rows.find((r) => r._dossier === true);
      if (head) {
        rows = rows.filter((r) => r !== head);
        const { journey, label, status, status_label } = head as Record<string, any>;
        return { rows: rows.map((r) => ({ ...r, can: {} }) as Row), can: {}, dossier: { journey, label: label ?? null, status, status_label: status_label ?? null } };
      }
      for (const [k, v] of Object.entries(args)) {
        // the records API's equality filter (`f.<field>`, what a table narrowed to the page's record sends): a row
        // without the field does not match; a plain column arg as before
        if (k.startsWith('f.')) rows = rows.filter((r) => r[k.slice(2)] !== undefined && r[k.slice(2)] !== null && String(r[k.slice(2)]) === v);
        else if (v !== '' && rows.length && k in rows[0]) rows = rows.filter((r) => String(r[k]) === v);
      }
      return {
        rows: rows.map((r) => {
          const deny = (r._deny as string[] | undefined) ?? [];
          return { ...r, can: Object.fromEntries(data.commands.map((c) => [c, can(c) && !deny.includes(c)])) } as Row;
        }),
        can: pageCan,
      };
    },
    /** The agency's app languages (f-app-language), from the tenant data; none declared: no choice. */
    async languages(): Promise<AppLanguages | { error: ReasonCode }> {
      return data.languages ?? { offered: [], default: 'en' };
    },
    /** The signed-in person's messages from the mock rows of an inbox query (newest first as listed); marks stay in
     * memory for this API's life, as the kernel's read model keeps them. */
    async inbox(id: string, o: { unread?: boolean } = {}): Promise<Inbox | { error: ReasonCode }> {
      if (!decide(data.cedar, roles, 'query', id)) return { error: { code: 'access.query_denied', params: { query: id } } };
      const items = (data.rows[id] ?? []).map((r) => mockMessage(r, marks)).filter((m) => !o.unread || !m.read);
      return { items, more: false };
    },
    async markInbox(msg: string, read: boolean): Promise<{ ok: true; item: InboxMessage } | { ok: false; error: ReasonCode }> {
      const row = Object.values(data.rows).flat().find((r) => r.id === msg && typeof r.template === 'string');
      if (!row) return { ok: false, error: { code: 'record.not_found', params: {} } };
      marks.set(msg, read ? '2026-11-26T12:00:00Z' : null);
      return { ok: true, item: mockMessage(row, marks) };
    },
    /** Marks every unread message sent at or before `until` read, as the kernel does. */
    async readInbox(until?: string): Promise<{ ok: true; marked: number; more: boolean } | { ok: false; error: ReasonCode }> {
      const rows = Object.values(data.rows).flat().filter((r) => typeof r.template === 'string' && !mockMessage(r, marks).read && (!until || String(r.sent_at) <= until));
      const ids = new Set(rows.map((r) => String(r.id)));
      for (const id of ids) marks.set(id, '2026-11-26T12:00:00Z');
      return { ok: true, marked: ids.size, more: false };
    },
    /** The drop-ins offered, from the mock rows of a drop-ins query: rows marked `under_way` are current, the first
     *  other one is the next, as the kernel answers. */
    async dropIns(id: string): Promise<DropIns | { error: ReasonCode }> {
      if (!decide(data.cedar, roles, 'query', id)) return { error: { code: 'access.query_denied', params: { query: id } } };
      const rows = (data.rows[id] ?? []).map((r) => ({ under: r.under_way === true, d: dropInOf(r) }));
      return { current: rows.filter((r) => r.under).map((r) => r.d), next: rows.find((r) => !r.under)?.d ?? null };
    },
    /** The tenant's help (the mock row `help`), with the texts of the caller's own roles only, as the kernel answers. */
    async help(): Promise<Help | { error: ReasonCode }> {
      const h = (data.rows.help ?? [])[0] ?? {};
      const texts = Object.fromEntries(Object.entries((h.texts ?? {}) as Record<string, string>).filter(([a]) => roles.includes(a)));
      return { link: String(h.link ?? ''), phone: String(h.phone ?? ''), texts, chat: h.chat === true };
    },
    /** The help chat as the server answers it on the simulator: off unless the mock row `help` says `chat: true`. */
    async helpChat(messages: HelpSaid[]): Promise<HelpAnswer | { error: ReasonCode }> {
      const h = (data.rows.help ?? [])[0] ?? {};
      if (h.chat !== true) return { error: { code: 'ai.switched_off', params: {} } };
      const last = messages[messages.length - 1];
      if (!last || last.from !== 'person' || !last.text.trim()) return { error: { code: 'ai.no_question', params: {} } };
      // the server's `ai.request_max_bytes` (default 16000), counted on the texts alone here
      const long = messages.reduce((n, m) => n + new TextEncoder().encode(m.text).length, 0) > 16000;
      await new Promise((r) => setTimeout(r, 200));
      if (long) return { error: { code: 'ai.question_too_long', params: { max: '16000' } } };
      // a real answer takes a moment: the page must hold the box meanwhile (a test holds the clock here)
      await new Promise((r) => setTimeout(r, 200));
      // it says how many messages it got, so a test sees the whole conversation was sent, not only what is shown
      return { text: `This is a simulated answer to ${messages.length} message${messages.length === 1 ? '' : 's'}. Nothing was sent.`, cut_short: false };
    },
    command(id: string, _args: Record<string, string>): CommandResult {
      if (!can(id)) return { ok: false, error: { code: 'access.command_denied', params: { command: id } } };
      return { ok: true };
    },
  };
}
export type MockApi = ReturnType<typeof createMockApi>;

/** A drop-in as served, from a JSON answer or a mock row: a missing or mistyped field reads as none. */
export function dropInOf(j: any): DropIn {
  const text = (v: unknown) => (typeof v === 'string' ? v : null);
  return {
    id: String(j?.id ?? ''),
    title: text(j?.title) ?? '',
    audience: text(j?.audience),
    starts_at: text(j?.starts_at) ?? '',
    ends_at: text(j?.ends_at) ?? '',
    time_zone: text(j?.time_zone),
    places: typeof j?.places === 'number' && Number.isFinite(j.places) ? j.places : null,
  };
}
