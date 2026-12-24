// G-PCC-PW18: on a phone a long page title no longer pushes the bell and the user menu to a row of their own: the title
// gives way beside them, cut with an ellipsis, its full text kept for the pointer.
// G-PCC-PW19: on a tablet the rail's group names are no longer cut: « Configuration » needed 95 px in a 79 px button.
// The chevron goes under the name, which breaks inside a long word rather than being cut. Keyboard and no sideways
// scroll checked; the wider sizes keep their own layouts (topbar-one-row.spec.ts, menu-groups.spec.ts).
import { expect, test } from '@playwright/test';
import { horizontalOverflow, noErrors, open, url, WEB } from './util.ts';

const CARER = { tenant: 'northwind-care', roles: 'carer', route: 'page.round' };
const LONG = 'Planning of the school holidays and the support sessions of every site for the whole year';

for (const width of [320, 375] as const)
  test(`G-PCC-PW18 web ${width}: a long title gives way beside the bell and the user menu`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    await page.route('**/docs/northwind-care/web-1/**/*.json', async (route) => {
      const res = await route.fetch();
      const doc = await res.json();
      await route.fulfill({ response: res, json: { ...doc, title: LONG } });
    });
    noErrors(await open(page, url(WEB, CARER, 'web-1'), false));
    const bar = page.getByRole('banner');
    const title = bar.getByRole('heading', { level: 1 });
    const bell = bar.getByRole('link', { name: /Inbox/ });
    const menu = bar.getByRole('button', { name: 'Account' });
    await expect(bell).toBeVisible();
    const t = (await title.boundingBox())!;
    for (const [name, c] of [['bell', bell], ['user menu', menu]] as const) {
      const b = (await c.boundingBox())!;
      expect(b.y, `G-PCC-PW18: THE ${name.toUpperCase()} STAYS ON THE TITLE ROW`).toBeLessThan(t.y + t.height);
      expect(b.x + b.width, `the ${name} stays inside the window`).toBeLessThanOrEqual(width);
    }
    expect(t.height, 'the title keeps one line').toBeLessThan(48);
    await expect(title).toHaveAttribute('title', LONG);
    // the bell still takes the keyboard
    await bell.focus();
    await expect(bell).toBeFocused();
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'no sideways scroll').toBeLessThanOrEqual(o.client);
  });

const PLANNER = { tenant: 'brightpath', roles: 'planner', route: 'page.planning' };

for (const [locale, label] of [['fr', 'Paramètres'], ['fr', 'Configuration'], ['en', 'Configuration']] as const)
  test(`G-PCC-PW19 web 768 ${locale}: the rail's group name « ${label} » is whole`, async ({ page }) => {
    await page.setViewportSize({ width: 768, height: 900 });
    await page.route('**/docs/brightpath/web-1/**/*.json', async (route) => {
      const res = await route.fetch();
      const doc = await res.json();
      const groups = doc.nav.groups.map((g: any) => (g.id === 'setup' ? { ...g, label } : g));
      await route.fulfill({ response: res, json: { ...doc, nav: { ...doc.nav, groups } } });
    });
    noErrors(await open(page, url(WEB, PLANNER, 'web-1', locale), false));
    const rail = page.locator('nav.nav-rail, .nav-rail').first();
    await expect(rail).toBeVisible();
    const button = rail.getByRole('button', { name: label });
    await expect(button).toBeVisible();
    const fit = await button.evaluate((b) => {
      const name = b.querySelector('.nav-group-name > span:last-child') as HTMLElement;
      return { button: b.clientWidth, scroll: b.scrollWidth, name: name.scrollWidth, room: name.clientWidth };
    });
    expect(fit.scroll, 'G-PCC-PW19: THE GROUP BUTTON HOLDS ITS NAME').toBeLessThanOrEqual(fit.button);
    expect(fit.name, 'G-PCC-PW19: THE GROUP NAME IS NOT CUT').toBeLessThanOrEqual(fit.room);
    // the disclosure still works by keyboard
    const before = await button.getAttribute('aria-expanded');
    await button.focus();
    await page.keyboard.press('Enter');
    await expect(button).toHaveAttribute('aria-expanded', before === 'true' ? 'false' : 'true');
    const o = await horizontalOverflow(page);
    expect(o.scroll, 'no sideways scroll').toBeLessThanOrEqual(o.client);
  });
