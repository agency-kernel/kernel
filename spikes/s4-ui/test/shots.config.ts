// Screenshots of the learner module against the real kernel API (same servers as the live tests).
// Run: `npx playwright test -c test/shots.config.ts`; images land in spikes/bo-learners/shots/.
import { defineConfig } from '@playwright/test';
import live from './live.config.ts';

export default defineConfig({
  ...live,
  testDir: './shots',
  outputDir: '../out/shots-results',
  reporter: [['list']],
  use: { ...live.use, viewport: { width: 1440, height: 900 }, deviceScaleFactor: 2 },
});
