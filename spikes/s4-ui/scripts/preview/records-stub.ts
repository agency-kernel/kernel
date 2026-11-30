// A records API answered from a tenant's preview fixture (`fixtures/tenants/<tenant>/preview.yaml`), for the
// generated preview only: the build has no kernel server. Rows are fictional; entity metadata comes from the packs'
// blueprints (test/e2e/blueprints.ts). No filter, sort or paging is emulated: a list answers every row of its entity.
import type { Page, Route } from '@playwright/test';
import { meta } from '../../test/e2e/blueprints.ts';

export type PreviewData = {
  /** Rows per entity (`id` required). */
  records?: Record<string, Record<string, unknown>[]>;
  /** `GET /v1/settings` items, as the settings API serves them. */
  settings?: Record<string, unknown>[];
  /** Route arguments to open a page with (a record page needs its id). */
  args?: Record<string, string>;
};

function countBy(rows: Record<string, unknown>[], by: string | null) {
  const out: Record<string, Record<string, number>> = {};
  for (const f of (by ?? '').split(',').filter(Boolean)) {
    out[f] = {};
    for (const r of rows) {
      const k = String(r[f] ?? '');
      out[f][k] = (out[f][k] ?? 0) + 1;
    }
  }
  return out;
}

/** Answers `/v1/**` of the page from `data`; anything not served answers 404 like an unknown record. */
export async function stubRecords(page: Page, data: PreviewData): Promise<void> {
  const records = data.records ?? {};
  await page.route('**/v1/**', async (route: Route) => {
    const url = new URL(route.request().url());
    const parts = url.pathname.split('/').filter(Boolean).slice(1); // after "v1"
    const json = (body: unknown, status = 200) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
    if (route.request().method() !== 'GET') return json({ code: 'preview.read_only', params: {} }, 403);
    const [kind, entity, id] = parts;
    if (kind === 'meta' && entity) {
      try {
        return json(meta(entity));
      } catch {
        return json({ code: 'record.not_found', params: {} }, 404);
      }
    }
    if (kind === 'settings') return json({ version: 1, items: data.settings ?? [] });
    if (kind === 'views') return json({ items: [] });
    if (kind === 'history') return json({ items: [], truncated: false });
    if (kind === 'records' && entity) {
      const rows = records[entity] ?? [];
      if (id === 'count') return json({ total: rows.length, by: countBy(rows, url.searchParams.get('by')) });
      if (id) {
        const row = rows.find((r) => String(r.id) === decodeURIComponent(id));
        return row ? json({ ...row, version: 1, can: {} }) : json({ code: 'record.not_found', params: {} }, 404);
      }
      return json({ items: rows.map((r) => ({ ...r, version: 1, can: {} })), total: rows.length, page: { more: false }, can: { create: false } });
    }
    return json({ code: 'record.not_found', params: {} }, 404);
  });
}
