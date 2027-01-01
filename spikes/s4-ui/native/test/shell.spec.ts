// The usager app's shell (native/app/** under Expo Router) in the Expo web export the server serves under
// /app/native/, at phone size: a sign-in link leaves the address bar at once and opens the role home; the role's pages
// are tabs with real paths; a record is a path of its own (row link, deep link, reload, back); a path the app does not
// have goes home. The pages, the home and the tabs are the reader's compiled documents (nothing in the shell names
// them); this tenant's tutor lands on Sessions and has Sessions, Reports and Calendar.
import { expect, test } from '@playwright/test';
import { APP, onScreen, seeded, signInLink, tabs, UI, watch } from './util.ts';

const DATA = 'agency-reports';

test('a sign-in link opens the role home; the token and the selection leave the address bar', async ({ page }) => {
  const errors = watch(page);
  const token = seeded(UI).tokens.tutor;
  const answer = await page.goto(signInLink(token, 'tutor'));
  expect(answer!.headers()['content-security-policy']).toBe("default-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; img-src 'self' data:");
  await expect.poll(async () => (await onScreen(page)).page).toBe('page.sessions');
  expect(page.url()).toBe(`${process.env.NATIVE_BASE ?? 'http://127.0.0.1:8090'}${APP}/`);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Sessions');
  await expect(tabs(page).getByRole('link')).toHaveText(['Sessions', 'Reports', 'Calendar'].map((t) => new RegExp(t)));
  await expect(tabs(page).getByRole('link', { name: /Sessions/ })).toHaveAttribute('aria-current', 'page');
  // a reload signs in again from the tab's storage, with nothing in the address
  await page.reload();
  await expect.poll(async () => (await onScreen(page)).page).toBe('page.sessions');
  expect(errors).toEqual([]);
});

test('tabs are paths: a tab opens its page, back returns, a reload keeps the page', async ({ page }) => {
  const errors = watch(page);
  await page.goto(signInLink(seeded(UI).tokens.tutor, 'tutor'));
  await onScreen(page);
  const reports = tabs(page).getByRole('link', { name: /Reports/ });
  await expect(reports).toHaveAttribute('href', `${APP}/page.reports`);
  await reports.click();
  await expect(page).toHaveURL(`${APP}/page.reports`);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Session reports');
  await expect(reports).toHaveAttribute('aria-current', 'page');
  await tabs(page).getByRole('link', { name: /Calendar/ }).click();
  await expect(page).toHaveURL(`${APP}/page.calendar`);
  await page.goBack();
  await expect(page).toHaveURL(`${APP}/page.reports`);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Session reports');
  await page.reload();
  await expect.poll(async () => (await onScreen(page)).page).toBe('page.reports');
  expect(errors).toEqual([]);
});

test('a record is a path: a deep link, a reload and a block link keep its id; back returns', async ({ page }) => {
  const errors = watch(page);
  const d = seeded(DATA);
  const section = d.ids['section_draft.0'];
  const report = { page: 'page.report', route: { page: 'page.report', args: { id: section } } };
  // a sign-in link straight to the record (`to=` with its id, as the web app's links carry it); the tenant's pages,
  // the reports tenant's token (as in test/live/reports.spec.ts)
  await page.goto(signInLink(d.tokens.tutor, 'tutor', `/page.report?id=${section}`));
  await expect(page).toHaveURL(`${APP}/page.report/${section}`);
  await expect.poll(() => onScreen(page)).toEqual(report);
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Report section');
  await page.reload();
  await expect.poll(() => onScreen(page)).toEqual(report);
  // another page, then a block's link (the renderers' hash href, `#/page.report?id=..&tab=..`, as registry.tsx's Link
  // renders it on the web) opens the record's path
  await tabs(page).getByRole('link', { name: /Reports/ }).click();
  await expect(page).toHaveURL(`${APP}/page.reports`);
  await page.evaluate((id) => {
    const a = document.createElement('a');
    a.href = `#/page.report?id=${id}&tab=scores`;
    a.textContent = 'a block link';
    document.querySelector('[role="main"]')!.appendChild(a);
  }, section);
  await page.getByRole('link', { name: 'a block link' }).click();
  await expect(page).toHaveURL(`${APP}/page.report/${section}?tab=scores`);
  await expect.poll(() => onScreen(page)).toEqual({ page: 'page.report', route: { page: 'page.report', args: { id: section, tab: 'scores' } } });
  await page.goBack();
  await expect(page).toHaveURL(`${APP}/page.reports`);
  await expect.poll(async () => (await onScreen(page)).page).toBe('page.reports');
  // a hash set another way (a script, an old bookmark) is turned into the path in place
  await page.evaluate((id) => (location.hash = `#/page.report?id=${id}`), section);
  await expect(page).toHaveURL(`${APP}/page.report/${section}`);
  expect(errors).toEqual([]);
});

test('a path the app does not have goes to the role home', async ({ page }) => {
  const errors = watch(page);
  await page.goto(signInLink(seeded(UI).tokens.tutor, 'tutor'));
  await onScreen(page);
  await page.goto(`${APP}/page.reports/x/y`);
  await expect(page).toHaveURL(`${APP}/`);
  await expect.poll(async () => (await onScreen(page)).page).toBe('page.sessions');
  expect(errors).toEqual([]);
});
