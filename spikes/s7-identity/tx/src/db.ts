import pg from 'pg';
import { readFile } from 'node:fs/promises';
import type { SessionClaims } from './session.ts';

// Owner pool: schema and test seeding only. App pool: every request, as a role without BYPASSRLS.
export const owner = new pg.Pool({ connectionString: process.env.OWNER_DATABASE_URL, max: 2 });
export const app = new pg.Pool({ connectionString: process.env.APP_DATABASE_URL, max: 10 });

export async function migrate() {
  const sql = await readFile('/sql/schema.sql', 'utf8');
  for (let i = 0; ; i++) {
    try { await owner.query(sql); return; } catch (e) {
      if (i > 30) throw e;
      await new Promise((r) => setTimeout(r, 1000));
    }
  }
}

// What the kernel's TenantTx consumes: tenant from the verified session token only (never from a client header),
// plus account, actor party and acting-for party so Cedar sees actor and subject (ADR 004).
export type TenantCtx = Pick<SessionClaims, 'ten' | 'acc' | 'pty' | 'act_for' | 'kind' | 'rec'>;

export async function tenantTx<T>(ctx: TenantCtx, fn: (c: pg.PoolClient) => Promise<T>): Promise<T> {
  const c = await app.connect();
  try {
    await c.query('BEGIN');
    await c.query(
      `SELECT set_config('app.tenant_id', $1, true), set_config('app.account_id', $2, true),
              set_config('app.party_id', $3, true), set_config('app.acting_for', $4, true),
              set_config('app.principal_kind', $5, true), set_config('app.record_id', $6, true)`,
      [ctx.ten, ctx.acc ?? '', ctx.pty ?? '', ctx.act_for ?? '', ctx.kind, ctx.rec ?? ''],
    );
    const out = await fn(c);
    await c.query('COMMIT');
    return out;
  } catch (e) {
    await c.query('ROLLBACK').catch(() => {});
    throw e;
  } finally {
    c.release();
  }
}
