// Each fixture the fixtures build reads in place of a live endpoint has the shape of that endpoint's real answer:
// no field the server does not send, no field it sends missing, the same kind of value in each. The fixtures build
// is how pages are built and tested; a fixture that drifts from the server tests a page against an answer that
// never comes (boui-34).
import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { versionsFrom } from '../../../console/src/versions.ts';
import { seeded } from './seeded.ts';

type Shape = string | { [k: string]: Shape } | Shape[];

/** The kind of every value, field by field; a list is the union of its items' fields. null fits any kind. */
function shape(v: unknown, path = ''): Shape {
  if (v === null) return 'null';
  if (Array.isArray(v)) return [v.map((x) => shape(x, `${path}[]`)).reduce<Shape>((a, b) => merge(a, b), 'null')];
  // a map whose keys are data (setting keys): its values are checked per key, against that setting (below)
  if (typeof v === 'object' && MAPS.includes(path)) return { '*': 'null' };
  if (typeof v === 'object') return Object.fromEntries(Object.entries(v as object).map(([k, x]) => [k, shape(x, `${path}.${k}`)]));
  return typeof v;
}
/** Objects keyed by data, not by field names: a version's overlay holds a value per setting key; a message
 *  template's variables and its variants are keyed by their names, and `sent_on` and `goes_on` by the pack's channels (which a
 *  template is sent on is the pack's, not a field: the invitations go by email, the fixture's eight do not); an agency's
 *  colours by their token names. */
const MAPS = ['.items[].overlay', '.templates[].variables', '.templates[].variants', '.templates[].sent_on', '.templates[].goes_on', '.labels.roles', '.labels.entities', '.labels.actions', '.overlay.set', '.overlay.schemes'];
const kinds = (x: Shape): string[] => (typeof x === 'string' ? x.split('|') : [Array.isArray(x) ? 'array' : 'object']);
function merge(a: Shape, b: Shape): Shape {
  if (a === 'null') return b;
  if (b === 'null') return a;
  if (Array.isArray(a) && Array.isArray(b)) return [merge(a[0], b[0])];
  if (typeof a === 'object' && typeof b === 'object' && !Array.isArray(a) && !Array.isArray(b)) {
    const out: Record<string, Shape> = { ...a };
    for (const [k, x] of Object.entries(b)) out[k] = k in out ? merge(out[k], x) : x;
    return out;
  }
  // a field whose value differs in kind (a setting's value: a number here, a word there): the set of its kinds
  return [...new Set([...kinds(a), ...kinds(b)])].filter((k) => k !== 'null').sort().join('|');
}
/** Where `fixture` and `live` differ: `+path` only in the fixture, `-path` only in the answer, `~path` a kind only
 *  in the fixture. */
function differ(fixture: Shape, live: Shape, path = '', out: string[] = []): string[] {
  if (fixture === 'null' || live === 'null') return out;
  if (Array.isArray(fixture) && Array.isArray(live)) return differ(fixture[0], live[0], `${path}[]`, out);
  if (typeof fixture === 'object' && typeof live === 'object' && !Array.isArray(fixture) && !Array.isArray(live)) {
    for (const k of Object.keys(fixture)) if (!(k in live)) out.push(`+${path}.${k}`);
    for (const k of Object.keys(live)) if (!(k in fixture)) out.push(`-${path}.${k}`);
    for (const k of Object.keys(fixture)) if (k in live) differ(fixture[k], live[k], `${path}.${k}`, out);
    return out;
  }
  // a kind the fixture holds and the server never sends
  const extra = kinds(fixture).filter((k) => !kinds(live).includes(k));
  if (extra.length) out.push(`~${path}: ${extra.join('|')}`);
  return out;
}

const fixture = (name: string) => JSON.parse(readFileSync(new URL(`../../../console/fixtures/${name}.json`, import.meta.url), 'utf8'));
// the Screens and Terminology pages' own fixtures (lane BO-S's, read by src/screens/api.ts)
const screenFixture = (name: string) => JSON.parse(readFileSync(new URL(`../../../console/src/screens/fixtures/${name}.json`, import.meta.url), 'utf8'));

// What a fixture holds that the server does not send, each with its reason, so no other difference slips in.
const FIXTURE_ONLY: Record<string, string> = {
  // no pack declares a secret setting yet; this row is how the settings page is tested to show a secret (never its
  // value). Goes once a pack declares one: then the fixture takes that key.
  'integrations.video_api_key': 'a secret setting, to test how one reads',
};

const answer = async (request: import('@playwright/test').APIRequestContext, path: string) => {
  const a = seeded();
  const res = await request.get(path, { headers: { authorization: `Bearer ${a.tokens.admin}`, 'x-tenant': a.tenant } });
  expect(res.status()).toBe(200);
  return res.json();
};

test('fixture settings-explain: each setting it holds is one the server has, with the same shape', async ({ request }) => {
  type Item = { key: string };
  const live = (await answer(request, '/v1/settings/explain')) as { items: Item[] };
  const mine = fixture('settings-explain') as { items: Item[] };
  const byKey = new Map(live.items.map((x) => [x.key, x]));
  const diff: string[] = [];
  // the answer around the items
  differ(shape({ ...mine, items: [] }), shape({ ...live, items: [] }), '', diff);
  for (const x of mine.items) {
    const l = byKey.get(x.key);
    if (!l) {
      if (!(x.key in FIXTURE_ONLY)) diff.push(`+${x.key}: no such setting on the server`);
    } else differ(shape(x), shape(l), x.key, diff);
  }
  expect(diff).toEqual([]);
});

const PLATFORM: [string, string][] = [
  ['platform-tenants', '/v1/platform/tenants'],
  ['platform-operators', '/v1/platform/operators'],
  ['platform-connections', '/v1/platform/connections'],
  ['platform-operator-requests', '/v1/platform/operator-requests'],
  ['platform-audit', '/v1/platform/audit'],
  ['platform-values', '/v1/platform/values'],
  ['platform-overview', '/v1/platform/overview'],
  ['platform-packs', '/v1/platform/packs'],
  ['platform-support', '/v1/platform/support'],
];
test("the platform's fixtures have the shape of what the server answers its admin", async ({ request }) => {
  const all = JSON.parse(readFileSync(new URL('../../../out/console-seeded.json', import.meta.url), 'utf8'));
  const headers = { authorization: `Bearer ${all.operators.tokens.platform_admin}` };
  // a spare agency, added and suspended: the audit log then holds what those write (`from` and `to` as objects)
  const made = await request.post('/v1/platform/tenants', { headers, data: { name: `Spare ${Date.now()}`, environment: 'staging', admin_email: 'spare@example.test', reason: 'fixture check' } });
  expect(made.status()).toBe(201);
  const { tenant } = (await made.json()) as { tenant: { id: string } };
  const closed = await request.put(`/v1/platform/tenants/${tenant.id}/status`, { headers, data: { suspended: true, reason: 'fixture check' } });
  expect(closed.status()).toBe(200);
  const diff: Record<string, string[]> = {};
  for (const [f, path] of PLATFORM) {
    const res = await request.get(path, { headers });
    expect(res.status(), path).toBe(200);
    const d = differ(shape(fixture(f)), shape(await res.json()));
    if (d.length) diff[f] = d;
  }
  expect(diff).toEqual({});
});

test('fixtures settings-connections and settings-secrets have the shape of the served lists', async ({ request }) => {
  for (const [f, path] of [['settings-connections', '/v1/settings/connections'], ['settings-secrets', '/v1/settings/secrets']])
    expect(differ(shape(fixture(f)), shape(await answer(request, path))), f).toEqual([]);
});

test('fixture settings-deliveries has the shape of a delivery log', async ({ request }) => {
  // email sends to people: the seeded server answers its log (its messages, if any, have the fixture's fields)
  expect(differ(shape(fixture('settings-deliveries')), shape(await answer(request, '/v1/settings/connections/email/deliveries')))).toEqual([]);
});

test('fixture popups has the shape of /v1/popups, and its draft is one the server saves and publishes', async ({ request }) => {
  // the seeded agency has no popup: the fixture's own draft is saved and made live, and the answer compared
  const a = seeded();
  const headers = { authorization: `Bearer ${a.tokens.admin}`, 'x-tenant': a.tenant };
  const mine = fixture('popups');
  const { version } = (await answer(request, '/v1/popups')) as { version: number };
  const put = await request.put('/v1/popups/draft', { headers, data: { version, draft: mine.draft } });
  expect(put.status(), JSON.stringify(await put.json())).toBe(200);
  const pub = await request.post('/v1/popups/publish', { headers, data: { version: version + 1, reason: 'fixture check' } });
  expect(pub.status(), JSON.stringify(await pub.json())).toBe(200);
  const live = await pub.json();
  expect(differ(shape(mine), shape(live))).toEqual([]);
  expect(live.live, 'THE FIXTURE HOLDS A DRAFT THE SERVER WOULD NOT PUBLISH AS IT IS').toEqual(mine.draft);
});

test('fixture config-messages has the shape of /v1/config/messages', async ({ request }) => {
  const live = (await answer(request, '/v1/config/messages')) as { templates: { variants: Record<string, unknown> }[] };
  expect(differ(shape(fixture('config-messages')), shape(live))).toEqual([]);
  // a variant's texts have the shape of the texts without a condition
  const variant = live.templates.flatMap((x) => Object.values(x.variants))[0];
  expect(variant).toBeTruthy();
  expect(differ(shape(fixture('config-messages').templates[0].variants.for_guardian), shape(variant))).toEqual([]);
});

test('fixture settings-access has the shape of /v1/settings/access, and holds the server rules of its record types', async ({ request }) => {
  type Map = { roles: string[]; entities: string[]; items: { role: string; entity: string; action: string }[]; labels: { roles: Record<string, string | null> } };
  const live = (await answer(request, '/v1/settings/access')) as Map;
  const mine = fixture('settings-access') as Map;
  expect(differ(shape(mine), shape(live))).toEqual([]);
  // the same roles and labels; the fixture keeps six record types, each with every rule the server gives on it
  expect(mine.roles).toEqual(live.roles);
  expect(mine.labels.roles).toEqual(live.labels.roles);
  const on = (m: Map) => m.items.filter((i) => mine.entities.includes(i.entity));
  expect(on(mine)).toEqual(on(live));
});

test('fixture config-versions has the shape of /v1/settings/versions', async ({ request }) => {
  // the fixture is the served answer; both go through the same adapter (versionsFrom) when a page reads them
  expect(differ(shape(fixture('config-versions')), shape(await answer(request, '/v1/settings/versions')))).toEqual([]);
  // each overlay value is a setting the server has, of that setting's kind (a secret reads { secret: true })
  const settings = new Map(((await answer(request, '/v1/settings/explain')) as { items: { key: string; value: unknown; default: unknown }[] }).items.map((x) => [x.key, x]));
  const wrong: string[] = [];
  for (const v of (fixture('config-versions') as { items: { version: number; overlay: Record<string, unknown> }[] }).items)
    for (const [k, x] of Object.entries(v.overlay)) {
      const l = settings.get(k);
      if (!l) {
        if (!(k in FIXTURE_ONLY)) wrong.push(`version ${v.version}: ${k} is no setting on the server`);
      } else if (x !== null) {
        const served = [l.value, l.default].filter((y) => y !== null).map((y) => kinds(shape(y))[0]);
        if (served.length && !served.includes(kinds(shape(x))[0])) wrong.push(`version ${v.version}: ${k} holds ${kinds(shape(x))[0]}, the server ${served[0]}`);
      }
    }
  expect(wrong).toEqual([]);
  // and the adapter reads both the same way
  expect(differ(shape(versionsFrom(fixture('config-versions'))), shape(versionsFrom(await answer(request, '/v1/settings/versions'))))).toEqual([]);
});

test('every fixture-only setting is still absent from the server, so the list cannot go stale', async ({ request }) => {
  const live = (await answer(request, '/v1/settings/explain')) as { items: { key: string }[] };
  for (const k of Object.keys(FIXTURE_ONLY)) expect(live.items.map((x) => x.key)).not.toContain(k);
});

// Data the seeded agency has none of, left out of the comparison: a screen draft and translated labels.
const NO_SEED_DATA = ['+.draft.nodes', '+.draft.labels.fr', '+.live.labels.fr', '+.texts[].draft.fr', '+.texts[].live.fr'];
// Fields a fixture of another lane's lacks, with the owner and what the server sends: the test below fails once
// the fixture has the field, so the entry is dropped then.
const KNOWN_GAPS: Record<string, Record<string, string>> = {};

for (const [name, path] of [
  ['screen-overlays', '/v1/screen-overlays'],
  ['screen-route.learners', '/v1/screen-overlays/route.learners'],
  ['filter-catalogue.learner', '/v1/filter-catalogue/learner'],
] as const)
  test(`fixture ${name} has the shape of ${path}`, async ({ request }) => {
    const diff = differ(shape(screenFixture(name)), shape(await answer(request, path)));
    const gaps = Object.keys(KNOWN_GAPS[name] ?? {});
    expect(diff.filter((d) => !NO_SEED_DATA.includes(d) && !gaps.includes(d))).toEqual([]);
    // each known gap is still there; once fixed, this fails and the entry goes
    for (const g of gaps) expect(diff, `${g} is fixed: drop it from KNOWN_GAPS`).toContain(g);
  });

test('fixture config-modules has the shape of GET /v1/config/modules', async ({ request }) => {
  const diff = differ(shape(fixture('config-modules')), shape(await answer(request, '/v1/config/modules')));
  expect(diff, 'THE MODULES FIXTURE DIFFERS FROM THE ANSWER').toEqual([]);
});

test('fixture config-theme has the shape of GET /v1/config/theme, and the same pack and colours', async ({ request }) => {
  const live = await answer(request, '/v1/config/theme');
  const mine = fixture('config-theme');
  expect(differ(shape(mine), shape(live)), 'THE THEME FIXTURE DIFFERS FROM THE ANSWER').toEqual([]);
  // the agency's colours are the fixture's own; the pack and what may be set are the server's
  expect([mine.pack, mine.colours]).toEqual([live.pack, live.colours]);
});
