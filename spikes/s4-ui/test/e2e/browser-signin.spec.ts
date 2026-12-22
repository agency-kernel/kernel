// f-browser-signin in the browser: with the server's sign-in settings (signin.json), a tab with no token signs in at
// the identity provider with the code flow and PKCE, and comes back to the address it was opened at, signed in. A
// provider here is the test's own (page.route): it answers the authorize address with a redirect and the token
// endpoint with a token, and checks the verifier against the challenge as the provider does.
import { test, expect, type Page } from '@playwright/test';
import { createHash } from 'node:crypto';
import { WEB } from './util.ts';

const IDP = 'https://idp.example.test';
const START = `${WEB}/?tenant=brightpath&roles=planner&client=web-1&locale=en#/page.learners`;
const SETTINGS = {
  authorization_endpoint: `${IDP}/oauth/v2/authorize`,
  token_endpoint: `${IDP}/oauth/v2/token`,
  client_id: 'web-app',
  scope: 'openid urn:example:aud',
  redirect_uri: `${WEB}/`,
};

type Seen = { authorize: URL[]; token: URLSearchParams[] };

async function provider(page: Page, opts: { silent: 'ok' | 'login_required'; settings?: object } = { silent: 'ok' }): Promise<Seen> {
  const seen: Seen = { authorize: [], token: [] };
  const challenges = new Map<string, string>(); // code -> challenge
  await page.route(`${WEB}/signin.json`, (r) => r.fulfill({ json: opts.settings ?? SETTINGS }));
  await page.route(`${IDP}/oauth/v2/authorize?*`, async (r) => {
    const u = new URL(r.request().url());
    seen.authorize.push(u);
    const back = new URL(u.searchParams.get('redirect_uri')!);
    back.searchParams.set('state', u.searchParams.get('state')!);
    if (u.searchParams.get('prompt') === 'none' && opts.silent === 'login_required') back.searchParams.set('error', 'login_required');
    else {
      const code = `code-${seen.authorize.length}`;
      challenges.set(code, u.searchParams.get('code_challenge')!);
      back.searchParams.set('code', code);
    }
    await r.fulfill({ status: 302, headers: { location: back.toString() } });
  });
  await page.route(`${IDP}/oauth/v2/token`, async (r) => {
    const body = new URLSearchParams(r.request().postData() ?? '');
    seen.token.push(body);
    const ok = createHash('sha256').update(body.get('code_verifier') ?? '').digest('base64url') === challenges.get(body.get('code') ?? '');
    await r.fulfill(ok ? { json: { access_token: 'provider-token', token_type: 'Bearer' }, headers: { 'access-control-allow-origin': WEB } } : { status: 400, json: { error: 'invalid_grant' }, headers: { 'access-control-allow-origin': WEB } });
  });
  return seen;
}

const token = (page: Page) => page.evaluate(() => sessionStorage.getItem('s4.token'));

test('a tab with no token signs in silently and comes back to the address it was opened at', async ({ page }) => {
  const seen = await provider(page);
  await page.goto(START);
  await page.waitForURL((u) => u.origin === WEB && !u.search.includes('code='));
  await expect(page.locator('.app[data-state]')).toBeVisible();
  expect(page.url()).toBe(START);
  expect(await token(page)).toBe('provider-token');
  expect(seen.authorize).toHaveLength(1);
  expect(seen.authorize[0].searchParams.get('prompt')).toBe('none');
  expect(seen.authorize[0].searchParams.get('code_challenge_method')).toBe('S256');
  expect(seen.token).toHaveLength(1);
  expect(await page.evaluate(() => Object.keys(localStorage).filter((k) => localStorage.getItem(k)?.includes('provider-token')))).toEqual([]);
  await page.reload();
  await expect(page.locator('.app[data-state]')).toBeVisible();
  expect(seen.authorize, 'a reload keeps the tab signed in').toHaveLength(1);
});

test('the provider needs the person: one prompted sign-in after the silent one', async ({ page }) => {
  const seen = await provider(page, { silent: 'login_required' });
  await page.goto(START);
  await page.waitForURL((u) => u.origin === WEB && !u.search.includes('code='));
  await expect(page.locator('.app[data-state]')).toBeVisible();
  expect(seen.authorize.map((u) => u.searchParams.get('prompt'))).toEqual(['none', null]);
  expect(await token(page)).toBe('provider-token');
  expect(page.url()).toBe(START);
});

test('login CSRF (GA22): a callback this tab did not start signs nobody in and starts no sign-in', async ({ page }) => {
  const seen = await provider(page);
  await page.goto(`${WEB}/?tenant=brightpath&roles=planner&client=web-1&locale=en&code=attacker&state=forged`);
  await expect(page.locator('.app[data-state]')).toBeVisible();
  expect(new URL(page.url()).search).toBe('?tenant=brightpath&roles=planner&client=web-1&locale=en');
  expect(await token(page)).toBeNull();
  expect(seen.authorize, 'no sign-in starts after a refused answer').toHaveLength(0);
  expect(seen.token, 'a forged code is never sent to the provider').toHaveLength(0);
});

test('without links (a server that is not a testkit build) a #token= link is not taken; the tab signs in instead', async ({ page }) => {
  const seen = await provider(page);
  await page.goto(`${START.replace('#/page.learners', '')}#token=from-a-link`);
  await page.waitForURL((u) => u.origin === WEB && !u.search.includes('code='));
  await expect(page.locator('.app[data-state]')).toBeVisible();
  expect(await token(page)).toBe('provider-token');
  expect(page.url()).not.toContain('from-a-link');
  expect(seen.authorize).toHaveLength(1);
});

test('the shipped settings (links on, no sign-in): a #token= link signs in as before, no provider', async ({ page }) => {
  const seen = await provider(page, { silent: 'ok', settings: { token_links: true } });
  await page.goto(`${START.replace('#/page.learners', '')}#token=from-a-link&to=${encodeURIComponent('page.learners')}`);
  await expect(page.locator('.app[data-state]')).toBeVisible();
  expect(await token(page)).toBe('from-a-link');
  expect(page.url()).not.toContain('from-a-link');
  expect(seen.authorize).toHaveLength(0);
});
