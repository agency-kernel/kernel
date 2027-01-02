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

/** What Modern adds to a list (ds-lists): the button of a row's menu, whose items are counted. */
const OWN_TO_MODERN = /^button: Actions: .*$/;
/** Every row's actions that stand in its one menu, opened one after the other. */
async function menuItems(page: Page): Promise<string[]> {
  const out: string[] = [];
  for (const b of await page.locator('.row-more[data-one] > button').all()) {
    await b.click();
    out.push(...(await page.locator('.row-more-menu[data-one] :is(button, a)').evaluateAll((all) => all.map((e) => `${e.tagName.toLowerCase()}: ${e.textContent!.trim()}`))));
    await page.keyboard.press('Escape');
  }
  return out;
}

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
            const list = (await settled(page)).filter((x) => !OWN_TO_MODERN.test(x));
            list.push(...(await menuItems(page)));
            const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
            await page.context().close();
            return { list, wide };
          }),
        );
        expect(was.list, `the page is drawn: ${at}`).toContainEqual(expect.stringContaining('block '));
        // the shell's own controls stand elsewhere in Modern (ds-nav): the same controls, each as often, in any order
        // on native a list near its end reads on by itself: where a look puts that end decides whether "Show more" is
        // still there (its own tests: phone-list.spec.ts)
        const inOrder = (l: string[]) => l.filter((c) => kind === 'web' || c !== 'button: Show more').sort();
        expect(inOrder(now.list), `NOTHING IS LOST IN MODERN: ${kind} ${width} ${at}`).toEqual(inOrder(was.list));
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
  for (const [what, l] of [['button', page.getByRole('button', { name: 'Danger' })], ['tab', page.getByRole('tab', { selected: false }).first()], ['choice', page.getByRole('main').locator('[role="radiogroup"] [role="radio"][aria-checked="false"]').first()]] as const) {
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
for (const [kind, base] of [['web', WEB], ['native', NATIVE]] as const)
  for (const width of [1400, 1000, 390])
    test(`${kind} ${width}: in Modern every page has its title in the same place`, async ({ page }) => {
      const at: { x: number; y: number }[] = [];
      for (const id of [PAGES[0], PAGES[1]] as const) {
        await open(page, base, { look: 'modern', at: id, width });
        const h = page.getByRole('heading', { level: 1 }).first();
        const b = (await h.boundingBox())!;
        // from the page's icon where it has one: the web's stands inside the heading, the phone app's beside it
        const icon = kind === 'native' ? await h.evaluate((e) => e.previousElementSibling?.matches('svg') && e.previousElementSibling.getBoundingClientRect().x) : null;
        at.push({ x: Math.round(icon || b.x), y: Math.round(b.y) });
      }
      // the first opens with its own page-header, the second with the shell's title
      expect(at[0], 'THE TITLE STAYS IN ITS PLACE').toEqual(at[1]);
    });

/** What the shell offers besides the menu: found by name, wherever a look puts it. */
for (const [kind, base] of [['web', WEB], ['native', NATIVE]] as const)
  test(`${kind}: in Modern the shell's controls stay in sight at the foot of the side menu, and a phone keeps its bar`, async ({ page }) => {
    await open(page, base, { look: 'modern' });
    const nav = page.getByRole('navigation', { name: 'Main' });
    const last = kind === 'web' ? nav.getByRole('button', { name: 'My account' }).or(nav.locator('.user-menu button')).first() : nav.getByTestId('sign-out');
    await page.evaluate(() => scrollTo(0, document.documentElement.scrollHeight));
    for (const l of [nav.getByRole('button', { name: 'New learner' }), last]) await expect(l, 'THE CONTROLS STAY IN SIGHT').toBeInViewport({ ratio: 1 });
    // a low window: the entries scroll, the controls stay
    await page.setViewportSize({ width: 1400, height: 420 });
    await expect(last, 'THE CONTROLS STAY IN SIGHT').toBeInViewport({ ratio: 1 });
    const settings = nav.getByText('Settings', { exact: true });
    await settings.scrollIntoViewIfNeeded();
    await expect(settings, 'EVERY ENTRY CAN BE REACHED').toBeInViewport();
    if (kind === 'web') {
      await last.click();
      await nav.getByText('Sign out').scrollIntoViewIfNeeded();
      await expect(nav.getByText('Sign out'), 'the list opens upwards, inside the window').toBeInViewport({ ratio: 1 });
    }
    await open(page, base, { look: 'modern', width: 390 });
    await expect(nav.locator('.user-menu, [data-testid="sign-out"]')).toHaveCount(0);
    await expect(nav.getByText('More', { exact: true })).toBeVisible();
  });

/** Clickable: in the window (after a scroll) and with nothing over it. */
const reach = (l: Locator, why: string) => l.click({ trial: true, timeout: 4000 }).catch((e) => { throw new Error(`${why}: ${String(e).slice(0, 600)}`); });
/** Nothing is drawn over any part of it: looked at in a grid of points. */
const uncovered = async (l: Locator, why: string) => {
  await l.scrollIntoViewIfNeeded();
  const over = await l.evaluate((e) => {
    const b = e.getBoundingClientRect();
    const seen: string[] = [];
    for (let x = 1; x < 20; x++) for (let y = 1; y < 20; y++) {
      const top = document.elementFromPoint(b.left + (b.width * x) / 20, b.top + (b.height * y) / 20);
      if (top && !e.contains(top)) seen.push(`${top.tagName} ${top.getAttribute('class')}`);
    }
    return [...new Set(seen)];
  });
  expect(over, why).toEqual([]);
};
for (const [width, height] of [[1400, 900], [1400, 420], [700, 700], [700, 500], [700, 420]] as const)
  test(`web ${width} by ${height}: in Modern nothing of the page covers the side menu's lists or the search, and every entry is within reach`, async ({ page }) => {
    await open(page, WEB, { look: 'modern', at: 'page.figures', width });
    await page.setViewportSize({ width, height });
    const nav = page.getByRole('navigation', { name: 'Main' });
    const over = await nav.evaluate((n) => [...n.querySelectorAll('.nav-controls *:not(.user-menu-name *), .row-actions *')].filter((e) => e.getBoundingClientRect().right > n.getBoundingClientRect().right + 1).map((e) => e.className));
    expect(over, `THE CONTROLS STAY INSIDE THE MENU at ${width}`).toEqual([]);
    expect(await nav.locator('.nav-entries').evaluate((e) => e.clientHeight), 'ROOM FOR THE ENTRIES').toBeGreaterThan(170); // four entries, the others scrolled to
    for (const l of await nav.locator('.nav-entries a').all()) if (await l.isVisible()) await reach(l, 'EVERY ENTRY IS WITHIN REACH');
    await expect(nav.locator('.user-menu > button'), 'the person is named').toHaveAccessibleName(/^Alexandra Konstantinopoulou-Vandenberghe, Regional coordinator/);
    await nav.locator('.user-menu > button').click();
    const list = nav.locator('.user-menu-list');
    expect(await list.locator('[role^="menuitem"]').count(), 'more than a low window holds').toBeGreaterThan(8);
    expect(await list.evaluate((e) => e.getBoundingClientRect().top + (getComputedStyle(e.closest('nav')!).position === 'static' ? scrollY : 0)), 'THE ACCOUNT LIST STARTS INSIDE THE WINDOW').toBeGreaterThanOrEqual(0);
    await uncovered(list, 'THE ACCOUNT LIST IS OVER THE PAGE');
    for (const l of await nav.locator('.user-menu-list').locator('button, a').all()) await reach(l, 'THE ACCOUNT LIST IS OVER THE PAGE');
    await page.keyboard.press('Escape');
    await nav.locator('.search-open').click();
    await uncovered(page.locator('.search-dialog'), 'THE SEARCH IS OVER THE PAGE');
    for (const l of await page.locator('.search-hit').all()) await reach(l, 'THE SEARCH IS OVER THE PAGE');
  });

test('native: a low rail lets every entry and control be reached', async ({ page }) => {
  await open(page, NATIVE, { look: 'modern', width: 700 });
  await page.setViewportSize({ width: 700, height: 420 });
  const nav = page.getByRole('navigation', { name: 'Main' });
  for (const l of await nav.getByRole('link').all()) if (await l.isVisible()) await reach(l, 'EVERY ENTRY IS WITHIN REACH');
  await reach(nav.getByTestId('sign-out'), 'SIGN OUT IS WITHIN REACH');
  expect(await nav.getByTestId('sign-out').evaluate((e) => { let p = e.parentElement; while (p && !/auto|scroll/.test(getComputedStyle(p).overflowY)) p = p.parentElement; return !!p?.querySelector('a'); }), 'A LOW RAIL SCROLLS AS ONE').toBe(true);
});

test('native: More is readable in the dark', async ({ page }) => {
  await open(page, NATIVE, { look: 'modern', width: 390, scheme: 'dark' });
  const more = page.getByRole('navigation', { name: 'Main' }).getByText('More', { exact: true });
  const other = page.getByRole('navigation', { name: 'Main' }).getByText('Filters', { exact: true });
  await expect(more).toBeVisible();
  expect(await css(more, 'color'), 'MORE IS READABLE IN THE DARK').toBe(await css(other.locator('xpath=..'), 'color'));
});

for (const [width, height] of [[1400, 900], [1400, 420], [700, 900], [700, 420], [390, 900]] as const)
  test(`native ${width} by ${height}: in Modern every control of the shell is in reach, inside the menu`, async ({ page }) => {
    await open(page, NATIVE, { look: 'modern', at: 'page.figures', width });
    await page.setViewportSize({ width, height });
    const nav = page.getByRole('navigation', { name: 'Main' });
    const why = `EVERY CONTROL OF THE PHONE APP STAYS IN REACH at ${width}`;
    const all = [page.getByRole('radio', { name: 'Français' }), page.getByRole('navigation', { name: 'Mode' }).getByRole('link', { name: 'Teaching' }), page.getByTestId('sign-out'), page.getByRole('button', { name: 'New learner' }).first()];
    for (const l of all) {
      await reach(l, why);
      const [box, menu] = [(await l.boundingBox())!, (await nav.boundingBox())!];
      if (width > 390) expect(box.x + box.width, why).toBeLessThanOrEqual(menu.x + menu.width);
    }
    if (width > 390) return;
    const [controls, title] = [await page.getByTestId('sign-out').elementHandle(), page.getByRole('heading', { level: 1 }).first()];
    expect(await title.evaluate((t, c) => !!(c!.compareDocumentPosition(t) & Node.DOCUMENT_POSITION_FOLLOWING), controls), 'THE TITLE IS DRAWN AFTER THE CONTROLS').toBe(true);
    await expect(nav).toBeVisible();
  });

test('native: the bar, the current tab and the entries take the look', async ({ page }) => {
  // colours of their own, so that no other token gives the same answer (the classic look: Modern reads no agency's values)
  await open(page, NATIVE, { look: 'classic', width: 390, change: (f) => (f.theme.set = { ...f.theme.set, 'nav.tab.background': '#102030', 'nav.tab.mark': '#405060' }) });
  const nav = page.getByRole('navigation', { name: 'Main' });
  expect(await css(nav, 'background-color'), 'THE MENU TAKES THE LOOK ON NATIVE: the bar').toBe('rgb(16, 32, 48)');
  expect(await css(nav.locator('[aria-current="page"] [data-testid^="nav-icon-"]').first(), 'background-color'), 'THE MENU TAKES THE LOOK ON NATIVE: the current tab').toBe('rgb(64, 80, 96)');
  await open(page, NATIVE, { look: 'modern' });
  expect(await css(nav.getByRole('link').first(), 'justify-content'), 'THE MENU TAKES THE LOOK ON NATIVE: entries at the start').not.toBe('center');
});
