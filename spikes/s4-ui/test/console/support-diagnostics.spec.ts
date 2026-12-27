// k-client-diagnostics part 3: an agency's client diagnostics in the platform console, read only from the operator's
// own live support grant (GET /v1/platform/tenants/{id}/support/{grant}/diagnostics, ADR 029 item 3), page by page
// through `next`. Mocked endpoints, then the fixtures build.
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const NORTH = '00000000-0000-4000-8000-00000000a001';
const ME = { id: 'op-me', email: 'ops@example.test' };
const OTHER = { id: 'op-2', email: 'support@example.test' };
const grant = (id: string, by: { id: string; email: string }, state: string) => ({
  id, tenant: NORTH, state, reason: 'A report will not open', minutes: 30, needs_second: false, requested_by: by.id, requested_email: by.email,
  requested_at: '2026-12-24T09:00:00Z', lapses_at: '2026-12-24T10:00:00Z', approved_by: null, approved_email: null, starts_at: '2026-12-24T09:00:00Z',
  ends_at: '2026-12-24T09:30:00Z', ended_at: null, ended_by: null, ended_by_operator: null,
});
const GRANTS = { items: [grant('g-mine', ME, 'live'), grant('g-other', OTHER, 'live'), grant('g-over', ME, 'over')] };
const report = (id: string, kind: string, message: string, hour: string, over: object = {}) => ({
  id, kind, client: 'web', app_version: '1.4.0', platform: 'web', route: 'route.reports', call_code: null, call_step: null, message, stack: null, hour, ...over,
});
type Read = { path: string; query: Record<string, string>; tenant?: string };

async function serve(page: Page, answer: (r: Read) => { status: number; json: unknown }) {
  const reads: Read[] = [];
  let lists = 0;
  await page.route('**/v1/platform/tenants', (r) => r.fulfill({ json: { items: [{ id: NORTH, name: 'Served North', environment: 'production', placement: 'shared', suspended: false, suspended_at: null }] } }));
  await page.route('**/v1/platform/operators**', (r) => r.fulfill({ json: { items: [{ ...ME, role: 'support', created_at: '2026-11-02T09:00:00Z', you: true }] } }));
  await page.route('**/v1/platform/support', (r) => (lists++, r.fulfill({ json: GRANTS })));
  await page.route(/\/v1\/platform\/tenants\/[^/]+\/support\/[^/]+\/diagnostics/, async (r) => {
    const u = new URL(r.request().url());
    const x: Read = { path: u.pathname, query: Object.fromEntries(u.searchParams), tenant: r.request().headers()['x-tenant'] };
    reads.push(x);
    const a = answer(x);
    await r.fulfill({ status: a.status, json: a.json });
  });
  return { reads, lists: () => lists };
}
async function tab(page: Page, base = LIVE) {
  await open(page, base, '#/platform/support', 1280);
  await page.getByRole('button', { name: 'Support access' }).click();
}
const row = (page: Page, id: string) => page.locator(`tr[data-grant="${id}"]`);
const panel = (page: Page) => page.locator('[data-section="support-diagnostics"]');
const shown = (page: Page) => panel(page).locator('tr[data-report]');

test("only the operator's own live grant opens an agency's diagnostics", async ({ page }) => {
  const s = await serve(page, () => ({ status: 200, json: { items: [], more: false, next: null } }));
  await tab(page);
  await expect(row(page, 'g-mine').getByRole('button', { name: 'Client diagnostics' })).toHaveCount(1);
  await expect(row(page, 'g-other').getByRole('button', { name: 'Client diagnostics' }), 'ANOTHER OPERATOR\'S GRANT OPENS DIAGNOSTICS').toHaveCount(0);
  await expect(row(page, 'g-over').getByRole('button', { name: 'Client diagnostics' }), 'A GRANT THAT IS OVER OPENS DIAGNOSTICS').toHaveCount(0);
  expect(s.reads).toEqual([]);
});

test('the reports, newest first, from the grant, with no X-Tenant; older ones page by page through next', async ({ page }) => {
  const first = { items: [report('r3', 'crash', 'Cannot read rows', '2026-12-24T09:00:00Z', { stack: 'at ReportList (reports.tsx:41)' }), report('r2', 'call', 'The camera was refused', '2026-12-24T08:00:00Z', { call_code: 'media.permission_denied', call_step: 'join', client: 'native', platform: 'android' })], more: true, next: 'r2' };
  const second = { items: [report('r1', 'crash', 'The first crash', '2026-12-23T22:00:00Z')], more: false, next: null };
  const s = await serve(page, (r) => ({ status: 200, json: r.query.after === 'r2' ? second : first }));
  await tab(page);
  await row(page, 'g-mine').getByRole('button', { name: 'Client diagnostics' }).click();
  await expect(panel(page).getByRole('heading')).toHaveText('Client diagnostics of Served North');
  await expect(shown(page)).toHaveCount(2);
  await expect(shown(page).nth(0)).toContainText('Dec 24, 2026, 9:00 AM UTC');
  await expect(shown(page).nth(0)).toContainText('Crash');
  await expect(shown(page).nth(0)).toContainText('web on web, version 1.4.0');
  await expect(shown(page).nth(0)).toContainText('route.reports');
  await expect(shown(page).nth(1)).toContainText('Call: media.permission_denied, at join');
  await expect(shown(page).nth(1)).toContainText('native on android');
  await shown(page).nth(0).getByText('Stack').click();
  await expect(shown(page).nth(0).locator('pre')).toHaveText('at ReportList (reports.tsx:41)');
  expect(s.reads, "DIAGNOSTICS: ONLY THE GRANT'S PATH, NO X-TENANT").toEqual([{ path: `/v1/platform/tenants/${NORTH}/support/g-mine/diagnostics`, query: { limit: '50' }, tenant: undefined }]);
  await panel(page).getByRole('button', { name: 'Older reports' }).click();
  await expect.poll(() => s.reads[1]?.query, 'DIAGNOSTICS: OLDER REPORTS ARE READ AFTER THE LAST SHOWN').toEqual({ limit: '50', after: 'r2' });
  await expect(shown(page), 'DIAGNOSTICS: OLDER REPORTS COME BELOW THE SHOWN ONES').toHaveText([/Cannot read rows/, /The camera was refused/, /The first crash/]);
  await expect(panel(page).getByRole('button', { name: 'Older reports' })).toHaveCount(0);
});

test('a kind reads again from the newest; a grant that is no longer open says so and the grants are read again', async ({ page }) => {
  let refuse = false;
  const s = await serve(page, (r) => (refuse ? { status: 403, json: { code: 'platform.no_grant', params: {}, status: 403 } } : { status: 200, json: { items: [report(`r-${r.query.kind ?? 'any'}`, r.query.kind ?? 'crash', `kind ${r.query.kind ?? 'any'}`, '2026-12-24T09:00:00Z')], more: false, next: null } }));
  await tab(page);
  await row(page, 'g-mine').getByRole('button', { name: 'Client diagnostics' }).click();
  await expect(shown(page)).toHaveText([/kind any/]);
  await panel(page).getByLabel('Kind').selectOption('call');
  await expect(shown(page), 'DIAGNOSTICS: A KIND SHOWS ONLY ITS OWN').toHaveText([/kind call/]);
  expect(s.reads.map((r) => r.query)).toEqual([{ limit: '50' }, { limit: '50', kind: 'call' }]);
  const before = s.lists();
  refuse = true;
  await panel(page).getByLabel('Kind').selectOption('crash');
  await expect(panel(page).getByRole('alert')).toHaveText('This grant is no longer open: it ran out or someone ended it. The list is read again.');
  await expect.poll(() => s.lists(), 'DIAGNOSTICS: A CLOSED GRANT READS THE GRANTS AGAIN').toBeGreaterThan(before);
  await panel(page).getByRole('button', { name: 'Close' }).click();
  await expect(panel(page)).toHaveCount(0);
});

test('ending the grant closes its diagnostics', async ({ page }) => {
  let state = 'live';
  await page.route('**/v1/platform/tenants', (r) => r.fulfill({ json: { items: [{ id: NORTH, name: 'Served North', environment: 'production', placement: 'shared', suspended: false, suspended_at: null }] } }));
  await page.route('**/v1/platform/operators**', (r) => r.fulfill({ json: { items: [{ ...ME, role: 'support', created_at: '2026-11-02T09:00:00Z', you: true }] } }));
  await page.route('**/v1/platform/support', (r) => r.fulfill({ json: { items: [grant('g-mine', ME, state)] } }));
  await page.route('**/support/g-mine/end', (r) => ((state = 'revoked'), r.fulfill({ json: {} })));
  await page.route(/\/diagnostics/, (r) => r.fulfill({ json: { items: [report('r1', 'crash', 'one', '2026-12-24T09:00:00Z')], more: true, next: 'r1' } }));
  await tab(page);
  await row(page, 'g-mine').getByRole('button', { name: 'Client diagnostics' }).click();
  await expect(shown(page)).toHaveCount(1);
  await row(page, 'g-mine').getByRole('button', { name: 'End it' }).click();
  await row(page, 'g-mine').locator('textarea').fill('Fixed');
  await row(page, 'g-mine').locator('.access-act').getByRole('button', { name: 'End it' }).click();
  await expect(row(page, 'g-mine')).not.toContainText('Open until');
  await expect(panel(page), 'DIAGNOSTICS: A GRANT NO LONGER LIVE KEEPS ITS PANEL OPEN').toHaveCount(0);
});

test('an older page that answers after a new kind is dropped; Older reports asks once at a time', async ({ page }) => {
  let hold: (() => void) | null = null;
  const afters: string[] = [];
  await serve(page, (r) => {
    if (r.query.kind) return { status: 200, json: { items: [report('c1', 'call', 'a call', '2026-12-24T09:00:00Z')], more: false, next: null } };
    return { status: 200, json: { items: [report('n1', 'crash', 'newest', '2026-12-24T09:00:00Z')], more: true, next: 'n1' } };
  });
  // the older page is held until the kind has changed
  await page.route(/\/diagnostics\?.*after=/, async (r) => {
    afters.push(new URL(r.request().url()).searchParams.get('after')!);
    await new Promise<void>((go) => (hold = go));
    await r.fulfill({ json: { items: [report('old', 'crash', 'an old crash', '2026-12-23T09:00:00Z')], more: false, next: null } });
  });
  await tab(page);
  await row(page, 'g-mine').getByRole('button', { name: 'Client diagnostics' }).click();
  await expect(shown(page)).toHaveText([/newest/]);
  // two presses in one moment, before the page has drawn the button disabled
  await panel(page).getByRole('button', { name: 'Older reports' }).evaluate((b: HTMLButtonElement) => (b.click(), b.click()));
  await expect.poll(() => hold !== null).toBe(true);
  expect(afters, 'DIAGNOSTICS: OLDER REPORTS ASKS ONCE AT A TIME').toEqual(['n1']);
  await panel(page).getByLabel('Kind').selectOption('call');
  await expect(shown(page)).toHaveText([/a call/]);
  hold!();
  await page.waitForTimeout(300);
  await expect(shown(page), 'DIAGNOSTICS: A LATE PAGE OF ANOTHER KIND IS SHOWN').toHaveText([/a call/]);
});

test('a long message and stack wrap on a narrow screen', async ({ page }) => {
  const long = 'Cannot read the rows of the weekly attendance report for this group '.repeat(6);
  await serve(page, () => ({ status: 200, json: { items: [report('r1', 'crash', long, '2026-12-24T09:00:00Z', { stack: `${long}\n${long}` })], more: false, next: null } }));
  await open(page, LIVE, '#/platform/support', 390);
  await page.getByRole('button', { name: 'Support access' }).click();
  await row(page, 'g-mine').getByRole('button', { name: 'Client diagnostics' }).click();
  await shown(page).getByText('Stack').click();
  const what = await shown(page).locator('td.what').evaluate((e) => [e.scrollWidth <= e.clientWidth + 1, e.getBoundingClientRect().width]);
  expect(what[0] === true && (what[1] as number) <= 600, `DIAGNOSTICS: A LONG MESSAGE STAYS ON ONE LINE (${what})`).toBe(true);
  const pre = await shown(page).locator('pre').evaluate((e) => e.scrollWidth <= e.clientWidth + 1);
  expect(pre, 'DIAGNOSTICS: A LONG STACK STAYS ON ONE LINE').toBe(true);
});

test('the fixtures build shows the fixture reports and asks no server', async ({ page }) => {
  const asked: string[] = [];
  page.on('request', (r) => { if (new URL(r.url()).pathname.startsWith('/v1/')) asked.push(r.url()); });
  await tab(page, FIXTURES);
  await row(page, '00000000-0000-4000-8000-0000000005a3').getByRole('button', { name: 'Client diagnostics' }).click();
  await expect(shown(page)).toHaveCount(2);
  await expect(shown(page).nth(0)).toContainText("Cannot read properties of undefined (reading 'rows')");
  await page.locator('[data-section="support-diagnostics"]').getByLabel('Kind').selectOption('call');
  await expect(shown(page)).toHaveText([/The camera was refused/]);
  expect(asked).toEqual([]);
});
