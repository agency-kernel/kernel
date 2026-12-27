// Table cells (Phase 1) on web and native: a column's second line (another field, muted) and icon (an unknown name draws nothing and the value stays). The props are set on a compiled page document.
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
    await expect(row.locator(kind === 'web' ? 'svg[data-icon="receipt"]' : 'svg'), 'THE PHONE DRAWS THE ICON').toHaveCount(1);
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

// G-PCC-PW17 (pcc 185): a cell's lead icon keeps its size when the value beside it wraps. The icon was a flex item
// that could shrink, so a wrapping value squeezed it. The cell is narrowed by a test style so the value wraps on any
// width; the icon must keep the width it has on one line.
test('G-PCC-PW17 web: a cell icon keeps its size when the value beside it wraps', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await withCells(page, 'receipt');
  noErrors(await open(page, url(WEB, FIN, 'web-1'), false));
  const row = page.getByRole('row').filter({ hasText: 'Ravi Patel' }).first();
  const icon = row.locator('svg[data-icon="receipt"]');
  const value = row.locator('.cell-main > span').first();
  await expect(icon).toHaveCount(1);
  const oneLine = (await icon.boundingBox())!;
  await page.addStyleTag({ content: '.cell-main { width: 5ch; }' });
  await expect.poll(async () => (await value.boundingBox())!.height, 'the value wraps').toBeGreaterThan(oneLine.height * 1.5);
  const wrapped = (await icon.boundingBox())!;
  expect(wrapped.width, 'G-PCC-PW17: A CELL ICON KEEPS ITS WIDTH WHEN ITS VALUE WRAPS').toBeCloseTo(oneLine.width, 0);
  expect(wrapped.height, 'G-PCC-PW17: A CELL ICON KEEPS ITS HEIGHT WHEN ITS VALUE WRAPS').toBeCloseTo(oneLine.height, 0);
});
