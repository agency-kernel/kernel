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
