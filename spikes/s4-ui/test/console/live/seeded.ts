import { readFileSync } from 'node:fs';
import type { Page } from '@playwright/test';
import { signIn } from '../../sign-in.ts';

type Agency = { tenant: string; tokens: Record<string, string>; ids: Record<string, string> };

/** What the seeded server wrote once seeded (crates/server/examples/seeded.rs): per agency its id, ids and tokens. */
export const seeded = (): Agency =>
  JSON.parse(readFileSync(new URL('../../../out/console-seeded.json', import.meta.url), 'utf8'))['console-agency'];

/** Opens `hash` of the product console as `who`, signed in as a sign-in does it. */
export async function as(page: Page, who: 'admin' | 'coordinator' | 'tutor', hash: string, search = '') {
  const a = seeded();
  await signIn(page, a.tokens[who]);
  await page.goto(`/${search}${hash.replace('{agency}', a.tenant)}`);
}

export type Operator = 'platform_admin' | 'support' | 'read_only';

/** Opens `hash` of the platform console as one of the platform's own people (seed.json `operators`). */
export async function asOperator(page: Page, who: Operator, hash: string) {
  const all = JSON.parse(readFileSync(new URL('../../../out/console-seeded.json', import.meta.url), 'utf8'));
  await signIn(page, all.operators.tokens[who]);
  await page.goto(`/${hash}`);
}

/** Every request the page sent to the API and its answer status, in order. */
export function apiLog(page: Page) {
  const log: string[] = [];
  page.on('response', (r) => {
    const u = new URL(r.url());
    if (u.pathname.startsWith('/v1/')) log.push(`${r.request().method()} ${u.pathname} ${r.status()}`);
  });
  return log;
}
