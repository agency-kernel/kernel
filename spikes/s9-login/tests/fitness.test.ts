// Fitness tests for spike S9 (no services needed): S7 parity, declared config keys, reason codes, translations,
// and no tenant names, codes or colours in code (AGENTS.md rule 2, lesson H1).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';

const root = new URL('..', import.meta.url).pathname;
const read = (p: string) => readFileSync(join(root, p), 'utf8');
const walk = (d: string): string[] => readdirSync(join(root, d)).flatMap((f) => {
  const p = join(d, f);
  return statSync(join(root, p)).isDirectory() ? walk(p) : [p];
});
const code = walk('src').filter((f) => f.endsWith('.ts'));
const src = Object.fromEntries([...code, 'static/login.js', 'static/login.css'].map((f) => [f, read(f)]));

test('S7 parity: the app uses S7 token-exchange code verbatim', () => {
  for (const f of ['identity.ts', 'session.ts', 'problems.ts']) {
    const s7 = readFileSync(join(process.env.S7_DIR ?? join(root, '../s7-identity'), 'tx/src', f), 'utf8');
    assert.equal(read(`src/rp/s7/${f}`), s7, `src/rp/s7/${f} drifted from S7`);
  }
});

test('config keys: every declared key is read, every read key is declared', () => {
  const declared = Object.keys(JSON.parse(read('config/keys.json'))).filter((k) => !k.startsWith('$'));
  const readKeys = new Set<string>();
  for (const s of [...Object.values(src), read('tests/setup.ts')]) {
    for (const m of s.matchAll(/cfg(?:<[^>]*>)?\('([a-z0-9_.]+)'/g)) readKeys.add(m[1]);
    for (const m of s.matchAll(/KEYS\['([a-z0-9_.]+)'\]/g)) readKeys.add(m[1]);
  }
  assert.deepEqual([...readKeys].sort(), [...declared].sort(), 'declared keys = read keys');
  const tenants = JSON.parse(read('config/tenants.json')).tenants;
  for (const t of Object.values<any>(tenants)) for (const k of Object.keys(t.config)) assert.ok(declared.includes(k), `tenant override of undeclared key ${k}`);
});

test('reason codes: declared, used, and translated in every locale', () => {
  const declared = [...read('src/shared/reasons.ts').matchAll(/^\s+'([a-z_.]+)': \d{3},$/gm)].map((m) => m[1]);
  const used = new Set<string>();
  for (const [f, s] of Object.entries(src)) if (f.startsWith('src/login') || f.startsWith('src/shared')) {
    for (const m of s.matchAll(/new Refusal\('([a-z_.]+)'/g)) used.add(m[1]);
  }
  for (const u of used) assert.ok(declared.includes(u), `undeclared reason ${u}`);
  for (const d of declared) assert.ok(used.has(d), `declared but never returned: ${d}`);
  for (const loc of ['en', 'fr']) {
    const t = JSON.parse(read(`config/i18n/${loc}.json`));
    for (const d of declared) assert.ok(t[`reason.${d}`], `${loc}: no text for ${d}`);
  }
});

test('translations: same keys in every locale, every ui key used exists', () => {
  const en = JSON.parse(read('config/i18n/en.json')), fr = JSON.parse(read('config/i18n/fr.json'));
  assert.deepEqual(Object.keys(fr).sort(), Object.keys(en).sort());
  for (const m of src['src/login/views.ts'].matchAll(/L\('(ui\.[a-z_]+)'\)/g)) assert.ok(en[m[1]], `missing ${m[1]}`);
});

test('no tenant ids, names, agency codes, realms or colours in code: they come from tenant config', () => {
  const tenants = JSON.parse(read('config/tenants.json')).tenants;
  const words = Object.entries<any>(tenants).flatMap(([id, t]) => [id, t.name, t.agency_code, t.custom_domain, t.sso?.realm, t.sso?.org,
    t.branding.primary, t.branding.background, t.branding.text].filter(Boolean));
  for (const [f, s] of Object.entries(src)) {
    for (const w of words) assert.ok(!s.toLowerCase().includes(String(w).toLowerCase()), `${f} names "${w}"`);
  }
});

test('a login flow ends before a reset code expires (so "expired" never tells accounts apart in production)', () => {
  const keys = JSON.parse(read('config/keys.json'));
  assert.ok(keys['login.flow.max_seconds'].default < keys['identity.reset.code_expiry_seconds'].default,
    'login.flow.max_seconds must be below identity.reset.code_expiry_seconds');
});

test('config bounds: every number has a min and a max, defaults and tenant values within them, no tenant above the platform', () => {
  const keys = JSON.parse(read('config/keys.json'));
  for (const [k, d] of Object.entries<any>(keys)) {
    if (k.startsWith('$') || typeof d.default !== 'number') continue;
    assert.ok(typeof d.min === 'number' && typeof d.max === 'number' && d.min <= d.max, `${k}: declare min and max`);
    assert.ok(d.default >= d.min && d.default <= d.max, `${k}: default outside its bounds`);
  }
  const tenants = JSON.parse(read('config/tenants.json')).tenants;
  for (const [id, t] of Object.entries<any>(tenants)) for (const [k, v] of Object.entries<any>(t.config)) {
    const d = keys[k];
    assert.equal(d.scope, 'tenant', `${id}: ${k} is not tenant-scoped`);
    assert.ok(v >= d.min && v <= d.default, `${id}: ${k} = ${v} must lie within [min, platform value ${d.default}]`);
  }
});
