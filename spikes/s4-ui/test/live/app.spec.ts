// U11: the product app as the server serves it (crates/server/src/ui.rs: one tenant's build under /app/, AP_UI_DIR;
// build it first with `npm run build:app -- --tenant oakridge-tutoring`), one origin with the API. A sign-in hands
// the token over in the URL fragment, which leaves the address bar at once; the calendar of the seeded agency reads
// its sessions from /v1 under the page's content security policy; the build holds that one tenant and no rows, and
// nothing outside it is served.
import { existsSync, readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';

const API = 'http://127.0.0.1:8090';
const T = 'oakridge-tutoring';
const seeded = () => JSON.parse(readFileSync(new URL('../../out/seeded.json', import.meta.url), 'utf8'))[T];

test.use({ timezoneId: 'America/New_York', viewport: { width: 1400, height: 900 } });

test('the server serves the app at /app/; the token comes in the fragment and never stays in the URL', async ({ page }) => {
  expect(existsSync(new URL(`../../out/app/${T}/index.html`, import.meta.url)), `run npm run build:app -- --tenant ${T}`).toBe(true);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
  const token = seeded().tokens.planner;
  const answer = await page.goto(`${API}/app/?tenant=${T}&roles=coordinator&client=web-1&locale=en#token=${token}&to=${encodeURIComponent('/page.calendar?day=2027-03-01')}`);
  expect(answer!.headers()['content-security-policy']).toBe("default-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; img-src 'self' data:");
  expect(answer!.headers()['referrer-policy']).toBe('no-referrer');
  await page.locator('.app[data-state="ready"]').waitFor();
  // the token is gone from the address bar (and so from the history); the route it carried is open
  expect(page.url()).not.toContain(token);
  expect(page.url()).toContain('#/page.calendar?day=2027-03-01');
  const cal = page.locator('[data-node="calendar"]');
  await expect(cal.locator(`[data-day="2027-03-23"] [data-row="${seeded().ids['s_dst.0']}"]`)).toHaveText('17:00 Physics');
  // a reload signs in from the tab's storage
  await page.reload();
  await expect(cal.locator(`[data-day="2027-03-23"] [data-row="${seeded().ids['s_dst.0']}"]`)).toHaveText('17:00 Physics');
  expect(errors, 'no error, no content security policy refusal').toEqual([]);
});

test('the build holds one tenant without rows or access answers; nothing else is served', async ({ request }) => {
  const plain = await request.get(`${API}/app`, { maxRedirects: 0 });
  expect([plain.status(), plain.headers()['location']]).toEqual([308, '/app/']);
  const data = await request.get(`${API}/app/data/${T}.json`);
  expect(data.headers()['content-type']).toBe('application/json');
  expect(Object.keys(await data.json()).sort()).toEqual(['api', 'commands', 'queries', 'tenant']);
  for (const p of ['/app/index.json', '/app/data/brightpath.json', '/app/docs/brightpath/web-1/en/planner/page.home/compact.json', '/app/page.sessions', '/app/%2e%2e/Cargo.toml', '/app/..%2f..%2fCargo.toml', '/app/.git/config', '/app/%ff']) {
    const r = await request.get(`${API}${p}`);
    expect(r.status(), p).toBe(404);
    expect(await r.json(), p).toMatchObject({ code: 'route.not_found' });
  }
});

test('with no route in the link, each reader lands on the first page they may read (G12)', async ({ page }) => {
  // a coordinator's declared home (learners); a tutor reads no learners, so the first page they do read
  for (const [role, who, lands] of [['coordinator', 'planner', 'page.learners'], ['tutor', 'tutor', 'page.sessions']] as const) {
    const errors: string[] = [];
    page.on('pageerror', (e) => errors.push(e.message));
    await page.goto('about:blank');
    await page.goto(`${API}/app/?tenant=${T}&roles=${role}&client=web-1&locale=en#token=${seeded().tokens[who]}`);
    await expect(page.locator('.app')).toHaveAttribute('data-state', 'ready');
    await expect(page.locator('.app')).toHaveAttribute('data-page', lands);
    expect(errors, role).toEqual([]);
  }
});


test('a French reader gets the pack\'s labels in French from the server (G5): fields, options and states', async ({ page }) => {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(e.message));
  // the reports seed's agency (its data), under the tutoring screens; a section validated there stays readable
  const reports = JSON.parse(readFileSync(new URL('../../out/seeded.json', import.meta.url), 'utf8'))['agency-reports'];
  const section = reports.ids['section_draft.0'];
  await page.goto(`${API}/app/?tenant=${T}&roles=tutor&client=web-1&locale=fr#token=${reports.tokens.tutor}&to=${encodeURIComponent(`/page.report?id=${section}&write=${section}`)}`);
  await expect(page.locator('.app')).toHaveAttribute('data-state', 'ready');
  const form = page.locator('[data-node="write_form"]');
  const activities = form.getByRole('group', { name: 'Activités', exact: true });
  await expect(activities.getByLabel('Exercices', { exact: true })).toHaveCount(1);
  await expect(activities.getByLabel('Préparation aux contrôles', { exact: true })).toHaveCount(1);
  await expect(form.getByLabel('Progression')).toBeVisible();
  // the report itself, its state in French
  await page.evaluate((id) => (location.hash = `#/page.report?id=${id}`), section);
  await expect(page.locator('[data-node="detail"]')).toContainText('Brouillon');
  expect(errors).toEqual([]);
});
