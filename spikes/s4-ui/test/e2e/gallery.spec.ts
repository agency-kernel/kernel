// The gallery (ds-components) in the browser, web and the native renderer: the same page files in the classic look
// and in Modern. A look may move and restyle; it hides nothing: every control a person can use in one is in the
// other. Then the states: under the pointer, pressed, running, refused, unusable, chosen; a dialog, a drawer, a menu.
import { test, expect, type Locator, type Page } from '@playwright/test';
import { LOOKS, PAGES } from '../gallery';
import { css, open } from './gallery-page';
import { NATIVE, WEB } from './util';

/** Every control and heading a person can reach, by role and name, in the order of the page. */
const inventory = (page: Page) =>
  page.evaluate(() => {
    const seen = (e: Element) => (e as HTMLElement).checkVisibility({ visibilityProperty: true });
    const name = (e: Element) => (e.getAttribute('aria-label') ?? (e as HTMLInputElement).labels?.[0]?.textContent ?? e.textContent ?? '').replace(/\s+/g, ' ').trim();
    const role = (e: Element) => e.getAttribute('role') ?? (e.tagName === 'INPUT' ? `input ${(e as HTMLInputElement).type}` : e.tagName.toLowerCase());
    return [...document.querySelectorAll('a[href], button, input, select, textarea, summary, h1, h2, h3, th, [role="heading"], [role="button"], [role="link"], [role="radio"], [role="tab"], [role="checkbox"], [role="columnheader"], [data-node], [data-testid^="node-"]')]
      .filter(seen)
      .map((e) => (e.hasAttribute('data-node') || /^node-/.test(e.getAttribute('data-testid') ?? '') ? `block ${e.getAttribute('data-node') ?? e.getAttribute('data-testid')}` : `${role(e)}: ${name(e)}`));
  });

/** The inventory once every read is answered and drawn: the same four times in a row, with no loading state left. */
async function settled(page: Page): Promise<string[]> {
  let last: string[] = [];
  for (let same = 0, turn = 0; same < 4 && turn < 80; turn++) {
    const next = await inventory(page);
    const busy = await page.locator('[data-state="loading"], [role="progressbar"]:not([aria-valuenow])').count();
    same = !busy && next.length > 0 && JSON.stringify(next) === JSON.stringify(last) ? same + 1 : 0;
    last = next;
    await new Promise((ok) => setTimeout(ok, 300));
  }
  return last;
}

for (const [kind, base] of [['web', WEB], ['native', NATIVE]] as const)
  for (const width of [1400, 390])
    test(`${kind} ${width}: Modern shows every control the classic look shows, on every page`, async ({ browser }) => {
      test.setTimeout(240_000);
      for (const at of PAGES) {
        const [was, now] = await Promise.all(
          LOOKS.map(async (look) => {
            const page = await (await browser.newContext({ serviceWorkers: 'block' })).newPage();
            expect(await open(page, base, { look, at, width })).toEqual([]);
            const list = await settled(page);
            const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
            await page.context().close();
            return { list, wide };
          }),
        );
        expect(was.list, `the page is drawn: ${at}`).toContainEqual(expect.stringContaining('block '));
        expect(now.list, `NOTHING IS LOST IN MODERN: ${kind} ${width} ${at}`).toEqual(was.list);
        expect(now.wide, `no sideways scroll: ${at}`).toBeLessThanOrEqual(Math.max(0, was.wide));
      }
    });

test('web: a control answers the pointer in Modern, and draws as before in the classic look', async ({ page }) => {
  await open(page, WEB, { look: 'modern' });
  const btn = page.getByRole('button', { name: 'Archive all' }).or(page.getByRole('button', { name: 'Main action' })).first();
  const plain = page.locator('.btn:not(.primary):visible:not([disabled]):not([aria-disabled="true"])').first();
  expect(await css(plain, 'background-image')).toBe('none');
  await plain.hover();
  expect(await css(plain, 'background-image'), 'A CONTROL ANSWERS THE POINTER').toContain('rgba(23, 20, 19, 0.06)');
  await page.mouse.down();
  expect(await css(plain, 'background-image'), 'A CONTROL ANSWERS A PRESS').toContain('rgba(23, 20, 19, 0.12)');
  await page.mouse.move(0, 0);
  await page.mouse.up();
  await expect(btn).toBeVisible();
  const tab = page.getByRole('tab', { selected: false }).first();
  await tab.hover();
  expect(await css(tab, 'background-image'), 'a tab answers the pointer').toContain('0.06');
  const search = page.getByRole('searchbox').first();
  const rest = await css(search, 'border-top-color');
  await search.hover();
  await expect.poll(() => css(search, 'border-top-color'), { message: 'a field answers the pointer' }).not.toBe(rest);
  await search.focus();
  await page.keyboard.press('Shift+Tab');
  const at = page.locator(':focus-visible');
  expect(await css(at, 'outline-style'), 'the keyboard sees where it is').not.toBe('none');
});

test('web: nothing lights up under the pointer in the classic look, nor on a control that cannot be used', async ({ page }) => {
  await open(page, WEB, { look: 'classic' });
  const plain = page.locator('.btn:not(.primary):visible').first();
  await plain.hover();
  expect(await css(plain, 'background-image'), 'THE CLASSIC LOOK STAYS').toMatch(/none|rgba\(0, 0, 0, 0\), rgba\(0, 0, 0, 0\)/);
  await open(page, WEB, { look: 'modern' });
  await plain.hover();
  expect(await css(plain, 'background-image'), 'this is Modern').toContain('0.06');
  await plain.evaluate((e) => e.setAttribute('aria-disabled', 'true'));
  await plain.hover({ force: true });
  expect(await css(plain, 'background-image'), 'AN UNUSABLE CONTROL DOES NOT ANSWER').toBe('none');
});

/** The create form with what it needs, ready to save. */
async function fill(form: Locator) {
  await form.getByLabel('Last name').fill('Benali');
  await form.getByLabel('First name').fill('Amina');
  await form.getByRole('radio').first().click();
  await form.getByLabel('Mode').selectOption('remote');
  const save = form.locator('button[type="submit"]');
  await expect(save).toBeEnabled();
  return save;
}

test('web: a save on its way shows a ring on its button in Modern; none in the classic look', async ({ page }) => {
  for (const look of LOOKS) {
    await open(page, WEB, { look });
    let done = () => {};
    const gate = new Promise<void>((ok) => (done = ok));
    await page.route('**/v1/records/learner*', async (route) => (route.request().method() === 'POST' && !route.request().url().includes('dry_run') ? (await gate, route.fallback()) : route.fallback()));
    const save = await fill(page.locator('form[data-node="form"]'));
    expect(await save.getAttribute('aria-busy')).toBeNull();
    await save.click();
    await expect(save, 'A RUNNING SAVE SAYS SO').toHaveAttribute('aria-busy', 'true');
    expect(await save.evaluate((e) => getComputedStyle(e, '::before').width), look).toBe(look === 'modern' ? '16px' : '0px');
    done();
    await expect(save, 'THE RING ENDS WITH THE SAVE').not.toHaveAttribute('aria-busy');
  }
});

test('web: the drawer, the question before a danger and the pressed choice take the look', async ({ page }) => {
  await open(page, WEB, { look: 'modern' });
  const three = page.locator('.segmented [role="radio"]');
  await three.nth(1).click();
  await expect(three.nth(1)).toHaveAttribute('aria-checked', 'true');
  expect(await css(three.nth(1), 'background-color'), 'the chosen option stands out').not.toBe(await css(page.locator('.segmented').first(), 'background-color'));
  await page.getByRole('button', { name: 'Danger' }).click();
  const ask = page.getByRole('alertdialog');
  await expect(ask).toBeVisible();
  expect([await css(ask, 'border-top-left-radius'), await css(ask, 'padding-top')]).toEqual(['18px', '24px']);
  await page.keyboard.press('Escape');
  await page.getByText('Open the drawer').first().click();
  const drawer = page.getByRole('dialog', { name: 'A record' });
  await expect(drawer.getByText('Archive this one')).toBeVisible();
  expect([await css(drawer, 'border-top-left-radius'), await css(drawer, 'border-top-right-radius')]).toEqual(['20px', '0px']);
});

/** One of each control the state colours are for, on its own over the page: [its element, inside, chosen by, unusable by]. */
const ANSWERS: [html: string, chosen?: string][] = [
  ['<button class="btn">x</button>', 'aria-pressed="true"'], ['<button class="nav-link">x</button>', 'aria-current="page"'],
  ['<div class="tablist"><button role="tab">x</button></div>', 'aria-selected="true"'], ['<button class="th-sort">x</button>'],
  ['<div class="radios"><button role="radio">x</button></div>', 'aria-checked="true"'], ['<div class="seg"><button>x</button></div>', 'aria-pressed="true"'],
  ['<div class="segmented"><button role="radio">x</button></div>', 'aria-checked="true"'], ['<button class="mode-option">x</button>', 'aria-current="page"'],
  ['<button class="chooser-option">x</button>', 'aria-pressed="true"'], ['<div class="user-menu-list"><button>x</button></div>'], ['<button class="cal-open-day">x</button>'],
];
test('web: every kind of control answers the pointer, none that is chosen or cannot be used', async ({ page }) => {
  await open(page, WEB, { look: 'modern' });
  const lit = async (html: string) => {
    await page.evaluate((h) => {
      document.querySelector('#probe')?.remove();
      document.querySelector('.app')!.insertAdjacentHTML('beforeend', `<div id="probe" style="position:fixed;top:0;left:0;z-index:99;padding:20px">${h}</div>`);
    }, html);
    const b = page.locator('#probe button');
    await b.hover({ force: true });
    return css(b, 'background-image');
  };
  for (const [html, chosen] of ANSWERS) {
    expect(await lit(html), `EVERY KIND ANSWERS THE POINTER: ${html}`).toContain('0.06');
    for (const off of ['disabled', 'aria-disabled="true"', ...(chosen ? [chosen] : [])]) expect(await lit(html.replace('<button', `<button ${off}`)), `A CHOSEN OR UNUSABLE CONTROL STAYS STILL: ${off} ${html}`).not.toContain('0.06');
  }
});

test('web: a field that is refused or cannot be written keeps its edge under the pointer; a ring stands still on request; pills take their tone', async ({ page }) => {
  await open(page, WEB, { look: 'modern' });
  const field = page.locator('form[data-node="form"]').getByLabel('Last name');
  const edge = () => css(field, 'border-top-color');
  for (const [attr, value] of [['disabled', ''], ['readonly', ''], ['aria-invalid', 'true']]) {
    await page.mouse.move(0, 0);
    await field.evaluate((e, [a, v]) => e.setAttribute(a, v), [attr, value]);
    await page.waitForTimeout(300);
    const rest = await edge();
    await field.hover({ force: true });
    await page.waitForTimeout(300);
    expect(await edge(), `A FIELD THAT CANNOT ANSWER STAYS STILL: ${attr}`).toBe(rest);
    await field.evaluate((e, a) => e.removeAttribute(a), attr);
  }
  const save = page.locator('.btn').first();
  await save.evaluate((e) => e.setAttribute('aria-busy', 'true'));
  const turning = () => save.evaluate((e) => getComputedStyle(e, '::before').animationName);
  expect(await turning()).not.toBe('none');
  await page.emulateMedia({ reducedMotion: 'reduce' });
  expect(await turning(), 'THE RING STANDS STILL ON REQUEST').toBe('none');
  const fills = await page.evaluate(() => ['success', 'warning', 'danger', 'info', 'neutral'].map((tone) => {
    document.querySelector('.app')!.insertAdjacentHTML('beforeend', `<span class="badge pill" data-tone="${tone}" id="t-${tone}">x</span>`);
    return getComputedStyle(document.querySelector(`#t-${tone}`)!).backgroundColor;
  }));
  expect(new Set(fills).size, `EACH TONE HAS ITS FILL: ${fills}`).toBe(5);
});

test('web: two saves on their way: the ring ends with the last', async ({ page }) => {
  await open(page, WEB, { look: 'modern' });
  const gates: (() => void)[] = [];
  await page.route('**/v1/records/learner*', async (route) => (route.request().method() === 'POST' && !route.request().url().includes('dry_run') ? (await new Promise<void>((ok) => gates.push(ok)), route.fallback()) : route.fallback()));
  const save = await fill(page.locator('form[data-node="form"]'));
  await save.click();
  await save.click();
  await expect.poll(() => gates.length).toBe(2);
  gates[0]();
  await page.waitForTimeout(400);
  await expect(save, 'THE RING WAITS FOR THE LAST SAVE').toHaveAttribute('aria-busy', 'true');
  gates[1]();
  await expect(save).not.toHaveAttribute('aria-busy');
});

test('native: a press, a running save, a filled pill and a popup take the look', async ({ page }) => {
  const popup = { id: 'p', revision: 1, as: 'dialog', blocking: false, title: 'News', text: 'Read this', params: {}, actions: [], snooze: false };
  await open(page, NATIVE, { look: 'modern', popup });
  const dialog = page.getByRole('dialog').or(page.getByRole('alertdialog')).first();
  await expect(dialog).toBeVisible();
  const boxes = await dialog.evaluate((e) => [e, ...e.querySelectorAll('*')].map((x) => [getComputedStyle(x).borderTopLeftRadius, getComputedStyle(x).paddingTop]));
  expect([boxes.some((b) => b[0] === '18px'), boxes.some((b) => b[1] === '24px')], 'A NATIVE POPUP TAKES THE LOOK').toEqual([true, true]);
  await open(page, NATIVE, { look: 'modern' });
  const plain = page.getByTestId('state-fill');
  for (const [what, l] of [['button', page.getByRole('button', { name: 'Danger' })], ['tab', page.getByRole('tab', { selected: false }).first()], ['choice', page.locator('[role="radiogroup"] [role="radio"][aria-checked="false"]').first()]] as const) {
    await page.mouse.move(0, 0);
    await expect(plain).toHaveCount(0);
    await l.hover();
    await expect(plain.first(), `A NATIVE CONTROL ANSWERS: ${what}`).toBeAttached();
  }
  const active = page.getByText('Active', { exact: true });
  await expect(active.first()).toBeAttached();
  const fills = await active.evaluateAll((all) => all.map((e) => getComputedStyle(e.parentElement!).borderTopLeftRadius));
  expect(new Set(fills), 'EVERY NATIVE PILL IS FILLED').toEqual(new Set(['7px']));
  let done = () => {};
  const gate = new Promise<void>((ok) => (done = ok));
  await page.route('**/v1/records/learner*', async (route) => (route.request().method() === 'POST' && !route.request().url().includes('dry_run') ? (await gate, route.fallback()) : route.fallback()));
  await page.getByRole('textbox', { name: 'Last name' }).first().fill('Benali');
  await page.getByRole('textbox', { name: 'First name' }).first().fill('Amina');
  const save = page.getByTestId('node-form').getByRole('button').last();
  await save.click();
  await expect(save, 'A RUNNING SAVE SAYS SO ON NATIVE').toHaveAttribute('aria-busy', 'true');
  await expect(save.getByRole('progressbar')).toBeVisible();
  done();
  await expect(save).not.toHaveAttribute('aria-busy');
});
