// (b) the web renderer and the Expo renderer (react-native-web build) expose the same accessibility tree
// (roles + names + states) for the same screen document.
import { test, expect } from '@playwright/test';
import { writeFileSync, mkdirSync } from 'node:fs';
import { a11yTree, NATIVE, noErrors, open, SCREENS, url, WEB } from './util.ts';

for (const s of SCREENS) {
  for (const w of [360, 1000, 1400]) {
    test(`(b) a11y parity ${s.name} @${w}`, async ({ browser }) => {
      const trees: string[][] = [];
      for (const [base, native] of [[WEB, false], [NATIVE, true]] as const) {
        const page = await browser.newPage({ viewport: { width: w, height: 900 } });
        noErrors(await open(page, url(base, s, 'native-1.4'), native));
        trees.push(await a11yTree(page));
        mkdirSync('out/a11y', { recursive: true });
        writeFileSync(`out/a11y/${s.name}-${w}.${native ? 'native' : 'web'}.raw.txt`, await page.locator('body').ariaSnapshot());
        await page.close();
      }
      mkdirSync('out/a11y', { recursive: true });
      writeFileSync(`out/a11y/${s.name}-${w}.web.txt`, trees[0].join('\n'));
      writeFileSync(`out/a11y/${s.name}-${w}.native.txt`, trees[1].join('\n'));
      expect(trees[0].length).toBeGreaterThan(10);
      expect(trees[1]).toEqual(trees[0]);
    });
  }
}
