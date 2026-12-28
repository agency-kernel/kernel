// ds-paging-phone: a phone's page, native and phone web (one renderer), is read again by a pull. The learners page over
// mocked learners; the records API here pages by offset, as the server does.
import { test, expect, devices, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE } from './util';

test.describe.configure({ mode: 'parallel' });
const { viewport, userAgent, hasTouch, isMobile } = devices['Pixel 7'];
test.use({ viewport, userAgent, hasTouch, isMobile });

const TENANT = 'oakridge-tutoring';
const PAGING = { size: 25, sizes: [10, 25, 50, 100], max: 200 };
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const learner = (n: number) => ({ id: `l-${String(n).padStart(4, '0')}`, last_name: `Learner ${String(n).padStart(4, '0')}`, first_name: 'Sam', level: n % 2 ? 'middle' : 'primary', mode: 'remote', status: n % 3 ? 'active' : 'archived', created_at: '2026-09-01', _can: {} });

/** `slow`: the processor that many times slower, a modest phone: what a late measure or a late block breaks shows. */
type Opts = { slow?: number; total?: number; paging?: typeof PAGING; props?: Record<string, unknown> };
async function open(page: Page, { slow = 1, total = 260, paging = PAGING, props = {} }: Opts = {}) {
  const files: any = structuredClone(loadTenant(TENANT));
  const visit = (n: any) => {
    if (n?.id === 'list') {
      Object.assign(n.props, { collapse: undefined, search: {}, filters: [{ field: 'status', label: 'Status' }], ...props });
      if (!('page_size' in props)) delete n.props.page_size;
    }
    for (const k of ['children', 'primary', 'secondary']) (n?.[k] ?? []).forEach(visit);
  };
  visit(files.pages['page.learners'].layout);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'native-1.4')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/native-1.4/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  if (slow > 1) await (await page.context().newCDPSession(page)).send('Emulation.setCPUThrottlingRate', { rate: slow });
  const server = { rows: Array.from({ length: total }, (_, i) => learner(i + 1)), reads: [] as URLSearchParams[], down: false, refused: false };
  await page.route('**/v1/**', (route) => {
    const u = new URL(route.request().url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'screens') return json(route, 503, {});
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, { ...(meta(entity) as any), paging }) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (kind === 'records' && entity === 'learner' && id) return json(route, 200, { ...server.rows.find((r) => r.id === id), version: 1 });
    if (kind === 'records' && entity === 'learner') {
      const p = u.searchParams;
      server.reads.push(p);
      if (server.down) return route.abort();
      if (server.refused) return json(route, 403, { code: 'access.query_denied', params: { query: 'learner' } });
      const got = server.rows.filter((r) => (!p.get('q') || r.last_name.includes(p.get('q')!)) && (!p.get('f.status') || r.status === p.get('f.status')));
      const offset = Number(p.get('offset') ?? 0);
      return json(route, 200, { items: got.slice(offset, offset + Math.min(Number(p.get('limit') ?? 25), paging.max)), total: got.length, can: {} });
    }
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${NATIVE}/?tenant=${TENANT}&roles=manager&client=native-1.4&locale=en#/page.learners`);
  const list = page.getByTestId('node-list');
  await expect(list.locator('[data-testid^="row-"]').first()).toBeVisible();
  return { server, list, rows: list.locator('[data-testid^="row-"]') };
}

/** A finger pulls the page down, which reads its lists again. */
async function pull(page: Page) {
  await page.evaluate(() => document.querySelectorAll('*').forEach((e) => (e.scrollTop = 0)));
  const cdp = await page.context().newCDPSession(page);
  const touch = (type: 'touchStart' | 'touchMove' | 'touchEnd', y?: number) => cdp.send('Input.dispatchTouchEvent', { type, touchPoints: y === undefined ? [] : [{ x: 200, y }] });
  await touch('touchStart', 300);
  for (let y = 320; y <= 480; y += 40) await touch('touchMove', y);
  await touch('touchEnd');
}

test('phone list: a pull down reads the list again', async ({ page }) => {
  const { server, rows } = await open(page, { total: 30 });
  server.rows[0] = { ...server.rows[0], last_name: 'Changed' };
  const asked = server.reads.length;
  await pull(page);
  await expect(rows.first(), 'A PULL READS THE LIST AGAIN').toContainText('Changed');
  expect(server.reads.length).toBeGreaterThan(asked);
  await expect(page.getByTestId('page-refreshing')).toHaveCount(0);
});
