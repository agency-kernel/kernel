import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from '../console.ts';

// The Public pages tab of Look & words (board G1, ADR 030 decision 13): the words of the pages people see before they
// sign in, per language. Each change is saved to the screen overlay draft.
const T1 = '00000000-0000-4000-8000-00000000a001';
const PUBLIC = `#/agency/${T1}/public`;
const draft = (page: Page) => page.evaluate((k) => JSON.parse(sessionStorage.getItem(k) ?? 'null'), `console.screens.draft.${T1}`);
const overlays = () => JSON.parse(readFileSync(new URL('../../../console/src/screens/fixtures/screen-overlays.json', import.meta.url), 'utf8'));
const pages = (page: Page) => page.getByRole('navigation', { name: 'Public pages' }).locator('[data-page]');

test('the product build lists the public pages the server answers, in its order', async ({ page }) => {
  await page.route('**/v1/screen-overlays**', (r) => r.fulfill({ json: overlays() }));
  await open(page, LIVE, PUBLIC, 1280);
  await expect(page.getByRole('navigation', { name: 'Look & words' }).getByRole('link', { name: 'Public pages' })).toHaveAttribute('aria-current', 'page');
  await expect(pages(page).locator('b')).toHaveText(['Join link', "You're in", 'Link no longer works', 'Forgot your password', 'Being updated', 'Space closed']);
  await expect(page.getByLabel('Title')).toHaveAttribute('placeholder', 'You are invited');
});

test('a server that lists no public pages: the tab waits, offering no words', async ({ page }) => {
  await page.route('**/v1/screen-overlays**', (r) => r.fulfill({ json: { ...overlays(), public: undefined } }));
  await open(page, LIVE, PUBLIC, 1280);
  await expect(page.locator('[data-state="not-connected"]')).toBeVisible();
  await expect(page.getByLabel('Title')).toHaveCount(0);
});

test('the words are set per language, the standard words shown until then', async ({ page }) => {
  await open(page, FIXTURES, PUBLIC, 1280);
  const title = page.getByLabel('Title');
  await expect(title).toHaveAttribute('placeholder', 'You are invited');
  await title.fill('Welcome to Harbor Learning');
  await title.blur();
  expect((await draft(page)).labels.en['public.join.title'], 'public pages: the words go to the draft').toBe('Welcome to Harbor Learning');
  await expect(pages(page).first()).toContainText('Changed, not live yet');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  await expect(title).toHaveValue('');
  await expect(title).toHaveAttribute('placeholder', 'Vous êtes invité');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'EN' }).click();
  await expect(title).toHaveValue('Welcome to Harbor Learning');
});

// A server that keeps each agency's draft (by X-Tenant) and checks its version, `delay` ms before each answer.
async function server(page: Page, delay: number, labels: Record<string, Record<string, string>> = {}) {
  const docs: Record<string, ReturnType<typeof overlays>> = {};
  const doc = (t: string) => (docs[t] ??= (() => { const o = overlays(); o.draft = { ...o.draft, labels: { ...o.draft.labels, ...labels } }; return o; })());
  const puts: { version: number; draft: { labels: Record<string, Record<string, string>> } }[] = [];
  const tenants: string[] = [];
  await page.route('**/v1/screen-overlays**', async (r) => {
    const t = r.request().headers()['x-tenant'] ?? '';
    tenants.push(`${r.request().method()} ${t}`);
    const o = doc(t);
    if (!new URL(r.request().url()).pathname.endsWith('/draft')) return r.fulfill({ json: o });
    const body = r.request().postDataJSON();
    puts.push(body);
    await new Promise((d) => setTimeout(d, delay));
    if (body.version !== o.version) return r.fulfill({ status: 409, json: { code: 'record.stale' } });
    Object.assign(o, { draft: body.draft, version: o.version + 1 });
    return r.fulfill({ json: o });
  });
  // a colleague's save: the version moves, with their words if given
  const bump = (theirs?: Record<string, string>) => {
    const o = doc(T1);
    o.version += 1;
    if (theirs) o.draft = { ...o.draft, labels: { ...o.draft.labels, en: { ...(o.draft.labels.en ?? {}), ...theirs } } };
  };
  return { puts, tenants, bump, stored: (t = T1) => doc(t).draft.labels as Record<string, Record<string, string> | undefined> };
}
const title = (page: Page) => page.getByLabel('Title');
const leave = (page: Page) => page.getByLabel('Text').click();

test('words typed in two parts while a save is under way are both kept, and the fields show the saved words', async ({ page }) => {
  const srv = await server(page, 300);
  await open(page, LIVE, PUBLIC, 1280);
  await title(page).fill('Welcome');
  await page.getByLabel('Text').fill('Join us here.');
  await title(page).click();
  await expect.poll(() => srv.stored().en, { message: 'public pages: each change is planned on the newest answer' }).toMatchObject({ 'public.join.title': 'Welcome', 'public.join.text': 'Join us here.' });
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'EN' }).click();
  await expect(title(page), 'public pages: the field shows the saved words').toHaveValue('Welcome');
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('words typed in one language stay in it while its save is under way', async ({ page }) => {
  await server(page, 2000);
  await open(page, LIVE, PUBLIC, 1280);
  await title(page).fill('Welcome');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  await title(page).fill('Bienvenue');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'EN' }).click();
  // read at once, while both saves wait
  expect(await title(page).inputValue(), 'public pages: typed words stay in their language').toBe('Welcome');
});

test("after a colleague's save the tab reads the pages again and says so; their words and the change made again are both kept", async ({ page }) => {
  const srv = await server(page, 0);
  await open(page, LIVE, PUBLIC, 1280);
  await expect(title(page)).toBeVisible();
  srv.bump({ 'public.join.button': 'Theirs' });
  await title(page).fill('Welcome');
  await leave(page);
  await expect(page.getByRole('alert'), 'public pages: a stale save is said').toHaveText(/Someone else saved changes/);
  await title(page).click();
  await leave(page);
  await expect.poll(() => srv.stored().en, { message: "public pages: a colleague's words are read again and kept" }).toMatchObject({ 'public.join.title': 'Welcome', 'public.join.button': 'Theirs' });
});

test('a refused change stays said while the change behind it in the same round is saved', async ({ page }) => {
  const srv = await server(page, 300);
  await open(page, LIVE, PUBLIC, 1280);
  await expect(title(page)).toBeVisible();
  srv.bump();
  await title(page).fill('Welcome');
  await page.getByLabel('Text').fill('Join us here.');
  await title(page).click();
  await expect.poll(() => srv.stored().en?.['public.join.text']).toBe('Join us here.');
  await expect(page.getByRole('alert'), 'public pages: a refusal stays said in its round').toHaveText(/Someone else saved changes/);
});
