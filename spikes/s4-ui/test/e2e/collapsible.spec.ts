// Collapsible detail sections (Phase 1) on web and native: a closed section shows only its heading until the reader
// unfolds it; a shown one folds. The props are set on a compiled page document.
import { test, expect } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const ME = { tenant: 'northwind-care', roles: 'carer', route: 'page.me' };

for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const) {
  test(`${kind}: a folded section unfolds on its heading, a shown one folds`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await page.route('**/docs/**', async (route: any) => {
      const res = await route.fetch();
      const doc = await res.json();
      const profile = doc.kind === 'screen' ? doc.root.children.find((n: any) => n.id === 'profile') : null;
      if (profile) {
        profile.props.sections[0].collapsed = false;
        profile.props.sections[1].collapsed = true;
      }
      await route.fulfill({ response: res, json: doc });
    });
    noErrors(await open(page, url(base, ME, client), kind === 'native'));
    // the shown section has its fields, the folded one only its heading
    await expect(page.getByText('Sam Rivera')).toBeVisible();
    await expect(page.getByText('31.5 h')).toBeHidden();
    const work = page.getByRole('region', { name: 'Work' });
    await work.getByText('Work').first().click();
    await expect(page.getByText('31.5 h')).toBeVisible();
    const contact = page.getByRole('region', { name: 'Contact' });
    await contact.getByText('Contact').first().click();
    await expect(page.getByText('Sam Rivera')).toBeHidden();
  });
}
