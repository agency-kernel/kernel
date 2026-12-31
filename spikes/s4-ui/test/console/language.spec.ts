import { readdirSync, readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open, PLATFORM_PAGES, TENANT_PAGES } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const choice = (page: Page) => page.getByTestId('console-language');
const lang = (page: Page) => page.evaluate(() => document.documentElement.lang);
/** `x` as a whole phrase of `text`, not part of a longer word ("Version" is not in "Versions"). */
const wordIn = (x: string, text: string) => new RegExp(`(^|\\W)${x.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}($|\\W)`).test(text);
/** The fixtures build's sample data: the console's own and the screen editor's. */
const SAMPLE = ['../../console/fixtures/', '../../console/src/screens/fixtures/']
  .map((d) => new URL(d, import.meta.url))
  .flatMap((dir) => readdirSync(dir).filter((f) => f.endsWith('.json')).map((f) => readFileSync(new URL(f, dir), 'utf8')))
  .join('\n');
/** The console's strings in one language: its own and the screen editor's. */
const bundle = (l: string): Record<string, string> => ({
  ...JSON.parse(readFileSync(new URL(`../../console/src/i18n/${l}.json`, import.meta.url), 'utf8')),
  ...Object.fromEntries(
    Object.entries(JSON.parse(readFileSync(new URL(`../../console/src/screens/${l}.json`, import.meta.url), 'utf8'))).map(([k, v]) => [`screens:${k}`, v]),
  ),
});

test.describe('a French browser', () => {
  test.use({ locale: 'fr-CA' });

  test('opens in French, the choice showing it', async ({ page }) => {
    await open(page, LIVE, '#/platform/agencies', 1280);
    await expect(page.getByRole('heading', { name: 'Agences', level: 1 })).toBeVisible();
    await expect(choice(page)).toHaveValue('fr');
    expect(await lang(page)).toBe('fr');
  });

  test('an address that names a language wins over the browser', async ({ page }) => {
    await open(page, LIVE, '#/platform/agencies', 1280, '?locale=en');
    await expect(page.getByRole('heading', { name: 'Agencies', level: 1 })).toBeVisible();
  });
});

test.describe('a browser in a language the console has no text for', () => {
  test.use({ locale: 'de-DE' });

  test('reads English, and so does an address naming one', async ({ page }) => {
    await open(page, LIVE, '#/platform/agencies', 1280);
    await expect(page.getByRole('heading', { name: 'Agencies', level: 1 })).toBeVisible();
    await open(page, LIVE, '#/platform/agencies', 1280, '?locale=xx');
    await expect(page.getByRole('heading', { name: 'Agencies', level: 1 })).toBeVisible();
    await expect(choice(page)).toHaveValue('en');
    expect(await lang(page)).toBe('en');
  });
});

test('both consoles offer both languages, each named in itself', async ({ page }) => {
  for (const hash of ['#/platform/home', `#/agency/${T1}/home`]) {
    await open(page, LIVE, hash, 1280, `?tenant=${T1}`);
    await expect(page.getByRole('navigation', { name: 'Console' }).getByLabel('Language')).toBeVisible();
    await expect(choice(page).locator('option')).toHaveText(['English', 'Français']);
  }
});

test('the choice is saved in this browser: it outlives a reload, even of an address naming another language', async ({ page }) => {
  await open(page, LIVE, `#/agency/${T1}/messages`, 1280, `?tenant=${T1}&locale=en`);
  await choice(page).selectOption('fr');
  await expect(page.getByRole('navigation', { name: 'Console' }).getByRole('link', { name: 'Accueil' })).toBeVisible();
  // the address follows the choice, the agency and the page stay
  expect(new URL(page.url()).searchParams.get('locale')).toBe('fr');
  expect(new URL(page.url()).searchParams.get('tenant')).toBe(T1);
  await page.reload();
  await expect(page.getByRole('heading', { name: 'Messages', level: 1 })).toBeVisible();
  await expect(choice(page)).toHaveValue('fr');
  // with no language in the address, the saved choice still decides
  await page.goto(`${LIVE}?tenant=${T1}#/agency/${T1}/home`);
  await expect(page.getByRole('heading', { name: 'Accueil', level: 1 })).toBeVisible();
});

test('switching keeps the page, the agency and the changes not live yet, without a reload', async ({ page }) => {
  await page.addInitScript((k) => sessionStorage.setItem(k, JSON.stringify({ 'series.max_occurrences': 100 })), `console.draft.${T1}`);
  await open(page, FIXTURES, `#/platform/agencies/${T1}/settings`, 1280);
  await expect(page.getByTestId('draft-counter')).toHaveText(/^1 change not live yet\s*Review and publish$/);
  await page.locator('nav.areas').getByRole('button', { name: /^Matching/ }).click();
  await page.evaluate(() => ((window as unknown as { kept: boolean }).kept = true));
  await choice(page).selectOption('fr');
  // the area chosen on the page stays chosen
  await expect(page.locator('nav.areas [aria-current="true"]')).toHaveText(/^Matching/);
  await expect(page.getByTestId('draft-counter')).toHaveText(/^1 modification pas encore en ligne\s*Vérifier et publier$/);
  await expect(page).toHaveURL(new RegExp(`#/platform/agencies/${T1}/settings$`));
  await expect(page.getByTestId('operator-banner')).toContainText('Example Tutoring North');
  expect(await page.evaluate(() => (window as unknown as { kept?: boolean }).kept)).toBe(true);
  expect(await lang(page)).toBe('fr');
});

test('switching keeps what is typed on the page: a planned publish stays planned', async ({ page }) => {
  await page.addInitScript((k) => sessionStorage.setItem(k, JSON.stringify({ 'occurrence.join_window_minutes': 20 })), `console.draft.${T1}`);
  await open(page, FIXTURES, `#/agency/${T1}/publish`, 1280, `?tenant=${T1}`);
  await page.getByRole('textbox', { name: /^Reason/ }).fill('Families asked for more time');
  await page.getByRole('radio', { name: 'At a set time' }).check();
  await page.getByLabel('Publish at').fill('2027-02-01T09:30');
  await choice(page).selectOption('fr');
  await expect(page.getByRole('heading', { name: 'Modifications et publication', level: 1 })).toBeVisible();
  await expect(page.getByRole('textbox', { name: /^Motif/ })).toHaveValue('Families asked for more time');
  await expect(page.getByRole('radio', { name: 'À une heure fixée' })).toBeChecked();
  await expect(page.getByLabel(/^Publier à/)).toHaveValue('2027-02-01T09:30');
});

test('dates follow the language', async ({ page }) => {
  await open(page, FIXTURES, `#/platform/agencies/${T1}/home`, 1280);
  await expect(page.locator('[data-card="publish"]')).toContainText('Dec 21, 2026');
  await choice(page).selectOption('fr');
  await expect(page.locator('[data-card="publish"]')).toContainText('21 déc. 2026');
});

test('every endpoint with labels is asked in the console language, again after a switch', async ({ page }) => {
  const asked: string[] = [];
  await page.route('**/v1/settings/explain**', (r) => {
    asked.push(new URL(r.request().url()).search);
    return r.fulfill({ json: { version: 1, items: [] } });
  });
  await open(page, LIVE, `#/agency/${T1}/settings`, 1280, `?tenant=${T1}`);
  await expect.poll(() => asked).toEqual(['']);
  await choice(page).selectOption('fr');
  await expect.poll(() => asked).toEqual(['', '?locale=fr']);
});

test('signed out: the language can be chosen there too', async ({ page }) => {
  await page.goto(`${LIVE}#/platform/home`);
  await expect(page.getByRole('heading', { name: 'Signed out' })).toBeVisible();
  await page.getByLabel('Language').selectOption('fr');
  await expect(page.getByRole('heading', { name: 'Déconnecté' })).toBeVisible();
});

// Texts French writes the same way; any other French text equal to its English one is English left in the French file.
const SAME_IN_FRENCH = ['Page {n}', 'AA', 'Action', 'Console', 'Invitation', 'Message', 'Messages', 'Minutes', '1 minute', '{n} minutes', '{action} · {object}', '{action} · {object} · {from} → {to}', '{at} UTC', 'Pack', 'Production', 'SMS', 'Standard', 'Test', 'Version {version}', 'Versions', '{environment} · {placement}', '{min} – {max}'];

test('every French text of the console and the screen editor is French, not a copy of the English', () => {
  const en = bundle('en');
  const fr = bundle('fr');
  expect(Object.keys(fr).sort()).toEqual(Object.keys(en).sort());
  expect(Object.keys(en).filter((k) => fr[k] === en[k] && !SAME_IN_FRENCH.includes(en[k]))).toEqual([]);
});

for (const [base, label] of [[LIVE, 'product'], [FIXTURES, 'fixtures']] as const)
  test(`French (${label} build): no console string left in English on any page of either console`, async ({ page }) => {
    const en = bundle('en');
    const fr = bundle('fr');
    const FRENCH = Object.values(fr).join('\n');
    // the English strings that French words differently, without their {holes}, long enough to be told apart (the
    // language list names each language in itself: English stays English there)
    const english = Object.entries(en)
      .filter(([k, v]) => fr[k] !== v && k !== 'lang.self')
      .flatMap(([, v]) => v.split(/\{\w+\}/).map((x) => x.trim()))
      // a piece French uses itself somewhere ("pages ·", "Version {version}") is not English left over
      .filter((x) => !wordIn(x, FRENCH))
      .filter((x) => x.length >= 6)
      // a word the sample data itself uses ("Sessions and series") is the data's, which the endpoint words
      .filter((x) => !(label === 'fixtures' && wordIn(x, SAMPLE)));
    const hashes = [
      ...PLATFORM_PAGES.map((p) => `#/platform/${p}`),
      ...TENANT_PAGES.map((p) => `#/agency/${T1}/${p}`),
      ...TENANT_PAGES.map((p) => `#/platform/agencies/${T1}/${p}`),
    ];
    await open(page, base, hashes[0], 1280, `?tenant=${T1}&locale=fr`);
    for (const h of hashes) {
      await page.evaluate((x) => (location.hash = x), h);
      await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
      await expect(page.locator('[role="status"]')).toHaveCount(0);
      // an endpoint a page names is the server's path, not text
      const text = (await page.locator('body').innerText()).replace(/\b(GET|PUT|POST|PATCH|DELETE) \/\S+/g, '');
      expect(english.filter((x) => wordIn(x, text)), h).toEqual([]);
    }
  });

// ADR 048: a reason goes to the audit log, which can never let a person go.
test('every reason the audit log keeps asks to mention nobody, in both languages', () => {
  // Read from the pages, so a new page's field is held too. A restore's reason is written by the page, not typed.
  const dir = new URL('../../console/src/pages/', import.meta.url);
  const pages = readdirSync(dir).filter((f) => f.endsWith('.tsx')).map((f) => readFileSync(new URL(f, dir), 'utf8')).join('\n');
  const kept = [...new Set([...pages.matchAll(/'(\w+\.(?:\w+_)?reason)'/g)].map((m) => m[1]!))].filter((k) => k !== 'publish.restore_reason').sort();
  expect(kept).toContain('team.end_reason');
  expect(kept.length).toBeGreaterThanOrEqual(10);
  for (const [l, words] of [['en', 'Do not mention anyone.'], ['fr', 'Ne nommez personne.']]) {
    const said = bundle(l!);
    expect(kept.filter((k) => !said[k]?.endsWith(words!)), `A REASON DOES NOT SAY TO NAME NOBODY (${l})`).toEqual([]);
  }
});
