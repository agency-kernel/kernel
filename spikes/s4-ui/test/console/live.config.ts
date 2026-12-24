// The console against the real kernel API: a seeded throw-away database (test/console/live/seed.json, its steps go
// through the real routes), the product build (`npm run build` in console/), no fixture. Needs KERNEL_TEST_DB (a
// Postgres admin URL): `eval "$(tools/cloud-test/setup.sh pg ui)"`. Run from console/:
// `npx playwright test -c ../test/console/live.config.ts`.
import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: './live',
  outputDir: '../../out/console-live-results',
  reporter: [['list']],
  workers: 1,
  timeout: 60_000,
  use: {
    browserName: 'chromium',
    headless: true,
    baseURL: 'http://127.0.0.1:47321',
    launchOptions: process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {},
  },
  webServer: [
    {
      command: 'cargo run -q -p server --features testkit --example seeded -- spikes/s4-ui/test/console/live/seed.json spikes/s4-ui/out/console-seeded.json',
      cwd: '../../../..',
      env: { LISTEN: '127.0.0.1:8091' },
      url: 'http://127.0.0.1:8091/v1/settings/explain',
      timeout: 300_000,
      reuseExistingServer: false,
    },
    { command: 'node test/console/live/serve.mjs', cwd: '../..', url: 'http://127.0.0.1:47321/index.html', reuseExistingServer: false },
  ],
});
