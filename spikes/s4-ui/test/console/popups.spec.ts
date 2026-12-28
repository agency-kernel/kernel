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
  await expect(editor(page).getByLabel('Combien de fois')).toHaveValue('until_done');
});

test('fixtures build: the page reads the fixture', async ({ page }) => {
  await open(page, FIXTURES, at, 1280);
  await expect(editor(page).locator('[data-lang="en"]').getByLabel('Title')).toHaveValue('Welcome back');
});

test('which popup comes first when several are due: three plain steps, 50 written as nothing, a value set in the file kept', async ({ page }) => {
  const own = JSON.parse(JSON.stringify(docs));
  own.draft.popups[0].priority = 65;
  const sent = await serve(page, own);
  await open(page, LIVE, at, 1280);
  const e = editor(page);
  const order = e.getByLabel('When several are due');
  await expect(order, 'A PRIORITY SET IN THE FILE IS LOST').toHaveValue('65');
  await expect(order.locator('option:checked')).toHaveText('As set in the popup file (65 of 100)');
  await order.selectOption({ label: 'Before the others' });
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('status')).toHaveText('Saved. Nobody sees it until it is live.');
  const saved = (sent.find((s) => s.method === 'PUT')!.body!.draft as { popups: { priority?: number }[] }).popups[0]!;
  expect(saved.priority, 'THE PRIORITY CHOSEN IS NOT SAVED').toBe(80);
  // the server's own middle is not written
  await order.selectOption({ label: 'As usual' });
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect.poll(() => sent.filter((s) => s.method === 'PUT').length).toBe(2);
  const again = (sent.filter((s) => s.method === 'PUT')[1]!.body!.draft as { popups: { priority?: number }[] }).popups[0]!;
  expect('priority' in again, 'THE SERVER’S DEFAULT IS WRITTEN INTO THE DOCUMENT').toBe(false);
});

test('a popup reads in plain words; a change is saved at the version read, then made live with a reason', async ({ page }) => {
  // saved but not live yet: only the draft holds it
  const sent = await serve(page, { ...docs, live: { format: 'popups/1' } });
  await open(page, LIVE, at, 1280);
  await expect(page.getByRole('group', { name: 'Your popups' }).getByRole('button', { name: 'Welcome back' })).toHaveAttribute('aria-pressed', 'true');
  const e = editor(page);
  await expect(e.getByLabel('Coordinator', { exact: true })).toBeChecked();
  await expect(e.getByLabel(access.labels.roles.parent)).not.toBeChecked();
  await expect(e.getByLabel('How often')).toHaveValue('until_done');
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

test('a new popup is not saved until it has a title, someone to see it and a moment', async ({ page }) => {
  const sent = await serve(page);
  await open(page, LIVE, at, 1280);
  await page.getByRole('button', { name: 'Add a popup' }).click();
  const e = editor(page);
  await expect(e.locator('[data-problem="popups.need_title"]')).toBeVisible();
  const save = saveCard(page).getByRole('button', { name: 'Save' });
  await expect(save).toBeDisabled();
  await e.locator('[data-lang="fr"]').getByLabel('Title').fill('Nouvelle période');
  await e.getByLabel('When they sign in').uncheck();
  await expect(e.locator('[data-problem="popups.need_moment"]')).toBeVisible();
  // the new popup is for the first role; with none left, nobody would see it
  const first = e.getByLabel(access.labels.roles[access.roles[0]], { exact: true });
  await expect(first).toBeChecked();
  await first.uncheck();
  await expect(e.locator('[data-problem="popups.need_role"]'), 'A POPUP FOR NOBODY IS SAVED').toBeVisible();
  await first.check();
  await e.getByLabel('When they sign in').check();
  await e.getByLabel('From', { exact: true }).fill('2027-02-01');
  await e.getByLabel('Until', { exact: true }).fill('2027-01-01');
  await expect(e.locator('[data-problem="popups.need_dates"]')).toBeVisible();
  await e.getByLabel('Until', { exact: true }).fill('2027-02-01');
  await expect(e.locator('[data-problem]'), 'ONE DAY (EQUAL DATES) IS REFUSED').toHaveCount(0);
  await e.getByLabel('Until', { exact: true }).fill('');
  await save.click();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  const p = (sent.find((s) => s.method === 'PUT')!.body!.draft as { popups: Record<string, unknown>[] }).popups[1];
  const id = p.id as string;
  expect(id).toMatch(/^popup_[0-9a-f]{10}$/);
  expect(p, 'A NEW POPUP STARTS AS A WINDOW AT SIGN-IN, ONCE, WITH A CLOSE BUTTON').toEqual({ id, as: 'dialog', on: ['sign_in'], for: [{ audience: [access.roles[0]] }], show: 'once', title: `${id}.title`, actions: [{ close: true }], from: '2027-02-01' });
  // the button bar was opened with the shared list of names in one language only (fr): the server reads it in any
  await expect(page.getByRole('group', { name: 'Your popups' }).getByRole('button', { name: 'Nouvelle période' })).toBeVisible();
});

test('a blocking popup asks to be acknowledged: no close button, never every time', async ({ page }) => {
  const one = structuredClone(docs);
  one.draft.popups[0].actions = [{ close: true }];
  one.draft.popups[0].snooze = { hours: 24, max: 3 };
  one.draft.popups[0].show = 'every_time';
  const sent = await serve(page, one);
  await open(page, LIVE, at, 1280);
  const e = editor(page);
  await e.getByLabel('People must answer before they go on').check();
  await expect(e.getByLabel('A button to close it')).not.toBeChecked();
  await expect(e.getByLabel('A button to say they have read it')).toBeChecked();
  await expect(e.getByLabel('How often')).toHaveValue('until_done');
  await expect(e.locator('option[value="every_time"]'), 'EVERY TIME IS OFFERED FOR A BLOCKING POPUP').toHaveJSProperty('disabled', true);
  await expect(e.locator('option[value="banner"]'), 'A STRIP AT THE TOP IS OFFERED FOR A BLOCKING POPUP').toHaveJSProperty('disabled', true);
  await expect(e.getByLabel('A button to close it'), 'A BLOCKING POPUP CAN BE GIVEN A CLOSE BUTTON').toBeDisabled();
  await expect(e.getByLabel('A button to say they have read it'), 'A BLOCKING POPUP CAN LOSE ITS READ BUTTON').toBeDisabled();
  // the button keeps the words it had; with none in any language, the page asks for them
  await expect(e.locator('[data-lang="en"]').getByLabel('Words on the button')).toHaveValue('I have read it');
  for (const l of ['en', 'fr']) await e.locator(`[data-lang="${l}"]`).getByLabel('Words on the button').fill('');
  await expect(e.locator('[data-problem="popups.need_ack_text"]')).toBeVisible();
  await expect(saveCard(page).getByRole('button', { name: 'Save' })).toBeDisabled();
  await e.locator('[data-lang="en"]').getByLabel('Words on the button').fill('I agree');
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  const p = (sent.find((s) => s.method === 'PUT')!.body!.draft as { popups: Record<string, unknown>[] }).popups[0];
  expect(p, 'A BLOCKING POPUP KEEPS A WAY OUT').toMatchObject({ blocking: true, show: 'until_done', actions: [{ acknowledge: true, label: 'welcome.ok' }] });
  expect((p.actions as unknown[]).length).toBe(1);
  expect(p.snooze, 'A BLOCKING POPUP KEEPS ITS SNOOZE: PUBLISH REFUSES IT').toBeUndefined();
});

test('until read needs no read button when a condition ends it: another such popup does not hold Save', async ({ page }) => {
  const two = structuredClone(docs);
  two.draft.popups.push({ id: 'todo', as: 'banner', on: ['sign_in'], for: [{ audience: ['tutor'] }], show: 'until_done', when: "person.status == 'active'", title: 'todo.title', actions: [{ route: 'route.profile', label: 'todo.go' }, { close: true }] });
  two.draft.texts.en['todo.title'] = 'To do';
  two.draft.texts.en['todo.go'] = 'Go';
  two.live = structuredClone(two.draft);
  await serve(page, two);
  await open(page, LIVE, at, 1280);
  await editor(page).locator('[data-lang="en"]').getByLabel('Title').fill('Welcome again');
  await expect(saveCard(page).locator('[data-problem-elsewhere]')).toHaveCount(0);
  await expect(saveCard(page).getByRole('button', { name: 'Save' }), 'A VALID POPUP ELSEWHERE HOLDS SAVE').toBeEnabled();
});

test('blocking keeps the words of the read button it had, and a strip at the top cannot block', async ({ page }) => {
  const one = structuredClone(docs);
  one.draft.popups[0].actions = [{ acknowledge: true, label: 'custom.ok' }];
  one.draft.texts.en['custom.ok'] = 'Got it';
  const sent = await serve(page, one);
  await open(page, LIVE, at, 1280);
  const e = editor(page);
  await e.getByLabel('How it opens').selectOption('banner');
  await expect(e.getByLabel('People must answer before they go on')).toBeDisabled();
  await e.getByLabel('How it opens').selectOption('sheet');
  await e.getByLabel('People must answer before they go on').check();
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  const p = (sent.find((s) => s.method === 'PUT')!.body!.draft as { popups: Record<string, unknown>[] }).popups[0];
  expect(p, 'BLOCKING REPLACES THE BUTTON WORDS').toMatchObject({ as: 'sheet', blocking: true, actions: [{ acknowledge: true, label: 'custom.ok' }] });
});

test('buttons and how often: each is saved, and "until read" asks for the read button', async ({ page }) => {
  const sent = await serve(page);
  await open(page, LIVE, at, 1280);
  const e = editor(page);
  await e.getByLabel('A button to close it').check();
  await e.getByLabel('A button to say they have read it').uncheck();
  await expect(e.locator('[data-problem="popups.need_ack_until"]'), 'UNTIL READ, WITHOUT THE READ BUTTON').toBeVisible();
  await expect(saveCard(page).getByRole('button', { name: 'Save' })).toBeDisabled();
  await e.getByLabel('How often').selectOption('daily');
  await expect(e.locator('[data-problem]')).toHaveCount(0);
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  const p = (sent.find((s) => s.method === 'PUT')!.body!.draft as { popups: Record<string, unknown>[] }).popups[0];
  expect(p).toMatchObject({ show: 'daily', actions: [{ close: true }] });
});

test('a removed popup takes its words, and a popup added after it has another id', async ({ page }) => {
  const sent = await serve(page);
  await open(page, LIVE, at, 1280);
  await page.getByRole('button', { name: 'Add a popup' }).click();
  const first = await editor(page).getAttribute('data-popup');
  await editor(page).locator('[data-lang="en"]').getByLabel('Title').fill('Old title');
  await editor(page).getByRole('button', { name: 'Remove this popup' }).click();
  await expect(page.getByRole('group', { name: 'Your popups' }).locator('button[aria-pressed]')).toHaveText(['Welcome back']);
  await page.getByRole('button', { name: 'Add a popup' }).click();
  const second = await editor(page).getAttribute('data-popup');
  expect(second, 'AN ID IS USED AGAIN: WHO CLOSED THE OLD ONE NEVER SEES THE NEW').not.toBe(first);
  await expect(editor(page).locator('[data-lang="en"]').getByLabel('Title')).toHaveValue('');
  await editor(page).locator('[data-lang="en"]').getByLabel('Title').fill('New one');
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  const draft = sent.find((s) => s.method === 'PUT')!.body!.draft as { popups: { id: string }[]; texts: Record<string, Record<string, string>> };
  expect(draft.popups.map((x) => x.id)).toEqual(['welcome', second]);
  expect(Object.keys(draft.texts.en), 'A REMOVED POPUP LEAVES ITS WORDS').not.toContain(`${first}.title`);
});

test('no role to choose: no popup can be added', async ({ page }) => {
  await serve(page);
  await page.route('**/v1/settings/access**', (r) => r.fulfill({ json: { ...access, roles: [] } }));
  await open(page, LIVE, at, 1280);
  await expect(page.getByRole('button', { name: 'Add a popup' })).toBeDisabled();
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

test('a moment the page does not offer yet is kept as it is', async ({ page }) => {
  const one = structuredClone(docs);
  one.draft.popups[0].on = ['sign_in', { page: 'route.sessions' }];
  const sent = await serve(page, one);
  await open(page, LIVE, at, 1280);
  await expect(editor(page).locator('[data-other-moments]')).toHaveText('It also opens at other moments (1), kept as they are.');
  await editor(page).getByLabel('When they sign in').uncheck();
  await saveCard(page).getByRole('button', { name: 'Save' }).click();
  await expect(saveCard(page).getByRole('status')).toBeVisible();
  expect((sent.find((s) => s.method === 'PUT')!.body!.draft as { popups: { on: unknown[] }[] }).popups[0].on).toEqual([{ page: 'route.sessions' }]);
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
