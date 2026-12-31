import { expect, test, type Page } from '@playwright/test';
import { LIVE, open } from './console.ts';

// RULE-SES-036: a value that must stay below another's (`below` in the registry). The server refuses a draft that
// leaves it at or above the other with `config.order` (crates/kernel/src/config_member.rs); the page says so on the
// card of the key it names, with the other's label, never as a bare code.
const FIRST = 'reminder.signup_first_minutes';
const SECOND = 'reminder.signup_second_minutes';
const int = (key: string, label: string, value: number, order: number) => ({
  key, type: 'int', label, secret: false, confirm: false, pairs: false, value, source: 'platform', default: value,
  levels: { platform: null, pack: null, targeted: [], tenant: null }, ceiling: null, min: 5, max: 20160, options: [],
  can_edit: true, org_unit_overrides: 0, group: { id: 'messaging', label: 'Messages', order: 1 }, order, risk: 'low',
  help: null, level: 'simple', sentence: null, effect: null, words: null, unit: 'minutes',
});

async function serve(page: Page) {
  const values: Record<string, number> = { [FIRST]: 1440, [SECOND]: 60 };
  await page.route('**/v1/settings/explain*', (r) =>
    r.fulfill({ json: { version: 3, items: [int(FIRST, 'First reminder', 1440, 1), int(SECOND, 'Second reminder', 60, 2)] } }),
  );
  await page.route('**/v1/settings/draft*', async (r) => {
    if (r.request().method() === 'GET') return r.fulfill({ json: { draft: null, version: 3 } });
    const changes = r.request().postDataJSON()?.changes ?? {};
    const after = { ...values, ...changes };
    if (after[SECOND] >= after[FIRST])
      return r.fulfill({ status: 422, json: { code: 'config.order', status: 422, params: { key: SECOND, above: FIRST, value: after[SECOND], limit: after[FIRST] } } });
    return r.fulfill({ json: {} });
  });
  await open(page, LIVE, '#/agency/a-1/settings', 1280);
}

test('a value refused for its order is said on its own card, with the other setting by name', async ({ page }) => {
  await serve(page);
  const second = page.locator(`[data-key="${SECOND}"]`);
  await second.getByRole('spinbutton').fill('1440');
  await second.getByRole('spinbutton').blur();
  await expect(second.getByRole('alert'), 'THE ORDER REFUSAL IS SAID ON THE CARD OF THE KEY IT NAMES').toHaveText('Must be less than 1440, the value of “First reminder”.');
  await expect(page.locator('[data-state="read-only"]'), 'NOT ALSO AS A BARE CODE ABOVE THE PAGE').toHaveCount(0);
  await expect(page.locator(`[data-key="${FIRST}"]`).getByRole('alert')).toHaveCount(0);
});
