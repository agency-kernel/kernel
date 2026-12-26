import type { Page } from '@playwright/test';
import { signIn } from '../sign-in.ts';

export const LIVE = 'http://localhost:47311/';
export const FIXTURES = 'http://localhost:47312/';
export const WIDTHS = [1280, 390] as const;

/** Every page of the two consoles: `#/platform/<id>`, and `#/agency/<agency>/<id>` for an agency's. */
export const PLATFORM_PAGES = ['home', 'agencies', 'connections', 'versions', 'limits', 'support'];
export const TENANT_PAGES = ['home', 'theme', 'screens', 'filters', 'terminology', 'help', 'public', 'forms', 'lists', 'settings', 'modules', 'messages', 'popups', 'access', 'support', 'connections', 'publish'];

export async function open(page: Page, base: string, hash: string, width: number, search = '') {
  await page.setViewportSize({ width, height: 900 });
  await signIn(page, 'test-token');
  await page.goto(`${base}${search}${hash}`);
}

/** True when nothing in the page is wider than the window (no sideways scroll of the whole page). */
export const noSidewaysScroll = (page: Page) =>
  page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth);
