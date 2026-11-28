// Test harness: admin SQL, the stub API, and simulated devices (PowerSync Node SDK, one SQLite file each).
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createHash } from 'node:crypto';
import pg from 'pg';
import { PowerSyncDatabase } from '@powersync/node';
import { AppSchema } from './schema.generated.ts';
import { createConnector, type OpResult } from '../shared/connector.ts';
import { signToken } from '../tools/jwt-issuer.ts';
import { type StubApi, startApi } from '../api/stub-api.ts';

export const POWERSYNC_URL = process.env.S3_POWERSYNC_URL ?? 'http://127.0.0.1:58080';
export const ADMIN_DB_URL = process.env.S3_ADMIN_DB_URL ?? 'postgresql://postgres:admin@127.0.0.1:57432/spike';
export const SYNCED = ['occurrences', 'participations', 'parties'] as const;

// Same ids as sql/03-seed.sql: md5(label)::uuid.
export function sid(label: string): string {
  const h = createHash('md5').update(label).digest('hex');
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}
export const T = (n: number) => sid(`t${n}`);
export const U = (n: number, who: string) => (who === 'multi' ? sid('multi') : sid(`t${n}-${who}`));
export const SITE = (n: number, s: number) => sid(`t${n}-site${s}`);

let adminPool: pg.Pool | null = null;
export function admin(): pg.Pool {
  adminPool ??= new pg.Pool({ connectionString: ADMIN_DB_URL, max: 2 });
  return adminPool;
}
export async function sql<T = any>(text: string, params: unknown[] = []): Promise<T[]> {
  return (await admin().query(text, params)).rows as T[];
}

let api: StubApi | null = null;
export async function stubApi(): Promise<StubApi> {
  api ??= await startApi();
  return api;
}

export interface Device {
  name: string;
  db: InstanceType<typeof PowerSyncDatabase>;
  sub: string;
  tid: string;
  results: OpResult[];
  connect(extra?: { params?: Record<string, string> }): Promise<void>;
  disconnect(): Promise<void>;
  rows(table: string): Promise<Record<string, any>[]>;
  ids(table: string): Promise<string[]>;
  close(): Promise<void>;
}

const dir = mkdtempSync(join(tmpdir(), 'ap-s3-devices-'));

export interface DeviceOptions {
  ttl?: number;
  // For forged-token tests: replaces the issuer.
  tokenFn?: () => Promise<string | null>;
}

export async function device(name: string, sub: string, tid: string, o: DeviceOptions = {}): Promise<Device> {
  const a = await stubApi();
  const db = new PowerSyncDatabase({ schema: AppSchema, database: { dbFilename: `${name}.db`, dbLocation: dir } });
  await db.init();
  const results: OpResult[] = [];
  const getToken =
    o.tokenFn ??
    (async () => {
      try {
        return signToken(sub, tid, o.ttl ?? 300);
      } catch {
        return null; // revoked: the issuer refuses
      }
    });
  const connector = createConnector({
    powersyncUrl: POWERSYNC_URL,
    apiUrl: a.url,
    getToken,
    onResults: (r) => results.push(...r),
  });
  const d: Device = {
    name,
    db,
    sub,
    tid,
    results,
    async connect(extra = {}) {
      await db.connect(connector as any, { params: extra.params, retryDelayMs: 300, crudUploadThrottleMs: 50 });
    },
    async disconnect() {
      await db.disconnect();
    },
    async rows(table) {
      return db.getAll(`SELECT * FROM ${table} ORDER BY id`);
    },
    async ids(table) {
      return (await db.getAll<{ id: string }>(`SELECT id FROM ${table} ORDER BY id`)).map((r) => r.id);
    },
    async close() {
      await db.disconnectAndClear().catch(() => {});
      await db.close();
      rmSync(join(dir, `${name}.db`), { force: true });
    },
  };
  return d;
}

export async function waitFor<T>(what: string, fn: () => Promise<T | false | null | undefined>, timeoutMs = 30_000): Promise<T> {
  const start = Date.now();
  let last: unknown;
  while (Date.now() - start < timeoutMs) {
    try {
      const v = await fn();
      if (v) return v as T;
    } catch (e) {
      last = e;
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`timeout after ${timeoutMs} ms waiting for ${what}${last ? `: ${String(last)}` : ''}`);
}

// Waits for the first full sync and an idle connection. Tests then wait on the data they expect.
export async function synced(d: Device, timeoutMs = 30_000): Promise<void> {
  await waitFor(`${d.name} first sync`, async () => d.db.currentStatus.hasSynced, timeoutMs);
  // A write checkpoint from the client side: resolves after the service has caught up with the source.
  await waitFor(`${d.name} idle`, async () => {
    const s = d.db.currentStatus;
    return s.connected && !s.dataFlowStatus.downloading && !s.dataFlowStatus.uploading;
  }, timeoutMs);
}

export async function apiVisible(sub: string, tid: string, table: string): Promise<string[]> {
  const a = await stubApi();
  const res = await fetch(`${a.url}/visible/${table}`, { headers: { authorization: `Bearer ${signToken(sub, tid)}` } });
  if (!res.ok) throw new Error(`visible ${table}: ${res.status}`);
  return ((await res.json()) as { ids: string[] }).ids;
}

export async function teardown(): Promise<void> {
  await api?.close();
  api = null;
  await adminPool?.end();
  adminPool = null;
  rmSync(dir, { recursive: true, force: true });
}

export const ms = (start: number) => `${Date.now() - start} ms`;

// Direct API upload (no device), for write-path tests.
export async function upload(sub: string, tid: string, ops: unknown[]): Promise<{ status: number; body: any }> {
  const a = await stubApi();
  const res = await fetch(`${a.url}/upload`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', authorization: `Bearer ${signToken(sub, tid)}` },
    body: JSON.stringify({ ops }),
  });
  return { status: res.status, body: res.status === 200 ? await res.json() : await res.text() };
}

let keySeq = 0;
export const opKey = (prefix = 'k') => `${prefix}-${process.pid}-${Date.now()}-${++keySeq}`;
