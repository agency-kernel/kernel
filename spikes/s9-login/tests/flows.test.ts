// Spike S9 flows at both agencies (alpha: English, custom domain; cadence: French, agency code), headless Chromium
// against our login UI on Zitadel's v2 APIs, ending in S7's token exchange checks at the app.
// Every page of every flow is checked for the agency's branding; every URL and document is scanned for tokens.
import { test, after, before } from 'node:test';
import assert from 'node:assert/strict';
import { writeJson, LOCAL, APP, LOGIN } from './lib.ts';
import * as H from './helpers.ts';

const { U, TENANTS } = H;
const STATE = (await import('node:fs')).readFileSync(`${LOCAL}/state/state.json`, 'utf8');
const st = JSON.parse(STATE);
const allSeen: H.Seen[] = [];
const via: Record<string, 'domain' | 'code'> = { alpha: 'domain', cadence: 'code' };
const results: Record<string, unknown> = {};

async function open(tenant: string) {
  const c = await H.context(H.LOCALE[tenant]);
  allSeen.push(c.seen);
  return c;
}

// Fresh limiter: the flows below sign the same accounts in many times.
before(async () => { await H.loginAdmin('/admin/limits/reset', {}); });

after(async () => {
  await H.closeBrowser();
  writeJson(`${LOCAL}/results/flows.json`, { results, timings: H.timings, branding: H.brandLog, seen: allSeen.map((s) => s.urls.length) });
  writeJson(`${LOCAL}/results/seen.json`, allSeen);
});

for (const ten of Object.keys(TENANTS)) {
  test(`[${ten}] discovery: invitation, agency code, remembered choice${ten === 'alpha' ? ', custom domain' : ''} all brand the login`, async () => {
    const hows = ['invitation', 'code', 'remembered', ...(TENANTS[ten].custom_domain ? ['domain'] : [])] as const;
    for (const how of hows) {
      const { ctx, page } = await open(ten);
      await H.startAt(page, ten, how);
      await H.assertBrand(page, ten);
      await ctx.close();
    }
    // Neutral start: platform branding and an agency-code form that restarts the login for the agency.
    const { ctx, page } = await open(ten);
    await page.goto(`${APP}/login`);
    await page.waitForURL(/\/f\//);
    assert.equal(await page.getAttribute('html', 'data-tenant'), '');
    await page.fill('#agency-code', TENANTS[ten].agency_code.toLowerCase());
    const neutralUrl = page.url();
    await page.click('#agency-go');
    await page.waitForURL((u) => u.pathname.startsWith('/f/') && u.toString() !== neutralUrl);
    await H.assertBrand(page, ten);
    await ctx.close();
  });

  test(`[${ten}] user name or email + password`, async () => {
    for (const [key, id] of [[`pw.${ten}`, `pw.${ten}`], [`pw.${ten}`, U[`pw.${ten}`].email]] as const) {
      const { ctx, page } = await open(ten);
      const t0 = performance.now();
      await H.startAt(page, ten, via[ten]);
      await H.assertBrand(page, ten);
      await H.identifier(page, id);
      await H.assertBrand(page, ten);
      await H.password(page, U[key].password);
      await H.assertBrand(page, ten);                        // enrolment offer
      await H.skipEnrolment(page);
      await H.assertSignedIn(page, ten, key, st.platformOrgId);
      (H.timings['password login end to end (app click → app session)'] ??= []).push(performance.now() - t0);
      await ctx.close();
    }
  });

  test(`[${ten}] TOTP second factor`, async () => {
    const key = await H.freshUser(ten, 'totp', { totp: true });
    const { ctx, page } = await open(ten);
    await H.startAt(page, ten, via[ten]);
    await H.identifier(page, key);
    await H.password(page, U[key].password);
    await H.assertShows(page, '#totp-form', 'TOTP step after the password');
    await H.assertBrand(page, ten);
    await page.fill('#code', '000000');
    await page.click('#verify');
    assert.equal(await H.reason(page), 'mfa.code_invalid');
    await H.assertBrand(page, ten);
    await page.fill('#code', await H.currentTotp(key));
    await H.timed('totp → app', () => page.click('#verify'));
    await H.assertSignedIn(page, ten, key);
    await ctx.close();
  });

  test(`[${ten}] TOTP enrolment from the login, issuer is the agency`, async () => {
    const key = await H.freshUser(ten, 'enrol');
    const { ctx, page } = await open(ten);
    await H.startAt(page, ten, via[ten]);
    await H.identifier(page, key);
    await H.password(page, U[key].password);
    await page.click('#enrol-totp');
    await H.assertBrand(page, ten);
    const secret = (await page.textContent('#totp-key'))!.trim();
    const uri = new URL((await page.textContent('#totp-uri'))!.trim());
    assert.equal(uri.searchParams.get('issuer'), TENANTS[ten].name);
    H.saveUser(key, { totp: secret });
    await page.fill('#code', await H.currentTotp(key));
    await page.click('#verify');
    await H.assertSignedIn(page, ten, key);
    await ctx.close();
    // Next login asks for the new second factor.
    const c2 = await open(ten);
    await H.startAt(c2.page, ten, via[ten]);
    await H.identifier(c2.page, key);
    await H.password(c2.page, U[key].password);
    await H.assertShows(c2.page, '#totp-form', 'next login asks for the new second factor');
    await c2.ctx.close();
  });

  test(`[${ten}] passkey registration and login (virtual authenticator)`, async () => {
    const key = await H.freshUser(ten, 'pkflow');
    const { ctx, page } = await open(ten);
    await H.virtualAuthenticator(page);
    await H.startAt(page, ten, via[ten]);
    await H.identifier(page, key);
    await H.password(page, U[key].password);
    await page.click('#enrol-passkey');
    await H.assertBrand(page, ten);
    await H.timed('passkey registration → app', () => page.click('#passkey-go'));
    await H.assertSignedIn(page, ten, key);
    // Same browser (the virtual authenticator holds the passkey): sign in with the passkey alone.
    await H.startAt(page, ten, via[ten]);
    await H.identifier(page, key, 'passkey');
    await H.assertBrand(page, ten);
    await H.timed('passkey login → app', () => page.click('#passkey-go'));
    await H.assertSignedIn(page, ten, key);
    // The account now has a passkey, so a password alone no longer signs it in: the passkey is the second step.
    await H.startAt(page, ten, via[ten]);
    await H.identifier(page, key);
    await H.password(page, U[key].password);
    assert.equal(await page.locator('#totp-form').count(), 0);
    assert.equal(await page.locator('#enrol-skip').count(), 0, 'no enrolment offer, no way around the second step');
    assert.equal(await page.locator('#passkey-go').count(), 1, 'passkey second step offered after the password');
    await H.assertBrand(page, ten);
    await H.timed('password + passkey second step → app', () => page.click('#passkey-go'));
    await H.assertSignedIn(page, ten, key);
    await ctx.close();
  });

  for (const channel of ['email', 'sms'] as const) {
    test(`[${ten}] password reset by a captured ${channel} code`, async () => {
      // Fresh account per run; the SMS one is phone-only (reserved fictional number range).
      const key = await H.freshUser(ten, 'reset', channel === 'sms' ? { phone: `+3363998${String(Date.now() % 10000).padStart(4, '0')}` } : {});
      const to = channel === 'email' ? U[key].email : U[key].phone;
      const before = (await H.outbox(to)).length;
      const { ctx, page } = await open(ten);
      await H.startAt(page, ten, via[ten]);
      await H.identifier(page, key);
      await page.click('#forgot');
      await H.assertBrand(page, ten);
      await H.timed('reset: send code', () => page.click('#reset-send'));
      assert.equal(await page.getAttribute('#info', 'data-info'), 'reset_sent');
      await H.assertBrand(page, ten);
      const msgs = await H.outbox(to);
      assert.equal(msgs.length, before + 1, `one ${channel} captured`);
      const msg = msgs.at(-1);
      assert.equal(msg.channel, channel);
      assert.equal(msg.tenant, ten);
      assert.ok(msg.text.startsWith(TENANTS[ten].name), 'message branded with the agency name');
      if (channel === 'email') assert.ok(msg.html.includes(TENANTS[ten].branding.primary), 'email in agency colours');
      const code = msg.text.match(/: ([A-Z0-9]{6,})$/m)[1];
      const newPw = `Bb2!${Math.random().toString(36).slice(2)}X`;
      await page.fill('#code', code);
      await page.fill('#new-password', newPw);
      await H.timed('reset: set password', () => page.click('#reset-save'));
      assert.equal(await page.getAttribute('#info', 'data-info'), 'reset_done');
      await H.assertBrand(page, ten);
      H.saveUser(key, { password: newPw });
      await H.password(page, newPw);
      await H.skipEnrolment(page);
      await H.assertSignedIn(page, ten, key);
      // Synthetic login emails never receive anything (S17).
      if (channel === 'sms') assert.equal((await H.outbox(`${key}@login.accounts.invalid`)).length, 0);
      await ctx.close();
    });
  }

  test(`[${ten}] hand-off to the agency SSO through the v2 IdP intent API`, async () => {
    const key = `staff.${ten}`;
    const { ctx, page } = await open(ten);
    await H.startAt(page, ten, via[ten]);
    assert.equal((await page.textContent('#sso'))?.trim(), TENANTS[ten].sso.label[H.LOCALE[ten].slice(0, 2)]);
    const t0 = performance.now();
    await page.click('#sso');
    await page.waitForURL(/127\.0\.0\.77/);
    assert.equal(await page.textContent('#sso-realm'), TENANTS[ten].sso.realm);
    await page.fill('#sso-username', key);
    await page.click('#sso-login');
    await H.assertSignedIn(page, ten, key, st.staffOrgs[ten]);
    (H.timings['SSO login end to end (button → app session)'] ??= []).push(performance.now() - t0);
    await ctx.close();
  });
}

test('two agencies sharing the platform organisation look different on every step', () => {
  const steps = new Map<string, Set<string>>();
  for (const b of H.brandLog) {
    const k = `${b.tenant}`;
    if (!steps.has(k)) steps.set(k, new Set());
    steps.get(k)!.add(`${b.name}|${b.primary}|${b.background}|${b.logo}`);
  }
  assert.deepEqual([...steps.get('alpha')!], [`Atelier Alpha|${TENANTS.alpha.branding.primary}|${TENANTS.alpha.branding.background}|/brand/alpha/logo.svg`]);
  assert.deepEqual([...steps.get('cadence')!], [`Cadence Tutoring|${TENANTS.cadence.branding.primary}|${TENANTS.cadence.branding.background}|/brand/cadence/logo.svg`]);
  results.branding_checks = H.brandLog.length;
});

// No token in any URL or document the browser saw. Allowed by protocol, and checked to be single use and bound:
// the OAuth `code` on the app's callback (PKCE) and Zitadel's IdP intent token on our SSO return URL.
test('no tokens in URLs or page source (all flows above)', () => {
  const jwtish = /eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]*/;
  let urls = 0, docs = 0;
  for (const s of allSeen) {
    for (const u of s.urls) {
      urls++;
      const url = new URL(u);
      // Only the protocol parameter itself is exempt; the rest of such a URL is scanned like any other.
      if (url.pathname.endsWith('/callback')) url.searchParams.delete('code');
      if (/^\/sso\/[\w-]+\/done$/.test(url.pathname) && url.origin === LOGIN) url.searchParams.delete('token');
      assert.doesNotMatch(url.toString(), jwtish, `token-like value in URL ${u}`);
      for (const k of ['access_token', 'id_token', 'sessionToken', 'session_token', 'idpIntentToken']) assert.ok(!url.searchParams.has(k), `${k} in ${u}`);
    }
    for (const d of s.docs) {
      docs++;
      // The one protocol value a page may carry: the authorization code of the app's callback URL (the WebAuthn
      // verify response hands the browser that URL). Only that parameter's value is exempt.
      const body = d.body.replace(/(\/callback\?code=)[A-Za-z0-9._-]+/g, '$1<code>');
      assert.doesNotMatch(body, jwtish, `token-like value in the page ${d.url}`);
      assert.doesNotMatch(body, /sessionToken|access_token|id_token/, `token field in the page ${d.url}`);
    }
  }
  assert.ok(urls > 10 && docs > 5, `scan saw ${urls} URLs and ${docs} documents`);
  results.token_scan = { urls, docs };
});
