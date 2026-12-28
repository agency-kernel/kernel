// People & access (bo-roles-access): what each role can do, from GET /v1/settings/access, and one check through
// /check. Roles, record types and actions go by the labels the server gives (k-access-labels); a name it gives no
// words for is shown as it is, never guessed. The product build against mocked endpoints, then the fixtures build.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const at = `#/agency/${T1}/access`;
const map = JSON.parse(readFileSync(new URL('../../console/fixtures/settings-access.json', import.meta.url), 'utf8'));
type Item = { role: string; entity: string; action: string; decision: string; sentence: string; labels: Record<string, string | null> };
const items = map.items as Item[];
const item = (role: string, entity: string, action: string) => items.find((i) => i.role === role && i.entity === entity && i.action === action)!;
const main = (page: Page) => page.locator('main');
const role = (page: Page) => page.locator('[data-section="role"]');
const checkCard = (page: Page) => page.locator('[data-section="check"]');

/** Serves the page's answer (`json`, or per locale) and the check; returns what was asked. */
async function serve(page: Page, json: (locale: string | null) => unknown = () => map) {
  const asked: { url: URL; tenant?: string }[] = [];
  await page.route('**/v1/settings/access**', (r) => {
    const url = new URL(r.request().url());
    asked.push({ url, tenant: r.request().headers()['x-tenant'] });
    if (url.pathname.endsWith('/check')) {
      const q = url.searchParams;
      return r.fulfill({ json: item(q.get('role')!, q.get('entity')!, q.get('action')!) });
    }
    return r.fulfill({ json: json(url.searchParams.get('locale')) });
  });
  return asked;
}

test('roles, record types and actions go by their labels; the system names wait under Details', async ({ page }) => {
  const asked = await serve(page);
  await open(page, LIVE, at, 1280);
  const roles = page.getByRole('group', { name: 'Role', exact: true });
  await expect(roles.getByRole('button')).toHaveText(map.roles.map((r: string) => new RegExp(`^${map.labels.roles[r]}\\d+$`)));
  await roles.getByRole('button', { name: /^Coordinator/ }).click();
  await expect(role(page).getByRole('heading', { level: 2 })).toHaveText('Coordinator');
  const rule = item('coordinator', 'Occurrence', 'view');
  await expect(role(page).locator('[data-rule="Occurrence.view"]')).toHaveText(`Session · See: ${rule.sentence}`);
  // what the page writes itself (the role names, each rule's record type and action, the check's options) goes by the
  // labels; a sentence is the server's own, and a rule it cannot word stays quoted there (k-access-labels)
  // the system names whose label differs (a record type `Learner` is called "Learner")
  const all = { ...map.labels.roles, ...map.labels.entities, ...map.labels.actions } as Record<string, string>;
  const system = Object.keys(all).filter((n) => all[n] !== n);
  const written = [
    ...(await roles.getByRole('button').allInnerTexts()),
    ...(await role(page).locator('[data-rule] b').allInnerTexts()),
    ...(await checkCard(page).locator('option').allInnerTexts()),
  ];
  expect(written.length).toBeGreaterThan(20);
  // each part as written: a button's name before its count, a rule's record type and action on either side of the dot
  for (const w of written) for (const n of system) expect(w.replace(/\d+$/, '').split(' · ').map((x) => x.trim()), `${w}: ${n}`).not.toContain(n);
  await expect(page.locator('[data-unlabelled]')).toHaveCount(0);
  expect(asked.every((a) => a.tenant === T1), 'every read names the agency').toBe(true);
});

test('a name the server gives no words for is shown as it is, never guessed', async ({ page }) => {
  const bare = structuredClone(map);
  bare.labels.roles.tutor = null;
  bare.labels.entities.Occurrence = null;
  bare.unlabelled = ['role:tutor', 'entity:Occurrence'];
  await serve(page, () => bare);
  await open(page, LIVE, at, 1280);
  await page.getByRole('group', { name: 'Role', exact: true }).getByRole('button', { name: /^tutor/ }).click();
  await expect(role(page).getByRole('heading', { level: 2 }).locator('code')).toHaveText('tutor');
  await expect(role(page).locator('[data-rule="Occurrence.view"] b code')).toHaveText('Occurrence');
  await expect(checkCard(page).getByLabel('Kind of record').locator('option[value="Occurrence"]')).toHaveText('Occurrence');
});

test('French: the page asks in French and shows the French labels', async ({ page }) => {
  const fr = structuredClone(map);
  fr.labels.roles.coordinator = 'Coordinateur';
  fr.labels.entities.Occurrence = 'Séance';
  fr.labels.actions.view = 'Voir';
  const asked = await serve(page, (l) => (l === 'fr' ? fr : map));
  await open(page, LIVE, at, 1280, '?locale=fr');
  const roles = page.getByRole('group', { name: 'Rôle', exact: true });
  await roles.getByRole('button', { name: /^Coordinateur/ }).click();
  await expect(role(page).locator('[data-rule="Occurrence.view"] b')).toHaveText('Séance · Voir');
  expect(asked.some((a) => a.url.pathname === '/v1/settings/access' && a.url.searchParams.get('locale') === 'fr')).toBe(true);
  // the check is asked in French too, so its sentence comes in French
  await checkCard(page).getByRole('button', { name: 'Vérifier' }).click();
  await expect(checkCard(page).locator('[data-answer]')).toBeVisible();
  expect(asked.filter((a) => a.url.pathname.endsWith('/check')).map((a) => a.url.searchParams.get('locale')), 'the check asks in the reader language').toEqual(['fr']);
});

test('the check asks for the system names it picked by their labels, and answers with the server sentence', async ({ page }) => {
  const asked = await serve(page);
  await open(page, LIVE, at, 1280);
  const c = checkCard(page);
  await c.getByLabel('Role').selectOption({ label: 'Coordinator' });
  await c.getByLabel('Kind of record').selectOption({ label: 'Session' });
  await c.getByLabel('Action').selectOption({ label: 'See' });
  await c.getByRole('button', { name: 'Check' }).click();
  // a rule that holds on some records says so; the sentence gives the cases
  await expect(c.locator('[data-answer]')).toHaveText(`Yes, in some cases. ${item('coordinator', 'Occurrence', 'view').sentence}`);
  const q = asked.find((a) => a.url.pathname.endsWith('/check'))!;
  expect([q.url.searchParams.get('role'), q.url.searchParams.get('entity'), q.url.searchParams.get('action'), q.tenant]).toEqual(['coordinator', 'Occurrence', 'view', T1]);
  await c.getByLabel('Role').selectOption({ label: 'Learner' });
  await c.getByLabel('Kind of record').selectOption({ label: 'Membership' });
  await c.getByLabel('Action').selectOption({ label: 'Add' });
  await c.getByRole('button', { name: 'Check' }).click();
  await expect(c.locator('[data-answer="no"]')).toHaveText(`No. ${item('learner', 'Membership', 'create').sentence}`);
  await c.getByLabel('Role').selectOption({ label: map.labels.roles.remote_coordinator });
  await c.getByLabel('Kind of record').selectOption({ label: map.labels.entities.Individual });
  await c.getByLabel('Action').selectOption({ label: 'See' });
  await c.getByRole('button', { name: 'Check' }).click();
  await expect(c.locator('[data-answer="yes"]')).toHaveText(`Yes. ${item('remote_coordinator', 'Individual', 'view').sentence}`);
});

test('an answer is dropped when the reader changes language: it was worded in the other one', async ({ page }) => {
  await serve(page);
  await open(page, LIVE, at, 1280);
  const c = checkCard(page);
  await c.getByRole('button', { name: 'Check' }).click();
  await expect(c.locator('[data-answer]')).toBeVisible();
  await page.getByTestId('console-language').selectOption('fr');
  await expect(c.getByRole('button', { name: 'Vérifier' })).toBeVisible();
  await expect(c.locator('[data-answer]'), 'AN ANSWER STAYS IN THE OLD LANGUAGE').toHaveCount(0);
});

test('an answer still on its way when the reader changes language is dropped, and nothing stays loading', async ({ page }) => {
  await serve(page);
  let release: () => void = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route('**/v1/settings/access/check**', async (r) => {
    await held;
    const q = new URL(r.request().url()).searchParams;
    r.fulfill({ json: item(q.get('role')!, q.get('entity')!, q.get('action')!) });
  });
  await open(page, LIVE, at, 1280);
  const c = checkCard(page);
  await c.getByRole('button', { name: 'Check' }).click();
  await expect(c.getByRole('status')).toBeVisible();
  await page.getByTestId('console-language').selectOption('fr');
  await expect(c.getByRole('button', { name: 'Vérifier' })).toBeVisible();
  release();
  await page.waitForTimeout(300);
  await expect(c.locator('[data-answer]'), 'A LATE ANSWER IN THE OLD LANGUAGE IS SHOWN').toHaveCount(0);
  await expect(c.getByRole('status')).toHaveCount(0);
});

test('a refusal of the check other than the role or the sign-in is said about the check, with its code', async ({ page }) => {
  await serve(page);
  await page.route('**/v1/settings/access/check**', (r) => r.fulfill({ status: 422, json: { code: 'access.unknown_action' } }));
  await open(page, LIVE, at, 1280);
  const c = checkCard(page);
  await c.getByRole('button', { name: 'Check' }).click();
  await expect(c.getByRole('alert'), 'THE CHECK READS AS THE PAGE NOT LOADED').toHaveText('This rule could not be checked (access.unknown_action). Try again; if it goes on, give support this code.');
  await page.unroute('**/v1/settings/access/check**');
  await page.route('**/v1/settings/access/check**', (r) => r.fulfill({ status: 403, json: { code: 'access.denied' } }));
  await c.getByRole('button', { name: 'Check' }).click();
  await expect(c.getByRole('alert')).not.toContainText('could not be checked');
});

test('an answer to an earlier question is dropped once the picks change', async ({ page }) => {
  await serve(page);
  let release: () => void = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route('**/v1/settings/access/check**', async (r) => {
    await held;
    const q = new URL(r.request().url()).searchParams;
    r.fulfill({ json: item(q.get('role')!, q.get('entity')!, q.get('action')!) });
  });
  await open(page, LIVE, at, 1280);
  const c = checkCard(page);
  await c.getByRole('button', { name: 'Check' }).click();
  await expect(c.getByRole('status')).toBeVisible();
  await c.getByLabel('Role').selectOption({ label: 'Manager' });
  release();
  await page.waitForTimeout(300);
  await expect(c.locator('[data-answer]'), 'the answer for the earlier picks is not shown').toHaveCount(0);
});

test('a rule the server quotes as the kernel text is said in plain words, its text under Details', async ({ page }) => {
  await serve(page);
  await open(page, LIVE, at, 1280);
  // the learner's sight of their own attendance: an exception the kernel gives as a rule's text
  const x = items.find((i) => i.role === 'learner' && i.entity === 'Participation' && i.action === 'view')!;
  const raw = (x as unknown as { unless: { kind: string; text?: string }[][] }).unless.flat().find((c) => c.kind === 'other')!.text!;
  expect(x.sentence).toContain(raw);
  const rule = role(page).locator('[data-rule="Participation.view"]');
  await expect(rule).toContainText('the rule written in the agency’s access rules holds');
  const read = await rule.evaluate((e) => { const c = e.cloneNode(true) as HTMLElement; c.querySelectorAll('details').forEach((d) => d.remove()); return c.innerText; });
  expect(read, 'THE KERNEL TEXT OF A RULE IS SHOWN').not.toContain(raw);
  await rule.locator('details summary').click();
  await expect(rule.locator('details code')).toHaveText(raw);
});

test('the people of the agency wait for their endpoint; a refusal is said', async ({ page }) => {
  await serve(page);
  await open(page, LIVE, at, 1280);
  await page.getByRole('button', { name: 'People', exact: true }).click();
  await expect(main(page).locator('[data-state="not-connected"]')).toContainText('GET /v1/config/access');
  await page.unrouteAll();
  await page.route('**/v1/settings/access**', (r) => r.fulfill({ status: 403, json: { code: 'access.forbidden', params: {}, status: 403 } }));
  await page.reload();
  await expect(main(page).getByRole('alert')).toBeVisible();
  await expect(role(page)).toHaveCount(0);
});

test('fixtures build: the page reads the fixture, every role with its label', async ({ page }) => {
  await open(page, FIXTURES, at, 1280);
  await expect(page.getByRole('group', { name: 'Role', exact: true }).getByRole('button')).toHaveCount(map.roles.length);
  await expect(role(page).getByRole('heading', { level: 2 })).toHaveText(map.labels.roles[map.roles[0]]);
});
