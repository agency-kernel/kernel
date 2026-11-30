// The tenant preview's fixture data (fixtures/tenants/<tenant>/preview.yaml, UI conception 6.2): rows of real
// entities with real fields, so the preview shows what the records API would; fictional addresses only.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { listTenants } from '@s4/compiler';
import { blueprints } from '../e2e/blueprints.ts';

const SPIKE = join(import.meta.dirname, '..', '..');

test('every preview row is a record of a pack entity, with only that entity\'s fields', () => {
  let files = 0;
  for (const t of listTenants()) {
    const f = join(SPIKE, 'fixtures', 'tenants', t, 'preview.yaml');
    if (!existsSync(f)) continue;
    files++;
    const d = parse(readFileSync(f, 'utf8'));
    for (const [entity, rows] of Object.entries<any[]>(d.records ?? {})) {
      const b = blueprints[entity];
      assert.ok(b, `${t}: ${entity} is a pack entity`);
      const names = new Set(['id', 'created_at', 'updated_at', ...(b.fields ?? []).map((x: any) => x.name), ...['labels', 'computed', 'counts'].flatMap((k) => (b.read_model?.[k] ?? []).map((x: any) => x.name))]);
      for (const r of rows) {
        assert.ok(r.id, `${t}: ${entity} row has an id`);
        for (const k of Object.keys(r)) assert.ok(names.has(k), `${t}: ${entity}.${k} is a field`);
        for (const v of Object.values(r)) if (typeof v === 'string' && v.includes('@')) assert.match(v, /@example\.test$/, `${t}: ${entity} fictional address`);
      }
    }
  }
  assert.ok(files >= 1, 'the demo tenant has preview data');
});
