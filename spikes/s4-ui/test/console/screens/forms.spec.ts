import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from '../console.ts';

// The Forms tab (board F1): the questions of a pack form in order, everything about the chosen one beside them.
// Words per language and place are saved to the screen overlay draft; whether and who is asked wait for the kernel.
const T1 = '00000000-0000-4000-8000-00000000a001';
const FORMS = `#/agency/${T1}/forms`;
const draft = (page: Page) => page.evaluate((k) => JSON.parse(sessionStorage.getItem(k) ?? 'null'), `console.screens.draft.${T1}`);
const json = (name: string) => JSON.parse(readFileSync(new URL(`../../../console/src/screens/fixtures/${name}.json`, import.meta.url), 'utf8'));
const questions = (page: Page) => page.getByRole('region', { name: 'The form' }).locator('[data-question]');
const enrol = (d: { nodes?: { page: string; node: string; hide_fields?: string[] }[] }) => d.nodes?.find((e) => e.page === 'page.learners' && e.node === 'enrol');

test('the product build reads the overlays and the chosen screen, and lists its form in order', async ({ page }) => {
  const asked: string[] = [];
  await page.route('**/v1/screen-overlays**', (r) => {
    const u = new URL(r.request().url());
    asked.push(u.pathname + u.search);
    return r.fulfill({ json: u.pathname.endsWith('/screen-overlays') ? json('screen-overlays') : json('screen-route.learners') });
  });
  await open(page, LIVE, FORMS, 1280);
  await expect(page.getByRole('heading', { name: 'Forms', level: 1 })).toBeVisible();
  await expect(questions(page)).toHaveText(['First name *', 'Last name *', 'Email']);
  expect(asked).toContain('/v1/screen-overlays/route.learners?platform=web&locale=en');
});

// A server that keeps the draft and checks its version; `delay` ms before each answer, `bump` a colleague's save.
async function server(page: Page, delay: number) {
  const o = json('screen-overlays');
  const puts: { version: number; draft: { labels: Record<string, Record<string, string>> } & Parameters<typeof enrol>[0] }[] = [];
  const bump = (theirs?: string) => ((o.version += 1), theirs && (o.draft = { ...o.draft, labels: { ...o.draft.labels, en: { 'field.learner.email': theirs } } }));
  await page.route('**/v1/screen-overlays**', async (r) => {
    const u = new URL(r.request().url());
    if (!u.pathname.endsWith('/draft')) return r.fulfill({ json: u.pathname.endsWith('/screen-overlays') ? o : json('screen-route.learners') });
    const body = r.request().postDataJSON();
    puts.push(body);
    await new Promise((d) => setTimeout(d, delay));
    if (body.version !== o.version) return r.fulfill({ status: 409, json: { code: 'record.stale' } });
    Object.assign(o, { draft: body.draft, version: o.version + 1 });
    return r.fulfill({ json: o });
  });
  return { puts, bump, last: () => puts[puts.length - 1]?.draft };
}

test('words typed in each language while a save is under way land in that language', async ({ page }) => {
  const srv = await server(page, 150);
  await open(page, LIVE, FORMS, 1280);
  await questions(page).filter({ hasText: 'Email' }).click();
  const q = page.getByLabel('Question', { exact: true });
  await q.fill('Your email');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  await q.fill('Votre adresse');
  await q.blur();
  await expect.poll(() => srv.last()?.labels, { message: 'forms: words stay in the language they were typed in' }).toEqual({ fr: { "field.learner.first_name": "Prénom de l'élève", 'field.learner.email': 'Votre adresse' }, en: { 'field.learner.email': 'Your email' } });
  await expect(page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' })).toHaveAttribute('aria-pressed', 'true');
});

test('a move pressed while words are saved keeps both, with no false message', async ({ page }) => {
  const srv = await server(page, 150);
  await open(page, LIVE, FORMS, 1280);
  await questions(page).filter({ hasText: 'Email' }).click();
  await page.getByLabel('Question', { exact: true }).fill('Your email');
  await page.getByRole('button', { name: 'Move up' }).click();
  await page.getByRole('button', { name: 'Move up' }).click();
  await expect(questions(page)).toHaveText(['Your email', 'First name *', 'Last name *']);
  expect(srv.puts.map((p) => p.version), 'forms: each change is planned on the newest answer').toEqual([3, 4, 5]);
  expect(enrol(srv.last())).toMatchObject({ field_order: ['email', 'first_name', 'last_name'] });
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('after a save and a language press the field shows the saved words, and Tab through it changes nothing', async ({ page }) => {
  const srv = await server(page, 300);
  await open(page, LIVE, FORMS, 1280);
  await questions(page).filter({ hasText: 'Email' }).click();
  const q = page.getByLabel('Question', { exact: true });
  await q.fill('Your email');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'EN' }).click();
  await expect(questions(page).filter({ hasText: 'Your email' })).toHaveCount(1);
  await expect(q, 'forms: the field shows the saved words').toHaveValue('Your email');
  await q.focus();
  await q.press('Tab');
  await page.waitForTimeout(400);
  expect(srv.puts.length, 'forms: Tab through the field saves nothing').toBe(1);
});

test('a refused change stays said while the change behind it is saved', async ({ page }) => {
  const srv = await server(page, 150);
  await open(page, LIVE, FORMS, 1280);
  await questions(page).filter({ hasText: 'Email' }).click();
  srv.bump('Theirs');
  await page.getByLabel('Question', { exact: true }).fill('Mine');
  await page.getByRole('button', { name: 'Move up' }).click();
  await expect(questions(page)).toHaveText(['First name *', 'Theirs', 'Last name *']);
  await expect(page.getByRole('alert'), 'forms: a refusal stays said in its round').toHaveText(/Someone else saved changes/);
  await expect(page.getByLabel('Question', { exact: true })).toHaveValue('Mine');
});

test("after a colleague's save the page reads the screens again and says so; the change made again is kept", async ({ page }) => {
  const srv = await server(page, 0);
  await open(page, LIVE, FORMS, 1280);
  await questions(page).filter({ hasText: 'Email' }).click();
  srv.bump();
  await page.getByRole('button', { name: 'Move up' }).click();
  await expect(page.getByRole('alert')).toHaveText(/Someone else saved changes/);
  await page.getByRole('button', { name: 'Move up' }).click();
  await expect(questions(page)).toHaveText(['First name *', 'Email', 'Last name *']);
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('a needed question is always asked: Yes, and nothing offers to stop it', async ({ page }) => {
  await open(page, FIXTURES, FORMS, 1280);
  await questions(page).filter({ hasText: 'First name' }).click();
  await expect(page.getByTestId('must')).toHaveText('Yes');
  await expect(page.getByText('This answer is needed, so the question is always asked.')).toBeVisible();
  await expect(page.getByRole('button', { name: 'Stop asking it' }), 'forms: a needed question cannot be stopped').toHaveCount(0);
});

test('a question no longer asked is marked, kept in the draft, and can be asked again', async ({ page }) => {
  await open(page, FIXTURES, FORMS, 1280);
  await questions(page).filter({ hasText: 'Email' }).click();
  await expect(page.getByTestId('must')).toHaveText('No');
  await page.getByRole('button', { name: 'Stop asking it' }).click();
  await expect(questions(page).filter({ hasText: 'Email' })).toContainText('Not asked');
  expect(enrol(await draft(page)), 'forms: stop hides the question in the draft').toMatchObject({ hide_fields: ['email'] });
  await page.getByRole('button', { name: 'Ask it again' }).click();
  await expect(questions(page).filter({ hasText: 'Email' })).not.toContainText('Not asked');
  expect(enrol(await draft(page))?.hide_fields ?? []).toEqual([]);
});

test('Stop asking it pressed twice while its save waits hides the question once', async ({ page }) => {
  const srv = await server(page, 300);
  await open(page, LIVE, FORMS, 1280);
  await questions(page).filter({ hasText: 'Email' }).click();
  const stop = page.getByRole('button', { name: 'Stop asking it' });
  await stop.click();
  await stop.click();
  await expect.poll(() => srv.puts.length).toBe(2);
  await expect(questions(page).filter({ hasText: 'Email' })).toContainText('Not asked');
  expect(enrol(srv.last())?.hide_fields, 'forms: a name is hidden once').toEqual(['email']);
});

test('the last question asked cannot be stopped, as a form with none left asks them all', async ({ page }) => {
  const o = json('screen-overlays');
  const sc = json('screen-route.learners');
  for (const f of sc.elements.children.find((e: { id: string }) => e.id === 'enrol').fields) f.required = false;
  await page.route('**/v1/screen-overlays**', async (r) => {
    const u = new URL(r.request().url());
    if (!u.pathname.endsWith('/draft')) return r.fulfill({ json: u.pathname.endsWith('/screen-overlays') ? o : sc });
    Object.assign(o, { draft: r.request().postDataJSON().draft, version: o.version + 1 });
    return r.fulfill({ json: o });
  });
  await open(page, LIVE, FORMS, 1280);
  for (const q of ['First name', 'Last name']) {
    await questions(page).filter({ hasText: q }).click();
    await page.getByRole('button', { name: 'Stop asking it' }).click();
    await expect(questions(page).filter({ hasText: q })).toContainText('Not asked');
  }
  await questions(page).filter({ hasText: 'Email' }).click();
  await expect(page.getByRole('button', { name: 'Stop asking it' }), 'forms: the last question is kept').toBeDisabled();
  await expect(page.getByText('A form keeps at least one question')).toBeVisible();
});

test('words emptied while their save is under way stay emptied', async ({ page }) => {
  const srv = await server(page, 600);
  await open(page, LIVE, FORMS, 1280);
  await questions(page).filter({ hasText: 'Email' }).click();
  const q = page.getByLabel('Question', { exact: true });
  await q.fill('One');
  await q.blur();
  await q.fill('');
  await q.blur();
  await expect.poll(() => srv.puts.length, { message: 'forms: an undo during a save is saved' }).toBe(2);
  await expect(questions(page)).toHaveText(['First name *', 'Last name *', 'Email']);
  await expect(q).toHaveValue('');
  expect(srv.last()?.labels.en?.['field.learner.email']).toBeUndefined();
});

test('moving a question changes its place, saved as the form order', async ({ page }) => {
  await open(page, FIXTURES, FORMS, 1280);
  await questions(page).filter({ hasText: 'Email' }).click();
  await page.getByRole('button', { name: 'Move up' }).click();
  await expect(questions(page)).toHaveText(['First name *', 'Email', 'Last name *']);
  expect(enrol(await draft(page))).toMatchObject({ field_order: ['first_name', 'email', 'last_name'] });
  await expect(page.getByRole('button', { name: 'Move down' })).toBeEnabled();
});

test('the words of a question are set per language, the pack text shown until then', async ({ page }) => {
  await open(page, FIXTURES, FORMS, 1280);
  await questions(page).filter({ hasText: 'Last name' }).click();
  const q = page.getByLabel('Question', { exact: true });
  await expect(q).toHaveAttribute('placeholder', 'Last name');
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'FR' }).click();
  await expect(q).toHaveAttribute('placeholder', 'Nom');
  await q.fill("Nom de famille de l'élève");
  await q.blur();
  expect((await draft(page)).labels.fr['field.learner.last_name']).toBe("Nom de famille de l'élève");
  await page.getByRole('group', { name: 'Language' }).getByRole('button', { name: 'EN' }).click();
  await expect(q).toHaveValue('');
});

for (const w of WIDTHS)
  test(`the Forms tab fits at ${w}px`, async ({ page }) => {
    await open(page, FIXTURES, FORMS, w);
    await expect(questions(page).first()).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
  });

test('the last two questions stopped while the first is saved: one stays asked', async ({ page }) => {
  const o = json('screen-overlays');
  const sc = json('screen-route.learners');
  for (const f of sc.elements.children.find((e: { id: string }) => e.id === 'enrol').fields) f.required = false;
  const puts: { draft: Parameters<typeof enrol>[0] }[] = [];
  let answered = 0;
  await page.route('**/v1/screen-overlays**', async (r) => {
    const u = new URL(r.request().url());
    if (!u.pathname.endsWith('/draft')) return r.fulfill({ json: u.pathname.endsWith('/screen-overlays') ? o : sc });
    puts.push(r.request().postDataJSON());
    await new Promise((d) => setTimeout(d, 400));
    Object.assign(o, { draft: r.request().postDataJSON().draft, version: o.version + 1 });
    await r.fulfill({ json: o });
    answered += 1;
  });
  await open(page, LIVE, FORMS, 1280);
  await questions(page).filter({ hasText: 'First name' }).click();
  await page.getByRole('button', { name: 'Stop asking it' }).click();
  await expect(questions(page).filter({ hasText: 'First name' })).toContainText('Not asked');
  await questions(page).filter({ hasText: 'Last name' }).click();
  await page.getByRole('button', { name: 'Stop asking it' }).click();
  await questions(page).filter({ hasText: 'Email' }).click();
  await page.getByRole('button', { name: 'Stop asking it' }).click();
  await expect.poll(() => answered).toBe(3);
  expect(enrol(o.draft)?.hide_fields, 'forms: one question stays asked').toEqual(['first_name', 'last_name']);
});

test('a question says where its choices come from, what a choice fills and follows, read from its declared source', async ({ page }) => {
  const sc = json('screen-route.learners');
  const fields = sc.elements.children.find((e: { id: string }) => e.id === 'enrol').fields;
  // the keys are the server's: the console never guesses a label key from a field's name
  const keys = { first_name: 'field.learner.first_name', last_name: 'field.learner.last_name', site_id: 'field.common.site' };
  sc.texts.push({ key: 'field.common.site', pack: { en: 'Site', fr: 'Site' }, draft: {}, live: {} });
  fields.find((f: { name: string }) => f.name === 'email').source = {
    kind: 'records', of: ['establishment'], saves: 'id', fills: ['first_name'], follows: ['last_name', 'site_id', '$roles'], live_only: true, other: 'first_name', keys,
  };
  fields.find((f: { name: string }) => f.name === 'last_name').source = {
    kind: 'connector', of: ['town'], saves: 'text', fills: [], follows: [], live_only: false, other: null, keys: {},
  };
  fields.push({ name: 'reason_id', key: null, required: false, internal: false, source: {
    kind: 'records', of: ['option_value'], matches: ['pair_end'], saves: 'id', fills: [], follows: [], live_only: false, other: null, keys: {},
  } });
  const ov = json('screen-overlays');
  ov.draft.labels.en = { 'field.learner.first_name': 'Given name' };
  await page.route('**/v1/screen-overlays**', (r) => {
    const u = new URL(r.request().url());
    return r.fulfill({ json: u.pathname.endsWith('/screen-overlays') ? ov : sc });
  });
  await open(page, LIVE, FORMS, 1280);
  await questions(page).filter({ hasText: 'Given name' }).click();
  await expect(page.getByTestId('choices'), 'forms: a question typed freely says nothing of choices').toHaveCount(0);
  await questions(page).filter({ hasText: 'Email' }).click();
  const c = page.getByTestId('choices');
  await expect(c, 'forms: a records source says what is saved').toContainText('A record found by searching');
  await expect(c, 'forms: the fields a choice follows, by their words').toContainText('The choices offered follow: Last name, Site, the role of the person answering.');
  await expect(c, 'forms: a field named by a source reads in the agency\'s words').toContainText('A choice also fills in: Given name.');
  await expect(c).toContainText('A retired value is not offered for a new answer.');
  await expect(c).toContainText('kept in: Given name');
  await questions(page).filter({ hasText: 'Last name' }).click();
  await expect(page.getByTestId('choices'), 'forms: a lookup says which one it is').toContainText('A town search');
  await questions(page).filter({ hasText: 'reason_id' }).click();
  await expect(page.getByTestId('choices'), "forms: records of the shared-list values read as one of the agency's lists").toContainText('One of the agency’s own lists');
});

