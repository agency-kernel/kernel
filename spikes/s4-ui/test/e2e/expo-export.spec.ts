// The real Expo web export (Metro bundler, not the Vite harness) gives the same accessibility tree as the
// web renderer. Runs with EXPO_WEB=1 after `npm run export:expo-web`. The export is the router app (native/app/**,
// served under its base URL /app/native): the sign-in address's hash route becomes its path.
import { test, expect } from '@playwright/test';
import { a11yTree, noErrors, open, SCREENS, url, WEB } from './util.ts';

const EXPO = 'http://localhost:47303/app/native';
test.skip(!process.env.EXPO_WEB, 'needs EXPO_WEB=1 and the Metro export');

for (const s of SCREENS) {
  for (const w of [360, 1400]) {
    test(`expo export parity ${s.name} @${w}`, async ({ browser }) => {
      const trees: string[][] = [];
      for (const [base, native] of [[WEB, false], [EXPO, true]] as const) {
        const page = await browser.newPage({ viewport: { width: w, height: 900 } });
        noErrors(await open(page, url(base, s, 'native-1.4'), native));
        trees.push(await a11yTree(page));
        await page.close();
      }
      expect(trees[1]).toEqual(trees[0]);
    });
  }
}
