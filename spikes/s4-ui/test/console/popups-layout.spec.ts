// Popups page layout (rev8 #255): the agency writes the titles, so no title may widen the page on a phone.
import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { LIVE, noSidewaysScroll, open } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';
const read = (f: string) => JSON.parse(readFileSync(new URL(`../../console/fixtures/${f}.json`, import.meta.url), 'utf8'));

for (const width of [390, 1280])
  test(`a title of 200 letters without a space breaks inside its button at ${width} px`, async ({ page }) => {
    const docs = read('popups');
    docs.draft.texts.en['welcome.title'] = 'W'.repeat(200);
    docs.live = structuredClone(docs.draft);
    await page.route('**/v1/settings/access**', (r) => r.fulfill({ json: read('settings-access') }));
    await page.route('**/v1/popups**', (r) => r.fulfill({ json: docs }));
    await open(page, LIVE, `#/agency/${T1}/popups`, width);
    await expect(page.getByRole('group', { name: 'Your popups' }).getByRole('button', { name: 'W'.repeat(200) })).toBeVisible();
    expect(await noSidewaysScroll(page), 'A LONG TITLE WIDENS THE PAGE').toBe(true);
  });
