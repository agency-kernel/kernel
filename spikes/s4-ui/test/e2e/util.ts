import { expect, type Page } from '@playwright/test';

export const WEB = 'http://localhost:47301';
export const NATIVE = 'http://localhost:47302';
/** The web renderer on the dev server (development React: StrictMode runs effects twice). */
export const DEV = 'http://localhost:47304';
export const WIDTHS = [360, 700, 1000, 1400, 1800] as const;
export const SIZE_OF: Record<number, string> = { 320: 'compact', 360: 'compact', 700: 'medium', 1000: 'expanded', 1400: 'large', 1800: 'xlarge' };

export type Screen = { tenant: string; roles: string; route: string; args?: string; name: string };
/** The screens reviewed for each agency (home per role + main working pages). */
export const SCREENS: Screen[] = [
  { tenant: 'northwind-care', roles: 'carer', route: 'page.home', name: 'nw-carer-round' },
  { tenant: 'northwind-care', roles: 'carer', route: 'page.visit', args: 'id=v2', name: 'nw-carer-visit' },
  { tenant: 'northwind-care', roles: 'coordinator', route: 'page.home', name: 'nw-coord-team' },
  { tenant: 'northwind-care', roles: 'coordinator', route: 'page.planning', name: 'nw-coord-planning' },
  { tenant: 'brightpath', roles: 'planner', route: 'page.home', name: 'bp-planner-planning' },
  { tenant: 'brightpath', roles: 'planner', route: 'page.learners', args: 'id=p1', name: 'bp-planner-learners' },
  { tenant: 'brightpath', roles: 'finance', route: 'page.home', name: 'bp-finance-invoices' },
  { tenant: 'brightpath', roles: 'tutor', route: 'page.home', name: 'bp-tutor-week' },
];

export function url(base: string, s: { tenant: string; roles: string; route: string; args?: string }, client: string, locale = 'en') {
  return `${base}/?tenant=${s.tenant}&roles=${encodeURIComponent(s.roles)}&client=${client}&locale=${locale}#/${s.route}${s.args ? `?${s.args}` : ''}`;
}

/** Load a screen, fail on any page error or console error, wait for the document to render. */
export async function open(page: Page, href: string, native: boolean) {
  const errors: string[] = [];
  page.on('pageerror', (e) => errors.push(`pageerror: ${e.message}`));
  page.on('console', (m) => m.type() === 'error' && errors.push(`console: ${m.text()}`));
  await page.goto(href);
  await page.locator(native ? '[data-testid="state-ready"]' : '.app[data-state="ready"]').waitFor({ timeout: 15_000 });
  await page.waitForLoadState('networkidle');
  await page.waitForTimeout(150); // onLayout passes (native) settle
  return errors;
}

export async function horizontalOverflow(page: Page) {
  return page.evaluate(() => ({ scroll: Math.max(document.documentElement.scrollWidth, document.body.scrollWidth), client: document.documentElement.clientWidth }));
}

const KEEP = new Set([
  'banner', 'main', 'navigation', 'region', 'form', 'heading', 'link', 'button', 'tab', 'tablist', 'tabpanel', 'table', 'row', 'cell',
  'columnheader', 'rowheader', 'list', 'listitem', 'group', 'radiogroup', 'radio', 'checkbox', 'textbox', 'status', 'alert',
]);
/**
 * Accessibility tree as a flat list of `role "name" [state]` lines (structural noise removed), followed by
 * one `text:` line with the visible text of the page (rendered text in DOM order, whitespace and case
 * normalised), so labels, values and messages are compared too, not only roles and names. Visible text
 * is taken from the rendered page rather than the accessibility snapshot: a caption is a text node on web
 * (`<label>`) and an aria-hidden Text inside a labelled control on native, both visible, both named.
 */
export async function a11yTree(page: Page): Promise<string[]> {
  const snap = await page.locator('body').ariaSnapshot();
  const out: string[] = [];
  for (const raw of snap.split('\n')) {
    const m = /^\s*- ([a-z]+)(?: "((?:[^"\\]|\\.)*)")?((?: \[[^\]]+\])*)/.exec(raw);
    if (!m || !KEEP.has(m[1])) continue;
    const states = (m[3].match(/\[[^\]]+\]/g) ?? []).filter((s) => /^\[(level|checked|selected|pressed|disabled|expanded)/.test(s));
    out.push(`${m[1]}${m[2] !== undefined ? ` "${m[2].replace(/\s+/g, ' ').trim()}"` : ''}${states.length ? ' ' + states.join(' ') : ''}`);
  }
  const text = await page.evaluate(() => document.body.innerText);
  out.push(`text: ${text.replace(/\s+/g, ' ').trim().toLowerCase()}`);
  return out;
}

export function noErrors(errors: string[]) {
  expect(errors, errors.join('\n')).toEqual([]);
}
