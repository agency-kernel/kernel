// Browser helpers for the S9 tests: discovery entry points, login steps, branding probes, token scan, timings.
import assert from 'node:assert/strict';
import type { Browser, BrowserContext, Page } from 'playwright';
import { playwright, readJson, writeJson, LOCAL, APP, ALPHA_DOMAIN, ADMIN_TOKEN, http, freshTotp } from './lib.ts';

export const U = readJson(`${LOCAL}/users.json`);
// Tests that change a password or enrol a factor persist it, so later runs (mutation check) use what Zitadel has.
export function saveUser(key: string, patch: Record<string, unknown>) {
  Object.assign(U[key], patch);
  const disk = readJson(`${LOCAL}/users.json`);
  disk[key] = { ...(disk[key] ?? U[key]), ...patch };
  writeJson(`${LOCAL}/users.json`, disk);
}
export const TENANTS = readJson(new URL('../config/tenants.json', import.meta.url).pathname).tenants as Record<string, any>;
export const LOCALE: Record<string, string> = { alpha: 'en-GB', cadence: 'fr-FR' };
let browser: Browser;
export async function launch() { browser ??= await playwright.chromium.launch(); return browser; }
export async function closeBrowser() { await browser?.close(); }

// Everything the browser saw: URLs of every request and the body of every HTML document (for the token scan).
export type Seen = { urls: string[]; docs: { url: string; body: string }[] };
export async function context(locale = 'en-GB'): Promise<{ ctx: BrowserContext; page: Page; seen: Seen }> {
  const ctx = await (await launch()).newContext({ locale });
  const seen: Seen = { urls: [], docs: [] };
  ctx.on('request', (r) => { seen.urls.push(r.url()); });
  ctx.on('response', async (r) => {
    if (r.request().resourceType() !== 'document' && r.request().resourceType() !== 'fetch') return;
    try { seen.docs.push({ url: r.url(), body: await r.text() }); } catch { /* redirects have no body */ }
  });
  const page = await ctx.newPage();
  return { ctx, page, seen };
}

// Tenant discovery entry points (the app decides; the login UI shows the branding the redirect URI carries).
export async function startAt(page: Page, tenant: string, how: 'domain' | 'code' | 'invitation' | 'remembered' | 'path') {
  if (how === 'domain') await page.goto(`${ALPHA_DOMAIN}/`);
  else if (how === 'code') await page.goto(`${APP}/?code=${TENANTS[tenant].agency_code.toLowerCase()}`);
  else if (how === 'invitation') await page.goto(`${APP}/i/${U._invitations[tenant]}`);
  else if (how === 'remembered') {
    await page.context().addCookies([{ name: 'ap_last_tenant', value: tenant, url: APP }]);
    await page.goto(`${APP}/`);
  } else { await page.goto(`${APP}/t/${tenant}/login`); return; }
  assert.equal(await page.getAttribute('html', 'data-tenant'), tenant, `app shell discovered ${tenant} by ${how}`);
  assert.equal(await page.getAttribute('html', 'data-source'), how === 'code' ? 'agency_code' : how);
  await page.click('#signin');
  await page.waitForURL(/login\.s9\.localhost.*\/f\//);
}

export async function brand(page: Page) {
  return page.evaluate(() => ({
    tenant: document.documentElement.dataset.tenant,
    name: document.getElementById('brand-name')?.textContent,
    logo: (document.getElementById('logo') as HTMLImageElement | null)?.getAttribute('src'),
    logoLoaded: (document.getElementById('logo') as HTMLImageElement | null)?.naturalWidth ?? 0,
    primary: getComputedStyle(document.querySelector('.card')!).borderTopColor,
    background: getComputedStyle(document.body).backgroundColor,
    step: document.getElementById('step-title')?.textContent,
    lang: document.documentElement.lang,
  }));
}
const hex = (rgb: string) => '#' + (rgb.match(/\d+/g) ?? []).slice(0, 3).map((n) => Number(n).toString(16).padStart(2, '0')).join('');

// Asserts the page shows this tenant's logo, name and colours; records the step for the per-step branding table.
export const brandLog: { tenant: string; step: string; name: string; primary: string; background: string; logo: string }[] = [];
export async function assertBrand(page: Page, tenant: string) {
  const b = await brand(page);
  const want = TENANTS[tenant];
  assert.equal(b.tenant, tenant, `page tenant on ${page.url()}`);
  assert.equal(b.name, want.name);
  assert.equal(b.logo, `/brand/${tenant}/logo.svg`);
  assert.ok(b.logoLoaded > 0, 'logo loaded');
  assert.equal(hex(b.primary), want.branding.primary);
  assert.equal(hex(b.background), want.branding.background);
  brandLog.push({ tenant, step: String(b.step), name: String(b.name), primary: hex(b.primary), background: hex(b.background), logo: String(b.logo) });
  return b;
}

export const timings: Record<string, number[]> = {};
export async function timed<T>(label: string, fn: () => Promise<T>) {
  const t = performance.now();
  const out = await fn();
  (timings[label] ??= []).push(performance.now() - t);
  return out;
}

export async function identifier(page: Page, id: string, method: 'password' | 'passkey' = 'password') {
  await page.fill('#identifier', id);
  await timed('identifier → next page', () => page.click(method === 'password' ? '#continue' : '#use-passkey'));
}
export async function password(page: Page, pw: string) {
  await page.fill('#password', pw);
  await timed('password → next page', () => page.click('#sign-in'));
}
export async function skipEnrolment(page: Page) {
  if (await page.locator('#enrol-skip').count()) await page.click('#enrol-skip');
}

// Signed in at the app: the session cookie holds S7's session token for this tenant and account.
export async function assertSignedIn(page: Page, tenant: string, userKey: string, org?: string) {
  await page.waitForSelector('#signed-in', { timeout: 15000 }).catch(async (e) => {
    assert.fail(`not signed in at the app: ${await pageState(page)} (${String(e).split('\n')[0]})`);
  });
  assert.equal(await page.getAttribute('#signed-in', 'data-tenant'), tenant);
  // Same browser, same origin: the HttpOnly session cookie goes with the navigation (the app's CSP forbids fetch).
  const r = await page.goto(`${new URL(page.url()).origin}/api/whoami`);
  const s = await r!.json();
  assert.equal(r!.status(), 200, JSON.stringify(s));
  assert.equal(s.ten, tenant);
  assert.equal(s.acc, U[userKey].id);
  assert.equal(s.kind, 'account');
  if (org) assert.equal(s.org, org);
  return s;
}

export function reason(page: Page) { return page.getAttribute('#refusal', 'data-reason'); }

export const currentTotp = (key: string) => freshTotp(U[key].totp);

// What the page shows, for assertion messages: a failed step assertion then names the reason code, not just "0".
export async function pageState(page: Page) {
  const s = await page.evaluate(() => ({
    step: document.getElementById('step-title')?.textContent?.trim(),
    reason: document.getElementById('refusal')?.dataset.reason,
    forms: [...document.querySelectorAll('form[id]')].map((f) => f.id),
  })).catch((e) => ({ error: String(e) }));
  return JSON.stringify({ url: page.url(), ...s });
}
// Asserts the page shows `selector`; on failure the message carries the page's reason code, step and forms.
export async function assertShows(page: Page, selector: string, what: string) {
  if (await page.locator(selector).count()) return;
  assert.fail(`${what}: ${selector} not on the page ${await pageState(page)}`);
}

export async function outbox(to: string) {
  const { readFileSync, existsSync } = await import('node:fs');
  const f = `${LOCAL}/outbox/messages.jsonl`;
  if (!existsSync(f)) return [];
  return readFileSync(f, 'utf8').trim().split('\n').filter(Boolean).map((l) => JSON.parse(l)).filter((m) => m.to === to);
}

export async function virtualAuthenticator(page: Page) {
  const cdp = await page.context().newCDPSession(page);
  await cdp.send('WebAuthn.enable');
  const { authenticatorId } = await cdp.send('WebAuthn.addVirtualAuthenticator', {
    options: { protocol: 'ctap2', transport: 'internal', hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
  });
  return { cdp, authenticatorId };
}

// A fresh password account in the platform organisation, linked to the tenant for the app: tests that change an
// account (passkey, factors) use one per run, so a second run (mutation check) starts from the same state.
let freshCount = 0;
export async function freshUser(tenant: string, prefix: string, opts: { phone?: string; totp?: boolean } = {}) {
  const { readFileSync, writeFileSync } = await import('node:fs');
  const pat = readFileSync(`${LOCAL}/bootstrap/admin.pat`, 'utf8').trim();
  const auth = { authorization: `Bearer ${pat}` };
  const stFile = `${LOCAL}/state/state.json`;
  const st = JSON.parse(readFileSync(stFile, 'utf8'));
  const username = `${prefix}.${tenant}.${Date.now().toString(36)}${(freshCount++).toString(36)}`;
  const password = `Ee5!${Math.random().toString(36).slice(2)}Z`;
  // Phone-only accounts carry a synthetic `.invalid` login email (S17); recovery goes to the verified phone.
  const email = opts.phone ? `${username}@login.accounts.invalid` : `${username}@example.test`;
  const r = await http('POST', 'http://localhost:18080/v2/users/human', { username, organization: { orgId: st.platformOrgId },
    profile: { givenName: prefix, familyName: tenant }, email: { email, isVerified: true },
    ...(opts.phone ? { phone: { phone: opts.phone, isVerified: true } } : {}),
    password: { password, changeRequired: false } }, auth);
  if (r.status >= 300) throw new Error(`fresh user: ${r.status} ${JSON.stringify(r.body)}`);
  const id = r.body.userId as string;
  let secret: string | undefined;
  if (opts.totp) {
    const reg = await http('POST', `http://localhost:18080/v2/users/${id}/totp`, {}, auth);
    secret = reg.body.secret;
    const v = await http('POST', `http://localhost:18080/v2/users/${id}/totp/verify`, { code: await freshTotp(secret!) }, auth);
    if (v.status >= 300) throw new Error(`fresh user totp: ${v.status} ${JSON.stringify(v.body)}`);
  }
  const cur = JSON.parse(readFileSync(stFile, 'utf8'));
  cur.links[id] = [tenant];
  writeFileSync(stFile, JSON.stringify(cur));
  U[username] = { id, username, password, email: opts.phone ? undefined : email, phone: opts.phone, totp: secret, tenant };
  return username;
}

export const loginAdmin = (path: string, body?: unknown) =>
  http(body === undefined ? 'GET' : 'POST', `http://127.0.0.1:18100${path}`, body, { 'x-admin-token': ADMIN_TOKEN });
export const flowId = (page: Page) => new URL(page.url()).pathname.split('/')[2];
