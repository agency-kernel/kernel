// k-page-calls-family: a page adds the reader's own child (`POST /v1/children`: the pack's words fixed by the page, the
// child's fields under `fields`, no membership named), lists the meetings they may book and books one, then gives it back.
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { addFamilyPage } from '../family-page';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });

async function setUp(page: Page, base: string, refuse?: 'list' | 'book' | 'plan') {
  const files: any = addFamilyPage(structuredClone(loadTenant(TENANT)));
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: files.tenant.api, queries: files.tenant.queries };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['tutor'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  // the server: two meetings, one of them full once booked by this person
  const booked = new Set<string>();
  const posts: { path: string; body: any }[] = [];
  const meeting = (id: string, title: string) => ({ id, site_id: 's1', title, meeting_type: 'welcome', delivery_mode: 'in_person', starts_at: '2027-01-12T16:00:00Z', ends_at: '2027-01-12T17:00:00Z', time_zone: 'Europe/Paris', places_left: booked.has(id) ? 2 : 3, booked: booked.has(id) });
  await page.route('**/v1/**', (route) => {
    const req = route.request();
    const path = new URL(req.url()).pathname.replace(/^.*(?=\/v1\/)/, '');
    const [, kind, entity, id] = path.split('/').filter(Boolean);
    const of = /^\/v1\/bookings\/(m[12])(\/cancel)?$/.exec(path);
    if (refuse === 'book' && of) return json(route, 409, { code: 'booking.full', params: {} });
    if (refuse === 'list' && path === '/v1/bookings/open') return json(route, 403, { code: 'access.forbidden', params: {} });
    if (req.method() === 'POST' && (of || path === '/v1/children' || path === '/v1/pairs/e1/sessions')) {
      if (refuse === 'plan' && path.startsWith('/v1/pairs')) return json(route, 409, { code: 'occurrence.planned_in_past', params: {} });
      if (!req.url().includes('dry_run')) {
        posts.push({ path, body: JSON.parse(req.postData() || '{}') });
        if (of) of[2] ? booked.delete(of[1]) : booked.add(of[1]);
      }
      return json(route, 200, of ? { id: of[1], booked: !of[2] } : { child: 'c1', record: { id: 'r1' } });
    }
    if (path === '/v1/bookings/open') return json(route, 200, { items: [meeting('m1', 'Welcome evening'), meeting('m2', 'Welcome morning')] });
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'records' && id) return json(route, 404, { code: 'record.not_found' });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=tutor&client=web-1&locale=en#/page.family`);
  return posts;
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const) {
  test(`family ${name}: a parent adds their child`, async ({ page }) => {
    const posts = await setUp(page, base);
    const form = page.getByRole('form', { name: 'Add a child' });
    await expect(form.locator('input')).toHaveCount(3);
    for (const [n, v] of ['Lea', 'Martin', '2015-04-02'].entries()) await form.locator('input').nth(n).fill(v);
    await form.getByRole('button', { name: /save/i }).click();
    const fields = { kind: 'learner', first_name: 'Lea', last_name: 'Martin', birth_date: '2015-04-02' };
    await expect.poll(() => posts, { message: `FAMILY ${name}: the child as the route reads it` }).toEqual([{ path: '/v1/children', body: { entity: 'individual', fields } }]);
    await expect(form.getByText('Your child is added.')).toBeVisible();
  });

  test(`family ${name}: they book a meeting and give the place back`, async ({ page }) => {
    const posts = await setUp(page, base);
    const press = async (link: string, title: string) => {
      await page.getByRole('link', { name: link }).first().click();
      const form = page.getByRole('form', { name: title });
      await form.getByRole('button', { name: /save/i }).click();
      await expect(form).toHaveCount(0);
    };
    await expect(page.getByText('Welcome evening'), `FAMILY ${name}: the open meetings`).toBeVisible();
    await press('Book this meeting', 'Book this meeting');
    await expect.poll(() => posts.map((p) => p.path), { message: `FAMILY ${name}: booked` }).toEqual(['/v1/bookings/m1']);
    // the list is read again: that meeting now offers to give the place back, and only that one
    await expect(page.getByRole('link', { name: 'Give the place back' })).toHaveCount(1);
    await press('Give the place back', 'Give the place back');
    await expect.poll(() => posts.map((p) => p.path)).toEqual(['/v1/bookings/m1', '/v1/bookings/m1/cancel']);
    await expect(page.getByRole('link', { name: 'Give the place back' })).toHaveCount(0);
  });

  test(`family ${name}: a full meeting and a refused list say so`, async ({ page }) => {
    await setUp(page, base, 'book');
    await page.getByRole('link', { name: 'Book this meeting' }).first().click();
    const form = page.getByRole('form', { name: 'Book this meeting' });
    await form.getByRole('button', { name: /save/i }).click();
    await expect(form.getByText('This meeting has no place left').first(), `FAMILY ${name}: a full meeting is not said`).toBeVisible();
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    await setUp(page, base, 'list');
    await page.reload();
    await expect(page.getByText('You may not do this.').first(), `FAMILY ${name}: a refused list reads as no meetings`).toBeVisible();
  });

  test(`family ${name}: a tutor plans one session of their pair`, async ({ page }) => {
    const posts = await setUp(page, base);
    const form = page.getByRole('form', { name: 'Plan a session' });
    const fill = async () => {
      await form.getByLabel('Starts').fill('2027-01-12T17:00');
      await form.getByLabel('Ends').fill('2027-01-12T18:00');
      await form.getByRole('button', { name: /save/i }).click();
    };
    await fill();
    await expect.poll(() => posts.map((p) => p.path), { message: `PLAN ${name}: the pair's own route` }).toEqual(['/v1/pairs/e1/sessions']);
    expect(Object.keys(posts[0].body).sort(), `PLAN ${name}: times only, the rest is the pair's`).toEqual(['ends_at', 'starts_at']);
    await expect(form.getByText('Session planned.')).toBeVisible();
    await page.unrouteAll({ behavior: 'ignoreErrors' });
    await setUp(page, base, 'plan');
    await page.reload();
    await fill();
    await expect(form.getByText('A session is planned at a time to come').first(), `PLAN ${name}: a refusal is not said`).toBeVisible();
  });
}
