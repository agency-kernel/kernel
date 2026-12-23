// Browser tests of the usager app as the server serves it (native/app/** under Expo Router, the Expo web export under
// /app/native/, crates/server/src/ui.rs) against the real kernel API on a seeded throw-away database, at phone size.
// Needs KERNEL_TEST_DB (eval "$(tools/cloud-test/setup.sh pg)"), the export (`npm run build:native -- --tenant
// oakridge-tutoring`) and the web app (`npm run build:web`). Run: `npm run test:native`. REUSE_SERVER=1 keeps a
// server already listening on :8090, or on NATIVE_BASE (it must serve the same builds: the server reads them once, at
// start).
import { defineConfig, devices } from '@playwright/test';

export default defineConfig({
  testDir: '.',
  // the browser tests only: the *.test.ts files here are node:test unit tests (npm run test:unit)
  testMatch: '*.spec.ts',
  outputDir: '../../out/native-results',
  reporter: [['list'], ['json', { outputFile: '../../out/native.json' }]],
  workers: 1,
  timeout: 60_000,
  use: {
    ...devices['Pixel 7'],
    browserName: 'chromium',
    baseURL: process.env.NATIVE_BASE ?? 'http://127.0.0.1:8090',
    // PW_CHROMIUM_PATH: a pre-installed headless shell, as in test/playwright.config.ts
    launchOptions: process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {},
  },
  webServer: {
    command: 'cargo run -q -p server --features testkit --example seeded -- spikes/s4-ui/test/live/seed.json crates/server/tests/seed/reports.json spikes/s4-ui/out/seeded.json',
    cwd: '../../../..',
    // the web app too (npm run build:web): the usager app's browser sign-in comes back through it (signin.spec.ts)
    env: { LISTEN: '127.0.0.1:8090', AP_NATIVE_DIR: new URL('../../out/native/oakridge-tutoring', import.meta.url).pathname, AP_UI_DIR: new URL('../../out/web', import.meta.url).pathname },
    url: `${process.env.NATIVE_BASE ?? 'http://127.0.0.1:8090'}/v1/meta/learner`,
    timeout: 300_000,
    reuseExistingServer: !!process.env.REUSE_SERVER,
  },
});
