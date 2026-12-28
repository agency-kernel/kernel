// The product app (U11): what one tenant's build holds, and how the app takes its bearer token. A product build
// serves one tenant and nothing the server would not answer the reader itself: no rows, no mock access answers, no
// list of tenants, no test documents. The token never travels in a URL (GA25).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { appendFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRecordsApi } from '@s4/runtime';
import { readSelection, takeToken, TOKEN_KEY } from '@s4/runtime/host';

const ROOT = fileURLToPath(new URL('../..', import.meta.url));
const compile = (args: string[]) => spawnSync('npx', ['tsx', 'compiler/src/cli.ts', ...args], { cwd: ROOT, encoding: 'utf8' });

test('a product build holds one tenant and nothing the server would not answer the reader: no rows, no access answers, no index', () => {
  const out = join(ROOT, 'out', 'app-test', `t${process.pid}`);
  const r = compile(['--product', '--tenant', 'oakridge-tutoring', '--out', out]);
  assert.equal(r.status, 0, r.stderr);
  assert.deepEqual(readdirSync(join(out, 'docs')), ['oakridge-tutoring'], 'one tenant');
  assert.deepEqual(readdirSync(join(out, 'data')), ['oakridge-tutoring.json']);
  assert.deepEqual(readdirSync(join(out, 'theme')), ['oakridge-tutoring']);
  const data = JSON.parse(readFileSync(join(out, 'data', 'oakridge-tutoring.json'), 'utf8'));
  assert.deepEqual(Object.keys(data).sort(), ['api', 'commands', 'queries', 'tenant']);
  for (const f of ['index.json', 'blocks.json']) assert.equal(existsSync(join(out, f)), false, f);
  assert.equal(existsSync(join(out, 'docs', 'oakridge-tutoring', 'web-1-unknown-block')), false, 'no test documents');
});

test("a product build carries the agency's kernel id into its data file, which the app sends as X-Tenant", () => {
  // the agency's id is the deployment's: a copy of the fixture names one (kmob/bundle-3, rev8 #120)
  const tenants = mkdtempSync(join(tmpdir(), 's4-kernel-tenant-'));
  cpSync(join(ROOT, 'fixtures', 'tenants', 'oakridge-tutoring'), join(tenants, 'oakridge-tutoring'), { recursive: true });
  const id = '0b6f3c1e-5d2a-4c8e-9f1a-2e3d4c5b6a70';
  appendFileSync(join(tenants, 'oakridge-tutoring', 'tenant.yaml'), `kernel_tenant: ${id}\n`);
  const out = join(ROOT, 'out', 'app-test', `k${process.pid}`);
  const r = compile(['--product', '--tenants', tenants, '--tenant', 'oakridge-tutoring', '--out', out]);
  assert.equal(r.status, 0, r.stderr);
  const data = JSON.parse(readFileSync(join(out, 'data', 'oakridge-tutoring.json'), 'utf8'));
  assert.equal(data.kernel_tenant, id, "the data file names the agency's kernel id");
  // what the server draws the agency's own colours over (crates/server/src/look.rs)
  const look = JSON.parse(readFileSync(join(out, 'theme', 'oakridge-tutoring', 'pack.json'), 'utf8'));
  assert.deepEqual(look, { pack: 'tutoring', look: 'classic' }, 'the build says whose look it has');
  // a build of every page (the demo and previews) carries it the same way
  const all = join(ROOT, 'out', 'app-test', `a${process.pid}`);
  const r2 = compile(['--tenants', tenants, '--out', all]);
  assert.equal(r2.status, 0, r2.stderr);
  const data2 = JSON.parse(readFileSync(join(all, 'data', 'oakridge-tutoring.json'), 'utf8'));
  assert.equal(data2.kernel_tenant, id, "a full build's data file names the agency's kernel id");
});

test('a build says whose look it drew: the theme pack\'s, and the look the agency\'s own file chooses', () => {
  // the server draws an agency's own colours over these two names only (crates/server/src/look.rs)
  const built = (overlay: string, tenant: string) => {
    const tmp = mkdtempSync(join(tmpdir(), 's4-look-'));
    const at = join(tmp, 'tenants', 'oakridge-tutoring');
    cpSync(join(ROOT, 'fixtures', 'tenants', 'oakridge-tutoring'), at, { recursive: true });
    appendFileSync(join(at, 'theme.overlay.yaml'), overlay);
    appendFileSync(join(at, 'tenant.yaml'), tenant);
    mkdirSync(join(tmp, 'packs', 'brand', 'ui'), { recursive: true });
    writeFileSync(join(tmp, 'packs', 'brand', 'ui', 'theme.yaml'), 'format: theme/1\nset: {}\nlook: modern\nbrand: { color: "#0f766e" }\n');
    const out = join(ROOT, 'out', 'app-test', `l${process.pid}`);
    const r = compile(['--product', '--tenants', join(tmp, 'tenants'), '--pack-root', join(tmp, 'packs'), '--tenant', 'oakridge-tutoring', '--out', out]);
    assert.equal(r.status, 0, r.stderr);
    return JSON.parse(readFileSync(join(out, 'theme', 'oakridge-tutoring', 'pack.json'), 'utf8'));
  };
  assert.deepEqual(built('', 'theme_pack: brand\n'), { pack: 'brand', look: 'modern' }, "the theme pack's look");
  assert.deepEqual(built('look: modern\n', ''), { pack: 'tutoring', look: 'modern' }, "the agency's own look");
});

test('a product build is refused for several tenants at once, a tenant it does not hold, and a tenant off the records API', () => {
  const out = join(ROOT, 'out', 'app-test', `r${process.pid}`);
  assert.equal(compile(['--product', '--out', out]).status, 2, 'no --tenant');
  assert.equal(compile(['--product', '--tenant', 'nobody', '--out', out]).status, 2);
  const mock = compile(['--product', '--tenant', 'brightpath', '--out', out]);
  assert.equal(mock.status, 2);
  assert.match(mock.stderr, /records API/);
  // never a folder outside the spike's out/: it is emptied before the build
  const outside = compile(['--product', '--tenant', 'oakridge-tutoring', '--out', mkdtempSync(join(tmpdir(), 's4-elsewhere-'))]);
  assert.equal(outside.status, 2);
  assert.match(outside.stderr, /--out/);
});

/** A window with a URL, a history and a session storage, recording what the code does to them. */
function windowAt(url: string, stored: Record<string, string> = {}) {
  const u = new URL(url);
  const store = new Map(Object.entries(stored));
  const replaced: string[] = [];
  return {
    replaced,
    store,
    w: {
      location: { hash: u.hash, pathname: u.pathname, search: u.search } as unknown as Location,
      history: { replaceState: (_: unknown, __: string, to: string) => replaced.push(to) } as unknown as History,
      sessionStorage: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => store.set(k, v) } as unknown as Storage,
    },
  };
}

test('the token comes in the fragment, is kept for the tab and leaves the address bar at once', () => {
  const a = windowAt('https://agency.test/app/?tenant=t&roles=tutor#token=abc.def&to=%2Fpage.calendar%3Fday%3D2027-03-01');
  assert.equal(takeToken(a.w), 'abc.def');
  assert.equal(a.store.get(TOKEN_KEY), 'abc.def');
  assert.deepEqual(a.replaced, ['/app/?tenant=t&roles=tutor#/page.calendar?day=2027-03-01']);
  // without a route to open, the fragment is simply gone
  const b = windowAt('https://agency.test/app/#token=xyz');
  assert.equal(takeToken(b.w), 'xyz');
  assert.deepEqual(b.replaced, ['/app/']);
  // a reload reads it from the tab's storage, and changes no URL
  const c = windowAt('https://agency.test/app/#/page.sessions', { [TOKEN_KEY]: 'kept' });
  assert.equal(takeToken(c.w), 'kept');
  assert.deepEqual(c.replaced, []);
});

test('a malformed fragment leaves the address bar too, and signs nobody in', () => {
  // an undecodable token: nothing kept, the fragment gone
  const a = windowAt('https://agency.test/app/#token=%E0%A4%A&to=%2Fpage.sessions');
  assert.equal(takeToken(a.w), undefined);
  assert.equal(a.store.has(TOKEN_KEY), false);
  assert.deepEqual(a.replaced, ['/app/#/page.sessions']);
  // a good token with an undecodable route: the token kept, the route dropped
  const b = windowAt('https://agency.test/app/#token=abc&to=%E0%A4%A');
  assert.equal(takeToken(b.w), 'abc');
  assert.deepEqual(b.replaced, ['/app/']);
  // an empty token signs nobody in
  const c = windowAt('https://agency.test/app/#token=');
  assert.equal(takeToken(c.w), undefined);
  assert.deepEqual(c.replaced, ['/app/']);
});

test('the query string carries neither a token nor the API\'s address', () => {
  const sel = readSelection('?tenant=t&roles=tutor&token=leaked&api=https://elsewhere.test');
  assert.deepEqual(Object.keys(sel).sort(), ['client', 'density', 'locale', 'roles', 'scheme', 'tenant']);
  assert.equal(JSON.stringify(sel).includes('leaked'), false);
  assert.equal(JSON.stringify(sel).includes('elsewhere'), false);
});

test('without mock access answers the app leaves every decision to the server', async () => {
  const api = createRecordsApi({ tenant: 't', commands: [], queries: { 'q.x': { entity: 'learner', fields: ['id'] } } }, ['tutor'], 'http://api.test', 'tok');
  assert.equal(api.decide('query', 'q.x'), true);
  assert.equal(api.decide('command', 'learner.archive'), true);
  const real = globalThis.fetch;
  const sent: string[] = [];
  globalThis.fetch = (async (u: string) => (sent.push(String(u)), new Response('{"code":"access.forbidden"}', { status: 403 }))) as any;
  try {
    const r = await api.query('q.x');
    assert.deepEqual(sent, ['http://api.test/v1/records/learner?']);
    assert.equal(r.error?.code, 'access.forbidden', 'the server\'s refusal, shown as it is');
  } finally {
    globalThis.fetch = real;
  }
});
