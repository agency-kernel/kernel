// On a phone the entries that do not fit in the bottom tabs open under "More", web and native: one under the other, every
// one of them inside the window or scrolled to. The example agencies have few pages, so the document gets more here.
import { expect, test } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const LONG = 'Messages, media and everything the families of this agency have sent since the start of the year';
const NAMES = [LONG, ...Array.from({ length: 13 }, (_, i) => `Entry ${i + 1}.`)];

for (const [kind, base] of [['web', WEB], ['native', NATIVE]] as const)
  for (const [width, height] of [[375, 800], [320, 320]])
    test(`${kind} ${width} x ${height}: every entry under "More" can be reached, one under the other`, async ({ page }) => {
      await page.route('**/docs/**/*.json', async (route) => {
        const doc = await (await route.fetch()).json();
        if (doc.nav?.items) doc.nav.more = NAMES.map((label, i) => ({ ...doc.nav.items[0], id: `more-${i}`, label }));
        return route.fulfill({ json: doc });
      });
      await page.setViewportSize({ width, height });
      noErrors(await open(page, url(base, { tenant: 'northwind-care', roles: 'coordinator', route: 'page.team' }, 'web-1'), kind === 'native'));
      const nav = page.getByRole('navigation', { name: 'Main' });
      await nav.getByRole('button', { name: 'More', exact: true }).click();
      const links = NAMES.map((name) => nav.getByRole('link', { name }));
      // as it opens: a column inside the window, whatever is still to be scrolled to
      const at = await Promise.all(links.map(async (l) => (await l.boundingBox())!));
      at.forEach((b, i) => {
        expect(b.x >= 0 && b.x + b.width <= width, `WIDER THAN THE WINDOW UNDER MORE: ${NAMES[i]}`).toBe(true);
        if (i) expect(b.y, `ONE UNDER THE OTHER: ${NAMES[i]}`).toBeGreaterThanOrEqual(at[i - 1].y + at[i - 1].height - 1);
      });
      for (const link of links) {
        await link.scrollIntoViewIfNeeded();
        const b = (await link.boundingBox())!;
        expect(b.y >= 0 && b.y + b.height <= height, `OUT OF REACH UNDER MORE, ${kind}: ${await link.textContent()}`).toBe(true);
        await link.click({ trial: true, timeout: 3000 });
      }
    });
