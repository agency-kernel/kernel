// Table cells (Phase 1) on web and native: a column's second line (another field, muted) and icon (web draws registry
// icons; an unknown name draws nothing and the value stays). The props are set on a compiled page document.
import { test, expect } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const FIN = { tenant: 'brightpath', roles: 'finance', route: 'page.invoices' };
function withCells(page: any, icon: string) {
  return page.route('**/docs/**', async (route: any) => {
    const res = await route.fetch();
    const doc = await res.json();
    const find = (n: any): any => (n?.id === 'invoice_table' ? n : [...(n?.children ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children)].map(find).find(Boolean));
    const t = doc.kind === 'screen' ? find(doc.root) : null;
    if (t) t.props.columns = [{ field: 'payer', secondary: 'number', icon }, { field: 'amount', format: 'currency' }, 'status'];
    await route.fulfill({ response: res, json: doc });
  });
}

for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const) {
  test(`${kind}: a cell shows its second line under the value`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await withCells(page, 'receipt');
    noErrors(await open(page, url(base, FIN, client), kind === 'native'));
    const row = page.getByRole('row').filter({ hasText: 'Ravi Patel' }).first();
    await expect(row).toContainText('BP-1042');
    if (kind === 'web') await expect(row.locator('svg[data-icon="receipt"]')).toHaveCount(1);
  });

  test(`${kind}: an unknown cell icon draws nothing and keeps the value`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await withCells(page, 'no-such-icon');
    noErrors(await open(page, url(base, FIN, client), kind === 'native'));
    const row = page.getByRole('row').filter({ hasText: 'Ravi Patel' }).first();
    await expect(row).toContainText('BP-1042');
    await expect(row.locator('svg')).toHaveCount(0);
  });
}
