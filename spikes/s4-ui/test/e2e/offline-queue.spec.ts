// k-offline-queue part 3: a records form of an entity the agency lets wait (`offline.forms`), saved while the browser
// is offline, says it is kept on this phone and sends nothing; once the network is back it is sent once, with its
// replay key, and the shell says so. Not in CI: the S4 Playwright suite stays manual (s4-checks.yml header), so run
// it by hand (`npm run test:e2e -- test/e2e/offline-queue.spec.ts`).
import { test, expect, type Page, type Route } from '@playwright/test';
import { buildBundle, compileScreen, loadTenant } from '@s4/compiler';
import { core } from '../unit/helpers';
import { blueprints, meta } from './blueprints';
import { NATIVE, WEB } from './util';

const TENANT = 'oakridge-tutoring';
const json = (route: Route, status: number, body: unknown) => route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) });
const PAGE = {
  format: 'ui/1', id: 'page.person_new', route: '/people/new', title: { t: 'title.learners' },
  layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'person', block: 'form@2', props: {
    entity: 'individual', mode: 'create', title: { t: 'title.learners' }, command: 'learner.create', on_success: { route: 'page.learners' },
    layout: [{ group: { t: 'sec.identity' }, fields: ['first_name', 'last_name'] }] } }] },
};

/** The form's page on the records api; every create that reaches the server is counted with its key. */
async function open(page: Page, base: string) {
  const files: any = structuredClone(loadTenant(TENANT));
  files.pages['page.person_new'] = structuredClone(PAGE);
  const { bundle, errors } = buildBundle(core, files);
  expect(errors).toEqual([]);
  const client = core.clients.find((c) => c.id === 'web-1')!;
  const data = { tenant: TENANT, commands: files.tenant.commands, cedar: files.cedar, rows: files.data, api: 'records', queries: files.tenant.queries };
  const made: (string | null)[] = [];
  const bodies: Record<string, unknown>[] = [];
  // a dead connection the browser still calls online (wifi without internet): every write fails on its way
  const net = { dead: false };
  await page.route(`**/docs/${TENANT}/web-1/**/*.json`, (route) => {
    const parts = new URL(route.request().url()).pathname.split('/');
    const size = parts.pop()!.replace('.json', '');
    return json(route, 200, compileScreen(bundle, { roles: ['manager'], size: size as any, client, locale: 'en', route: parts.pop()! }).doc);
  });
  await page.route(`**/data/${TENANT}.json`, (route) => json(route, 200, data));
  await page.route('**/v1/**', (route) => {
    const r = route.request();
    const u = new URL(r.url());
    const [, kind, entity, id] = u.pathname.split('/').filter(Boolean);
    if (kind === 'me' && entity === 'offline') return json(route, 200, { forms: ['learner'], keep_days: 3, queue_max: 20, replay_window_minutes: 1440 });
    if (kind === 'meta') return blueprints[entity] ? json(route, 200, meta(entity)) : json(route, 404, {});
    if (kind === 'views') return json(route, 200, { items: [] });
    if (kind === 'records' && id === 'count') return json(route, 200, { total: 0, by: {} });
    if (r.method() === 'POST' && !u.searchParams.has('dry_run') && net.dead) return route.abort('failed');
    if (r.method() === 'POST' && !u.searchParams.has('dry_run')) {
      made.push(r.headers()['idempotency-key'] ?? null);
      bodies.push(r.postDataJSON());
      return json(route, 201, { id: `n${made.length}`, first_name: 'Ana', last_name: 'Lee', version: 1 });
    }
    if (r.method() === 'POST') return json(route, 200, { record: {} });
    return json(route, 200, { items: [], total: 0, can: {} });
  });
  await page.goto(`${base}/?tenant=${TENANT}&roles=manager&client=web-1&locale=en#/page.person_new`);
  return { made, bodies, net };
}

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`k-offline-queue ${name}: a form saved offline waits on the phone and is sent once when the network is back`, async ({ page, context }) => {
    const { made, bodies } = await open(page, base);
    await page.getByRole('textbox', { name: /first name/i }).fill('Ana');
    await page.getByRole('textbox', { name: /last name/i }).fill('Lee');
    await context.setOffline(true);
    await page.getByRole('button', { name: /^save$/i }).click();
    await expect(page.getByRole('status').filter({ hasText: /kept on this phone/i }), `OFFLINE ${name}: A SAVE WITHOUT NETWORK DOES NOT SAY IT WAITS`).toBeVisible();
    expect(made, `OFFLINE ${name}: A SAVE WITHOUT NETWORK REACHED THE SERVER`).toEqual([]);
    // Save pressed again, nothing changed: nothing more is kept (rev9 kmob #430, 2)
    await page.getByRole('button', { name: /^save$/i }).click();
    // a correction made offline replaces the kept save: it is what is sent, once (rev9 kmob #430, 3)
    await page.getByRole('textbox', { name: /last name/i }).fill('Lee-Marsh');
    await page.getByRole('button', { name: /^save$/i }).click();
    await expect(page.getByRole('status').filter({ hasText: /kept on this phone/i })).toBeVisible();
    await context.setOffline(false);
    await expect.poll(() => made.length, { message: `OFFLINE ${name}: THE NETWORK CAME BACK AND NOTHING WAS SENT` }).toBe(1);
    expect(made[0], `OFFLINE ${name}: A WAITING WRITE WAS SENT WITHOUT ITS KEY`).toBeTruthy();
    await expect(page.getByText(/1 change\(s\) kept on this phone sent/i), `OFFLINE ${name}: THE SEND IS NOT TOLD`).toBeVisible();
    await page.waitForTimeout(300);
    expect(made.length, `OFFLINE ${name}: A WAITING WRITE WAS SENT TWICE`).toBe(1);
    expect(JSON.stringify(bodies[0]), `OFFLINE ${name}: THE CORRECTION MADE OFFLINE IS NOT WHAT WAS SENT`).toContain('Lee-Marsh');
    // once sent, the form nothing was edited in since goes on as a save online does (rev9 kmob #436, 4)
    await expect(page, `OFFLINE ${name}: A SENT FORM STAYS, FILLED, AS IF UNSAVED`).toHaveURL(/#\/page\.learners/);
  });

for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`k-offline-queue ${name}: on a dead connection the browser calls online, the kept save is sent by itself once it works`, async ({ page }) => {
    const { made, bodies, net } = await open(page, base);
    await page.getByRole('textbox', { name: /first name/i }).fill('Ana');
    await page.getByRole('textbox', { name: /last name/i }).fill('Lee');
    net.dead = true;
    await page.getByRole('button', { name: /^save$/i }).click();
    await expect(page.getByRole('status').filter({ hasText: /kept on this phone/i }), `OFFLINE ${name}: A SAVE ON A DEAD CONNECTION DOES NOT SAY IT WAITS`).toBeVisible();
    // the correction cannot go before the first save's answer: the form says so and keeps it (rev9 kmob #443)
    await page.getByRole('textbox', { name: /last name/i }).fill('Lee-Marsh');
    await page.getByRole('button', { name: /^save$/i }).click();
    await expect(page.getByText(/still being sent/i), `OFFLINE ${name}: A SAVE BEHIND ONE ON ITS WAY DOES NOT SAY SO`).toBeVisible();
    // the connection works again, nobody presses anything, and the browser never said it was offline
    net.dead = false;
    await expect
      .poll(() => made.length, { message: `OFFLINE ${name}: THE CONNECTION WORKS AGAIN AND THE KEPT SAVE IS NEVER SENT`, timeout: 15000 })
      .toBe(1);
    expect(JSON.stringify(bodies[0])).toContain('"Lee"');
    await expect(page.getByRole('textbox', { name: /last name/i }), `OFFLINE ${name}: THE CORRECTION TYPED IN THE FORM IS LOST`).toHaveValue('Lee-Marsh');
  });

// RULE-MOBUI-070: the shell says it while there is no network, on every page, and stops by itself
for (const [name, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`offline line ${name}: said while there is no network, gone when it is back`, async ({ page, context }) => {
    await open(page, base);
    const line = page.getByRole('status').filter({ hasText: 'No network' });
    await expect(page.getByRole('button', { name: /save|create|send/i }).first()).toBeVisible();
    await expect(line).toHaveCount(0);
    await context.setOffline(true);
    await expect(line, 'NOBODY IS TOLD THERE IS NO NETWORK').toBeVisible();
    await context.setOffline(false);
    await expect(line, 'THE LINE STAYS WHEN THE NETWORK IS BACK').toHaveCount(0);
  });
