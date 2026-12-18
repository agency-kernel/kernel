// G42 in the browser, web and native, on the mock door (brightpath): a `detail@1` route action reads the shown record
// as `row`, as a command action already did, so "Plan sessions" on a learner opens the planning page for that learner.
import { test, expect } from '@playwright/test';
import { NATIVE, noErrors, open, url, WEB } from './util.ts';

const LEARNER = { tenant: 'brightpath', roles: 'planner', route: 'page.learners', args: 'id=p2' };

function withRouteAction(page: any) {
  return page.route('**/docs/**', async (route: any) => {
    // the page may close while a document is still on its way (after the last assertion): nothing to patch then
    const res = await route.fetch().catch(() => null);
    const doc = res && (await res.json().catch(() => null));
    if (!res || !doc) return;
    const find = (n: any): any => (n?.id === 'detail' ? n : [...(n?.children ?? []), ...(n?.primary ?? []), ...(n?.secondary ?? []), ...(n?.tabs ?? []).flatMap((t: any) => t.children)].map(find).find(Boolean));
    const d = doc.kind === 'screen' ? find(doc.root) : null;
    if (d) d.actions = [{ kind: 'route', route: 'page.planning', args: { party: 'row.id' }, label: 'Plan sessions' }];
    await route.fulfill({ response: res, json: doc }).catch(() => {});
  });
}

for (const [kind, base, client] of [['web', WEB, 'web-1'], ['native', NATIVE, 'native-1.4']] as const) {
  test(`G42 ${kind}: a detail's route action reads the shown record`, async ({ page }) => {
    await page.setViewportSize({ width: 1400, height: 900 });
    await withRouteAction(page);
    noErrors(await open(page, url(base, LEARNER, client), kind === 'native'));
    await page.getByText('Plan sessions', { exact: true }).first().click();
    await expect.poll(() => decodeURIComponent(new URL(page.url()).hash), { message: `G42 ${kind}: ROUTE ACTION GETS THE ROW` }).toContain('party=p2');
  });
}
