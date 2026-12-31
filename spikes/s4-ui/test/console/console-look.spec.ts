import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, LIVE, open } from './console.ts';

// ds-console-shared: the console's styles read only the shared tokens. The platform console draws in the platform's
// theme; an agency's console in that agency's live theme (GET /v1/config/theme), and in the platform's while that is
// not read or refused. The fixture's pack is the tutoring one, whose primary colour is not the platform's.
const T1 = '00000000-0000-4000-8000-00000000a001';
const THEME = JSON.parse(readFileSync(new URL('../../console/fixtures/config-theme.json', import.meta.url), 'utf8'));
const own = (page: Page, name: string) => page.locator('.layout').evaluate((e, n) => (e as HTMLElement).style.getPropertyValue(n), name);
const page_ = (page: Page, name: string) => page.locator('html').evaluate((e, n) => (e as HTMLElement).style.getPropertyValue(n), name);
const drawn = (page: Page, sel: string, prop: 'color' | 'backgroundColor') => page.locator(sel).first().evaluate((e, p) => getComputedStyle(e)[p], prop);
/** A token's value as the browser draws it (`rgb(...)`), read through a probe under the layout. */
const asDrawn = (page: Page, name: string) =>
  page.locator('.layout').evaluate((l, n) => {
    const probe = document.createElement('i');
    probe.style.color = `var(${n})`;
    l.appendChild(probe);
    const c = getComputedStyle(probe).color;
    probe.remove();
    return c;
  }, name);

test("the agency's console draws in its own theme; the page keeps the platform's", async ({ page }) => {
  await open(page, FIXTURES, `#/agency/${T1}/settings`, 1280);
  await expect.poll(() => own(page, '--color-brand-primary'), 'THE AGENCY THEME IS ON ITS CONSOLE').not.toBe('');
  const agency = await own(page, '--color-brand-primary');
  expect(agency, "THE AGENCY'S PRIMARY IS ITS PACK'S, NOT THE PLATFORM'S").not.toBe(await page_(page, '--color-brand-primary'));
  // the parts read it: the page under the menu, the current tab's line, the link colour
  expect(await drawn(page, '.tabs a[aria-current="page"]', 'color')).toBe(await asDrawn(page, '--color-text-default'));
  expect(await drawn(page, '.layout', 'backgroundColor')).toBe(await asDrawn(page, '--color-surface-raised'));
  expect(await page.locator('.tabs a[aria-current="page"]').evaluate((e) => getComputedStyle(e).borderBottomColor), "THE CURRENT TAB'S LINE IS THE AGENCY'S PRIMARY").toBe(await asDrawn(page, '--color-brand-primary'));
});

test("the platform console draws in the platform's theme, and an agency's tokens do not follow it there", async ({ page }) => {
  await open(page, FIXTURES, `#/agency/${T1}/settings`, 1280);
  await expect.poll(() => own(page, '--color-brand-primary')).not.toBe('');
  await page.goto(`${FIXTURES}#/platform/home`);
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  expect(await own(page, '--color-brand-primary'), 'NO AGENCY TOKEN LEFT ON THE PLATFORM CONSOLE').toBe('');
  expect(await drawn(page, '.btn.primary', 'backgroundColor')).toBe(await asDrawn(page, '--button-primary-background'));
});

test("product build: the theme as the server answers it is drawn; refused, the platform's stays", async ({ page }) => {
  let answer = 200;
  await page.route('**/v1/config/theme', (r) => (answer === 200 ? r.fulfill({ json: THEME }) : r.fulfill({ status: answer, json: { code: 'access.denied' } })));
  await open(page, LIVE, `#/agency/${T1}/settings`, 1280);
  await expect.poll(() => own(page, '--color-brand-primary'), 'THE SERVED THEME IS DRAWN').not.toBe('');
  answer = 403;
  await page.reload();
  await expect(page.getByRole('heading', { name: 'Settings', exact: true })).toBeVisible();
  await page.waitForTimeout(300);
  expect(await own(page, '--color-brand-primary'), 'A REFUSED THEME LEAVES THE PLATFORM TOKENS').toBe('');
  expect(await page_(page, '--color-brand-primary')).not.toBe('');
});

test('a pressed choice draws its own fill and text, readable in the agency theme', async ({ page }) => {
  await open(page, FIXTURES, `#/agency/${T1}/theme`, 1280);
  await expect.poll(() => own(page, '--color-brand-primary')).not.toBe('');
  const on = page.locator('.segmented button[aria-pressed="true"]').first();
  expect(await on.evaluate((e) => getComputedStyle(e).backgroundColor)).toBe(await asDrawn(page, '--choice-current-background'));
  expect(await on.evaluate((e) => getComputedStyle(e).color), 'THE TEXT ON A PRESSED CHOICE IS ITS OWN TOKEN').toBe(await asDrawn(page, '--choice-current-text'));
});

const EXPLAIN = JSON.parse(readFileSync(new URL('../../console/fixtures/settings-explain.json', import.meta.url), 'utf8'));
/** The agency's theme as the server answers it, with its primary shade set to `primary`. */
const themeWith = (primary: string) => ({ ...THEME, overlay: { ...THEME.overlay, set: { ...THEME.overlay.set, 'ref.color.primary.600': primary } } });

test("product build: the agency's own colours, asked for that agency, and its new ones once a publish is done", async ({ page }) => {
  const asked: (string | undefined)[] = [];
  let primary = THEME.overlay.set['ref.color.primary.600'];
  await page.route('**/v1/config/theme', (r) => {
    asked.push(r.request().headers()['x-tenant']);
    return r.fulfill({ json: themeWith(primary) });
  });
  await page.route('**/v1/settings/explain*', (r) => r.fulfill({ json: EXPLAIN }));
  await page.route('**/v1/settings/versions*', (r) => r.fulfill({ json: { items: [{ version: 7, reason: 'Start', published_by: null, published_at: '2026-12-20T10:00:00Z', restored_from: null, overlay: {} }], version: 7 } }));
  await page.route('**/v1/settings/draft', (r) => r.fulfill({ json: { draft: { base_version: 7, changes: { 'occurrence.late_alert_minutes': 7 } }, version: 7 } }));
  await page.route('**/v1/settings/draft/publish', (r) => {
    primary = '#1f5f23';
    return r.fulfill({ json: { version: 8 } });
  });
  await open(page, LIVE, '#/agency/a-1/publish', 1280);
  await expect.poll(() => own(page, '--color-brand-primary'), "THE AGENCY'S OWN PRIMARY, FROM ITS OVERLAY").toBe('#9c3a1a');
  expect(asked.length).toBeGreaterThan(0);
  expect(new Set(asked), 'THE THEME IS ASKED FOR THIS AGENCY').toEqual(new Set(['a-1']));
  await page.getByRole('textbox', { name: /^Reason/ }).fill('New colour');
  await page.getByRole('button', { name: /^Publish version \d+$/ }).click();
  await expect.poll(() => own(page, '--color-brand-primary'), 'A PUBLISH BRINGS THE NEW COLOURS WITHOUT A RELOAD').toBe('#1f5f23');
});

test("at the phone's width the agency's tokens are its compact ones", async ({ page }) => {
  await open(page, FIXTURES, `#/agency/${T1}/settings`, 1280);
  // the tutoring pack sets its sizes for both classes: the class itself is what tells them apart
  await expect.poll(() => own(page, '--mode-size')).toBe('expanded');
  await page.setViewportSize({ width: 390, height: 900 });
  await expect.poll(() => own(page, '--mode-size'), 'THE PHONE TAKES THE COMPACT SIZE CLASS').toBe('compact');
});

test("the agency menu's current item is drawn in the pair publish checks for contrast", async ({ page }) => {
  await open(page, FIXTURES, `#/agency/${T1}/settings`, 1280);
  await expect.poll(() => own(page, '--color-brand-primary')).not.toBe('');
  const current = page.locator('.nav-link[aria-current="page"]');
  expect(await current.evaluate((e) => getComputedStyle(e).color), 'THE CURRENT ITEM READS nav.item.current.text').toBe(await asDrawn(page, '--nav-item-current-text'));
  expect(await current.evaluate((e) => getComputedStyle(e).backgroundColor), 'ON nav.item.current.background').toBe(await asDrawn(page, '--nav-item-current-background'));
});

// ds-console-shared part 2: spacing, corners and text sizes read the shared scale, so a pack that changes the scale
// changes the console. Each part below takes a new value of its token, set on the page as a theme sets it.
test('the console takes its spacing, corners and text sizes from the shared scale', async ({ page }) => {
  await open(page, FIXTURES, '#/platform/home', 1280);
  await expect(page.getByRole('heading', { name: 'Home', exact: true })).toBeVisible();
  const sized = (sel: string) =>
    page.locator(sel).first().evaluate((e) => {
      const s = getComputedStyle(e);
      return [s.paddingLeft, s.borderTopLeftRadius, s.fontSize].join(' ');
    });
  expect(await sized('.nav-link'), 'THE MENU ITEM IS ON THE SCALE').toBe('8px 6px 13px');
  await page.locator('html').evaluate((e) => {
    for (const [k, v] of [['--space-2', '11px'], ['--radius-sm', '3px'], ['--font-size-caption', '15px']]) (e as HTMLElement).style.setProperty(k, v);
  });
  expect(await sized('.nav-link'), "A NEW SCALE REACHES THE MENU ITEM: ITS PADDING, CORNER AND TEXT SIZE").toBe('11px 3px 15px');
});

// ds-console-shared part 3: the screen pages (screens.css) read the same tokens: a form's question: its line, ground and
// padding follow them, on an agency's console where its theme sits on the layout.
test('the screen pages take their colours and sizes from the tokens', async ({ page }) => {
  await open(page, FIXTURES, `#/agency/${T1}/forms`, 1280);
  const row = page.locator('.question[aria-pressed="false"]').first();
  await expect(row).toBeVisible();
  const look = () => row.evaluate((e) => {
    const s = getComputedStyle(e);
    return [s.borderTopColor, s.backgroundColor, s.paddingLeft].join(' ');
  });
  await page.locator('.layout').evaluate((e) => {
    for (const [k, v] of [['--color-surface-border', 'rgb(1, 2, 3)'], ['--color-surface-base', 'rgb(4, 5, 6)'], ['--space-3', '9px']]) (e as HTMLElement).style.setProperty(k, v);
  });
  expect(await look(), "A SCREEN PAGE'S QUESTION FOLLOWS THE TOKENS: ITS LINE, GROUND AND PADDING").toBe('rgb(1, 2, 3) rgb(4, 5, 6) 9px');
});

test('the buttons, tabs, choices and fields are the shared components: each reads its own tokens', async ({ page }) => {
  await open(page, FIXTURES, `#/agency/${T1}/popups`, 1280);
  await expect.poll(() => own(page, '--color-brand-primary')).not.toBe('');
  const look = () =>
    page.evaluate(() => {
      const get = (sel: string) => getComputedStyle(document.querySelector(sel)!);
      return [
        get('.btn.primary').backgroundColor,
        get(".tabs a[aria-current='page']").borderBottomColor,
        get(".pills button[aria-pressed='true']").backgroundColor,
      ].join(' ');
    });
  // an agency's tokens sit on the layout: a new value there reaches each control
  await page.locator('.layout').evaluate((e) => {
    for (const [k, v] of [['--button-primary-background', 'rgb(1, 2, 3)'], ['--tab-active-indicator', 'rgb(4, 5, 6)'], ['--choice-picked-background', 'rgb(7, 8, 9)']])
      (e as HTMLElement).style.setProperty(k, v);
  });
  expect(await look(), 'THE MAIN BUTTON, THE CURRENT TAB AND THE PICKED CHOICE READ THEIR COMPONENT TOKENS').toBe('rgb(1, 2, 3) rgb(4, 5, 6) rgb(7, 8, 9)');
  await page.goto(`${FIXTURES}#/agency/${T1}/settings`);
  await page.getByRole('navigation', { name: 'Areas' }).getByRole('button', { name: /^Sessions/ }).click();
  const field = page.locator('[data-key="occurrence.late_alert_minutes"]').getByRole('spinbutton');
  await expect(field).toBeVisible();
  await page.locator('.layout').evaluate((e) => (e as HTMLElement).style.setProperty('--field-radius', '3px'));
  expect(await field.evaluate((e) => getComputedStyle(e).borderTopLeftRadius), "A FIELD'S CORNER IS THE FIELD TOKEN").toBe('3px');
});

test("a setting's own field reads the field's ground, as a field in a sentence does", async ({ page }) => {
  await open(page, FIXTURES, `#/agency/${T1}/settings`, 1280);
  await page.getByRole('navigation', { name: 'Areas' }).getByRole('button', { name: /^Matching/ }).click();
  await page.getByRole('button', { name: /^Show advanced settings/ }).click();
  const field = page.locator('[data-key="matching.proposals_max"] .control input');
  await expect(field).toBeVisible();
  await page.locator('.layout').evaluate((e) => (e as HTMLElement).style.setProperty('--field-background', 'rgb(9, 8, 7)'));
  expect(await field.evaluate((e) => getComputedStyle(e).backgroundColor), "A SETTING'S FIELD READS THE FIELD TOKEN'S GROUND").toBe('rgb(9, 8, 7)');
});
