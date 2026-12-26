import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { LIVE, open } from '../console.ts';

// The Screens endpoints act in the agency the X-Tenant header names (review #109): a sign-in that may open several
// agencies reads and saves the one on screen, and a save of the agency left behind shows nothing under the next.
const T1 = '00000000-0000-4000-8000-00000000a001';
const T2 = '00000000-0000-4000-8000-00000000a002';
const json = (name: string) => JSON.parse(readFileSync(new URL(`../../../console/src/screens/fixtures/${name}.json`, import.meta.url), 'utf8'));

// one document per agency, `delay` ms before each save is answered; every request's method, path and X-Tenant
async function server(page: Page, delay = 0) {
  const docs: Record<string, ReturnType<typeof json>> = {};
  const seen: string[] = [];
  await page.route('**/v1/screen-overlays**', async (r) => {
    const t = r.request().headers()['x-tenant'] ?? '';
    const path = new URL(r.request().url()).pathname;
    seen.push(`${r.request().method()} ${path.split('/').pop()} ${t}`);
    const o = (docs[t] ??= json('screen-overlays'));
    if (path.endsWith('/screen-overlays')) return r.fulfill({ json: o });
    if (!path.endsWith('/draft')) return r.fulfill({ json: json('screen-route.learners') });
    const body = r.request().postDataJSON();
    await new Promise((d) => setTimeout(d, delay));
    Object.assign(o, { draft: body.draft, version: o.version + 1 });
    return r.fulfill({ json: o });
  });
  return { seen, terms: (t: string) => docs[t]?.draft.terms as Record<string, Record<string, { one?: string }>> | undefined };
}
const word = (page: Page) => page.locator('[data-term="session"]').getByLabel('Singular');
const name = async (page: Page, w: string) => {
  const s = page.locator('[data-term="session"]');
  await s.getByLabel('Singular').fill(w);
  await s.getByLabel('Plural').fill(`${w}s`);
  await s.getByLabel('Plural').blur();
};

test('every read and save of the screens names the agency on screen', async ({ page }) => {
  const srv = await server(page);
  for (const tab of ['screens', 'forms', 'filters', 'help']) {
    await open(page, LIVE, `#/agency/${T1}/${tab}`, 1280);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  }
  await open(page, LIVE, `#/agency/${T1}/terminology`, 1280);
  await name(page, 'lesson');
  await expect.poll(() => srv.seen.some((s) => s.startsWith('PUT'))).toBe(true);
  expect(srv.seen.length).toBeGreaterThan(4);
  expect(srv.seen.filter((s) => !s.endsWith(` ${T1}`)), 'screens: every read and save names the agency').toEqual([]);
});

test('a save of one agency that lands after moving to another shows nothing of it there', async ({ page }) => {
  const srv = await server(page, 800);
  await open(page, LIVE, `#/agency/${T1}/terminology`, 1280);
  await name(page, 'Only for A');
  await page.evaluate((h) => (location.hash = h), `#/agency/${T2}/terminology`);
  await expect.poll(() => JSON.stringify(srv.terms(T1) ?? {})).toContain('Only for A');
  await expect(word(page), "screens: an agency's late answer stays with it").toHaveValue('');
  expect(JSON.stringify(srv.terms(T2) ?? {})).not.toContain('Only for A');
});
