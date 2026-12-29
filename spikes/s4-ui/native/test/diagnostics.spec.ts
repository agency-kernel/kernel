// k-client-diagnostics in the usager app (native/app/** under Expo Router), as the server serves it: a crash while the
// app reads its clients file, before the shell is drawn, is kept and sent once the app has its API. The app reports
// from its boot step (src/shell/boot.web.ts), before the session and the clients file are read (rev6 kmob #448 FYI).
import { expect, test } from '@playwright/test';
import { onScreen, seeded, signInLink, UI } from './util.ts';

test('a crash while the app reads its clients file is reported once the app has its API', async ({ page }) => {
  const reports: Record<string, unknown>[] = [];
  await page.route('**/v1/diagnostics', (route) => (reports.push(route.request().postDataJSON()), route.fulfill({ json: { kept: true } })));
  let release: () => void = () => undefined;
  const held = new Promise<void>((done) => (release = done));
  let asked: () => void = () => undefined;
  const reading = new Promise<void>((done) => (asked = done));
  await page.route('**/clients.json', async (route) => {
    asked();
    await held;
    await route.continue();
  });
  void page.goto(signInLink(seeded(UI).tokens.tutor, 'tutor'));
  await reading;
  // nothing of the shell is drawn yet: what breaks now has nobody to send it to
  await page.evaluate(() =>
    setTimeout(() => {
      throw new Error('forced start-up crash');
    }),
  );
  await page.waitForTimeout(100);
  release();
  await expect.poll(async () => (await onScreen(page)).page).toBe('page.sessions');
  await expect.poll(() => reports.map((r) => r.message), 'ROUTER: A CRASH WHILE THE APP STARTS IS LOST').toContain('forced start-up crash');
  await page.waitForTimeout(300);
  expect(
    reports.filter((r) => r.message === 'forced start-up crash'),
    'ROUTER: A CRASH WHILE THE APP STARTS IS LOST',
  ).toHaveLength(1);
  expect(reports[0], 'the app is named').toMatchObject({ client: 'native', kind: 'crash' });
  await page.unrouteAll({ behavior: 'ignoreErrors' });
});
