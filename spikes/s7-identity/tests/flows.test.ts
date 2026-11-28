// End-to-end flows (a)-(g) for spike S7. Headless Chromium against Zitadel's hosted login, then the token-exchange
// service's API like a mobile client would. Results and timings go to /local/results/flows.json.
import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { chromium, type Browser, type Page } from 'playwright';
import { TX, ZITADEL, LOCAL, http, bearer, decodeJwt, readJson, writeJson } from './lib.ts';

const S = readJson(`${LOCAL}/users.json`);
const TTL = Number(process.env.SESSION_TTL_SECONDS ?? 15);
const results: Record<string, unknown> = { ttl_seconds: TTL };
let browser: Browser;

before(async () => { browser = await chromium.launch(); });
after(async () => { await browser?.close(); writeJson(`${LOCAL}/results/flows.json`, results); });

type LoginResult = { account: string; org: string; tenants: { id: string; name: string }[]; session?: any; refusal?: any;
  upstream_access_token: string; ms: number; zitadelPages: string[]; page: Page };

// Drive the hosted login until the token-exchange callback page. `who` selects the credentials.
async function login(page: Page, who: 'multi' | 'parent' | 'invitee' | 'phoneonly' | 'staffb'): Promise<LoginResult> {
  const t = Date.now();
  const seen: string[] = [];
  await page.click('#signin');
  for (let i = 0; i < 40; i++) {
    await page.waitForLoadState('domcontentloaded');
    const u = new URL(page.url());
    if (u.pathname === '/callback' && (await page.locator('#result').count())) break;
    seen.push(`${u.host}${u.pathname}`);
    if (u.host.startsWith('sso.bright.test')) {
      await page.fill('input[name=username]', 'staff.b');
      await Promise.all([page.waitForNavigation(), page.click('input[type=submit], button[type=submit]')]);
    } else if (await page.locator('#loginName').isVisible().catch(() => false)) {
      await page.fill('#loginName', S.users[who].loginName);
      await Promise.all([page.waitForNavigation(), page.click('#submit-button')]);
    } else if (await page.locator('#password').isVisible().catch(() => false)) {
      await page.fill('#password', S.passwords[who]);
      await Promise.all([page.waitForNavigation(), page.click('#submit-button')]);
    } else if (await page.locator('button[name=skip], #skip-button, a:has-text("skip")').first().isVisible().catch(() => false)) {
      await Promise.all([page.waitForNavigation(), page.locator('button[name=skip], #skip-button, a:has-text("skip")').first().click()]);
    } else {
      await page.waitForTimeout(250);
      if (i > 30) throw new Error(`stuck on ${page.url()}: ${(await page.content()).slice(0, 1500)}`);
    }
  }
  const data = JSON.parse(await page.locator('#result').textContent() ?? '{}');
  return { ...data, ms: Date.now() - t, zitadelPages: seen, page };
}

async function shellPage(url: string, cookies: { name: string; value: string; url: string }[] = []) {
  const ctx = await browser.newContext({ locale: 'en-US' });
  if (cookies.length) await ctx.addCookies(cookies);
  const page = await ctx.newPage();
  await page.goto(url);
  return page;
}
const brand = async (page: Page) => ({
  tenant: await page.getAttribute('html', 'data-tenant'), source: await page.getAttribute('html', 'data-source'),
  name: await page.textContent('#brand'),
  color: await page.evaluate(() => getComputedStyle(document.querySelector('#brand')!).color),
});
const exchange = (upstream: string, tenant: string) => http('POST', `${TX}/exchange`, { tenant }, bearer(upstream));
const api = (path: string, token: string, headers: Record<string, string> = {}) => http('GET', `${TX}${path}`, undefined, { ...bearer(token), ...headers });
const pct = (xs: number[], p: number) => { const s = [...xs].sort((a, b) => a - b); return s[Math.min(s.length - 1, Math.floor(p * s.length))]; };

const ctx: Record<string, any> = {};
// App sessions live SESSION_TTL_SECONDS; each test exchanges the (long-lived) Zitadel token again.
const fresh = async (upstream: string, tenant: string) => {
  const r = await exchange(upstream, tenant);
  assert.equal(r.status, 200, JSON.stringify(r.body));
  return r.body.token as string;
};

test('(a) one account in two agencies: switcher, one token per tenant, nothing leaks', async () => {
  const page = await shellPage('http://app.s7.test:8090/');
  assert.equal((await brand(page)).source, 'none');
  const r = await login(page, 'multi');
  ctx.multiUpstream = r.upstream_access_token;
  ctx.multiIdToken = r.upstream_id_token;
  assert.deepEqual(r.tenants.map((t) => t.id), ['alpha', 'cadence'], 'switcher lists both agencies');
  assert.equal(r.session, undefined, 'neutral login issues no tenant session before a choice');

  // Browser switcher (server-side upstream token, cookie session).
  await page.goto('http://app.s7.test:8090/switch?tenant=alpha');
  const a = JSON.parse(await page.locator('#result').textContent() ?? '{}').session;
  await page.goto('http://app.s7.test:8090/switch?tenant=cadence');
  const c = JSON.parse(await page.locator('#result').textContent() ?? '{}').session;
  assert.equal(a.claims.ten, 'alpha'); assert.equal(c.claims.ten, 'cadence');
  assert.equal(a.claims.acc, c.claims.acc, 'same account');
  assert.equal(a.claims.pty, S.partyIds.multi_a); assert.equal(c.claims.pty, S.partyIds.multi_c);
  assert.notEqual(a.claims.sid, c.claims.sid, 'separate sessions per tenant');

  // Mobile path: same Zitadel token exchanged per tenant.
  const ma = await exchange(ctx.multiUpstream, 'alpha');
  const mc = await exchange(ctx.multiUpstream, 'cadence');
  assert.equal(ma.status, 200); assert.equal(mc.status, 200);
  ctx.multiA = ma.body.token; ctx.multiC = mc.body.token;

  // Leaks: lists, direct record ids, a forged tenant header, a tampered token, an agency the account is not in.
  const pa = await api('/api/parties', ctx.multiA);
  assert.ok(pa.body.parties.length > 0 && pa.body.parties.every((p: any) => p.tenant_id === 'alpha'));
  const pc = await api('/api/parties', ctx.multiC);
  assert.ok(pc.body.parties.every((p: any) => p.tenant_id === 'cadence'));
  assert.equal(pa.body.parties.filter((p: any) => pc.body.parties.some((q: any) => q.id === p.id)).length, 0);
  assert.equal((await api('/api/records/rec-c1', ctx.multiA)).body.code, 'record.not_found');
  const forged = await api('/api/parties', ctx.multiA, { 'x-tenant': 'cadence' });
  // Regression guard only (the service never reads X-Tenant): keeps a future header-based shortcut from slipping in.
  assert.ok(forged.body.parties.every((p: any) => p.tenant_id === 'alpha'), 'regression guard: X-Tenant header ignored');
  const [h, p, sig] = ctx.multiA.split('.');
  const body = Buffer.from(JSON.stringify({ ...decodeJwt(ctx.multiA), ten: 'cadence' })).toString('base64url');
  assert.equal((await api('/api/parties', `${h}.${body}.${sig}`)).body.code, 'session.invalid');
  void p;
  assert.equal((await exchange(ctx.multiUpstream, 'bright')).body.code, 'tenant.sso_required');
  assert.equal((await exchange(ctx.multiUpstream, 'nope')).body.code, 'tenant.not_found');
  assert.equal((await exchange('not-a-jwt', 'alpha')).body.code, 'identity.token_invalid');

  // Timing: exchange (JWKS-verified Zitadel token -> session), 200 sequential calls.
  const xs: number[] = [];
  for (let i = 0; i < 200; i++) { const t = performance.now(); await exchange(ctx.multiUpstream, i % 2 ? 'alpha' : 'cadence'); xs.push(performance.now() - t); }
  results.a = { login_ms: r.ms, zitadel_pages: r.zitadelPages, exchange_ms: { p50: pct(xs, 0.5), p95: pct(xs, 0.95), max: Math.max(...xs) },
    upstream_claims: Object.keys(decodeJwt(ctx.multiUpstream)).sort() };
  await page.context().close();
});

test('(b) agency with its own SSO: staff login federated, still linked to a Party', async () => {
  const page = await shellPage('http://portal.bright.test:8090/');
  const b = await brand(page);
  assert.deepEqual([b.tenant, b.source, b.name], ['bright', 'domain', 'Bright Care']);
  const r = await login(page, 'staffb');
  assert.ok(r.zitadelPages.some((p) => p.startsWith('sso.bright.test')), 'went through the agency identity provider');
  assert.equal(r.org, S.ids.brightOrgId, 'account belongs to the agency-owned organisation');
  assert.equal(r.session?.claims.ten, 'bright');
  assert.equal(r.session?.claims.pty, S.partyIds.staff_b);
  assert.equal((await exchange(r.upstream_access_token, 'alpha')).body.code, 'tenant.no_membership');
  const who = await api('/api/whoami', r.session.token);
  assert.equal(who.body.names[S.partyIds.staff_b], 'Sam Staff');
  ctx.staffUpstream = r.upstream_access_token;
  results.b = { login_ms: r.ms, zitadel_pages: r.zitadelPages };
  await page.context().close();
});

test('(c) tenant discovery: invitation link, custom domain, agency code, remembered choice; branding', async () => {
  // Invitation link on the neutral host decides the tenant and branding before login.
  const page = await shellPage(`http://app.s7.test:8090/i/${S.invitation}`);
  const b = await brand(page);
  assert.deepEqual([b.tenant, b.source, b.name, b.color], ['alpha', 'invitation', 'Atelier Alpha', 'rgb(27, 127, 59)']);
  const r = await login(page, 'invitee');
  assert.equal(r.session?.claims.ten, 'alpha');
  assert.equal(r.session?.claims.pty, S.partyIds.invitee_a, 'invitation linked the account to the invited Party');
  ctx.inviteeUpstream = r.upstream_access_token;

  // Single use: another account cannot take the same invitation.
  const page2 = await shellPage(`http://app.s7.test:8090/i/${S.invitation}`);
  await page2.click('#signin');
  await page2.fill('#loginName', S.users.parent.loginName); await Promise.all([page2.waitForNavigation(), page2.click('#submit-button')]);
  await page2.fill('#password', S.passwords.parent);
  const [resp] = await Promise.all([page2.waitForResponse((x) => new URL(x.url()).pathname === '/callback'), page2.click('#submit-button')]);
  assert.equal(resp.status(), 409); assert.equal((await resp.json()).code, 'invitation.used');
  await page2.context().close();

  const d = async (url: string, cookie?: string) => (await http('GET', url, undefined, cookie ? { cookie } : {})).body;
  assert.deepEqual(await d('http://learn.alpha.test:8090/discover').then((x) => [x.tenant.id, x.source]), ['alpha', 'domain']);
  assert.deepEqual(await d('http://portal.bright.test:8090/discover').then((x) => [x.tenant.id, x.source, x.tenant.sso]), ['bright', 'domain', true]);
  assert.deepEqual(await d('http://app.s7.test:8090/discover?code=cadence').then((x) => [x.tenant.id, x.source]), ['cadence', 'agency_code']);
  assert.deepEqual(await d('http://app.s7.test:8090/discover', 'ap_last_tenant=cadence').then((x) => [x.tenant.id, x.source]), ['cadence', 'remembered']);
  assert.equal((await d('http://app.s7.test:8090/discover?code=zzz')).code, 'tenant.not_found');
  assert.equal((await d('http://app.s7.test:8090/discover')).source, 'none');

  // Remembered choice set by the last login: the neutral host now opens as that tenant.
  const remembered = (await r.page.context().cookies()).find((c) => c.name === 'ap_last_tenant')?.value;
  assert.equal(remembered, 'alpha');
  await r.page.goto('http://app.s7.test:8090/');
  assert.deepEqual(await brand(r.page).then((x) => [x.tenant, x.source]), ['alpha', 'remembered']);
  await r.page.context().close();

  // Branding on Zitadel's hosted login: one label policy per organisation. The agency-owned organisation gets its
  // own; tenants whose staff use personal accounts (platform organisation) all share the platform's.
  const hosted = async (orgId: string) => {
    const p = await (await browser.newContext({ locale: 'en-US' })).newPage();
    const brandingOrgs = new Set<string>();
    p.on('request', (rq) => { const u = new URL(rq.url()); if (u.pathname.startsWith('/ui/login/resources/dynamic')) brandingOrgs.add(u.searchParams.get('orgId') ?? ''); });
    const q = new URLSearchParams({ client_id: S.ids.clientId, redirect_uri: 'http://app.s7.test:8090/callback', response_type: 'code',
      scope: `openid urn:zitadel:iam:org:id:${orgId}`, code_challenge: 'x'.repeat(43), code_challenge_method: 'S256' });
    await p.goto(`${ZITADEL}/oauth/v2/authorize?${q}`);
    const css = await p.evaluate(async () => {
      const links = [...document.querySelectorAll('link[rel=stylesheet]')].map((l) => (l as HTMLLinkElement).href).filter((h) => h.includes('variables'));
      return Promise.all(links.map((h) => fetch(h).then((r) => r.text())));
    });
    const out = { url: p.url(), css: css.join('\n'), orgs: [...brandingOrgs] };
    await p.context().close();
    return out;
  };
  const hb = await hosted(S.ids.brightOrgId);
  const hp = await hosted(S.ids.platformOrgId);
  // SSO-only agency (one IdP, no password): Zitadel renders no page at all and sends the person straight to the
  // agency's own login. Its label policy still applies to any Zitadel page shown (errors, MFA): served per org.
  assert.equal(new URL(hb.url).host, 'sso.bright.test:8080', 'SSO-only organisation skips the hosted login');
  assert.deepEqual(hb.orgs, []);
  const brightCss = await (await fetch(`${ZITADEL}/ui/login/resources/dynamic?orgId=${S.ids.brightOrgId}&default-policy=false&filename=policy/label/css/variables.css`)).text();
  assert.match(brightCss, /rgb\(10, 92, 214\)/, 'agency organisation colour served for its pages');
  assert.deepEqual(hp.orgs, [S.ids.platformOrgId]);
  assert.match(hp.css, /rgb\(68, 68, 68\)/, 'platform colour for personal-account tenants');
  assert.doesNotMatch(hp.css, /rgb\(27, 127, 59\)|rgb\(194, 94, 0\)/, 'no per-tenant colour for platform-organisation tenants');
  results.c = { invite_login_ms: r.ms, hosted_bright_page: hb.url, hosted_platform_page: hp.url };
});

test('fix 5: login CSRF: the callback needs the pre-login cookie of the browser that started it', async () => {
  const start = await fetch('http://app.s7.test:8090/login?tenant=alpha', { redirect: 'manual' });
  const state = new URL(start.headers.get('location')!).searchParams.get('state')!;
  const nonce = /ap_login=([^;]+)/.exec(start.headers.get('set-cookie') ?? '')?.[1] ?? '';
  const cb = (cookie?: string) => http('GET', `http://app.s7.test:8090/callback?state=${state}&code=forged`, undefined, cookie ? { cookie } : {});
  assert.deepEqual(await cb().then((x) => [x.status, x.body.code]), [400, 'login.state_mismatch'], 'no pre-login cookie');
  assert.equal((await cb(`ap_login=${'x'.repeat(24)}`)).body.code, 'login.state_mismatch', 'wrong nonce');
  assert.equal((await cb(`ap_login=${nonce}`)).body.code, 'identity.token_invalid', 'right cookie passes the check (the code is forged)');
  assert.equal((await cb(`ap_login=${nonce}`)).body.code, 'login.state_unknown', 'state is single use');
});

test('fix 6: only an access token for this client is exchanged (an ID token is refused)', async () => {
  assert.ok(ctx.multiIdToken, 'callback exposes the ID token (spike only)');
  const x = await exchange(ctx.multiIdToken, 'alpha');
  assert.deepEqual([x.status, x.body.code], [401, 'identity.token_invalid']);
  const hdr = JSON.parse(Buffer.from(ctx.multiUpstream.split('.')[0], 'base64url').toString());
  assert.equal(hdr.alg, 'RS256');
});

test('fix 7: invitation checks run before it is used; refusals have reason codes', async () => {
  const accept = (up: string, token: string) => http('POST', `${TX}/invitations/accept`, { token }, bearer(up));
  assert.equal((await accept(ctx.multiUpstream, S.invitationBright)).body.code, 'tenant.sso_required', 'platform account refused for an SSO tenant');
  assert.equal((await accept(ctx.staffUpstream, S.invitationBright)).body.code, 'invitation.already_member', 'already linked: reason code, no 500');
  assert.equal((await accept(ctx.multiUpstream, S.invitation2)).body.code, 'invitation.already_member');
  // The positive half (invitation2 still usable by an unlinked account) runs after flow g.
});

test('(d) profile session for a child: server-checked PIN, 5 wrong tries lock the profile only', async () => {
  const page = await shellPage('http://learn.alpha.test:8090/');
  const r = await login(page, 'parent');
  await page.context().close();
  const parent = r.session.token;
  ctx.parentUpstream = r.upstream_access_token;
  ctx.multiA = await fresh(ctx.multiUpstream, 'alpha'); ctx.multiC = await fresh(ctx.multiUpstream, 'cadence');
  assert.equal(r.session.claims.ten, 'alpha');
  const open = (token: string, party: string, pin: string) => http('POST', `${TX}/profile/open`, { party_id: party, pin }, bearer(token));
  const wrong = (pin: string) => String((Number(pin) + 1) % 10000).padStart(4, '0');

  const codes: string[] = [];
  for (let i = 0; i < 5; i++) { const x = await open(parent, S.partyIds.child1, wrong(S.pins.child1)); codes.push(`${x.status}:${x.body.code}:${x.body.params?.remaining ?? ''}`); }
  assert.deepEqual(codes, ['403:profile.pin_invalid:4', '403:profile.pin_invalid:3', '403:profile.pin_invalid:2', '403:profile.pin_invalid:1', '423:profile.locked:']);
  assert.equal((await open(parent, S.partyIds.child1, S.pins.child1)).body.code, 'profile.locked', 'right PIN after lock still refused');

  assert.equal((await api('/api/whoami', parent)).status, 200, 'parent session unaffected');
  assert.equal((await http('POST', `${TX}/refresh`, undefined, bearer(parent))).status, 200, 'parent can still refresh');
  const k2 = await open(parent, S.partyIds.child2, S.pins.child2);
  assert.equal(k2.status, 200, 'other child profile not locked');

  const who = (await api('/api/whoami', k2.body.token)).body;
  assert.deepEqual([who.kind, who.acc, who.pty, who.act_for], ['profile', r.session.claims.acc, S.partyIds.parent_a, S.partyIds.child2]);
  assert.equal((await open(k2.body.token, S.partyIds.child1, S.pins.child1)).body.code, 'principal.kind_not_allowed');
  assert.equal((await http('POST', `${TX}/guest`, { record_id: 'rec-a1' }, bearer(k2.body.token))).body.code, 'principal.kind_not_allowed');
  assert.ok(!JSON.stringify(decodeJwt(k2.body.token)).includes(S.pins.child2), 'PIN never in the token');
  // Not a guardian / other tenant.
  assert.equal((await open(ctx.multiA, S.partyIds.child2, S.pins.child2)).body.code, 'profile.not_guardian');
  // The seed holds an alpha guardian row whose guardian is multi's cadence Party: only RLS stops this.
  assert.equal((await open(ctx.multiC, S.partyIds.child2, S.pins.child2)).body.code, 'profile.not_guardian', 'cross-tenant guardian row invisible');
  results.d = { login_ms: r.ms, codes };
});

test('fix 3: a profile session sees only its acting-for Party (not the sibling, not the parent)', async () => {
  const parent = await fresh(ctx.parentUpstream, 'alpha');
  const k2 = await http('POST', `${TX}/profile/open`, { party_id: S.partyIds.child2, pin: S.pins.child2 }, bearer(parent));
  assert.equal(k2.status, 200);
  assert.deepEqual((await api('/api/parties', k2.body.token)).body.parties.map((x: any) => x.id), [S.partyIds.child2]);
  assert.equal((await api('/api/records/rec-k2', k2.body.token)).body.title, 'Alpha room of child 2');
  assert.equal((await api('/api/records/rec-k1', k2.body.token)).body.code, 'record.not_found', "sibling's record hidden");
  assert.equal((await api('/api/records/rec-a1', k2.body.token)).body.code, 'record.not_found', "parent's record hidden");
  assert.equal((await api('/api/records/rec-k1', parent)).status, 200, 'the parent session still sees it');
});

test('fix 4a: derived tokens (profile, guest) never outlive the session that created them', async () => {
  const parent = await fresh(ctx.parentUpstream, 'alpha');
  const coord = await fresh(ctx.multiUpstream, 'cadence');
  await new Promise((res) => setTimeout(res, 1100)); // an uncapped token issued now would expire after its parent
  const k2 = await http('POST', `${TX}/profile/open`, { party_id: S.partyIds.child2, pin: S.pins.child2 }, bearer(parent));
  assert.ok(decodeJwt(k2.body.token).exp <= decodeJwt(parent).exp, 'profile exp <= parent exp');
  const g = await http('POST', `${TX}/guest`, { record_id: 'rec-c1', ttl_seconds: 600 }, bearer(coord));
  assert.equal(g.status, 200);
  assert.ok(decodeJwt(g.body.token).exp <= decodeJwt(coord).exp, 'guest exp <= minting session exp');
});

test('(e) guest principal: signed, scoped to one record, expires', async () => {
  ctx.multiA = await fresh(ctx.multiUpstream, 'alpha'); ctx.multiC = await fresh(ctx.multiUpstream, 'cadence');
  const mint = (token: string, record: string, ttl = 4) => http('POST', `${TX}/guest`, { record_id: record, ttl_seconds: ttl }, bearer(token));
  const g = await mint(ctx.multiC, 'rec-c1');
  assert.equal(g.status, 200);

  const claims = decodeJwt(g.body.token);
  assert.deepEqual([claims.kind, claims.ten, claims.acc, claims.rec], ['guest', 'cadence', null, 'rec-c1']);
  assert.equal((await api('/api/records/rec-c1', g.body.token)).body.title, 'Cadence video room 1');
  assert.equal((await api('/api/records/rec-c2', g.body.token)).body.code, 'guest.out_of_scope');
  assert.equal((await api('/api/parties', g.body.token)).body.code, 'guest.out_of_scope');
  assert.equal((await http('POST', `${TX}/api/messaging/resolve`, { party_id: S.partyIds.other_c, channel: 'email' }, bearer(g.body.token))).body.code, 'principal.kind_not_allowed');
  const [h, , sig] = g.body.token.split('.');
  const forged = Buffer.from(JSON.stringify({ ...claims, rec: 'rec-c2' })).toString('base64url');
  assert.equal((await api('/api/records/rec-c2', `${h}.${forged}.${sig}`)).body.code, 'session.invalid');
  assert.equal((await mint(ctx.multiA, 'rec-a1')).body.code, 'guest.not_allowed', 'a tutor cannot mint guests');
  assert.equal((await mint(ctx.multiC, 'rec-a1')).body.code, 'record.not_found', 'record of another tenant');
  assert.equal((await mint(ctx.multiC, 'rec-c1', 9999)).body.code, 'guest.ttl_too_long');
  await new Promise((r) => setTimeout(r, 5000));
  assert.equal((await api('/api/records/rec-c1', g.body.token)).body.code, 'session.expired');
});

test('(g) phone-only account: no email contact point; messaging never uses the login identifier', async () => {
  const page = await shellPage('http://app.s7.test:8090/?code=CADENCE');
  assert.deepEqual(await brand(page).then((x) => [x.tenant, x.source]), ['cadence', 'agency_code']);
  const r = await login(page, 'phoneonly');
  await page.context().close();
  ctx.phoneUpstream = r.upstream_access_token;
  assert.equal(r.session?.claims.pty, S.partyIds.phone_c);
  // What the identity provider knows about this account (synthetic login email, if Zitadel required one).
  const ui = await http('GET', `${ZITADEL}/oidc/v1/userinfo`, undefined, bearer(r.upstream_access_token));
  const loginEmail = ui.body.email as string | undefined;
  const res = (party: string, channel: string, token = r.session.token) => http('POST', `${TX}/api/messaging/resolve`, { party_id: party, channel }, bearer(token));
  const email = await res(S.partyIds.phone_c, 'email');
  assert.equal(email.status, 422); assert.equal(email.body.code, 'messaging.no_contact_point');
  assert.equal((await res(S.partyIds.phone_c, 'sms')).body.value, '+33600000001');
  // A child with no contact point is reached through the guardian, or not at all.
  ctx.parentA = await fresh(ctx.parentUpstream, 'alpha');
  const child = await res(S.partyIds.child1, 'email', ctx.parentA);
  assert.deepEqual([child.body.via, child.body.value], ['guardian', 'paul@example.test']);
  assert.equal((await res(S.partyIds.child1, 'sms', ctx.parentA)).body.code, 'messaging.no_contact_point');

  // Fitness check: messaging code must not import identity or read login fields.
  const src = readFileSync('/t/tx-src/messaging.ts', 'utf8');
  assert.doesNotMatch(src, /from '\.\/identity/);
  assert.doesNotMatch(src, /preferred_username|loginName|login_name|account_links|userinfo|claims/);
  const others = readdirSync('/t/tx-src').filter((f) => f !== 'identity.ts' && f !== 'server.ts');
  for (const f of others) assert.doesNotMatch(readFileSync(`/t/tx-src/${f}`, 'utf8'), /zitadel/i, `${f} must not know the identity provider`);
  results.g = { login_ms: r.ms, login_email_in_idp: loginEmail, zitadel_phone_only_without_email: S.phoneOnlyWithoutEmail };
});

test('fix 9: messaging resolution: self, guardian or staff only; input validated', async () => {
  const phone = await fresh(ctx.phoneUpstream, 'cadence');
  const res = (party: string, channel: string, token = phone) => http('POST', `${TX}/api/messaging/resolve`, { party_id: party, channel }, bearer(token));
  assert.equal((await res(S.partyIds.other_c, 'email')).body.code, 'messaging.not_allowed', 'a tutor cannot resolve another Party');
  const coord = await fresh(ctx.multiUpstream, 'cadence');
  assert.equal((await res(S.partyIds.other_c, 'email', coord)).body.code, 'messaging.no_contact_point', 'a coordinator may resolve');
  assert.deepEqual(await res('not-a-uuid', 'email').then((x) => [x.status, x.body.code]), [400, 'request.invalid']);
  assert.deepEqual(await res(S.partyIds.phone_c, 'pigeon').then((x) => [x.status, x.body.code]), [400, 'request.invalid']);
});

test('fix 7 (positive): the refused attempts did not burn invitation2', async () => {
  const acc = await http('POST', `${TX}/invitations/accept`, { token: S.invitation2 }, bearer(ctx.phoneUpstream));
  assert.deepEqual([acc.status, acc.body.claims?.ten, acc.body.claims?.pty], [200, 'alpha', S.partyIds.invitee2_a]);
});

test('fix 1a: refresh repeats every exchange check (account link removed)', async () => {
  const inv = await fresh(ctx.inviteeUpstream, 'alpha');
  assert.equal((await http('POST', `${TX}/refresh`, undefined, bearer(inv))).status, 200);
  const del = await http('POST', `${TX}/admin/links/delete`, { account_id: S.users.invitee.id, tenant: 'alpha' }, { 'x-admin-token': process.env.TX_ADMIN_TOKEN! });
  assert.equal(del.body.deleted, 1);
  assert.equal((await http('POST', `${TX}/refresh`, undefined, bearer(inv))).body.code, 'tenant.no_membership', 'refresh after unlink');
  assert.equal((await exchange(ctx.inviteeUpstream, 'alpha')).body.code, 'tenant.no_membership');
});

test('fix 4b: opening a profile re-checks the parent membership', async () => {
  const par = await fresh(ctx.parentUpstream, 'alpha');
  const end = await http('POST', `${TX}/admin/memberships/end`, { tenant: 'alpha', party_id: S.partyIds.parent_a }, { 'x-admin-token': process.env.TX_ADMIN_TOKEN! });
  assert.equal(end.body.ended, 1);
  const prof = await http('POST', `${TX}/profile/open`, { party_id: S.partyIds.child2, pin: S.pins.child2 }, bearer(par));
  assert.equal(prof.body.code, 'membership.ended');
});

test('(f) revocation: end-dated membership refuses the next exchange; existing session cut within its lifetime', async () => {
  ctx.multiC = await fresh(ctx.multiUpstream, 'cadence');
  assert.equal((await http('POST', `${TX}/refresh`, undefined, bearer(ctx.multiC))).status, 200);
  const live = (await exchange(ctx.multiUpstream, 'cadence')).body.token;
  const end = await http('POST', `${TX}/admin/memberships/end`, { tenant: 'cadence', party_id: S.partyIds.multi_c }, { 'x-admin-token': process.env.TX_ADMIN_TOKEN! });
  assert.equal(end.body.ended, 1);
  const t0 = Date.now();
  const x = await exchange(ctx.multiUpstream, 'cadence');
  assert.equal(x.status, 403); assert.equal(x.body.code, 'membership.ended'); assert.ok(x.body.params.ended_at);
  assert.equal((await http('POST', `${TX}/refresh`, undefined, bearer(live))).body.code, 'membership.ended');
  assert.equal((await exchange(ctx.multiUpstream, 'alpha')).status, 200, 'the other agency is unaffected');
  // The stateless session keeps working until it expires, never longer.
  let stillValid = 0;
  for (;;) {
    const w = await api('/api/whoami', live);
    if (w.status !== 200) { assert.equal(w.body.code, 'session.expired'); break; }
    stillValid = Date.now() - t0;
    assert.ok(stillValid <= TTL * 1000 + 1000, 'cut within the token lifetime');
    await new Promise((r) => setTimeout(r, 250));
  }
  results.f = { session_cut_after_ms: Date.now() - t0, last_valid_after_ms: stillValid, ttl_seconds: TTL };
});

test('fix H1: identity and messaging code holds no role or relationship-type names (config owns them)', async () => {
  const names = ['tutor', 'family', 'coordinator', 'staff', 'guardian_of']; // seeded by the pack/tenant config
  for (const f of readdirSync('/t/tx-src')) {
    const code = readFileSync(`/t/tx-src/${f}`, 'utf8').split('\n')
      .filter((l) => !/^\s*'[a-z_.]+': \{ default:/.test(l)) // the declared config registry itself
      .join('\n');
    for (const n of names) assert.doesNotMatch(code, new RegExp(`'${n}'`), `${f} hard-codes '${n}'`);
  }
});

test('fix 1b + 2: upstream expiry bounds every session: switch, refresh and derived tokens', async () => {
  const pat = readFileSync(`${LOCAL}/bootstrap/admin.pat`, 'utf8').trim();
  const cur = (await http('GET', `${ZITADEL}/admin/v1/settings/oidc`, undefined, bearer(pat))).body.settings;
  const keep = { accessTokenLifetime: cur.accessTokenLifetime, idTokenLifetime: cur.idTokenLifetime,
    refreshTokenIdleExpiration: cur.refreshTokenIdleExpiration, refreshTokenExpiration: cur.refreshTokenExpiration };
  const SHORT = 8; // shorter than the session TTL, so an uncapped session would outlive the upstream token
  const set = await http('PUT', `${ZITADEL}/admin/v1/settings/oidc`, { ...keep, accessTokenLifetime: `${SHORT}s` }, bearer(pat));
  assert.equal(set.status, 200, JSON.stringify(set.body));
  try {
    const page = await shellPage('http://app.s7.test:8090/');
    const r = await login(page, 'multi');
    const up = decodeJwt(r.upstream_access_token);
    assert.ok(up.exp - up.iat <= SHORT, `upstream lifetime ${up.exp - up.iat}s`);
    await page.goto('http://app.s7.test:8090/switch?tenant=alpha');
    const s = JSON.parse(await page.locator('#result').textContent() ?? '{}').session;
    assert.equal(s.claims.uexp, up.exp);
    assert.ok(s.claims.exp <= up.exp, 'session capped at the upstream expiry');
    await new Promise((res) => setTimeout(res, (up.exp + 1) * 1000 - Date.now() + 100));
    const sw = await page.goto('http://app.s7.test:8090/switch?tenant=cadence');
    assert.equal(sw!.status(), 401);
    assert.equal((await sw!.json()).code, 'identity.upstream_expired', '/switch refused after upstream expiry');
    assert.equal((await exchange(r.upstream_access_token, 'alpha')).body.code, 'identity.token_invalid');
    const rf = await http('POST', `${TX}/refresh`, undefined, bearer(s.token));
    assert.equal(rf.status, 401, 'refresh refused after upstream expiry');
    await page.context().close();
    results.h = { upstream_lifetime_s: up.exp - up.iat, session_exp_minus_uexp: s.claims.exp - up.exp, refresh_code: rf.body.code };
  } finally {
    await http('PUT', `${ZITADEL}/admin/v1/settings/oidc`, keep, bearer(pat));
  }
});
