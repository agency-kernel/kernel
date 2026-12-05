// Stub of the kernel API door for the spike. In production: Cedar point decisions + residual → SQL + RLS
// (S2), field stripping and command checks. Here: decisions come from a JSON fixture of mock Cedar answers.
// The API never reads the UI config: its only inputs are the principal, the action and the resource.
import type { ReasonCode } from '@s4/schema';

export type CedarFixture = {
  roles: Record<string, { queries: string[]; commands: string[]; plugins?: string[]; calls?: string[]; attributes: { capabilities: string[]; org_units?: string[] } }>;
};
export type TenantData = {
  tenant: string;
  commands: string[];
  cedar: CedarFixture;
  rows: Record<string, Record<string, unknown>[]>;
};
export type Row = Record<string, any> & { can: Record<string, boolean> };
/** `groups`: a count query's grouped counts as served (`by[field][value]`), for blocks that read every value. */
export type QueryResult = { rows: Row[]; can: Record<string, boolean>; error?: ReasonCode; groups?: Record<string, Record<string, number>> };
export type CommandResult = { ok: true } | { ok: false; error: ReasonCode };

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

export function createMockApi(data: TenantData, roles: string[]) {
  const can = (cmd: string) => decide(data.cedar, roles, 'command', cmd);
  const pageCan = Object.fromEntries(data.commands.map((c) => [c, can(c)]));
  return {
    kind: 'mock' as const,
    principal: principalFor(data.cedar, roles),
    decide: (kind: DecisionKind, id: string) => decide(data.cedar, roles, kind, id),
    query(id: string, args: Record<string, string> = {}): QueryResult {
      if (!decide(data.cedar, roles, 'query', id)) return { rows: [], can: {}, error: { code: 'access.query_denied', params: { query: id } } };
      let rows = data.rows[id] ?? [];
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
    command(id: string, _args: Record<string, string>): CommandResult {
      if (!can(id)) return { ok: false, error: { code: 'access.command_denied', params: { command: id } } };
      return { ok: true };
    },
  };
}
export type MockApi = ReturnType<typeof createMockApi>;
