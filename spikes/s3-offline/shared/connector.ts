// PowerSync backend connector shared by the Expo app and the Node tests. No package imports (structural types only),
// so both the React Native and the Node SDK can use it.
//
// Upload rules (ADR 016):
//   - every queued op carries an idempotency key `<client id>:<op id>`; the API applies each key at most once
//   - network errors and 5xx throw: the SDK keeps the batch and retries it later (same keys, no duplicates)
//   - 401 throws after dropping the cached token, so the next try fetches a new one
//   - an op the API rejects (403/422) is recorded in the local-only `rejected_writes` table and the batch completes,
//     so one bad write never blocks the queue

export interface CrudEntryLike {
  clientId: number;
  id: string;
  op: string;
  table: string;
  opData?: Record<string, unknown>;
}

export interface CrudBatchLike {
  crud: CrudEntryLike[];
  complete: (writeCheckpoint?: string) => Promise<void>;
}

export interface DatabaseLike {
  getCrudBatch(limit?: number): Promise<CrudBatchLike | null>;
  getClientId(): Promise<string>;
  execute(sql: string, params?: unknown[]): Promise<unknown>;
}

export interface OpResult {
  key: string;
  outcome: 'applied' | 'rejected' | 'kept_server';
  // True when the key was already processed: the API answers with the stored outcome and applies nothing.
  replayed?: boolean;
  status?: number;
  reason?: string;
  table?: string;
  id?: string;
}

export interface ConnectorOptions {
  powersyncUrl: string;
  apiUrl: string;
  // Returns a fresh token, or null when the user may no longer sync (revoked / signed out).
  getToken: () => Promise<string | null>;
  fetchImpl?: typeof fetch;
  batchSize?: number;
  onResults?: (results: OpResult[]) => void;
}

export function createConnector(opts: ConnectorOptions) {
  const f = opts.fetchImpl ?? fetch;
  let cached: { token: string; exp: number } | null = null;

  async function token(): Promise<string | null> {
    if (cached && cached.exp - 10 > Date.now() / 1000) return cached.token;
    const t = await opts.getToken();
    if (!t) {
      cached = null;
      return null;
    }
    const payload = JSON.parse(atobUrl(t.split('.')[1] ?? ''));
    cached = { token: t, exp: Number(payload.exp ?? 0) };
    return t;
  }

  return {
    async fetchCredentials() {
      cached = null; // the SDK calls this when it (re)connects or the token expires: always ask the issuer
      const t = await token();
      return t ? { endpoint: opts.powersyncUrl, token: t } : null;
    },

    async uploadData(db: DatabaseLike) {
      const batch = await db.getCrudBatch(opts.batchSize ?? 100);
      if (!batch) return;
      const clientId = await db.getClientId();
      const ops = batch.crud.map((e) => ({
        key: `${clientId}:${e.clientId}`,
        op: e.op,
        table: e.table,
        id: e.id,
        data: e.opData ?? null,
      }));
      const t = await token();
      if (!t) throw new Error('upload: no credentials');
      const res = await f(`${opts.apiUrl}/upload`, {
        method: 'POST',
        headers: { 'content-type': 'application/json', authorization: `Bearer ${t}` },
        body: JSON.stringify({ ops }),
      });
      if (res.status === 401) {
        cached = null;
        throw new Error('upload: 401');
      }
      if (res.status >= 500) throw new Error(`upload: ${res.status}, will retry`);
      if (!res.ok) throw new Error(`upload: unexpected ${res.status}`);
      const body = (await res.json()) as { results: OpResult[] };
      for (const r of body.results) {
        if (r.outcome === 'rejected') {
          await db.execute(
            'INSERT INTO rejected_writes (id, op_key, tbl, row_id, status, reason) VALUES (uuid(), ?, ?, ?, ?, ?)',
            [r.key, r.table ?? null, r.id ?? null, r.status ?? null, r.reason ?? null],
          );
        }
      }
      opts.onResults?.(body.results);
      await batch.complete();
    },
  };
}

function atobUrl(s: string): string {
  const b64 = s.replace(/-/g, '+').replace(/_/g, '/');
  // atob exists in Node >= 16 and in Hermes.
  return decodeURIComponent(
    Array.from(atob(b64 + '='.repeat((4 - (b64.length % 4)) % 4)))
      .map((c) => '%' + c.charCodeAt(0).toString(16).padStart(2, '0'))
      .join(''),
  );
}
