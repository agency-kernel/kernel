// f-phone-app-signin: the usager app signs in at launch as the web app does, through it (one redirect address, the web
// app's /app/, crates/server/src/web_signin.rs for_native). A launch with no token (a home-screen start: the tab's
// storage is empty) signs in silently; the identity provider sends the person back to the web app, which trades the
// code and goes on to the usager app in the same tab, holding the token. A sign-in link's token is taken only when
// the settings allow links (GA22).
// Both apps come from the real server on one origin (the web app's build from AP_UI_DIR, playwright.config.ts). The
// provider is the test's own (page.route), and so are the sign-in settings and the one header the server adds with a
// sign-in on (the pages' connect-src to the provider, ui.rs page_csp): a testkit server with a provider configured
// would no longer take the seeded dev tokens.
import { createHash } from 'node:crypto';
import { existsSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { APP, onScreen, seeded, signInLink, UI, watch } from './util.ts';

const ORIGIN = process.env.NATIVE_BASE ?? 'http://127.0.0.1:8090';
const IDP = 'https://idp.example.test';
const SETTINGS = {
  authorization_endpoint: `${IDP}/oauth/v2/authorize`,
  token_endpoint: `${IDP}/oauth/v2/token`,
  client_id: 'web-app',
  scope: 'openid urn:example:aud',
  redirect_uri: `${ORIGIN}/app/`,
};
const CSP = "default-src 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; img-src 'self' data:";

type Seen = { authorize: URL[]; token: URLSearchParams[] };

async function provider(page: Page, token: string, opts: { links?: boolean; refuse?: boolean } = {}): Promise<Seen> {
  expect(existsSync(new URL('../../out/web/index.html', import.meta.url)), 'run npm run build:web (the web app the provider sends the person back to)').toBe(true);
  const seen: Seen = { authorize: [], token: [] };
  const challenges = new Map<string, string>();
  const settings = opts.links ? { ...SETTINGS, token_links: true } : SETTINGS;
  for (const at of [`${ORIGIN}/app/signin.json`, `${ORIGIN}${APP}/signin.json`]) await page.route(at, (r) => r.fulfill({ json: settings }));
  // the web app's page as the server answers it with a sign-in on: its CSP lets it call the provider's origin
  await page.route(`${ORIGIN}/app/?*`, async (r) => {
    const res = await r.fetch();
    await r.fulfill({ response: res, headers: { ...res.headers(), 'content-security-policy': `${CSP}; connect-src 'self' ${IDP}` } });
  });
  await page.route(`${IDP}/oauth/v2/authorize?*`, async (r) => {
    const u = new URL(r.request().url());
    seen.authorize.push(u);
    const back = new URL(u.searchParams.get('redirect_uri')!);
    back.searchParams.set('state', u.searchParams.get('state')!);
    if (opts.refuse) back.searchParams.set('error', 'access_denied');
    else {
      const code = `code-${seen.authorize.length}`;
      challenges.set(code, u.searchParams.get('code_challenge')!);
      back.searchParams.set('code', code);
    }
    // back with a page that moves on, not a 302: page.route sees no request a redirect makes, and the web app's page
    // must get its sign-in CSP (above)
    await r.fulfill({ contentType: 'text/html', body: `<meta http-equiv="refresh" content="0;url=${back.toString().replace(/&/g, '&amp;')}">` });
  });
  await page.route(`${IDP}/oauth/v2/token`, async (r) => {
    const body = new URLSearchParams(r.request().postData() ?? '');
    seen.token.push(body);
    const verifier = createHash('sha256').update(body.get('code_verifier') ?? '').digest('base64url');
    const ok = challenges.get(body.get('code') ?? '') === verifier;
    await r.fulfill({
      status: ok ? 200 : 400,
      headers: { 'access-control-allow-origin': ORIGIN },
      json: ok ? { access_token: token, token_type: 'Bearer' } : { error: 'invalid_grant' },
    });
  });
  return seen;
}

test('a launch with no token signs in through the web app and comes back to the usager app, signed in', async ({ page }) => {
  const errors = watch(page);
  const token = seeded(UI).tokens.tutor;
  const seen = await provider(page, token);
  await page.goto(`${APP}/page.reports?tenant=${UI}&roles=tutor&locale=en`);
  await expect.poll(async () => (await onScreen(page)).page).toBe('page.reports');
  expect(seen.authorize).toHaveLength(1);
  expect(seen.authorize[0].searchParams.get('prompt'), 'silent first').toBe('none');
  expect(seen.authorize[0].searchParams.get('redirect_uri')).toBe(`${ORIGIN}/app/`);
  expect(seen.token).toHaveLength(1);
  expect(page.url(), 'back on the usager app, at the path it was opened at, the answer gone').toBe(`${ORIGIN}${APP}/page.reports`);
  expect(await page.evaluate(() => sessionStorage.getItem('s4.token'))).toBe(token);
  expect(await page.evaluate(() => localStorage.length), 'the token is never kept in localStorage').toBe(0);
  expect(errors).toEqual([]);
});

test('links off: a sign-in link\'s token is never taken; the tab signs in at the provider instead', async ({ page }) => {
  const link = seeded(UI).tokens.tutor;
  const seen = await provider(page, link, { refuse: true });
  await page.goto(signInLink(link, 'tutor'));
  await page.waitForURL(`${ORIGIN}/app/`);
  expect(seen.authorize, 'a sign-in started, as for a tab with no token').toHaveLength(1);
  expect(seen.token, 'a refused answer is traded for nothing').toHaveLength(0);
  expect(await page.evaluate(() => sessionStorage.getItem('s4.token')), 'the usager app takes no token from a link when links are off').toBe(null);
});

test('links on (a testkit server): the link signs in, with no sign-in at the provider', async ({ page }) => {
  const errors = watch(page);
  const token = seeded(UI).tokens.tutor;
  const seen = await provider(page, token, { links: true });
  await page.goto(signInLink(token, 'tutor'));
  await expect.poll(async () => (await onScreen(page)).page).toBe('page.sessions');
  expect(seen.authorize).toHaveLength(0);
  expect(await page.evaluate(() => sessionStorage.getItem('s4.token'))).toBe(token);
  expect(errors).toEqual([]);
});
