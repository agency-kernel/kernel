import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from '../console.ts';

// The Public pages tab of Look & words (board G1, ADR 030 decision 13): the words of the pages people see before they
// sign in, per language, beside an example on the phone. Each change is saved to the screen overlay draft.
const T1 = '00000000-0000-4000-8000-00000000a001';
const T2 = '00000000-0000-4000-8000-00000000a002';
const PUBLIC = `#/agency/${T1}/public`;
const draft = (page: Page) => page.evaluate((k) => JSON.parse(sessionStorage.getItem(k) ?? 'null'), `console.screens.draft.${T1}`);
const overlays = () => JSON.parse(readFileSync(new URL('../../../console/src/screens/fixtures/screen-overlays.json', import.meta.url), 'utf8'));
const pages = (page: Page) => page.getByRole('navigation', { name: 'Public pages' }).locator('[data-page]');

test('the product build lists the public pages the server answers, in its order', async ({ page }) => {
  await page.route('**/v1/screen-overlays**', (r) => r.fulfill({ json: overlays() }));
  await open(page, LIVE, PUBLIC, 1280);
  await expect(page.getByRole('navigation', { name: 'Look & words' }).getByRole('link', { name: 'Public pages' })).toHaveAttribute('aria-current', 'page');
  await expect(pages(page).locator('b')).toHaveText(['Join link', "You're in", 'Link no longer works', 'Forgot your password', 'Being updated', 'Space closed']);
  await expect(page.getByTestId('example')).toContainText('You are invited');
});

test('a server that lists no public pages: the tab waits, offering no words', async ({ page }) => {
  await page.route('**/v1/screen-overlays**', (r) => r.fulfill({ json: { ...overlays(), public: undefined } }));
  await open(page, LIVE, PUBLIC, 1280);
  await expect(page.locator('[data-state="not-connected"]')).toBeVisible();
  await expect(page.getByLabel('Title')).toHaveCount(0);
});

test('the words are set per language and shown in the example; back to the standard words clears them', async ({ page }) => {
  await open(page, FIXTURES, PUBLIC, 1280);
  const title = page.getByLabel('Title');
  await expect(title).toHaveAttribute('placeholder', 'You are invited');
  await title.fill('Welcome to Harbor Learning');
  await title.blur();
  await expect(page.getByTestId('example')).toContainText('Welcome to Harbor Learning');
  expect((await draft(page)).labels.en['public.join.title'], 'public pages: the words go to the draft').toBe('Welcome to Harbor Learning');
  await expect(pages(page).first()).toContainText('Changed, not live yet');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  await expect(title).toHaveValue('');
  await expect(page.getByTestId('example')).toContainText('Vous êtes invité');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'EN' }).click();
  await page.getByRole('button', { name: 'Back to the standard words' }).click();
  await expect(page.getByTestId('example')).toContainText('You are invited');
  expect((await draft(page)).labels.en?.['public.join.title']).toBeUndefined();
});

test('a page without a button offers none, and says what stays as it is', async ({ page }) => {
  await open(page, FIXTURES, PUBLIC, 1280);
  await pages(page).filter({ hasText: 'Space closed' }).click();
  await expect(page.getByLabel('Button')).toHaveCount(0);
  await expect(page.getByText('Shown to everyone, administrators included, while the space is paused.')).toBeVisible();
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

test("a save of one agency that lands after moving to another shows nothing of it there", async ({ page }) => {
  const srv = await server(page, 800);
  await open(page, LIVE, PUBLIC, 1280);
  await title(page).fill('Only for A');
  await leave(page);
  await page.evaluate((h) => (location.hash = h), `#/agency/${T2}/public`);
  await expect.poll(() => srv.stored().en?.['public.join.title']).toBe('Only for A');
  await expect(title(page), "public pages: an agency's late answer stays with it").toHaveValue('');
  await expect(page.getByTestId('draft-count'), 'only its own change waits').toHaveText(/^1 change not live yet/);
  expect(srv.stored(T2).en?.['public.join.title']).toBeUndefined();
});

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

test('words changed back while their save waits are saved as they end', async ({ page }) => {
  const srv = await server(page, 400);
  await open(page, LIVE, PUBLIC, 1280);
  await title(page).fill('X');
  await leave(page);
  await expect.poll(() => srv.stored().en?.['public.join.title']).toBe('X');
  await title(page).fill('Y');
  await leave(page);
  await title(page).fill('X');
  await leave(page);
  await expect.poll(() => srv.puts.length).toBe(3);
  await expect.poll(() => srv.stored().en?.['public.join.title'], { message: 'public pages: an undo during a save is saved' }).toBe('X');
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

test('back to the standard words clears that page in that language only', async ({ page }) => {
  const srv = await server(page, 0, { en: { 'public.join.title': 'A', 'public.accepted.title': 'C' }, fr: { 'public.join.title': 'B' } });
  await open(page, LIVE, PUBLIC, 1280);
  await expect(title(page)).toHaveValue('A');
  await page.getByRole('button', { name: 'Back to the standard words' }).click();
  await expect.poll(() => srv.stored().en?.['public.join.title']).toBeUndefined();
  expect(srv.stored().en?.['public.accepted.title'], 'public pages: other pages are kept').toBe('C');
  expect(srv.stored().fr?.['public.join.title'], 'public pages: other languages are kept').toBe('B');
});

test('words typed back to the old ones while back to the standard words is saved are saved after it', async ({ page }) => {
  const srv = await server(page, 600, { en: { 'public.join.title': 'A' } });
  await open(page, LIVE, PUBLIC, 1280);
  await expect(title(page)).toHaveValue('A');
  await page.getByRole('button', { name: 'Back to the standard words' }).click();
  await title(page).fill('');
  await title(page).pressSequentially('A');
  await leave(page);
  await expect.poll(() => srv.puts.length).toBe(2);
  await expect.poll(() => srv.stored().en?.['public.join.title'], { message: 'public pages: words typed during a reset are saved' }).toBe('A');
  await expect(title(page)).toHaveValue('A');
});

for (const w of WIDTHS)
  test(`the Public pages tab fits at ${w}px`, async ({ page }) => {
    await open(page, FIXTURES, PUBLIC, w);
    await expect(pages(page).first()).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
  });

test('a page this console does not know yet goes by its pack title, with no when or rule line', async ({ page }) => {
  const o = overlays();
  const pack = { en: 'Room full', fr: 'Salle complète' };
  o.public.push({ page: 'room_full', parts: [{ part: 'title', key: 'public.room_full.title', pack }, { part: 'text', key: 'public.room_full.text', pack }] });
  await page.route('**/v1/screen-overlays**', (r) => r.fulfill({ json: o }));
  await open(page, LIVE, PUBLIC, 1280);
  await expect(pages(page).last().locator('b'), 'public: a page unknown here goes by its pack title').toHaveText('Room full');
  await pages(page).last().click();
  await expect(page.locator('#public-title')).toHaveText('Room full');
});

test('a page this console does not know yet goes by its pack title in the console language', async ({ page }) => {
  const o = overlays();
  const pack = { en: 'Room full', fr: 'Salle complète' };
  o.public.push({ page: 'room_full', parts: [{ part: 'title', key: 'public.room_full.title', pack }] });
  await page.route('**/v1/screen-overlays**', (r) => r.fulfill({ json: o }));
  await open(page, LIVE, PUBLIC, 1280, '?locale=fr');
  await expect(page.locator('[data-page="room_full"] b'), 'public: the title is in the console language').toHaveText('Salle complète');
});
