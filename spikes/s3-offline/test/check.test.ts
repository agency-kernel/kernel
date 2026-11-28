// The sync config check catches the mistakes that would leak data (no stack needed: runs in CI).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { SPIKE_DIR, loadBlueprint } from '../tools/blueprint.ts';
import { generatePublication, generateSyncConfig } from '../tools/gen-sync-config.ts';
import { checkSyncConfig } from '../tools/check-sync-config.ts';

const bp = loadBlueprint();
const yamlText = generateSyncConfig(bp);
const schemaSql = readFileSync(join(SPIKE_DIR, 'sql', '01-schema.sql'), 'utf8');
const publicationSql = generatePublication(bp);
const check = (y: string, s = schemaSql, p = publicationSql) => checkSyncConfig({ bp, yamlText: y, schemaSql: s, publicationSql: p });

test('generated config passes', () => {
  assert.deepEqual(check(yamlText), []);
});

const mutations: [string, (y: string) => string, RegExp][] = [
  ['tenant predicate removed', (y) => y.replaceAll("tenant_id = auth.parameter('tid') AND site_id", 'site_id'), /lacks top-level/],
  ['tenant from a client parameter', (y) => y.replace("tenant_id = auth.parameter('tid') AND site_id", "tenant_id = connection.parameter('tid') AND site_id"), /forbidden parameter|lacks top-level/],
  ['subscription parameter', (y) => y.replace("kind = 'site')", "kind = subscription.parameter('kind'))"), /forbidden parameter/],
  ['top-level OR', (y) => y.replace("AND (status <> 'archived')", "OR (status <> 'archived')"), /top-level OR/],
  ['scope subquery not bound to the user', (y) => y.replace('WHERE user_id = auth.user_id() AND', 'WHERE'), /scope lookup/],
  ['select *', (y) => y.replace(/SELECT id, tenant_id, site_id, name, phone, email, updated_at/, 'SELECT *'), /selects \*/],
  ['server-only column', (y) => y.replace('SELECT id, tenant_id, site_id, provider_id', 'SELECT id, tenant_id, data, site_id, provider_id'), /undeclared column data/],
  ['table in two streams', (y) => y + '  extra:\n    queries:\n      - "SELECT id FROM parties WHERE tenant_id = auth.parameter(\'tid\') AND id IN (SELECT ref FROM sync_scopes WHERE user_id = auth.user_id() AND tenant_id = auth.parameter(\'tid\') AND kind = \'party\')"\n', /exactly one stream/],
  ['server-only table streamed', (y) => y + '  roles:\n    queries:\n      - "SELECT id FROM user_roles WHERE tenant_id = auth.parameter(\'tid\')"\n', /server-only table|no Cedar-derived/],
  ['stream dropped', (y) => y.replace(/ {2}parties:[\s\S]*$/, ''), /parties must appear in exactly one stream/],
];

for (const [name, mutate, expected] of mutations) {
  test(`check fails: ${name}`, () => {
    const mutated = mutate(yamlText);
    assert.notEqual(mutated, yamlText, 'mutation did not apply');
    const errors = check(mutated);
    assert.ok(errors.some((e) => expected.test(e)), `expected ${expected}, got:\n${errors.join('\n')}`);
  });
}

test('check fails: new tenant table without a sync decision', () => {
  const s = schemaSql + '\nCREATE TABLE invoices (\n  tenant_id uuid NOT NULL,\n  id uuid NOT NULL\n);\n';
  assert.ok(check(yamlText, s).some((e) => /invoices has tenant_id but no blueprint entry/.test(e)));
});

test('check fails: publication drifts from the blueprint', () => {
  const p = publicationSql.replace("'parties', ", '');
  assert.ok(check(yamlText, schemaSql, p).some((e) => /publication must list exactly/.test(e)));
});
