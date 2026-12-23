import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { FIXTURES, open, TENANT_PAGES } from './console.ts';

const T1 = '00000000-0000-4000-8000-00000000a001';

// The platform's words, which an agency's people do not use (owner, 22 Dec: plain words on every agency page)
const JARGON: Record<string, RegExp> = {
  en: /\b(packs?|tenants?|drafts?|shadow|tokens?|overlays?|ceilings?)\b/gi,
  fr: /\b(packs?|tenants?|locataires?|brouillons?|ombre|jetons?|surcouches?|plafonds?)\b/gi,
};
// a raw key (`occurrence.join_window_minutes`, `session_reminder`): only inside Details
const RAW_KEY = /\b[a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)+\b|\b[a-z][a-z0-9]*(_[a-z0-9]+)+\b/g;
// strings only the platform console shows (its agency list, its menu and title)
const PLATFORM_ONLY = /^(tenants\.|menu\.platform\.|console\.platform$)/;

for (const locale of ['en', 'fr'] as const) {
  test(`every agency string in ${locale} says it in plain words`, () => {
    const strings = JSON.parse(readFileSync(new URL(`../../console/src/i18n/${locale}.json`, import.meta.url), 'utf8')) as Record<string, string>;
    const found = Object.entries(strings)
      .filter(([k]) => !PLATFORM_ONLY.test(k))
      // a {hole} is filled with the page's data, not a word of the string
      .filter(([, v]) => new RegExp(JARGON[locale].source, 'i').test(v.replace(/\{\w+\}/g, '')))
      .map(([k, v]) => `${k}: ${v}`);
    expect(found).toEqual([]);
  });
}

/** The page's text a person reads at first sight: what is under Details is left out, so are words a person typed
 *  (a publish reason, a message's {placeholders}) and e-mail addresses. */
const visible = (page: Page) =>
  page.evaluate(() => {
    const main = document.querySelector('main')!.cloneNode(true) as HTMLElement;
    main.querySelectorAll('details, [data-typed], .fixture-banner').forEach((e) => e.remove());
    // a {placeholder} is what a person types into a message (bo-ux-message-page gives it plain names)
    return main.innerText.replace(/\S+@\S+/g, '').replace(/\{[a-z_]+\}/g, '');
  });

for (const locale of ['en', 'fr'] as const) {
  test(`agency pages in ${locale}: no platform word, no raw key outside Details`, async ({ page }) => {
    await page.addInitScript((k) => sessionStorage.setItem(k, JSON.stringify({
          'occurrence.join_window_minutes': 20,
          // rows the review page shows only when they are in the draft: a paused automation, a module turned off,
          // a number out of range, a colour too light to read
          'automations.paused': ['session_moved'],
          'modules.enabled': ['scheduling', 'roster', 'reporting'],
          'series.max_occurrences': 500,
          'theme:ref.color.neutral.900': '#fff0e0',
        })), `console.draft.${T1}`);
    await open(page, FIXTURES, `#/agency/${T1}/home`, 1280, `?locale=${locale}`);
    const found: Record<string, string[]> = {};
    // Screens and Terminology are lane BO-S's pages (their strings are theirs): not checked here
    for (const p of TENANT_PAGES.filter((x) => x !== 'screens' && x !== 'terminology')) {
      await page.evaluate((h) => (location.hash = h), `#/agency/${T1}/${p}`);
      await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
      await expect(page.locator('main p.muted[role="status"]')).toHaveCount(0);
      const text = await visible(page);
      const hits = [...new Set([...(text.match(JARGON[locale]) ?? []), ...(text.match(RAW_KEY) ?? [])])];
      if (hits.length) found[p] = hits;
    }
    expect(found).toEqual({});
  });
}
