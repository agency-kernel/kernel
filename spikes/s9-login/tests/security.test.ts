// Spike S9 negative tests. Each protection has a test here that fails when the protection is removed
// (tests/mutate.ts removes each one in a copy of the sources and requires its test to fail).
import { test, after, before } from 'node:test';
import assert from 'node:assert/strict';
import { request as httpRequest } from 'node:http';
import { readFileSync, writeFileSync } from 'node:fs';
import type { Page } from 'playwright';
import { writeJson, LOCAL, LOGIN, ZITADEL, http } from './lib.ts';
import * as H from './helpers.ts';
import { compareTiming, describe as describeTiming, type TimingOpts } from './timing.ts';

const { U, TENANTS } = H;
const TEN = Object.keys(TENANTS);
const results: Record<string, unknown> = {};
const ADMIN_PAT = readFileSync(`${LOCAL}/bootstrap/admin.pat`, 'utf8').trim();
const via: Record<string, 'domain' | 'code'> = { alpha: 'domain', cadence: 'code' };
// Reset finish timing (S41, S71): the leak without the protection is 18-21 ms; unmutated, each side
// spreads about 3 ms, so 3 standard errors over 40 pairs is about 3 ms. minThreshold covers offsets the spread does
// not show (the unknown path's delay overshoots by a timer tick); maxThreshold stays well below the smallest leak, so
// a noisy run fails instead of hiding one.
const RESET_FINISH_TIMING: TimingOpts = { pairs: 40, rounds: 3, warmup: 64, z: 3, minThreshold: 5, maxThreshold: 10 };

before(async () => { await H.loginAdmin('/admin/limits/reset', {}); await H.loginAdmin('/admin/config', { clear: true }); });
after(async () => {
  await H.loginAdmin('/admin/config', { clear: true });
  await H.closeBrowser();
  writeJson(`${LOCAL}/results/security.json`, results);
});

// Raw HTTP to the login UI (Node cannot resolve *.localhost; the Host header selects the site).
type Raw = { status: number; body: string; headers: Record<string, string | string[] | undefined>; ms: number };
function raw(method: string, path: string, form?: Record<string, string>, headers: Record<string, string> = {}, localAddress?: string): Promise<Raw> {
  const body = form ? new URLSearchParams(form).toString() : undefined;
  const t = performance.now();
  return new Promise((resolve, reject) => {
    const r = httpRequest({ host: '127.0.0.1', port: 18100, path, method, localAddress, headers: { host: 'login.s9.localhost:18100',
      ...(body ? { 'content-type': 'application/x-www-form-urlencoded', 'content-length': Buffer.byteLength(body), origin: LOGIN } : {}), ...headers } }, (res) => {
      let s = '';
      res.on('data', (c) => { s += c; });
      res.on('end', () => resolve({ status: res.statusCode!, body: s, headers: res.headers, ms: performance.now() - t }));
    });
    r.on('error', reject);
    if (body) r.write(body);
    r.end();
  });
}
const reasonOf = (html: string) => html.match(/data-reason="([^"]+)"/)?.[1];
const csrfOf = (html: string) => html.match(/name="csrf" value="([^"]+)"/)?.[1] ?? '';

// A browser flow at the tenant's login page, plus what a raw client needs to drive it as that browser.
async function flowAt(ten: string) {
  const c = await H.context(H.LOCALE[ten]);
  await H.startAt(c.page, ten, via[ten]);
  const id = H.flowId(c.page);
  const cookie = (await c.ctx.cookies(LOGIN)).map((k) => `${k.name}=${k.value}`).join('; ');
  const csrf = csrfOf(await c.page.content());
  const lang = H.LOCALE[ten];
  const post = (step: string, form: Record<string, string>, extra: Record<string, string> = {}, from?: string) =>
    raw('POST', `/f/${id}/${step}`, { csrf, ...form }, { cookie, 'accept-language': lang, ...extra }, from);
  // Back to the identifier step first ("Use another account"): an identifier is accepted only there.
  const restart = () => raw('GET', `/f/${id}/restart`, undefined, { cookie, 'accept-language': lang });
  const attempt = async (identifier: string, password: string, from?: string, extra: Record<string, string> = {}) => {
    await restart();
    await post('identifier', { identifier, method: 'password' });
    return post('password', { password }, extra, from);
  };
  // The reset form is accepted only after opening the reset page ("Forgot password?").
  const resetRequest = async (identifier: string) => {
    await raw('GET', `/f/${id}/reset`, undefined, { cookie, 'accept-language': lang });
    return post('reset/start', { identifier });
  };
  return { ...c, id, cookie, csrf, post, attempt, restart, resetRequest };
}

// A fresh account with a passkey, registered through the login (each run starts from the same state).
let passkeyAccount: string | undefined;
async function accountWithPasskey() {
  if (passkeyAccount) return passkeyAccount;
  const key = await H.freshUser('alpha', 'pkenum');
  const reg = await H.context();
  await H.virtualAuthenticator(reg.page);
  await H.startAt(reg.page, 'alpha', 'path');
  await H.identifier(reg.page, key);
  await H.password(reg.page, U[key].password);
  await reg.page.click('#enrol-passkey');
  await reg.page.click('#passkey-go');
  await H.assertSignedIn(reg.page, 'alpha', key);
  await reg.ctx.close();
  return (passkeyAccount = key);
}

for (const ten of TEN) {
  test(`[${ten}] CSRF: a form without its token is refused, nothing is checked`, async () => {
    const { ctx, page } = await flowAt(ten);
    await H.identifier(page, `pw.${ten}`);
    await page.evaluate(() => document.querySelector('input[name=csrf]')!.remove());
    await page.fill('#password', U[`pw.${ten}`].password);
    const [resp] = await Promise.all([page.waitForResponse((r) => r.request().method() === 'POST'), page.click('#sign-in')]);
    assert.equal(resp.status(), 403, 'form without its CSRF token refused');
    assert.equal(await H.reason(page), 'request.csrf_invalid');
    await H.assertBrand(page, ten);
    await ctx.close();
  });

  test(`[${ten}] CSRF: a post from another origin is refused even with the token`, async () => {
    const f = await flowAt(ten);
    const r = await f.post('identifier', { identifier: `pw.${ten}` }, { origin: 'http://attacker.localhost:18999' });
    assert.equal(r.status, 403, 'post from another origin refused');
    assert.equal(reasonOf(r.body), 'request.origin_invalid');
    await f.ctx.close();
  });

  test(`[${ten}] login state from another browser is refused`, async () => {
    const a = await flowAt(ten);
    await H.identifier(a.page, `pw.${ten}`);
    const b = await H.context(H.LOCALE[ten]);
    // B opens A's flow URL: refused, and B sees neither A's tenant nor its CSRF token.
    const r = await b.page.goto(`${LOGIN}/f/${a.id}`);
    assert.equal(r!.status(), 400, 'another browser cannot open the flow');
    assert.equal(await H.reason(b.page), 'login.state_mismatch');
    assert.equal(csrfOf(await b.page.content()), '');
    // B posts A's form with A's CSRF token (copied from A's page) and the right password, without A's cookie.
    const p = await raw('POST', `/f/${a.id}/password`, { csrf: a.csrf, password: U[`pw.${ten}`].password }, { cookie: (await b.ctx.cookies(LOGIN)).map((k) => `${k.name}=${k.value}`).join('; ') });
    assert.equal(p.status, 400, 'another browser cannot post to the flow');
    assert.equal(reasonOf(p.body), 'login.state_mismatch');
    // A still works.
    await H.password(a.page, U[`pw.${ten}`].password);
    await H.skipEnrolment(a.page);
    await H.assertSignedIn(a.page, ten, `pw.${ten}`);
    await a.ctx.close(); await b.ctx.close();
  });

  test(`[${ten}] rate limit per account, from config`, async () => {
    await H.loginAdmin('/admin/limits/reset', {});
    const f = await flowAt(ten);
    const max = 6; // login.rate.account.max_attempts (config default)
    const who = `nobody.${ten}.${Date.now()}`;
    const statuses: number[] = [];
    for (let i = 0; i < max + 1; i++) statuses.push((await f.attempt(who, 'Wrong-pass-1')).status);
    assert.deepEqual(statuses, [...Array(max).fill(401), 429], 'per-account limit for an unknown name');
    const limited = await f.attempt(who, 'Wrong-pass-1');
    assert.equal(reasonOf(limited.body), 'login.rate_limited');
    assert.equal((await f.attempt(`${who}.other`, 'Wrong-pass-1')).status, 401, 'another account is not limited');
    results[`rate_account_${ten}`] = statuses;
    await f.ctx.close();
  });

  test(`[${ten}] rate limit per account: user name and email of one account share one budget`, async () => {
    await H.loginAdmin('/admin/limits/reset', {});
    const f = await flowAt(ten);
    const key = `rate.${ten}`;
    const names = [key, U[key].email.toUpperCase(), ` ${key} `, U[key].email];
    const statuses: number[] = [];
    for (let i = 0; i < 7; i++) statuses.push((await f.attempt(names[i % names.length], 'Wrong-pass-1')).status);
    assert.deepEqual(statuses, [401, 401, 401, 401, 401, 401, 429], 'one budget per account across its names');
    await f.ctx.close();
    await H.loginAdmin('/admin/limits/reset', {});
  });

  test(`[${ten}] tenant limit slows attempts down instead of refusing the agency`, async () => {
    await H.loginAdmin('/admin/limits/reset', {});
    // Same lowered limit for every tenant: if two agencies shared one bucket, the other agency would be slowed too.
    for (const t of TEN) {
      await H.loginAdmin('/admin/config', { key: 'login.rate.tenant.max_attempts', value: 3, tenant: t });
      await H.loginAdmin('/admin/config', { key: 'login.rate.tenant.delay_ms', value: 1500, tenant: t });
    }
    const f = await flowAt(ten);
    const runs: { status: number; ms: number }[] = [];
    for (let i = 0; i < 4; i++) { const r = await f.attempt(`t${i}.${ten}.${Date.now()}`, 'Wrong-pass-1'); runs.push({ status: r.status, ms: r.ms }); }
    assert.deepEqual(runs.map((r) => r.status), [401, 401, 401, 401], 'nobody is refused because of the tenant limit');
    assert.ok(runs[3].ms > runs[0].ms + 1200, `4th attempt slowed: ${runs.map((r) => r.ms.toFixed(0)).join(', ')} ms`);
    const other = TEN.find((t) => t !== ten)!;
    const g = await flowAt(other);
    const o = await g.attempt(`t.${other}.${Date.now()}`, 'Wrong-pass-1');
    assert.equal(o.status, 401);
    assert.ok(o.ms < runs[0].ms + 600, `the other agency has its own budget and is not slowed (${o.ms.toFixed(0)} ms)`);
    results[`tenant_limit_${ten}`] = runs;
    await H.loginAdmin('/admin/config', { clear: true });
    await H.loginAdmin('/admin/limits/reset', {});
    await f.ctx.close(); await g.ctx.close();
  });

  test(`[${ten}] rate limit per client IP, before any account`, async () => {
    await H.loginAdmin('/admin/limits/reset', {});
    await H.loginAdmin('/admin/config', { key: 'login.rate.ip.max_attempts', value: 3 });
    const f = await flowAt(ten);
    const statuses: number[] = [];
    for (let i = 0; i < 4; i++) statuses.push((await f.attempt(`ip${i}.${ten}.${Date.now()}`, 'Wrong-pass-1')).status);
    assert.deepEqual(statuses, [401, 401, 401, 429], 'per-IP limit refuses the 4th attempt');
    await H.loginAdmin('/admin/config', { clear: true });
    await H.loginAdmin('/admin/limits/reset', {});
    await f.ctx.close();
  });

  test(`[${ten}] per-IP budgets are per client address, and only a trusted proxy's forwarded address counts`, async () => {
    await H.loginAdmin('/admin/limits/reset', {});
    await H.loginAdmin('/admin/config', { key: 'login.rate.ip.max_attempts', value: 3 });
    const f = await flowAt(ten);
    const name = () => `ipc.${ten}.${Math.random().toString(36).slice(2)}`;
    const a: number[] = [];
    for (let i = 0; i < 4; i++) a.push((await f.attempt(name(), 'Wrong-pass-1', '127.0.0.2')).status);
    assert.deepEqual(a, [401, 401, 401, 429], 'client 127.0.0.2 reaches its limit');
    assert.equal((await f.attempt(name(), 'Wrong-pass-1', '127.0.0.3')).status, 401, 'another client address has its own budget');
    // Behind a declared trusted proxy, the forwarded client address is the key; anyone else's header is ignored.
    await H.loginAdmin('/admin/config', { key: 'login.client_ip.trusted_proxies', value: ['127.0.0.4'] });
    const xff = (ip: string) => ({ 'x-forwarded-for': ip });
    const b: number[] = [];
    for (let i = 0; i < 4; i++) b.push((await f.attempt(name(), 'Wrong-pass-1', '127.0.0.4', xff('198.51.100.1'))).status);
    assert.deepEqual(b, [401, 401, 401, 429], 'forwarded client reaches its limit behind the trusted proxy');
    assert.equal((await f.attempt(name(), 'Wrong-pass-1', '127.0.0.4', xff('198.51.100.2'))).status, 401, 'another forwarded client has its own budget');
    assert.equal((await f.attempt(name(), 'Wrong-pass-1', '127.0.0.5', xff('198.51.100.1'))).status, 401, 'a forwarded header from an untrusted peer is ignored');
    await H.loginAdmin('/admin/config', { clear: true });
    await H.loginAdmin('/admin/limits/reset', {});
    await f.ctx.close();
  });

  test(`[${ten}] finish gate: a session missing a required factor cannot finish the sign-in`, async () => {
    await H.loginAdmin('/admin/limits/reset', {});
    const key = await H.freshUser(ten, 'gate', { totp: true });
    const f = await flowAt(ten);
    await f.post('identifier', { identifier: key, method: 'password' });
    assert.equal((await f.post('password', { password: U[key].password })).status, 303);   // now at the TOTP step
    // Test API: finish the flow as it stands (password checked, TOTP not).
    const r = await H.loginAdmin(`/admin/flows/${f.id}/finish`, {});
    assert.equal(r.status, 403, 'finishing without the required second factor is refused');
    assert.equal(r.body.code, 'login.incomplete');
    await f.ctx.close();
  });

  test(`[${ten}] one request at a time per flow`, async () => {
    await H.loginAdmin('/admin/limits/reset', {});
    const f = await flowAt(ten);
    await f.post('identifier', { identifier: `pw.${ten}`, method: 'password' });
    const slow = f.post('password', { password: 'Wrong-pass-1' });           // ~0.9 s in Zitadel
    await new Promise((r) => setTimeout(r, 150));
    const second = await f.post('password', { password: U[`pw.${ten}`].password });
    assert.equal(second.status, 409, 'second request while one is in flight refused');
    assert.equal(reasonOf(second.body), 'login.busy');
    assert.equal((await slow).status, 401);
    await f.ctx.close();
  });

  test(`[${ten}] each action only from its own steps (no identity swap after the first factor)`, async () => {
    await H.loginAdmin('/admin/limits/reset', {});
    const f = await flowAt(ten);
    // Before any account: no second step, no enrolment, no finishing a passkey.
    for (const step of ['totp', 'enrol', 'password']) assert.equal(reasonOf((await f.post(step, { code: '000000', choice: 'skip', password: 'x' })).body), 'login.step_invalid', step);
    // After the password of an account with TOTP: nothing but the second step (or starting over).
    await f.post('identifier', { identifier: `totp.${ten}`, method: 'password' });
    const p = await f.post('password', { password: U[`totp.${ten}`].password });
    assert.equal(p.status, 303);
    for (const [step, form] of [['identifier', { identifier: `pw.${ten}`, method: 'password' }], ['password', { password: U[`pw.${ten}`].password }],
      ['enrol', { choice: 'skip' }], ['reset/start', { identifier: `pw.${ten}` }]] as const) {
      const r = await f.post(step, form as Record<string, string>);
      assert.equal(r.status, 409, `${step}: ${r.status}`);
      assert.equal(reasonOf(r.body), 'login.step_invalid', step);
    }
    const wa = await raw('POST', `/f/${f.id}/passkey/verify`, undefined, { cookie: f.cookie, 'x-csrf-token': f.csrf, origin: LOGIN, 'content-type': 'application/json' });
    assert.equal(JSON.parse(wa.body).code, 'login.step_invalid');
    await f.ctx.close();
  });

  test(`[${ten}] password accounts are looked up in the platform organisation only`, async () => {
    await H.loginAdmin('/admin/limits/reset', {});
    const key = `orgscope.${ten}`;     // right password, but the account lives in another organisation that allows passwords
    const f = await flowAt(ten);
    const r = await f.attempt(key, U[key].password);
    assert.equal(r.status, 401, 'account outside the platform organisation is not found');
    assert.equal(reasonOf(r.body), 'login.failed');
    await f.ctx.close();
  });

  test(`[${ten}] Zitadel refuses an IdP link outside the IdP's organisation (what the SSO organisation wall rests on)`, async () => {
    const st = JSON.parse(readFileSync(`${LOCAL}/state/state.json`, 'utf8'));
    const r = await http('POST', `${ZITADEL}/v2/users/human`, { username: `linkprobe.${ten}.${Date.now()}`, organization: { orgId: st.platformOrgId },
      profile: { givenName: 'l', familyName: 'p' }, email: { email: `linkprobe.${ten}@login.accounts.invalid`, isVerified: true },
      idpLinks: [{ idpId: st.idps[ten], userId: `probe.${ten}`, userName: `probe.${ten}` }] }, { authorization: `Bearer ${ADMIN_PAT}` });
    assert.equal(r.status, 400, JSON.stringify(r.body));
    assert.match(JSON.stringify(r.body), /COMMAND-39nf2/);
  });

  test(`[${ten}] lockout from Zitadel's policy, same answer as a wrong password, lifted by a reset code`, async () => {
    await H.loginAdmin('/admin/limits/reset', {});
    const key = await H.freshUser(ten, 'lock');
    const f = await flowAt(ten);
    const max = 3; // identity.lockout.max_password_attempts, written into Zitadel's lockout policy by setup
    for (let i = 0; i < max; i++) assert.equal(reasonOf((await f.attempt(key, 'Wrong-pass-1')).body), 'login.failed');
    const right = await f.attempt(key, U[key].password);
    assert.equal(right.status, 401, 'right password refused once locked');
    assert.equal(reasonOf(right.body), 'login.failed');
    const unknown = await f.attempt(`nobody.lock.${ten}`, U[key].password);
    assert.equal(right.body.replaceAll(key, 'X'), unknown.body.replaceAll(`nobody.lock.${ten}`, 'X'), 'locked page = unknown-account page');
    await f.ctx.close();
    // Reset by code unlocks (fresh limiter: the attempts above used up most of this account's budget).
    await H.loginAdmin('/admin/limits/reset', {});
    const { ctx, page } = await flowAt(ten);
    await H.identifier(page, key);
    await page.click('#forgot');
    await page.click('#reset-send');
    const code = (await H.outbox(U[key].email)).at(-1).text.match(/: ([A-Z0-9]{6,})$/m)[1];
    const pw = `Cc3!${Math.random().toString(36).slice(2)}Y`;
    await page.fill('#code', code); await page.fill('#new-password', pw); await page.click('#reset-save');
    await H.password(page, pw);
    await H.skipEnrolment(page);
    await H.assertSignedIn(page, ten, key);
    H.saveUser(key, { password: pw });
    await ctx.close();
  });

  test(`[${ten}] expired reset code is refused with its own reason`, async () => {
    const key = `expire.${ten}`;
    const gen = '/admin/v1/secretgenerators/SECRET_GENERATOR_TYPE_PASSWORD_RESET_CODE';
    const cur = (await http('GET', `${ZITADEL}${gen}`, undefined, { authorization: `Bearer ${ADMIN_PAT}` })).body.secretGenerator;
    const set = (expiry: string) => http('PUT', `${ZITADEL}${gen}`, { length: cur.length, expiry, includeUpperLetters: cur.includeUpperLetters,
      includeLowerLetters: !!cur.includeLowerLetters, includeDigits: cur.includeDigits, includeSymbols: !!cur.includeSymbols }, { authorization: `Bearer ${ADMIN_PAT}` });
    assert.ok((await set('2s')).status < 300);
    // The login's own copy of the expiry (used for unknown accounts) follows the same value.
    await H.loginAdmin('/admin/config', { key: 'identity.reset.code_expiry_seconds', value: 2 });
    try {
      const { ctx, page } = await flowAt(ten);
      await H.identifier(page, key);
      await page.click('#forgot');
      await page.click('#reset-send');
      const code = (await H.outbox(U[key].email)).at(-1).text.match(/: ([A-Z0-9]{6,})$/m)[1];
      // A wrong code while the code is still valid is a different refusal. (Once a code has expired, Zitadel
      // answers "expired" for any value.)
      await page.fill('#code', 'ZZZZZZZZ'); await page.fill('#new-password', 'Dd4!expired-try-1'); await page.click('#reset-save');
      assert.equal(await H.reason(page), 'reset.code_invalid');
      await new Promise((r) => setTimeout(r, 3000));
      await page.fill('#code', code); await page.fill('#new-password', 'Dd4!expired-try-1');
      const [resp] = await Promise.all([page.waitForResponse((r) => r.request().method() === 'POST'), page.click('#reset-save')]);
      assert.equal(resp.status(), 410, 'expired code refused (known account)');
      assert.equal(await H.reason(page), 'reset.code_expired');
      await H.assertBrand(page, ten);
      await ctx.close();
      // An unknown account gets the same two answers at the same moments.
      const g = await flowAt(ten);
      await g.restart();
      await g.resetRequest(`ghost.expire.${ten}`);
      const early = await g.post('reset/finish', { code: 'ZZZZZZZZ', password: 'Dd4!expired-try-1' });
      assert.equal(reasonOf(early.body), 'reset.code_invalid');
      await new Promise((r) => setTimeout(r, 3000));
      const late = await g.post('reset/finish', { code: 'ZZZZZZZZ', password: 'Dd4!expired-try-1' });
      assert.equal(late.status, 410, 'expired code refused (unknown account)');
      assert.equal(reasonOf(late.body), 'reset.code_expired');
      await g.ctx.close();
    } finally { await set(cur.expiry); await H.loginAdmin('/admin/config', { clear: true }); }
  });

  test(`[${ten}] SSO error shows the provider's real cause`, async () => {
    const { ctx, page } = await flowAt(ten);
    await page.click('#sso');
    await page.waitForURL(/127\.0\.0\.77/);
    const [resp] = await Promise.all([page.waitForResponse((r) => r.url().startsWith(`${LOGIN}/sso/`)), page.click('#sso-deny')]);
    assert.equal(resp.status(), 502);
    assert.equal(await H.reason(page), 'sso.failed');
    assert.equal(await page.locator('#cause').count(), 1, 'the cause is shown');
    const cause = await page.textContent('#cause');
    assert.match(cause!, /user_not_assigned/, `cause shown: ${cause}`);
    assert.match(cause!, /access_denied|not assigned/);
    await H.assertBrand(page, ten);
    results[`sso_cause_${ten}`] = cause;
    await ctx.close();
  });

  test(`[${ten}] a weak new password gets the same answer whether the account exists or not`, async () => {
    await H.loginAdmin('/admin/limits/reset', {});
    const out: string[] = [];
    for (const who of [`pw.${ten}`, `ghost.weak.${ten}`]) {
      const f = await flowAt(ten);
      await f.restart();
      await f.resetRequest(who);
      const r = await f.post('reset/finish', { code: 'ZZZZZZZZ', password: 'weak' });
      out.push(`${r.status} ${reasonOf(r.body)}`);
      await f.ctx.close();
    }
    assert.deepEqual(out, ['400 reset.password_rejected', '400 reset.password_rejected']);
  });

  test(`[${ten}] SSO return is bound to the intent this flow started`, async () => {
    const { ctx, page, id } = await flowAt(ten);
    await page.click('#sso');
    await page.waitForURL(/127\.0\.0\.77/);
    const r = await page.goto(`${LOGIN}/sso/${id}/done?id=401000000000000000&token=forged&user=1`);
    assert.equal(r!.status(), 400, 'forged intent refused');
    assert.equal(await H.reason(page), 'login.state_mismatch');
    await ctx.close();
  });
}

test("forceMfa in the organisation's login policy: enrolment cannot be skipped and the new factor is proved (both agencies)", async () => {
  const st = JSON.parse(readFileSync(`${LOCAL}/state/state.json`, 'utf8'));
  const h = { authorization: `Bearer ${ADMIN_PAT}`, 'x-zitadel-orgid': st.platformOrgId };
  const LP = `${ZITADEL}/management/v1/policies/login`;
  const until = async (want: boolean) => {
    for (let i = 0; i < 50; i++) {
      const r = await http('GET', `${ZITADEL}/v2/settings/login?ctx.orgId=${st.platformOrgId}`, undefined, { authorization: `Bearer ${ADMIN_PAT}` });
      if (!!r.body.settings?.forceMfa === want) return;
      await new Promise((r) => setTimeout(r, 200));
    }
    throw new Error(`forceMfa never became ${want}`);
  };
  const policy = { allowUsernamePassword: true, allowRegister: false, allowExternalIdp: false, forceMfa: true,
    passwordlessType: 'PASSWORDLESS_TYPE_ALLOWED', hidePasswordReset: false, ignoreUnknownUsernames: true,
    passwordCheckLifetime: '864000s', externalLoginCheckLifetime: '864000s', mfaInitSkipLifetime: '0s',
    secondFactorCheckLifetime: '64800s', multiFactorCheckLifetime: '43200s', secondFactors: ['SECOND_FACTOR_TYPE_OTP'] };
  const created = await http('POST', LP, policy, h);
  assert.ok(created.status < 300, JSON.stringify(created.body));
  try {
    await until(true);
    await H.loginAdmin('/admin/limits/reset', {});
    for (const ten of TEN) {
      const key = await H.freshUser(ten, 'force');     // fresh account: a forced enrolment is one-off per account
      const f = await flowAt(ten);
      await H.identifier(f.page, key);
      await H.password(f.page, U[key].password);
      await H.assertShows(f.page, '#enrol-form', 'enrolment required');
      assert.equal(await f.page.locator('#enrol-skip').count(), 0, 'no skip when the policy forces a second factor');
      assert.equal(reasonOf((await f.post('enrol', { choice: 'skip' })).body), 'login.step_invalid');
      await f.page.click('#enrol-totp');
      const secret = (await f.page.textContent('#totp-key'))!.trim();
      H.saveUser(key, { totp: secret });
      await f.page.fill('#code', await H.currentTotp(key));
      await f.page.click('#verify');
      // Enrolled; the policy still wants the second step proved in this sign-in (currentTotp waits for the next
      // step: Zitadel refuses a replayed code).
      await H.assertShows(f.page, '#totp-form', 'second step after enrolment');
      await f.page.fill('#code', await H.currentTotp(key));
      await f.page.click('#verify');
      await H.assertSignedIn(f.page, ten, key);
      await f.ctx.close();
    }
  } finally {
    await http('DELETE', LP, undefined, h);
    await until(false);
  }
});

test('SSO organisation wall: a tenant configured with an IdP whose account lives outside the agency organisation gets no staff sign-in', async () => {
  const file = `${LOCAL}/state/state.json`;
  const before = readFileSync(file, 'utf8');
  const st = JSON.parse(before);
  // Misconfiguration under test: alpha's SSO pointed at an instance-level IdP (links not limited to alpha's org).
  writeFileSync(file, JSON.stringify({ ...st, idps: { ...st.idps, alpha: st.sharedIdp } }));
  try {
    const { ctx, page } = await flowAt('alpha');
    await page.click('#sso');
    await page.waitForURL(/127\.0\.0\.77/);
    await page.fill('#sso-username', 'staffwrong.alpha');
    const [resp] = await Promise.all([page.waitForResponse((r) => r.url().startsWith(`${LOGIN}/sso/`)), page.click('#sso-login')]);
    assert.equal(resp.status(), 403, 'staff sign-in refused by the organisation wall');
    assert.equal(await H.reason(page), 'sso.not_linked');
    await ctx.close();
  } finally { writeFileSync(file, before); }
});

test('no user enumeration: same page for unknown, wrong password and locked accounts (both agencies)', async () => {
  await H.loginAdmin('/admin/limits/reset', {});
  for (const ten of TEN) {
    const f = await flowAt(ten);
    const norm = (r: Raw, who: string) => ({ status: r.status, body: r.body.replaceAll(who, '<who>') });
    const a = norm(await f.attempt(`pw.${ten}`, 'Wrong-pass-1'), `pw.${ten}`);
    const b = norm(await f.attempt(`ghost.${ten}`, 'Wrong-pass-1'), `ghost.${ten}`);
    const c = norm(await f.attempt(`ghost.${ten}@example.test`, 'Wrong-pass-1'), `ghost.${ten}@example.test`);
    assert.equal(a.status, 401);
    assert.deepEqual(b, a, 'unknown name answers like a wrong password');
    assert.deepEqual(c, a, 'unknown email answers like a wrong password');
    // Reset: same page whether the account exists or not.
    const r1 = await f.resetRequest(`pw.${ten}`);
    const r2 = await f.resetRequest(`ghost.${ten}`);
    assert.equal(r1.status, 303); assert.equal(r2.status, 303);
    assert.equal(r1.headers.location, r2.headers.location);
    await f.ctx.close();
  }
  await H.loginAdmin('/admin/limits/reset', {});
});

test('no user enumeration: similar timing on every step (password, reset request, reset finish, passkey options)', async () => {
  await H.loginAdmin('/admin/limits/reset', {});
  const f = await flowAt('alpha');
  // Fresh accounts every run: wrong-password attempts would otherwise pile up across runs until Zitadel locks them.
  const wrong: string[] = [], locked: string[] = [];
  for (let i = 0; i < 4; i++) { wrong.push(await H.freshUser('alpha', 'twrong')); locked.push(await H.freshUser('alpha', 'tlocked')); }
  for (const who of locked) for (let k = 0; k < 3; k++) await f.attempt(who, 'Wrong-pass-1');  // Zitadel lockout policy
  await H.loginAdmin('/admin/limits/reset', {});
  const ms: Record<'unknown' | 'wrong' | 'locked', number[]> = { unknown: [], wrong: [], locked: [] };
  for (let round = 0; round < 2; round++) {
    for (let i = 0; i < 4; i++) {
      ms.wrong.push((await f.attempt(wrong[i], 'Wrong-pass-1')).ms);
      ms.unknown.push((await f.attempt(`ghost.timing.${round}.${i}`, 'Wrong-pass-1')).ms);
      ms.locked.push((await f.attempt(locked[i], 'Wrong-pass-1')).ms);
    }
  }
  const med = (xs: number[]) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];
  const m = { unknown: med(ms.unknown), wrong: med(ms.wrong), locked: med(ms.locked) };
  results.timing_ms = { median: m, samples: ms };
  const tol = Math.max(0.2 * m.wrong, 100);
  assert.ok(Math.abs(m.unknown - m.wrong) < tol, `unknown ${m.unknown.toFixed(0)} ms vs wrong ${m.wrong.toFixed(0)} ms`);
  assert.ok(Math.abs(m.locked - m.wrong) < tol, `locked ${m.locked.toFixed(0)} ms vs wrong ${m.wrong.toFixed(0)} ms`);
  // Reset requests.
  const rs: Record<'known' | 'unknown', number[]> = { known: [], unknown: [] };
  for (let i = 0; i < 5; i++) {
    rs.known.push((await f.resetRequest(`pw.alpha`)).ms);
    rs.unknown.push((await f.resetRequest(`ghost.reset.${i}`)).ms);
  }
  results.reset_timing_ms = { median: { known: med(rs.known), unknown: med(rs.unknown) }, samples: rs };
  // Reset finish: a wrong code for an account that has one, against an unknown account. Interleaved pairs, and a
  // threshold from this run's spread (tests/timing.ts). The warm-up refreshes the login's own timing samples, which
  // the unknown path draws its delay from (earlier tests left samples from other paths). The account budget is
  // raised for this measurement only.
  await H.loginAdmin('/admin/config', { key: 'login.rate.account.max_attempts', value: 1000 });
  const gk = await flowAt('alpha'), gu = await flowAt('alpha');
  await gk.resetRequest('pw.alpha');
  await gu.resetRequest('ghost.finish');
  const finish = await compareTiming(async (side, i) =>
    (await (side === 'known' ? gk : gu).post('reset/finish', { code: `WRONG${i}XX`, password: 'Dd4!valid-pass-1' })).ms, RESET_FINISH_TIMING);
  await gk.ctx.close(); await gu.ctx.close();
  await H.loginAdmin('/admin/config', { clear: true });
  results.reset_finish_timing_ms = finish;
  await H.loginAdmin('/admin/limits/reset', {});
  // Passkey options: an account with a passkey against an unknown name.
  const po: Record<'known' | 'unknown', number[]> = { known: [], unknown: [] };
  const withPasskey = await accountWithPasskey();
  for (let i = 0; i < 5; i++) for (const [kind, who] of [['known', withPasskey], ['unknown', `ghost.pk.${i}`]] as const) {
    const g = await flowAt('alpha');
    await g.post('identifier', { identifier: who, method: 'passkey' });
    po[kind].push((await raw('POST', `/f/${g.id}/passkey/options`, undefined, { cookie: g.cookie, 'x-csrf-token': g.csrf, origin: LOGIN, 'content-type': 'application/json' })).ms);
    await g.ctx.close();
  }
  results.passkey_options_timing_ms = { median: { known: med(po.known), unknown: med(po.unknown) }, samples: po };
  // Passkey options: threshold from the leak measured without the protection (13 ms): 5 ms, a fixed floor, little noise.
  assert.ok(!finish.noisy, `reset finish: too noisy to decide, ${JSON.stringify({ threshold: finish.threshold, max: RESET_FINISH_TIMING.maxThreshold, spread: finish.spread })}`);
  assert.ok(finish.similar, describeTiming('reset finish', finish));
  assert.ok(Math.abs(med(po.known) - med(po.unknown)) < 5, `passkey options known ${med(po.known).toFixed(0)} ms vs unknown ${med(po.unknown).toFixed(0)} ms`);
  // Without the floor the difference is about 15 ms (two Zitadel calls); with it the medians agree within 1-2 ms.
  assert.ok(Math.abs(med(rs.known) - med(rs.unknown)) < 5, `reset known ${med(rs.known).toFixed(0)} ms vs unknown ${med(rs.unknown).toFixed(0)} ms`);
  await f.ctx.close();
  await H.loginAdmin('/admin/limits/reset', {});
});

test('no user enumeration: passkey options look the same for unknown accounts and accounts with passkeys', async () => {
  const key = await accountWithPasskey();
  const shapes: string[] = [];
  for (const who of [key, 'pw.alpha', 'ghost.passkey']) {
    const f = await flowAt('alpha');
    await f.post('identifier', { identifier: who, method: 'passkey' });
    const r = await raw('POST', `/f/${f.id}/passkey/options`, undefined, { cookie: f.cookie, 'x-csrf-token': f.csrf, origin: LOGIN, 'content-type': 'application/json' });
    assert.equal(r.status, 200, r.body);
    const o = JSON.parse(r.body).options.publicKey;
    shapes.push(JSON.stringify(Object.keys(o).sort()) + `|${o.rpId}|${o.challenge.length}|${o.allowCredentials ?? 'none'}`);
    await f.ctx.close();
  }
  assert.equal(new Set(shapes).size, 1, shapes.join('\n'));
});

test('CSP: no inline script, frame-ancestors none, and the login cannot be framed', async () => {
  const f = await flowAt('alpha');
  const r = await raw('GET', `/f/${f.id}`, undefined, { cookie: f.cookie });
  const csp = String(r.headers['content-security-policy']);
  const dir = Object.fromEntries(csp.split(';').map((d) => d.trim().split(/\s+/)).map(([k, ...v]) => [k, v]));
  assert.deepEqual(dir['frame-ancestors'], ["'none'"], "frame-ancestors 'none'");
  assert.equal(r.headers['x-frame-options'], 'DENY', 'X-Frame-Options DENY');
  assert.deepEqual(dir['script-src'], ["'self'"], "script-src 'self' only");
  assert.deepEqual(dir['default-src'], ["'none'"]);
  assert.ok(!csp.includes('unsafe-inline') && !csp.includes('unsafe-eval'));
  assert.deepEqual(dir['form-action'], ["'self'", 'http://learn.alpha.localhost:18090', 'http://127.0.0.77:18081']);
  // A page that frames the login gets nothing.
  const p: Page = f.page;
  await p.goto('about:blank');
  await p.setContent(`<iframe id="x" src="${LOGIN}/f/${f.id}"></iframe>`);
  await p.waitForTimeout(800);
  const framed = p.frames().find((fr) => fr !== p.mainFrame());
  const text = await framed?.evaluate(() => document.body?.innerText ?? '').catch(() => '');
  assert.ok(!String(text).includes('Atelier Alpha'), 'login rendered inside a frame');
  results.csp = csp;
  await f.ctx.close();
});

test('every refusal is a reason code with translated text (French at cadence)', async () => {
  const f = await flowAt('cadence');
  const r = await f.attempt('ghost.fr', 'Wrong-pass-1');
  assert.equal(reasonOf(r.body), 'login.failed');
  const fr = JSON.parse(readFileSync(new URL('../config/i18n/fr.json', import.meta.url), 'utf8'));
  assert.ok(r.body.includes(fr['reason.login.failed'].replaceAll('"', '&#34;').replaceAll("'", '&#39;').slice(0, 30)), 'French text shown');
  assert.match(r.body, /<html lang="fr"/);
  await f.ctx.close();
});
