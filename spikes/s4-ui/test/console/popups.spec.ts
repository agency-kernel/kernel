// Popups: the agency's own popups, from GET /v1/popups (ADR 036 decision 8), read here (bo-popup-read); saved with PUT
// /v1/popups/draft at the version read and made live with POST /v1/popups/publish and a reason (bo-popup-builder). Who
// sees one goes by the roles' plain names (GET /v1/settings/access). The product build against mocked endpoints, then
// the fixtures build.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const at = `#/agency/${T1}/popups`;
const read = (f: string) => JSON.parse(readFileSync(new URL(`../../console/fixtures/${f}.json`, import.meta.url), 'utf8'));
const docs = read('popups');
const access = read('settings-access');
const editor = (page: Page) => page.locator('[data-section="popup"]');
const saveCard = (page: Page) => page.locator('[data-section="save"]');

type Sent = { method: string; path: string; body: Record<string, unknown> | null; tenant?: string };
/** Serves the popups (`answer` for a save or a publish, else the documents after it) and the roles; returns what was sent. */
async function serve(page: Page, first: unknown = docs, answer?: (s: Sent) => { status: number; json: unknown }) {
  const sent: Sent[] = [];
  let now = structuredClone(first) as { version: number; draft: unknown; live: unknown };
  await page.route('**/v1/settings/access**', (r) => r.fulfill({ json: access }));
  await page.route('**/v1/popups**', (r) => {
    const req = r.request();
    const s: Sent = { method: req.method(), path: new URL(req.url()).pathname, body: req.postDataJSON?.() ?? null, tenant: req.headers()['x-tenant'] };
    sent.push(s);
    if (s.method === 'GET') return r.fulfill({ json: now });
    const a = answer?.(s);
    if (a) return r.fulfill({ status: a.status, json: a.json });
    now = s.path.endsWith('/draft') ? { ...now, draft: s.body!.draft, version: now.version + 1 } : { ...now, live: now.draft, version: now.version + 1 };
    return r.fulfill({ json: now });
  });
  return sent;
}

test('the popups read in plain words: each by its title, its texts per language, who sees it by role', async ({ page }) => {
  const two = structuredClone(docs);
  two.draft.popups.push({ ...two.draft.popups[0], id: 'term', title: 'term.title', text: undefined, actions: [], for: [{ audience: ['parent'] }] });
  two.live = structuredClone(two.draft);
  const sent = await serve(page, two);
  await open(page, LIVE, at, 1280);
  const list = page.getByRole('group', { name: 'Your popups' });
  await expect(list.getByRole('button', { name: 'Welcome back' })).toHaveAttribute('aria-pressed', 'true');
  expect(sent[0].tenant, 'THE POPUPS OF ANOTHER AGENCY').toBe(T1);
  const e = editor(page);
  await expect(e.locator('[data-lang="en"]').getByLabel('Title')).toHaveValue('Welcome back');
  await expect(e.locator('[data-lang="fr"]').getByLabel('Title')).toHaveValue('Bon retour');
  await expect(e.locator('[data-lang="fr"]').getByLabel('Words on the button')).toHaveValue('J’ai lu');
  await expect(e.getByLabel('Coordinator', { exact: true })).toBeChecked();
  await expect(e.getByLabel(access.labels.roles.parent, { exact: true })).not.toBeChecked();
  await expect(page.locator('[data-waiting]'), 'THE DRAFT IS LIVE: NOTHING WAITS').toHaveCount(0);
  // a popup with no title in any language is named so; choosing it shows it
  await list.getByRole('button', { name: 'Popup without a title' }).click();
  await expect(e).toHaveAttribute('data-popup', 'term');
  await expect(e.getByLabel(access.labels.roles.parent, { exact: true })).toBeChecked();
  await expect(e.getByLabel('Words on the button'), 'NO READ BUTTON, NO WORDS FOR IT').toHaveCount(0);
});

test('a draft not live yet is said', async ({ page }) => {
  await serve(page, { ...docs, live: { format: 'popups/1' } });
  await open(page, LIVE, at, 1280);
  await expect(page.locator('[data-waiting]')).toBeVisible();
});

// each way a popup is narrower than its roles (a condition is the kernel's own example, a CEL string)
for (const [why, narrower] of [
  ['a platform', { for: [{ audience: ['tutor'], platform: 'mobile' }] }],
  ['some units', { units: ['00000000-0000-4000-8000-0000000000u1'] }],
  ['some people', { people: ['00000000-0000-4000-8000-0000000000p1'] }],
  ['a condition', { when: "person.status == 'active'" }],
] as const)
  test(`who sees a popup, narrowed by ${why}, is said to be narrower than its roles`, async ({ page }) => {
    const one = structuredClone(docs);
    Object.assign(one.draft.popups[0], narrower);
    await serve(page, one);
    await open(page, LIVE, at, 1280);
    await expect(editor(page).locator('[data-narrower]'), `A POPUP NARROWED BY ${why.toUpperCase()} READS AS IF ALL ITS ROLES SAW IT`).toBeVisible();
  });

test('on a phone, many popups wrap: no sideways scroll', async ({ page }) => {
  const many = structuredClone(docs);
  for (let i = 0; i < 9; i++) {
    many.draft.popups.push({ ...many.draft.popups[0], id: `p${i}`, title: `p${i}.title` });
    many.draft.texts.en[`p${i}.title`] = `An ordinary popup title ${i}`;
  }
  many.live = structuredClone(many.draft);
  await serve(page, many);
  await open(page, LIVE, at, 390);
  await expect(page.getByRole('group', { name: 'Your popups' }).locator('button[aria-pressed]')).toHaveCount(10);
  expect(await noSidewaysScroll(page), 'TEN POPUPS MAKE THE PAGE WIDER THAN A PHONE').toBe(true);
});

test('no popup yet: said', async ({ page }) => {
  await serve(page, { version: 0, draft: { format: 'popups/1' }, live: { format: 'popups/1' }, pack: [] });
  await open(page, LIVE, at, 1280);
  await expect(page.locator('[data-section="popups"]')).toContainText('No popup yet');
  await expect(editor(page)).toHaveCount(0);
});

test('French: the page and the roles read in French; the name in the reader\'s language first', async ({ page }) => {
  await serve(page);
  await open(page, LIVE, at, 1280, '?locale=fr');
  await expect(page.getByRole('group', { name: 'Vos fenêtres' }).getByRole('button', { name: 'Bon retour' })).toBeVisible();
  await expect(editor(page).getByLabel(access.labels.roles.coordinator, { exact: true })).toBeChecked();
  await expect(editor(page).locator('[data-lang="fr"]').getByLabel('Titre')).toHaveValue('Bon retour');
});

test('fixtures build: the page reads the fixture', async ({ page }) => {
  await open(page, FIXTURES, at, 1280);
  await expect(editor(page).locator('[data-lang="en"]').getByLabel('Title')).toHaveValue('Welcome back');
});

test('a popup reads in plain words; a change is saved at the version read, then made live with a reason', async ({ page }) => {
  // saved but not live yet: only the draft holds it
  const sent = await serve(page, { ...docs, live: { format: 'popups/1' } });
  await open(page, LIVE, at, 1280);
  await expect(page.getByRole('group', { name: 'Your popups' }).getByRole('button', { name: 'Welcome back' })).toHaveAttribute('aria-pressed', 'true');
  const e = editor(page);
  await expect(e.getByLabel('Coordinator', { exact: true })).toBeChecked();
  await expect(e.getByLabel(access.labels.roles.parent)).not.toBeChecked();
  const save = saveCard(page).getByRole('button', { name: 'Save' });
  const live = saveCard(page).getByRole('button', { name: 'Make it live' });
  await expect(save).toBeDisabled();
  await expect(page.locator('[data-waiting]')).toBeVisible();
  await saveCard(page).getByLabel('Why you make it live').fill('new term');
  await expect(live).toBeEnabled();
  await e.locator('[data-lang="en"]').getByLabel('Title').fill('Welcome to the new term');
  await e.getByLabel(access.labels.roles.parent).check();
  await expect(saveCard(page).locator('[data-unsaved]')).toBeVisible();
  await expect(live, 'NOTHING GOES LIVE BEFORE IT IS SAVED').toBeDisabled();
  await save.click();
  await expect(saveCard(page).getByRole('status')).toHaveText('Saved. Nobody sees it until it is live.');
  const put = sent.find((s) => s.method === 'PUT')!;
  expect(put.path).toBe('/v1/popups/draft');
  expect(put.tenant).toBe(T1);
  expect(put.body!.version, 'A SAVE NAMES THE VERSION IT READ').toBe(docs.version);
  const draft = put.body!.draft as { popups: { for: { audience: string[] }[] }[]; texts: Record<string, Record<string, string>> };
  expect(draft.texts.en['welcome.title']).toBe('Welcome to the new term');
  expect(draft.texts.fr['welcome.title'], 'the other language is kept').toBe('Bon retour');
  expect(draft.popups[0].for).toEqual([{ audience: ['tutor', 'coordinator', 'parent'] }]);
  await saveCard(page).getByLabel('Why you make it live').fill('');
  await expect(live, 'A REASON IS ASKED').toBeDisabled();
  await saveCard(page).getByLabel('Why you make it live').fill('   ');
  await expect(live, 'A REASON OF SPACES IS TAKEN').toBeDisabled();
  await saveCard(page).getByLabel('Why you make it live').fill('new term');
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route('**/v1/popups/publish', async (r) => (await held, r.fallback()));
  await live.click();
  await expect(live, 'A SECOND PUBLISH WHILE ONE IS ANSWERED').toBeDisabled();
  release();
  await expect(saveCard(page).getByRole('status')).toHaveText('Live. People see it at the next moment it opens.');
  expect(sent.find((s) => s.method === 'POST')!.body).toEqual({ version: docs.version + 1, reason: 'new term' });
  await expect(saveCard(page).getByLabel('Why you make it live'), 'THE REASON STAYS FOR THE NEXT CHANGE').toHaveValue('');
});

test('the words of a button to say it was read are written per language, and asked for', async ({ page }) => {
  const sent = await serve(page);
  await open(page, LIVE, at, 1280);
  const e = editor(page);
  await expect(e.locator('[data-lang="fr"]').getByLabel('Words on the button')).toHaveValue('J’ai lu');
  for (const l of ['en', 'fr']) await e.locator(`[data-lang="${l}"]`).getByLabel('Words on the button').fill('');
  await expect(e.locator('[data-problem="popups.need_ack_text"]'), 'A BUTTON WITHOUT WORDS IS SAVED').toBeVisible();
  await expect(saveCard(page).getByRole('button', { name: 'Save' })).toBeDisabled();
  await e.locator('[data-lang="en"]').getByLabel('Words on the button').fill('I agree');
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  const texts = (sent.find((s) => s.method === 'PUT')!.body!.draft as { texts: Record<string, Record<string, string>> }).texts;
  expect([texts.en['welcome.ok'], texts.fr['welcome.ok']], 'AN EMPTIED TEXT IS SENT EMPTY: PUBLISH REFUSES IT').toEqual(['I agree', undefined]);
});

test('the text is optional: emptied in every language, the popup no longer names it', async ({ page }) => {
  const sent = await serve(page);
  await open(page, LIVE, at, 1280);
  // emptied in one, spaces in the other: no text in any
  await editor(page).locator('[data-lang="en"]').getByLabel('Text').fill('');
  await editor(page).locator('[data-lang="fr"]').getByLabel('Text').fill('   ');
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  const p = (sent.find((s) => s.method === 'PUT')!.body!.draft as { popups: Record<string, unknown>[] }).popups[0];
  expect(p.text, 'A KEY WITH NO TEXT IS SENT: PUBLISH REFUSES IT').toBeUndefined();
});

test('a save refused because someone saved meanwhile reads their version, keeps the change, and the next save goes', async ({ page }) => {
  // the first save meets someone else's newer version; the page reads it again and the second save names it
  let theirs = true;
  const sent = await serve(page, docs, (s) => {
    if (s.method !== 'PUT' || !theirs) return undefined as never;
    theirs = false;
    return { status: 409, json: { code: 'record.stale' } };
  });
  await page.route('**/v1/popups', async (r) => (r.request().method() === 'GET' && !theirs ? r.fulfill({ json: { ...docs, version: docs.version + 5 } }) : r.fallback()));
  await open(page, LIVE, at, 1280);
  const title = editor(page).locator('[data-lang="en"]').getByLabel('Title');
  await title.fill('Changed');
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('alert')).toHaveText(/Someone else saved the popups meanwhile/);
  await expect(title, 'THE CHANGE IS LOST ON A STALE SAVE').toHaveValue('Changed');
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  await page.route('**/v1/popups/draft', async (r) => (await held, r.fallback()));
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('alert'), 'THE OLD MESSAGE STAYS WHILE THE NEXT SAVE IS ANSWERED').toHaveCount(0);
  release();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  const puts = sent.filter((s) => s.method === 'PUT').map((s) => s.body!.version);
  expect(puts, 'THE NEXT SAVE NAMES THE VERSION READ AGAIN').toEqual([docs.version, docs.version + 5]);
});

test('a publish refused because someone saved meanwhile shows what they saved, nothing to undo', async ({ page }) => {
  const waiting = { ...docs, live: { format: 'popups/1' } };
  const theirs = structuredClone(waiting);
  theirs.version += 3;
  theirs.draft.texts.en['welcome.title'] = 'Their title';
  let stale = false;
  await serve(page, waiting, (s) => (s.method === 'POST' ? ((stale = true), { status: 409, json: { code: 'record.stale' } }) : (undefined as never)));
  await page.route('**/v1/popups', (r) => (r.request().method() === 'GET' && stale ? r.fulfill({ json: theirs }) : r.fallback()));
  await open(page, LIVE, at, 1280);
  await saveCard(page).getByLabel('Why you make it live').fill('new term');
  await saveCard(page).getByRole('button', { name: 'Make it live' }).click();
  await expect(saveCard(page).getByRole('alert')).toHaveText(/The page now shows what they saved/);
  await expect(editor(page).locator('[data-lang="en"]').getByLabel('Title'), 'THEIR VERSION IS HIDDEN, OURS OFFERED AS A CHANGE').toHaveValue('Their title');
  await expect(saveCard(page).locator('[data-unsaved]')).toHaveCount(0);
  await expect(saveCard(page).getByRole('button', { name: 'Save' })).toBeDisabled();
});

test('a text of spaces is no text: it is not sent', async ({ page }) => {
  const sent = await serve(page);
  await open(page, LIVE, at, 1280);
  const fr = editor(page).locator('[data-lang="fr"]');
  await fr.getByLabel('Title').fill(' ');
  await fr.getByLabel('Text').fill('  ');
  await editor(page).locator('[data-lang="en"]').getByLabel('Title').fill('Hello');
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  const texts = (sent.find((s) => s.method === 'PUT')!.body!.draft as { texts: Record<string, Record<string, string>> }).texts;
  expect([texts.fr['welcome.title'], texts.fr['welcome.text']], 'A TEXT OF SPACES IS SENT: PUBLISH REFUSES THE DOCUMENT').toEqual([undefined, undefined]);
});

test('a refused save is said in words; "take back my changes" returns to what is saved', async ({ page }) => {
  await serve(page, docs, (s) => (s.method === 'PUT' ? { status: 403, json: { code: 'access.denied' } } : (undefined as never)));
  await open(page, LIVE, at, 1280);
  const title = editor(page).locator('[data-lang="en"]').getByLabel('Title');
  await title.fill('Changed');
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('alert')).toHaveText("Your role can't change this.");
  await saveCard(page).getByRole('button', { name: 'Take back my changes' }).click();
  await expect(title).toHaveValue('Welcome back');
  await expect(saveCard(page).getByRole('alert'), 'AN OLD MESSAGE STAYS AFTER A NEW ACTION').toHaveCount(0);
  await expect(saveCard(page).locator('[data-unsaved]')).toHaveCount(0);
});

test('typing goes on while a save is answered, and through a change of language', async ({ page }) => {
  let release = () => {};
  const held = new Promise<void>((r) => (release = r));
  const sent = await serve(page);
  await page.route('**/v1/popups/draft', async (r) => (await held, r.fallback()));
  await open(page, LIVE, at, 1280);
  const title = editor(page).locator('[data-lang="en"]').getByLabel('Title');
  const save = saveCard(page).getByRole('button', { name: 'Save' });
  await title.fill('First');
  await save.click();
  await expect(save, 'A SECOND SAVE WHILE ONE IS ANSWERED').toBeDisabled();
  await title.fill('First and more');
  release();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  await expect(title, 'WHAT WAS TYPED WHILE THE SAVE WAS ANSWERED IS LOST').toHaveValue('First and more');
  await expect(saveCard(page).locator('[data-unsaved]')).toBeVisible();
  const reads = sent.filter((s) => s.method === 'GET').length;
  await page.getByTestId('console-language').selectOption('fr');
  await expect.poll(() => sent.filter((s) => s.method === 'GET').length, 'the page reads the popups again in French').toBeGreaterThan(reads);
  await expect(editor(page).locator('[data-lang="en"]').getByLabel('Titre'), 'A CHANGE OF LANGUAGE DROPS WHAT WAS TYPED').toHaveValue('First and more');
});

test('two popups: each is opened from the list, and Save waits for both to be ready', async ({ page }) => {
  const two = structuredClone(docs);
  two.draft.popups.push({ ...two.draft.popups[0], id: 'term', title: 'term.title', text: undefined, for: [{ audience: ['parent'] }] });
  two.draft.texts.en['term.title'] = 'New term';
  const sent = await serve(page, two);
  await open(page, LIVE, at, 1280);
  const list = page.getByRole('group', { name: 'Your popups' });
  await list.getByRole('button', { name: 'New term' }).click();
  await expect(editor(page)).toHaveAttribute('data-popup', 'term');
  await expect(list.getByRole('button', { name: 'New term' })).toHaveAttribute('aria-pressed', 'true');
  // the second has no text yet: writing one names its key on the popup
  await editor(page).locator('[data-lang="en"]').getByLabel('Text').fill('Hello all');
  await expect(editor(page).locator('[data-lang="en"]').getByLabel('Text')).toHaveValue('Hello all');
  // nobody left to see it, and no title: Save is held, here and from the other popup
  await editor(page).getByLabel(access.labels.roles.parent, { exact: true }).uncheck();
  await expect(editor(page).locator('[data-problem="popups.need_role"]'), 'A POPUP FOR NOBODY IS SAVED').toBeVisible();
  await editor(page).locator('[data-lang="en"]').getByLabel('Title').fill('  ');
  await expect(editor(page).locator('[data-problem="popups.need_title"]'), 'A POPUP WITHOUT A TITLE IS SAVED').toBeVisible();
  await list.getByRole('button', { name: 'Welcome back' }).click();
  await expect(saveCard(page).locator('[data-problem-elsewhere="term"]')).toHaveText('“Popup without a title” is not ready yet: open it to see what it needs.');
  await expect(saveCard(page).getByRole('button', { name: 'Save' }), 'ANOTHER POPUP NOT READY IS SAVED').toBeDisabled();
  await list.getByRole('button', { name: 'Popup without a title' }).click();
  await editor(page).locator('[data-lang="en"]').getByLabel('Title').fill('New term');
  await editor(page).getByLabel(access.labels.roles.parent, { exact: true }).check();
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  const draft = sent.find((s) => s.method === 'PUT')!.body!.draft as { popups: Record<string, unknown>[]; texts: Record<string, Record<string, string>> };
  expect(draft.popups[1]).toMatchObject({ text: 'term.text', for: [{ audience: ['parent'] }] });
  expect(draft.texts.en['term.text']).toBe('Hello all');
});

test('who sees a popup, narrower than roles, is kept as it is and said', async ({ page }) => {
  const one = structuredClone(docs);
  one.draft.popups[0].for = [{ audience: ['tutor'], platform: 'mobile' }, { audience: ['coordinator'] }];
  const sent = await serve(page, one);
  await open(page, LIVE, at, 1280);
  await expect(editor(page).locator('[data-narrower]')).toBeVisible();
  await expect(editor(page).getByLabel(access.labels.roles.parent, { exact: true }), 'A ROLE TICK DROPS THE PLATFORM').toBeDisabled();
  await editor(page).locator('[data-lang="en"]').getByLabel('Title').fill('On phones');
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  expect((sent.find((s) => s.method === 'PUT')!.body!.draft as { popups: { for: unknown }[] }).popups[0].for).toEqual(one.draft.popups[0].for);
});

test('no popup yet: said, and nothing to save or make live', async ({ page }) => {
  await serve(page, { version: 0, draft: { format: 'popups/1' }, live: { format: 'popups/1' }, pack: [] });
  await open(page, LIVE, at, 1280);
  await expect(page.locator('[data-section="popups"]')).toContainText('No popup yet');
  await expect(editor(page)).toHaveCount(0);
  await saveCard(page).getByLabel('Why you make it live').fill('x');
  await expect(saveCard(page).getByRole('button', { name: 'Make it live' }), 'NOTHING WAITING IS MADE LIVE').toBeDisabled();
});

test('fixtures build: the page reads the fixture and keeps a saved change in the tab', async ({ page }) => {
  await open(page, FIXTURES, at, 1280);
  await editor(page).locator('[data-lang="en"]').getByLabel('Title').fill('Kept in the tab');
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  await page.reload();
  await expect(editor(page).locator('[data-lang="en"]').getByLabel('Title')).toHaveValue('Kept in the tab');
});
