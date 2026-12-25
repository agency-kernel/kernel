// Browser tests of the learner module against the real kernel API (seeded throw-away database). Needs
// KERNEL_TEST_DB (a Postgres admin URL) and a built web renderer (`npm run compile && npm run build:web`).
import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: './live',
  outputDir: '../out/live-results',
  reporter: [['list'], ['json', { outputFile: '../out/live.json' }]],
  workers: 1,
  timeout: 60_000,
  use: {
    browserName: 'chromium',
    headless: true,
    baseURL: 'http://127.0.0.1:47311',
    // PW_CHROMIUM_PATH: a pre-installed headless shell, as in playwright.config.ts (cloud-test-env cte-2)
    launchOptions: process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {},
  },
  webServer: [
    {
      command: 'cargo run -q -p server --features testkit --example seeded -- spikes/s4-ui/test/live/seed.json crates/server/tests/seed/reports.json spikes/s4-ui/test/live/seed-closed.json spikes/s4-ui/out/seeded.json',
      cwd: '../../..',
      // the server also serves the product app of the tutoring fixture under /app/ (crates/server/src/ui.rs), as in
      // production: `npm run build:app -- --tenant oakridge-tutoring` first (test/live/app.spec.ts)
      env: { LISTEN: '127.0.0.1:8090', AP_UI_DIR: new URL('../out/app/oakridge-tutoring', import.meta.url).pathname },
      url: 'http://127.0.0.1:8090/v1/meta/learner',
      timeout: 300_000,
      reuseExistingServer: false,
    },
    { command: 'node test/live/serve.mjs', cwd: '..', url: 'http://127.0.0.1:47311/clients.json', reuseExistingServer: false },
  ],
});
