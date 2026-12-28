import { readFileSync } from 'node:fs';
import { expect, test, type Browser, type Page } from '@playwright/test';
import { FIXTURES, LIVE, noSidewaysScroll, open, WIDTHS } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const THEME = `#/agency/${T1}/theme`;

const draft = async (page: Page) => JSON.parse((await page.evaluate((k) => sessionStorage.getItem(k), `console.draft.${T1}`)) ?? '{}');
test('a main colour and, if wanted, a second: the agency’s as saved, over the pack’s', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  const colours = page.locator('[data-section="colours"]');
  await expect(colours.getByLabel('Main colour')).toHaveValue('#9c3a1a');
  // no second colour of its own: its shades come from the main one
  await expect(colours.getByLabel('Use a second colour')).not.toBeChecked();
  await expect(colours.getByLabel('Second colour', { exact: true })).toHaveCount(0);
  // no list of tokens on the page
  await expect(page.locator('[data-token]')).toHaveCount(0);
});

test('a new main colour drafts `brand.palette`: the shades mixed from it, only the colours the server takes', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  await page.getByLabel('Main colour').fill('#0f766e');
  const p = (await draft(page))['brand.palette'];
  expect(p.set['ref.color.primary.600'], 'THE MAIN COLOUR IS NOT SAVED').toBe('#0f766e');
  // its lighter and darker shades, mixed and kept readable
  expect(p.set['ref.color.primary.50']).toMatch(/^#[0-9a-f]{6}$/);
  expect(p.set['ref.color.primary.50']).not.toBe('#0f766e');
  // nothing but the palette's colours: no size, font, grey of the look, nor a token the server refuses
  expect(Object.keys(p.set).every((k) => /^ref\.color\.(primary|secondary|accent)\./.test(k)), 'A TOKEN THE SERVER REFUSES IS SAVED').toBe(true);
  expect(p.schemes).toBeUndefined();
  // without a second colour its shades are the main one's
  expect(p.set['ref.color.secondary.700']).toBe('#0f766e');
  await expect(page.getByTestId('theme-publish')).toHaveAttribute('href', `#/agency/${T1}/publish`);
  await expect(page.locator('[data-section="colours"]')).toContainText('Not live yet');
});

test('a second colour gives the second shades; unticked, they follow the main colour again', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  await page.getByLabel('Use a second colour').check();
  await page.getByLabel('Second colour', { exact: true }).fill('#2d6a5a');
  let p = (await draft(page))['brand.palette'];
  expect(p.set['ref.color.secondary.700'], 'THE SECOND COLOUR IS NOT SAVED').toBe('#2d6a5a');
  expect(p.set['ref.color.primary.600']).toBe('#9c3a1a');
  await page.getByLabel('Use a second colour').uncheck();
  p = (await draft(page))['brand.palette'];
  // back to the saved colours: nothing left in the draft
  expect(p, 'THE SAVED COLOURS READ AS A CHANGE').toBeUndefined();
});

// a palette as the page mixes it, to stand for an agency's colours in another test
async function mixed(browser: Browser, main: string, second: string | null) {
  const page = await browser.newPage();
  await open(page, FIXTURES, THEME, 1280);
  await page.getByLabel('Main colour').fill(main);
  if (second) {
    await page.getByLabel('Use a second colour').check();
    await page.getByLabel('Second colour', { exact: true }).fill(second);
  }
  const p = (await draft(page))['brand.palette'];
  await page.close();
  return p;
}

// the product build on a server whose agency has `overlay` as its colours and `changes` as its draft; the draft can come
// late, and each PUT or DELETE of it is kept
async function serve(page: Page, overlay: unknown, changes: Record<string, unknown> = {}, late = 0, put = 200) {
  const docs = JSON.parse(readFileSync(new URL('../../console/fixtures/config-theme.json', import.meta.url), 'utf8'));
  await page.route('**/v1/config/theme**', (r) => r.fulfill({ json: { ...docs, overlay } }));
  const sent: { method: string; body: any }[] = [];
  await page.route('**/v1/settings/draft*', async (r) => {
    if (r.request().method() === 'GET') {
      await new Promise((go) => setTimeout(go, late));
      return r.fulfill({ json: { draft: Object.keys(changes).length ? { base_version: 3, changes } : null, version: 3 } });
    }
    sent.push({ method: r.request().method(), body: r.request().postDataJSON() });
    return put === 200 ? r.fulfill({ status: 200, json: {} }) : r.fulfill({ status: put, json: { code: 'settings.stale_draft', message: 'The draft changed' } });
  });
  await open(page, LIVE, THEME, 1280);
  return sent;
}

test('a drafted second colour that arrives after the page shows, and a new main colour keeps it (F2)', async ({ page, browser }) => {
  const two = await mixed(browser, '#9c3a1a', '#2d6a5a');
  const docs = JSON.parse(readFileSync(new URL('../../console/fixtures/config-theme.json', import.meta.url), 'utf8'));
  const sent = await serve(page, docs.overlay, { 'brand.palette': two }, 1500);
  await expect(page.getByLabel('Use a second colour'), 'A SAVED SECOND COLOUR IS NOT SHOWN').toBeChecked();
  await expect(page.getByLabel('Second colour', { exact: true })).toBeVisible();
  await page.getByLabel('Main colour').fill('#0f766e');
  await expect.poll(() => sent.length).toBe(1);
  const p = sent[0]!.body.changes['brand.palette'];
  expect(p.set['ref.color.primary.600']).toBe('#0f766e');
  expect(p.set['ref.color.secondary.700'], 'A NEW MAIN COLOUR DROPS THE SECOND').toBe(two.set['ref.color.secondary.700']);
});

test('product build, a refused save: the page shows the server’s draft again, not the colour picked (F2)', async ({ page }) => {
  const docs = JSON.parse(readFileSync(new URL('../../console/fixtures/config-theme.json', import.meta.url), 'utf8'));
  const sent = await serve(page, docs.overlay, {}, 0, 409);
  await expect(page.getByLabel('Main colour')).toHaveValue('#9c3a1a');
  await page.getByLabel('Main colour').fill('#0f766e');
  await expect.poll(() => sent.length).toBe(1);
  await expect(page.getByTestId('theme-publish')).toHaveText('No theme changes');
  await expect(page.getByLabel('Main colour'), 'THE FIELD SHOWS A COLOUR THE SERVER REFUSED').toHaveValue('#9c3a1a');
});

test('the shades are laid over the agency’s colours: any other colour it has stays (F1)', async ({ page }) => {
  await page.addInitScript((d) => sessionStorage.setItem('console.draft.00000000-0000-4000-8000-00000000a001', JSON.stringify(d)), {
    'brand.palette': { set: { 'ref.color.neutral.900': '#222222' }, schemes: { dark: { 'ref.color.neutral.800': '#333333', 'ref.color.primary.400': '#ff0000' } } },
  });
  await open(page, FIXTURES, THEME, 1280);
  await page.getByLabel('Main colour').fill('#0f766e');
  const p = (await draft(page))['brand.palette'];
  expect(p.set['ref.color.neutral.900'], 'A COLOUR OF THE AGENCY’S OWN IS DROPPED').toBe('#222222');
  expect(p.schemes.dark['ref.color.neutral.800']).toBe('#333333');
  // a shade mixed here is the page's, in every scheme: the old one would win over the new main colour in dark
  expect(p.schemes.dark['ref.color.primary.400']).toBeUndefined();
  expect(p.set['ref.color.primary.600']).toBe('#0f766e');
});

test('the colour picked stays as picked; a second colour ticked and unticked changes nothing (F3)', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  await page.getByLabel('Main colour').fill('#ffff00');
  // its shade is moved until it reads, but the field keeps what was picked
  await expect(page.getByLabel('Main colour'), 'THE FIELD SHOWS THE MOVED SHADE').toHaveValue('#ffff00');
  const picked = (await draft(page))['brand.palette'];
  expect(picked.set['ref.color.primary.600']).not.toBe('#ffff00');
  await page.getByLabel('Use a second colour').check();
  await page.getByLabel('Use a second colour').uncheck();
  expect((await draft(page))['brand.palette'], 'TICKED AND UNTICKED, THE COLOURS CHANGE').toEqual(picked);
  await expect(page.getByLabel('Main colour')).toHaveValue('#ffff00');
});

test('product build, an agency with no colours of its own: a second colour ticked and unticked, or back to the look, drafts nothing (F3)', async ({ page }) => {
  const sent = await serve(page, { set: {}, schemes: {} });
  const button = page.getByTestId('theme-publish');
  await expect(button).toHaveText('No theme changes');
  await page.getByLabel('Use a second colour').check();
  await expect(button).toHaveText('Colours changed · Review');
  await page.getByLabel('Use a second colour').uncheck();
  await expect(button, 'TICKED AND UNTICKED, THE PACK’S COLOURS READ AS A CHANGE').toHaveText('No theme changes');
  await expect.poll(() => sent.map((x) => x.method)).toEqual(['PUT', 'DELETE']);
  await page.getByLabel('Use a second colour').check();
  await page.getByRole('button', { name: 'Back to the standard look' }).click();
  await expect(button, 'BACK TO THE LOOK DRAFTS A CHANGE WHERE THE AGENCY HAS NONE').toHaveText('No theme changes');
  await expect(page.getByLabel('Use a second colour')).not.toBeChecked();
});

test('product build, a draft the server will not give: the colours are shown but cannot be changed (rev7)', async ({ page }) => {
  const docs = JSON.parse(readFileSync(new URL('../../console/fixtures/config-theme.json', import.meta.url), 'utf8'));
  await page.route('**/v1/config/theme**', (r) => r.fulfill({ json: docs }));
  await page.route('**/v1/settings/draft*', (r) => r.fulfill({ status: 500, body: 'down' }));
  await open(page, LIVE, THEME, 1280);
  await expect(page.getByLabel('Main colour')).toHaveValue('#9c3a1a');
  await expect(page.locator('[data-state="read-only"]')).toBeVisible();
  await expect(page.getByLabel('Main colour'), 'A COLOUR FIELD LOOKS LIVE WITHOUT A DRAFT').toBeDisabled();
  await expect(page.getByLabel('Use a second colour')).toBeDisabled();
  await expect(page.getByRole('button', { name: 'Back to the standard look' })).toBeDisabled();
});

test('the preview draws the web app\'s own blocks with the chosen colour', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  const frame = page.frameLocator('[data-testid="theme-preview"]');
  await expect(frame.getByRole('heading', { name: 'This week' })).toBeVisible();
  const primary = () => frame.locator('html').evaluate((h) => getComputedStyle(h).getPropertyValue('--color-brand-primary').trim());
  expect(await primary()).toBe('#9c3a1a');
  await page.getByLabel('Main colour').fill('#0f766e');
  await expect.poll(primary).toBe('#0f766e');
  await page.getByRole('button', { name: 'Dark' }).click();
  await expect(frame.locator('.app[data-scheme="dark"]')).toHaveCount(1);
});

test('back to the standard look drafts no colours of the agency’s: the pack’s show', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  await page.getByRole('button', { name: 'Back to the standard look' }).click();
  expect((await draft(page))['brand.palette']).toBeNull();
  await expect(page.getByLabel('Main colour')).toHaveValue('#b4441f');
  await expect(page.getByTestId('theme-publish')).toHaveAttribute('href', `#/agency/${T1}/publish`);
});

test('a pack of the modern look is drawn first, then the agency’s colours over it (bop; the server sends no pack with a look yet)', async ({ page }) => {
  // the pack in the modern look, with its own colour; the agency's palette in the draft
  await page.route('**/assets/config-theme-*.js', async (route) => {
    const r = await route.fetch();
    await route.fulfill({ response: r, body: (await r.text()).replace('pack:{id:', 'pack:{look:`modern`,brand:{color:`#0f766e`},id:') });
  });
  const palette = { set: { 'ref.color.neutral.900': '#eeeeee', 'ref.color.primary.600': '#ffff00' } };
  await page.addInitScript(([k, v]) => sessionStorage.setItem(k, v), [`console.draft.${T1}`, JSON.stringify({ 'brand.palette': palette })]);
  await open(page, FIXTURES, THEME, 1280);
  const publish = page.getByTestId('theme-publish');
  await expect(publish, 'THE AGENCY’S COLOURS ARE DROPPED IN A LOOK OF ITS OWN').toHaveText('Fix contrast to publish');
  await expect(publish).not.toHaveAttribute('href');
});

test('product build: GET /v1/config/theme as the server answers it', async ({ page }) => {
  const docs = JSON.parse(readFileSync(new URL('../../console/fixtures/config-theme.json', import.meta.url), 'utf8'));
  await page.route('**/v1/config/theme**', (r) => r.fulfill({ json: docs }));
  await open(page, LIVE, THEME, 1280);
  await expect(page.locator('[data-state="not-connected"]')).toHaveCount(0);
  await expect(page.getByLabel('Main colour')).toHaveValue('#9c3a1a');
  await expect(page.frameLocator('[data-testid="theme-preview"]').getByRole('heading', { name: 'This week' })).toBeVisible();
});

for (const width of WIDTHS)
  test(`theme at ${width} px: no sideways scroll`, async ({ page }) => {
    await open(page, FIXTURES, THEME, width);
    await expect(page.frameLocator('[data-testid="theme-preview"]').getByRole('heading', { name: 'This week' })).toBeVisible();
    expect(await noSidewaysScroll(page)).toBe(true);
  });

test('the console page holds the shared tokens', async ({ page }) => {
  await open(page, FIXTURES, THEME, 1280);
  expect(await page.locator('html').evaluate((h) => h.style.getPropertyValue('--color-text-default')), 'THE CONSOLE HAS THE SHARED TOKENS').not.toBe('');
});

