// Stub of the Rust API write path for the spike (Node, no framework). It does what the kernel will do:
//   - tenant and user only from the verified token (never from the body)
//   - one tenant transaction as the `app` role with the fail-closed context (ADR 003), explicit tenant predicate
//   - read visibility mirrors the S2 Cedar view policies (coordinator-scope, tutor-own, hide-archived), written
//     against user_roles directly, independent of sync_scopes, so tests can compare it with what devices hold
//   - writes are authorized by ACTION (create / edit / delete), Cedar-style: permits per role with the fields each
//     permit may set, forbids checked first, deny by default (no permit = denied; delete has almost none). The
//     pre-image is checked before the write and the post-image after it, so a write can never move a row out of
//     the writer's scope (other site, another provider)
//   - idempotency per (tenant, user, key), bound to a hash of the op; only final outcomes are stored. Rejections the
//     API decides (and deterministic data errors) are final; transient database errors abort the batch with 5xx
//   - per-op savepoint so one rejected op never fails the batch
//   - conflict rule per field from the blueprint: last_write_wins / field_merge / server_decides
// Endpoints: POST /upload, GET /visible/<table>, POST /dev/token (only with the DEV flag, ttl capped).
// Fault injection for tests: api.faults.failAfterCommit = n -> the next n uploads commit, then answer 503.
import { createHash } from 'node:crypto';
import { createServer, type IncomingMessage, type Server } from 'node:http';
import pg from 'pg';
import { type TableSpec, conflictRule, loadBlueprint, syncedTables } from '../tools/blueprint.ts';
import { type Claims, signToken, verifyToken } from '../tools/jwt-issuer.ts';
import type { OpResult } from '../shared/connector.ts';

const ZERO = '00000000-0000-0000-0000-000000000000';
const STATUSES = new Set(['planned', 'done', 'cancelled', 'archived']);
export const DEV_TOKEN_MAX_TTL = 900;

// Visibility as the API computes it ($1 tenant, $2 user). Mirrors S2's Cedar view policies.
const COORD_SITES = `SELECT scope_site FROM user_roles WHERE tenant_id = $1 AND user_id = $2 AND role = 'coordinator'`;
const IS_TUTOR = `EXISTS (SELECT 1 FROM user_roles WHERE tenant_id = $1 AND user_id = $2 AND role = 'tutor')`;
export const VISIBILITY: Record<string, string> = {
  occurrences: `tenant_id = $1 AND (site_id IN (${COORD_SITES}) OR (provider_id = $2 AND status <> 'archived' AND ${IS_TUTOR}))`,
  participations: `tenant_id = $1 AND (site_id IN (${COORD_SITES}) OR (party_id = $2 AND ${IS_TUTOR}))`,
  parties: `tenant_id = $1 AND (site_id IN (${COORD_SITES}) OR (id = $2 AND ${IS_TUTOR}))`,
};

// Write policies, one row at a time ($1 tenant, $2 user). `fields` = columns that permit may set (default: the
// blueprint's writable columns). Anything without a matching permit is denied.
type Action = 'create' | 'edit' | 'delete';
interface Permit {
  id: string;
  when: string;
  fields?: string[];
}
interface Forbid {
  id: string;
  actions: Action[];
  when: string;
}
const COORD_SCOPE = `site_id IN (${COORD_SITES})`;
export const WRITE_POLICIES: Record<string, { permit: Record<Action, Permit[]>; forbid: Forbid[] }> = {
  occurrences: {
    permit: {
      create: [{ id: 'coordinator-create', when: COORD_SCOPE }],
      edit: [
        { id: 'coordinator-edit', when: COORD_SCOPE },
        { id: 'tutor-own-notes', when: `provider_id = $2 AND ${IS_TUTOR}`, fields: ['notes'] },
      ],
      delete: [{ id: 'coordinator-delete', when: COORD_SCOPE }],
    },
    forbid: [{ id: 'archived-read-only', actions: ['edit', 'delete'], when: `status = 'archived'` }],
  },
  participations: {
    permit: {
      create: [{ id: 'coordinator-create', when: COORD_SCOPE }],
      edit: [
        { id: 'coordinator-edit', when: COORD_SCOPE },
        { id: 'tutor-own-attendance', when: `party_id = $2 AND ${IS_TUTOR}`, fields: ['attendance'] },
      ],
      delete: [],
    },
    forbid: [],
  },
  parties: {
    permit: {
      create: [{ id: 'coordinator-create', when: COORD_SCOPE }],
      edit: [
        { id: 'coordinator-edit', when: COORD_SCOPE },
        { id: 'tutor-own-contact', when: `id = $2 AND ${IS_TUTOR}`, fields: ['name', 'phone', 'email'] },
      ],
      delete: [],
    },
    forbid: [],
  },
};

export interface UploadOp {
  key: string;
  op: 'PUT' | 'PATCH' | 'DELETE';
  table: string;
  id: string;
  data: Record<string, unknown> | null;
}

// A final decision of the API about one op: stored under the idempotency key and replayed on retry.
class Reject extends Error {
  status: number;
  constructor(status: number, reason: string) {
    super(reason);
    this.status = status;
  }
}

// Transient errors: the batch is aborted with 503 and nothing is stored, so the device retries.
const TRANSIENT = new Set(['40001', '40P01', '55P03', '57014', '53300', '08006', '08003']);
// Deterministic data errors for this op (bad value, constraint): final rejection, like a validation failure.
const isDataError = (e: unknown) => /^2[23]/.test(String((e as { code?: string }).code ?? ''));

export function opHash(op: UploadOp): string {
  const data = op.data ? Object.fromEntries(Object.entries(op.data).sort(([a], [b]) => a.localeCompare(b))) : null;
  return createHash('sha256').update(JSON.stringify([op.op, op.table, op.id, data])).digest('hex');
}

export interface StubApi {
  url: string;
  faults: { failAfterCommit: number; failBefore: number };
  stats: { uploads: number; ops: number };
  close(): Promise<void>;
}

export async function startApi(opts: { port?: number; appDbUrl?: string; devTokens?: boolean } = {}): Promise<StubApi> {
  const pool = new pg.Pool({
    connectionString: opts.appDbUrl ?? process.env.S3_APP_DB_URL ?? 'postgresql://app:app@127.0.0.1:57432/spike',
    max: 4,
  });
  const devTokens = opts.devTokens ?? process.env.S3_DEV_TOKENS === '1';
  const bp = loadBlueprint();
  const tables = new Map(syncedTables(bp).map((t) => [t.name, t]));
  const faults = { failAfterCommit: 0, failBefore: 0 };
  const stats = { uploads: 0, ops: 0 };

  async function inTenant<T>(tenant: string, fn: (c: pg.PoolClient) => Promise<T>): Promise<T> {
    const c = await pool.connect();
    try {
      await c.query('BEGIN');
      await c.query(
        `SELECT set_config('app.tenant_id', $1, true), set_config('app.tenant_at', extract(epoch FROM now())::text, true)`,
        [tenant],
      );
      const r = await fn(c);
      await c.query('COMMIT');
      return r;
    } catch (e) {
      await c.query('ROLLBACK').catch(() => {});
      throw e;
    } finally {
      c.release();
    }
  }

  async function visible(c: pg.PoolClient, t: string, u: string, table: string, id: string): Promise<boolean> {
    const r = await c.query(`SELECT 1 FROM ${table} WHERE ${VISIBILITY[table]} AND id = $3`, [t, u, id]);
    return r.rowCount === 1;
  }

  // Evaluates the write policies on the current state of one row. Forbids win; then at least one permit must hold;
  // when `fields` is given, every field must be allowed by one of the permits that hold.
  async function authorize(c: pg.PoolClient, t: string, u: string, spec: TableSpec, action: Action, id: string, fields?: string[]) {
    const pol = WRITE_POLICIES[spec.name];
    const permits = pol?.permit[action] ?? [];
    if (!permits.length) throw new Reject(403, `no ${action} permit on ${spec.name}`);
    const forbids = pol.forbid.filter((f) => f.actions.includes(action));
    const cols = [...permits.map((p, i) => `(${p.when}) AS p${i}`), ...forbids.map((f, i) => `(${f.when}) AS f${i}`)];
    const r = await c.query(`SELECT ${cols.join(', ')} FROM ${spec.name} WHERE tenant_id = $1 AND id = $3`, [t, u, id]);
    const row = r.rows[0];
    if (!row) throw new Reject(404, 'row not found');
    const hit = forbids.find((_, i) => row[`f${i}`]);
    if (hit) throw new Reject(403, `forbid ${hit.id}`);
    const held = permits.filter((_, i) => row[`p${i}`]);
    if (!held.length) throw new Reject(403, `no ${action} permit holds`);
    if (fields) {
      const allowed = new Set(held.flatMap((p) => p.fields ?? spec.writable ?? []));
      const bad = fields.filter((f) => !allowed.has(f));
      if (bad.length) throw new Reject(403, `field ${bad.join(', ')} not allowed by ${held.map((p) => p.id).join(', ')}`);
    }
  }

  // Strips tenant_id (the device copies it from its own rows; it must equal the token's tenant) and checks columns.
  function validate(spec: TableSpec, tid: string, data: Record<string, unknown>): Record<string, unknown> {
    const { tenant_id, ...rest } = data;
    if (tenant_id !== undefined && tenant_id !== tid) throw new Reject(403, 'tenant_id differs from the token');
    for (const k of Object.keys(rest)) {
      if (!spec.writable?.includes(k)) throw new Reject(422, `column ${k} is not writable`);
    }
    if (spec.name === 'occurrences' && 'status' in data && !STATUSES.has(String(data.status))) {
      throw new Reject(422, `bad status ${String(data.status)}`);
    }
    return rest;
  }

  async function applyOp(c: pg.PoolClient, claims: Claims, op: UploadOp): Promise<OpResult> {
    const t = claims.tid;
    const u = claims.sub;
    const spec = tables.get(op.table);
    if (!spec || !WRITE_POLICIES[op.table]) throw new Reject(403, `table ${op.table} is not writable from devices`);
    const data = validate(spec, t, op.data ?? {});
    const exists = (await c.query(`SELECT 1 FROM ${op.table} WHERE tenant_id = $1 AND id = $2 FOR UPDATE`, [t, op.id])).rowCount === 1;

    if (op.op === 'DELETE') {
      if (!WRITE_POLICIES[op.table].permit.delete.length) throw new Reject(403, `no delete permit on ${op.table}`);
      if (!exists) return { key: op.key, outcome: 'applied' }; // already gone
      await authorize(c, t, u, spec, 'delete', op.id);
      await c.query(`DELETE FROM ${op.table} WHERE tenant_id = $1 AND id = $2`, [t, op.id]);
      return { key: op.key, outcome: 'applied' };
    }

    if (op.op === 'PUT' && !exists) {
      if (!WRITE_POLICIES[op.table].permit.create.length) throw new Reject(403, `no create permit on ${op.table}`);
      const cols = Object.keys(data);
      await c.query(
        `INSERT INTO ${op.table} (tenant_id, id${cols.map((k) => `, ${k}`).join('')}) VALUES ($1, $2${cols.map((_, i) => `, $${i + 3}`).join('')})`,
        [t, op.id, ...cols.map((k) => data[k])],
      );
      // Create is judged on the new row (inside the same transaction; the savepoint undoes it on rejection).
      await authorize(c, t, u, spec, 'create', op.id, cols);
      if (!(await visible(c, t, u, op.table, op.id))) throw new Reject(403, 'created row not visible to its writer');
      return { key: op.key, outcome: 'applied' };
    }

    // Edit (PATCH, or PUT on an existing row): pre-image check, field rules, apply, post-image check.
    if (!exists) throw new Reject(404, 'row not found');
    await authorize(c, t, u, spec, 'edit', op.id, Object.keys(data));
    const current = (await c.query(`SELECT * FROM ${op.table} WHERE tenant_id = $1 AND id = $2`, [t, op.id])).rows[0];
    const apply: Record<string, unknown> = {};
    const kept: string[] = [];
    for (const [k, v] of Object.entries(data)) {
      const rule = conflictRule(spec, k);
      // server_decides: a device may only fill a value the server has not decided yet.
      if (rule === 'server_decides' && !isUndecided(op.table, k, current[k])) kept.push(k);
      else apply[k] = v; // last_write_wins and field_merge: only the fields the device changed are sent and applied
    }
    const cols = Object.keys(apply);
    if (cols.length) {
      await c.query(
        `UPDATE ${op.table} SET ${cols.map((k, i) => `${k} = $${i + 3}`).join(', ')}, updated_at = now() WHERE tenant_id = $1 AND id = $2`,
        [t, op.id, ...cols.map((k) => apply[k])],
      );
      // The row must still be editable and visible by its writer: no moving it to another site or provider.
      await authorize(c, t, u, spec, 'edit', op.id);
      if (!(await visible(c, t, u, op.table, op.id))) throw new Reject(403, 'edited row no longer visible to its writer');
    }
    return kept.length
      ? { key: op.key, outcome: 'kept_server', reason: `server kept ${kept.join(', ')}` }
      : { key: op.key, outcome: 'applied' };
  }

  async function upload(claims: Claims, ops: UploadOp[]): Promise<OpResult[]> {
    return inTenant(claims.tid, async (c) => {
      const results: OpResult[] = [];
      for (const op of ops) {
        stats.ops++;
        const hash = opHash(op);
        const fresh = await c.query(
          `INSERT INTO api_idempotency (tenant_id, user_id, key, op_hash) VALUES ($1, $2, $3, $4)
           ON CONFLICT DO NOTHING RETURNING key`,
          [claims.tid, claims.sub, op.key, hash],
        );
        if (fresh.rowCount === 0) {
          const prev = (
            await c.query('SELECT op_hash, result FROM api_idempotency WHERE tenant_id = $1 AND user_id = $2 AND key = $3', [
              claims.tid, claims.sub, op.key,
            ])
          ).rows[0];
          if (prev.op_hash !== hash) {
            // Same key, different op: never apply it, never return the stored result of the other op.
            results.push({ key: op.key, outcome: 'rejected', status: 409, reason: 'idempotency_key_mismatch', table: op.table, id: op.id });
            continue;
          }
          // Replay: answer with the original outcome (so a rejection is still reported), never apply again.
          results.push({ ...prev.result, key: op.key, replayed: true });
          continue;
        }
        await c.query('SAVEPOINT op');
        let r: OpResult;
        try {
          r = await applyOp(c, claims, op);
          await c.query('RELEASE SAVEPOINT op');
        } catch (e) {
          if (!(e instanceof Reject) && !isDataError(e)) throw e; // transient or unknown: abort the batch, store nothing
          await c.query('ROLLBACK TO SAVEPOINT op');
          const status = e instanceof Reject ? e.status : 422;
          r = { key: op.key, outcome: 'rejected', status, reason: (e as Error).message, table: op.table, id: op.id };
        }
        await c.query('UPDATE api_idempotency SET result = $4 WHERE tenant_id = $1 AND user_id = $2 AND key = $3', [
          claims.tid, claims.sub, op.key, r,
        ]);
        await c.query('INSERT INTO api_write_log (tenant_id, user_id, key, tbl, row_id, outcome) VALUES ($1, $2, $3, $4, $5, $6)', [
          claims.tid, claims.sub, op.key, op.table, isUuid(op.id) ? op.id : ZERO, r.outcome,
        ]);
        results.push(r);
      }
      return results;
    });
  }

  const server: Server = createServer(async (req, res) => {
    const send = (status: number, body: unknown) => {
      res.writeHead(status, { 'content-type': 'application/json' });
      res.end(JSON.stringify(body));
    };
    try {
      const url = new URL(req.url ?? '/', 'http://x');
      if (req.method === 'POST' && url.pathname === '/dev/token') {
        // Dev only (S3_DEV_TOKENS=1 or devTokens: true): the Expo app asks for a short token for a seeded user.
        if (!devTokens) return send(404, { error: 'not found' });
        const { sub, tid, ttl } = JSON.parse(await body(req));
        if (typeof sub !== 'string' || typeof tid !== 'string' || !sub || !tid) return send(400, { error: 'sub and tid required' });
        const capped = Math.min(Math.max(Number(ttl) || 300, 1), DEV_TOKEN_MAX_TTL);
        return send(200, { token: signToken(sub, tid, capped) });
      }
      let claims: Claims;
      try {
        claims = verifyToken((req.headers.authorization ?? '').replace(/^Bearer /, ''));
      } catch (e) {
        return send(401, { error: (e as Error).message });
      }
      if (req.method === 'POST' && url.pathname === '/upload') {
        stats.uploads++;
        if (faults.failBefore > 0) {
          faults.failBefore--;
          return send(503, { error: 'injected before commit' });
        }
        const { ops } = JSON.parse(await body(req)) as { ops: UploadOp[] };
        let results: OpResult[];
        try {
          results = await upload(claims, ops);
        } catch (e) {
          const code = String((e as { code?: string }).code ?? '');
          return send(TRANSIENT.has(code) ? 503 : 500, { error: (e as Error).message, code });
        }
        if (faults.failAfterCommit > 0) {
          faults.failAfterCommit--;
          return send(503, { error: 'injected after commit (response lost)' });
        }
        return send(200, { results });
      }
      const m = /^\/visible\/(\w+)$/.exec(url.pathname);
      if (req.method === 'GET' && m && VISIBILITY[m[1]]) {
        const ids = await inTenant(claims.tid, async (c) =>
          (await c.query(`SELECT id::text FROM ${m[1]} WHERE ${VISIBILITY[m[1]]} ORDER BY id`, [claims.tid, claims.sub])).rows.map((r) => r.id),
        );
        return send(200, { ids });
      }
      send(404, { error: 'not found' });
    } catch (e) {
      send(500, { error: (e as Error).message });
    }
  });

  const port = await new Promise<number>((resolve) =>
    server.listen(opts.port ?? 0, '127.0.0.1', () => resolve((server.address() as { port: number }).port)),
  );
  return {
    url: `http://127.0.0.1:${port}`,
    faults,
    stats,
    async close() {
      await new Promise<void>((r) => server.close(() => r()));
      await pool.end();
    },
  };
}

function isUndecided(table: string, col: string, value: unknown): boolean {
  if (table === 'participations' && col === 'attendance') return value === 'pending';
  return value === null || value === undefined;
}

function isUuid(s: string): boolean {
  return /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(s);
}

function body(req: IncomingMessage): Promise<string> {
  return new Promise((resolve, reject) => {
    let s = '';
    req.on('data', (c) => (s += c));
    req.on('end', () => resolve(s));
    req.on('error', reject);
  });
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const api = await startApi({ port: Number(process.env.S3_API_PORT ?? 56080) });
  console.log(`[api] stub API on ${api.url}${process.env.S3_DEV_TOKENS === '1' ? ' (dev tokens on)' : ''}`);
}
