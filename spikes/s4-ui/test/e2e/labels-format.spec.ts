// G-PCA-8 on the web: a column holding a list of references (`[{id, label}]`, the kernel's `list_labels`) in the
// `labels` format draws one chip per item, in order, a dash for an item the reader may not see, with the registry's
// text as the list's accessible name; the same column without a format reads the labels as text, never as commas.
import { test, expect } from '@playwright/test';
import { noErrors, open, url, WEB } from './util.ts';

const FIN = { tenant: 'brightpath', roles: 'finance', route: 'page.invoices' };
const find = (n: any): any => (n?.id === 'invoice_table' ? n : [...(n?.children ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children ?? [])].map(find).find(Boolean));

test('web: a labels column draws chips, a plain one reads the labels', async ({ page }) => {
  await page.setViewportSize({ width: 1400, height: 900 });
  await page.route('**/docs/**', async (route) => {
    const res = await route.fetch();
    const doc = await res.json();
    const t = doc.kind === 'screen' ? find(doc.root) : null;
    if (t) t.props.columns = ['number', { field: 'subject_labels', label: 'Subjects', format: 'labels' }, { field: 'level_labels', label: 'Levels' }];
    await route.fulfill({ response: res, json: doc });
  });
  await page.route('**/data/brightpath.json', async (route) => {
    const res = await route.fetch();
    const data = await res.json();
    const items: Record<string, unknown> = { b1: [{ id: 'a1', label: 'Maths' }, { id: 'b2', label: null }, { id: 'c3', label: 'Physics' }], b2: [], b3: null };
    for (const r of data.rows['q.invoices.list']) {
      r.subject_labels = items[r.id];
      r.level_labels = items[r.id];
    }
    await route.fulfill({ response: res, json: data });
  });
  noErrors(await open(page, url(WEB, FIN, 'web-1'), false));
  const table = page.locator('[data-node="invoice_table"]');
  const row = (n: string) => table.getByRole('row').filter({ hasText: n });

  const chips = row('BP-1042').locator('.chips');
  await expect(chips).toHaveAccessibleName('Maths, —, Physics');
  expect(await chips.locator('.pill').allTextContents()).toEqual(['Maths', '—', 'Physics']);
  // the plain column reads the labels too
  await expect(row('BP-1042').getByRole('cell').nth(2)).toHaveText('Maths, —, Physics');
  // an empty list and no list are a dash, no chips
  await expect(row('BP-1043').locator('.chips')).toHaveCount(0);
  await expect(row('BP-1043').getByRole('cell').nth(1)).toHaveText('—');
  await expect(row('BP-1044').getByRole('cell').nth(1)).toHaveText('—');
});
