// G-PCB-3 on the web and native: a `range` column draws two numeric fields of the row as one value with its unit ("11–16 years"),
// a dash when both are empty; a list card whose meta names the column's field draws the same text.
import { test, expect } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const FIN = { tenant: 'brightpath', roles: 'finance', route: 'page.invoices' };
const find = (n: any): any => (n?.id === 'invoice_table' ? n : [...(n?.children ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children ?? [])].map(find).find(Boolean));
const AGES: Record<string, [unknown, unknown]> = { b1: [11, 16], b2: [null, null], b3: [7, null], b4: [3, 5] };

async function setUp(page: any, cards: boolean) {
  await page.route('**/docs/**', async (route: any) => {
    const res = await route.fetch();
    const doc = await res.json();
    const t = doc.kind === 'screen' ? find(doc.root) : null;
    if (t) {
      t.props.columns = ['number', { field: 'min_age', label: 'Ages', format: 'range', range: { to: 'max_age', unit: 'years' } }];
      if (cards) Object.assign(t.props, { collapse: 'cards', card: { title: 'number', meta: ['min_age'] } });
    }
    await route.fulfill({ response: res, json: doc });
  });
  await page.route('**/data/brightpath.json', async (route: any) => {
    const res = await route.fetch();
    const data = await res.json();
    for (const r of data.rows['q.invoices.list']) [r.min_age, r.max_age] = AGES[r.id] ?? [null, null];
    await route.fulfill({ response: res, json: data });
  });
}

test('web: a range column shows two fields as one value', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(page, false);
  noErrors(await open(page, url(WEB, FIN, 'web-1'), false));
  const row = (n: string) => page.locator('[data-node="invoice_table"]').getByRole('row').filter({ hasText: n });
  await expect(row('BP-1042').getByRole('cell').nth(1)).toHaveText('11–16 years');
  await expect(row('BP-1043').getByRole('cell').nth(1)).toHaveText('—');
  await expect(row('BP-1044').getByRole('cell').nth(1)).toHaveText('≥ 7 years');
});

test('web: a card meta naming the range column\'s field draws the range', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await setUp(page, true);
  noErrors(await open(page, url(WEB, FIN, 'web-1'), false));
  const card = page.locator('[data-node="invoice_table"] li.card').filter({ hasText: 'BP-1045' });
  await expect(card.locator('.meta')).toHaveText('3–5 years');
});

test('native: a range column shows two fields as one value', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await setUp(page, false);
  noErrors(await open(page, url(NATIVE, FIN, 'native-1.4'), true));
  const row = (n: string) => page.getByRole('row').filter({ hasText: n }).first();
  await expect(row('BP-1042'), 'G-PCB-3: the native cell reads both fields').toContainText('11–16 years');
  await expect(row('BP-1044')).toContainText('≥ 7 years');
});
