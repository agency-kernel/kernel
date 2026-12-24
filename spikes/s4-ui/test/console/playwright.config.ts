import { defineConfig } from '@playwright/test';

// The console's browser tests (spikes/s4-ui/console): the product build (every page on its real endpoint, so
// "not connected" until the endpoint lands) and the fixtures build, each served by `vite preview`.
// Build both first: `npm -w @s4/console test` does it.
export default defineConfig({
  testDir: '.',
  testMatch: '*.spec.ts',
  // live/: the same console against the real API (live.config.ts), not this suite
  testIgnore: 'live/**',
  outputDir: '../../out/console-test-results',
  reporter: [['list']],
  workers: 4,
  timeout: 30_000,
  use: {
    browserName: 'chromium',
    headless: true,
    deviceScaleFactor: 1,
    launchOptions: process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {},
  },
  webServer: [
    { command: 'npx vite preview -c console/vite.config.ts', cwd: '../..', url: 'http://localhost:47311/', reuseExistingServer: false },
    { command: 'npx vite preview -c console/vite.config.ts --mode fixtures', cwd: '../..', url: 'http://localhost:47312/', reuseExistingServer: false },
  ],
});
