// Helpers of the usager app's browser tests: the seeded data, a sign-in as a link hands it over, and the checks every
// test ends with (no page error, no content security policy refusal).
import { existsSync, readFileSync } from 'node:fs';
import { expect, type Page } from '@playwright/test';

export const UI = 'oakridge-tutoring';
export const APP = '/app/native';
type Seeded = Record<string, { tokens: Record<string, string>; ids: Record<string, string> }>;
export const seeded = (tenant: string): Seeded[string] => JSON.parse(readFileSync(new URL('../../out/seeded.json', import.meta.url), 'utf8'))[tenant];

/** Collects page errors, console errors and content security policy refusals of `page` from now on. */
export function watch(page: Page): string[] {
  expect(existsSync(new URL(`../../out/native/${UI}/index.html`, import.meta.url)), `run npm run build:native -- --tenant ${UI}`).toBe(true);
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(`pageerror: ${e.message}`));
  page.on('console', (m) => m.type() === 'error' && errors.push(`console: ${m.text()}`));
  page.addInitScript(() =>
    document.addEventListener('securitypolicyviolation', (e) => console.error(`csp: ${e.violatedDirective} ${e.blockedURI} ${e.sourceFile}:${e.lineNumber}`)),
  );
  return errors;
}

/** A sign-in link: the selection in the query, the token (and optionally the route to open) in the fragment. */
export function signInLink(token: string, roles: string, to?: string): string {
  return `${APP}/?tenant=${UI}&roles=${roles}&locale=en#token=${token}${to ? `&to=${encodeURIComponent(to)}` : ''}`;
}

/** The document on screen, once the app is ready (poll it after a move: the host keeps the last document on screen
 *  until the next one is fetched): its page (the host's test hook) and the route the host opened with
 *  its args (the shell's). */
export async function onScreen(page: Page): Promise<{ page: string; route: { page: string; args: Record<string, string> } }> {
  await page.getByTestId('state-ready').waitFor();
  return page.evaluate(() => ({ page: (globalThis as any).__s4.page, route: (globalThis as any).__s4route }));
}

export const tabs = (page: Page) => page.getByRole('navigation');
