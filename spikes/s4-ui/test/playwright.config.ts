import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: './e2e',
  outputDir: '../out/test-results',
  reporter: [['list'], ['json', { outputFile: '../out/e2e.json' }]],
  workers: 4,
  timeout: 60_000,
  // PW_CHROMIUM_PATH: a pre-installed headless shell, when its revision differs from the pinned Playwright's
  // (cloud sessions; see tools/cloud-test/README.md). Unset: Playwright's own download.
  use: {
    browserName: 'chromium',
    headless: true,
    deviceScaleFactor: 1,
    launchOptions: process.env.PW_CHROMIUM_PATH ? { executablePath: process.env.PW_CHROMIUM_PATH } : {},
  },
  webServer: [
    { command: 'npx vite preview -c web/vite.config.ts', cwd: '..', url: 'http://localhost:47301/clients.json', reuseExistingServer: false },
    { command: 'npx vite preview -c native/harness/vite.config.ts', cwd: '..', url: 'http://localhost:47302/clients.json', reuseExistingServer: false },
    // the dev server: React's development build, where StrictMode mounts, unmounts and mounts every component again
    { command: 'npx vite -c web/vite.config.ts --port 47304 --strictPort', cwd: '..', url: 'http://localhost:47304/clients.json', reuseExistingServer: false },
    // optional: the real Expo (Metro) web export, after `npm run export:expo-web` (EXPO_WEB=1)
    ...(process.env.EXPO_WEB
      ? [{ command: 'cp -r out/public/. out/expo-web/ && python3 -m http.server 47303 -d out/expo-web', cwd: '..', url: 'http://localhost:47303/clients.json', reuseExistingServer: false }]
      : []),
  ],
});
