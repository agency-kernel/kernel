// Spike S9: our own login UI on Zitadel's v2 session, user, OIDC and IdP intent APIs, branded per agency.
//
// Zitadel sends the browser here with ?authRequest=V2_… (the app's Login V2 base URI). We open a login flow bound
// to this browser (pre-login cookie nonce), run the steps through Zitadel's APIs with the login client's PAT, and
// finish the auth request with the Zitadel session: Zitadel then redirects to the app with an authorization code,
// which the app redeems with PKCE and hands to S7's token exchange.
//
// Walls, each with a test that fails without it (tests/security.test.ts, tests/policy.test.ts, mutation run in
// tests/mutate.ts): CSRF token on every form · flow bound to the browser by a cookie nonce · one request at a time
// per flow, each action allowed only from its steps, results committed once · finish only when Zitadel's session is
// the flow's user with every factor the policy requires (policy.ts) · rate limits per IP and per account, the tenant
// limit slows down instead of refusing · no user enumeration (same answers; unknown and locked accounts take the
// time of a real check) · Zitadel's lockout policy · no tokens in URLs or pages · strict CSP · reason codes.
import { createServer, type IncomingMessage, type ServerResponse } from 'node:http';
import { readFileSync, appendFileSync, mkdirSync } from 'node:fs';
import { randomBytes } from 'node:crypto';
import { fileURLToPath } from 'node:url';
import { cfg, tenant, tenantByCode, tenantByDomain, pickLocale, NEUTRAL, setOverride, clearOverrides, t as tr, type Tenant } from '../shared/config.ts';
import { Refusal, REASONS, type Reason } from '../shared/reasons.ts';
import { cookies, hmac, readForm, safeEqual, send, sleep } from '../shared/http.ts';
import * as Z from '../shared/zitadel.ts';
import * as V from './views.ts';
import { requirement, satisfies, type FirstFactor, type Requirement } from './policy.ts';

const PORT = 18100;
const ORIGIN = `http://login.s9.localhost:${PORT}`;
const RP_ID = 'login.s9.localhost';                     // WebAuthn relying party: the login host
const KEY = process.env.LOGIN_COOKIE_KEY!;
const LOCAL = process.env.S9_LOCAL!;
const STATIC = fileURLToPath(new URL('../../static/', import.meta.url));
const LOGOS = fileURLToPath(new URL('../../config/logos/', import.meta.url));
const state = () => JSON.parse(readFileSync(`${LOCAL}/state/state.json`, 'utf8')) as {
  platformOrgId: string; staffOrgs: Record<string, string>; idps: Record<string, string> };

// ---------- login flows (server side; the browser holds only the flow id and the cookie nonce)
type Step = 'identifier' | 'password' | 'passkey' | 'mfa' | 'enrol' | 'enrol_totp' | 'enrol_passkey' | 'reset_start' | 'reset_code';
type Flow = {
  id: string; nonce: string; authRequestId: string; tenantId: string; rpOrigin: string; createdAt: number; step: Step;
  identifier?: string; userId?: string | null; session?: Z.Session; passkeyId?: string; intentId?: string;
  first?: FirstFactor; req?: Requirement; reset?: { userId: string | null; issuedAt: number }; notice?: V.Notice;
  busy?: boolean;
};
const flows = new Map<string, Flow>();
const flowCookie = (id: string) => `__Host-ap_flow_${id}`;
const csrfFor = (f: Flow) => hmac(KEY, `csrf:${f.id}`);

function loadFlow(req: IncomingMessage, id: string): Flow {
  const f = flows.get(id);
  if (!f || Date.now() - f.createdAt > cfg('login.flow.max_seconds') * 1000) { flows.delete(id); throw new Refusal('login.state_unknown'); }
  // The flow is bound to the browser that started it: the pre-login cookie nonce must match (constant time).
  if (!safeEqual(cookies(req)[flowCookie(id)] ?? '', f.nonce)) throw new Refusal('login.state_mismatch');
  return f;
}

// CSRF: every state-changing request carries the flow's token (form field or header) and comes from our origin.
function checkCsrf(req: IncomingMessage, f: Flow, form: Record<string, string>) {
  const origin = req.headers.origin;
  if (origin && origin !== ORIGIN) throw new Refusal('request.origin_invalid');
  const token = form.csrf ?? String(req.headers['x-csrf-token'] ?? '');
  if (!safeEqual(token, csrfFor(f))) throw new Refusal('request.csrf_invalid');
}

// One request at a time per flow: a second request while one is in flight is refused, so two posts can never
// interleave their awaits on the same flow (one account's session finishing another account's sign-in).
async function locked<T>(f: Flow, fn: () => Promise<T>): Promise<T> {
  if (f.busy) throw new Refusal('login.busy');
  f.busy = true;
  try { return await fn(); } finally { f.busy = false; }
}

// Each action is allowed only from the steps that offer it.
const ALLOWED: Record<string, Step[]> = {
  identifier: ['identifier'], sso: ['identifier'], agency: ['identifier'],
  password: ['password'],
  'passkey/options': ['passkey'], 'passkey/verify': ['passkey'],
  totp: ['mfa'], 'mfa/webauthn/options': ['mfa'], 'mfa/webauthn/verify': ['mfa'],
  enrol: ['enrol'], 'enrol/totp': ['enrol_totp'], 'enrol/passkey/options': ['enrol_passkey'], 'enrol/passkey/verify': ['enrol_passkey'],
  reset: ['identifier', 'password', 'reset_start', 'reset_code'], 'reset/start': ['reset_start'], 'reset/finish': ['reset_code'],
  restart: ['identifier', 'password', 'passkey', 'mfa', 'enrol', 'enrol_totp', 'enrol_passkey', 'reset_start', 'reset_code'],
};
function stepGuard(f: Flow, action: string) {
  if (!ALLOWED[action]?.includes(f.step)) throw new Refusal('login.step_invalid', { step: f.step });
}

// ---------- rate limits: per client IP first, then per account (resolved account id and normalised name, so the
// user name and the email of one account share a budget, and unknown names count the same). The tenant-wide limit
// slows every attempt down instead of refusing, so one client cannot lock a whole agency out.
const hits = new Map<string, number[]>();
function limited(key: string, max: number, windowS: number) {
  const now = Date.now(), cut = now - windowS * 1000;
  const xs = (hits.get(key) ?? []).filter((x) => x > cut);
  xs.push(now);
  hits.set(key, xs);
  return xs.length > max;
}
const normName = (s: string) => s.normalize('NFKC').trim().toLowerCase();
// The client's address: the socket peer, unless the peer is a declared trusted proxy; then the nearest address in
// X-Forwarded-For that is not a trusted proxy. A forwarded header from anyone else is ignored.
function clientIp(req: IncomingMessage) {
  const plain = (a: string) => a.trim().replace(/^::ffff:/, '');
  const peer = plain(req.socket.remoteAddress ?? '');
  const trusted = cfg<string[]>('login.client_ip.trusted_proxies');
  if (!trusted.includes(peer)) return peer;
  const hops = String(req.headers['x-forwarded-for'] ?? '').split(',').map(plain).filter(Boolean);
  for (let i = hops.length - 1; i >= 0; i--) if (!trusted.includes(hops[i])) return hops[i];
  return peer;
}
async function rateLimit(req: IncomingMessage, f: Flow, keys: { name?: string; userId?: string | null }) {
  if (limited(`ip|${clientIp(req)}`, cfg('login.rate.ip.max_attempts'), cfg('login.rate.ip.window_seconds'))) {
    throw new Refusal('login.rate_limited');
  }
  const buckets = [keys.name ? `name|${normName(keys.name)}` : '', keys.userId ? `uid|${keys.userId}` : ''].filter(Boolean);
  let over = false;
  for (const b of buckets) over = limited(b, cfg('login.rate.account.max_attempts'), cfg('login.rate.account.window_seconds')) || over;
  if (over) throw new Refusal('login.rate_limited');
  if (limited(`ten|${f.tenantId || '_neutral'}`, cfg('login.rate.tenant.max_attempts', f.tenantId), cfg('login.rate.tenant.window_seconds', f.tenantId))) {
    await sleep(cfg('login.rate.tenant.delay_ms', f.tenantId));
  }
}

// ---------- accounts: password accounts are personal accounts in the platform organisation (ADR 006)
async function resolveUser(identifier: string): Promise<string | null> {
  const id = identifier.trim();
  if (!id || id.length > 200) return null;
  const org = { organizationIdQuery: { organizationId: state().platformOrgId } };
  const q = id.includes('@')
    ? { emailQuery: { emailAddress: id, method: 'TEXT_QUERY_METHOD_EQUALS_IGNORE_CASE' } }
    : { userNameQuery: { userName: id, method: 'TEXT_QUERY_METHOD_EQUALS_IGNORE_CASE' } };
  const found = await Z.findUsers([q, org]);
  return found.length === 1 ? String(found[0].userId) : null;
}

// Unknown and locked accounts must cost what a real check costs: Zitadel answers them in 10-40 ms, a wrong password
// in about 900 ms, a wrong reset code in about 25 ms. We wait for a duration drawn from recent real checks of the same
// kind (or a configured start value). A decoy account in Zitadel was tried first and dropped: its checks slowed from
// 0.9 s to 9.9 s after about 50 failures, which itself told decoy answers apart.
type CheckKind = 'password' | 'reset';
const samples: Record<CheckKind, number[]> = { password: [], reset: [] };
function record(kind: CheckKind, ms: number) {
  samples[kind].push(ms);
  if (samples[kind].length > 64) samples[kind].shift();
}
async function mimic(kind: CheckKind, startedAt: number) {
  const xs = samples[kind];
  const target = xs.length ? xs[Math.floor(Math.random() * xs.length)]
    : kind === 'password' ? cfg('login.mimic.password_initial_ms') : cfg('login.mimic.reset_initial_ms');
  const left = target - (performance.now() - startedAt);
  if (left > 0) await sleep(left);
}

const PASSWORD_INVALID = 'COMMAND-3M0fs';
async function checkPassword(userId: string | null, password: string): Promise<Z.Session> {
  const t0 = performance.now();
  if (!userId) { await mimic('password', t0); throw new Refusal('login.failed'); }
  try {
    const s = await Z.createSession({ user: { userId }, password: { password } });
    record('password', performance.now() - t0);
    return { sessionId: s.sessionId, sessionToken: s.sessionToken };
  } catch (e) {
    if (!(e instanceof Z.ZitadelError)) throw e;
    // A locked (Zitadel lockout policy) or inactive account answers at once, without a hash: wait like one.
    if (e.id === PASSWORD_INVALID) record('password', performance.now() - t0);
    else await mimic('password', t0);
    throw new Refusal('login.failed');
  }
}

// The factors this sign-in needs: the account's methods and its organisation's login policy (forceMfa).
async function requirementFor(f: Flow, userId: string, first: FirstFactor): Promise<Requirement> {
  const [methods, user] = await Promise.all([Z.authMethods(userId), Z.getUser(userId)]);
  const settings = await Z.loginSettings(String(user.details?.resourceOwner ?? ''));
  return requirement(methods, settings, first, tenant(f.tenantId)?.enrolment === 'offer');
}
function refuseUnmet(r: Requirement): asserts r is Extract<Requirement, { ok: true }> {
  if (!r.ok && r.reason === 'mfa.unsupported') throw new Refusal('mfa.unsupported', { detail: r.detail });
  if (!r.ok) throw new Refusal('mfa.unknown_method', { detail: r.detail });
}

// After the first factor: the second step if the policy requires one, enrolment if required or offered, else done.
async function afterFirstFactor(f: Flow, res: ServerResponse, json = false) {
  const r = f.req!;
  refuseUnmet(r);
  const next: Step | null = r.mfa && r.options.length ? 'mfa' : r.enrol !== 'none' ? 'enrol' : null;
  if (!next) return finish(f, res, json);
  f.step = next;
  if (json) return send(res, 200, { redirect: `/f/${f.id}` });
  return go(res, f, next);
}

// The last wall: Zitadel's own view of the session must be this flow's user with every required factor.
async function finish(f: Flow, res: ServerResponse, json = false) {
  const s = f.session ? await Z.getSession(f.session).catch(() => undefined) : undefined;
  if (!f.req || !satisfies(s?.factors, f.req, f.userId)) throw new Refusal('login.incomplete');
  const callbackUrl = await Z.finishAuthRequest(f.authRequestId, f.session!);
  flows.delete(f.id);
  const clear = `${flowCookie(f.id)}=; Path=/; Max-Age=0; Secure; HttpOnly; SameSite=Lax`;
  if (json) return send(res, 200, { redirect: callbackUrl }, { 'set-cookie': clear });
  send(res, 303, '', { location: callbackUrl, 'set-cookie': clear });
}

function go(res: ServerResponse, f: Flow, step: Step, notice?: V.Notice) {
  f.step = step;
  f.notice = notice;
  send(res, 303, '', { location: `/f/${f.id}` });
}

// ---------- outbox: reset codes are captured, never sent (stands in for the messaging adapter, ADR 010)
function capture(msg: Record<string, unknown>) {
  mkdirSync(`${LOCAL}/outbox`, { recursive: true });
  appendFileSync(`${LOCAL}/outbox/messages.jsonl`, `${JSON.stringify({ at: new Date().toISOString(), ...msg })}\n`);
}
// Recovery goes to the account's verified email, or to its verified phone when the login email is synthetic
// (`.invalid`, S17): a synthetic address never receives anything.
async function sendResetCode(f: Flow, userId: string) {
  const code = await Z.resetCode(userId);
  const u = await Z.getUser(userId);
  const email = u.human?.email?.email as string | undefined;
  const phone = u.human?.phone?.isVerified ? (u.human.phone.phone as string) : undefined;
  const tn = tenant(f.tenantId) ?? NEUTRAL;
  const m = V.resetMessage(tn, tn.locale, code);
  if (email && !email.endsWith('.invalid')) capture({ channel: 'email', to: email, tenant: f.tenantId, ...m });
  else if (phone) capture({ channel: 'sms', to: phone, tenant: f.tenantId, text: m.text });
}

const floor = async <T>(ms: number, fn: () => Promise<T>) => {
  const t = Date.now();
  try { return await fn(); } finally { const left = ms - (Date.now() - t); if (left > 0) await sleep(left); }
};

// ---------- WebAuthn helpers
// Zitadel lists the account's credential ids in allowCredentials. We drop them (passkeys are discoverable) so the
// options look the same whether the account exists, has passkeys, or not.
function publicRequestOptions(o: any) {
  const pk = o?.publicKey ?? o;
  return { publicKey: { challenge: pk.challenge, rpId: pk.rpId ?? RP_ID, timeout: pk.timeout ?? 60000, userVerification: 'required' } };
}
const fakeRequestOptions = () => publicRequestOptions({ challenge: randomBytes(32).toString('base64url') });

// ---------- pages
function view(req: IncomingMessage, f: Flow | null, tn?: Tenant): V.View {
  const ten = tn ?? tenant(f?.tenantId) ?? NEUTRAL;
  return { tenant: ten, locale: pickLocale(req.headers['accept-language'] as string, ten.locale), flowId: f?.id, csrf: f ? csrfFor(f) : undefined };
}
const ssoLabel = (v: V.View) => {
  const t = tenant(v.tenant.id);
  return t?.sso ? (t.sso.label[v.locale] ?? t.sso.label.en) : undefined;
};

function render(req: IncomingMessage, f: Flow) {
  const v = view(req, f);
  const n = f.notice ?? {};
  f.notice = undefined;
  switch (f.step) {
    case 'identifier': return V.identifierPage(v, { identifier: f.identifier, sso: ssoLabel(v) }, n);
    case 'password': return V.passwordPage(v, f.identifier ?? '', n);
    case 'passkey': return V.passkeyPage(v, f.identifier ?? '', 'login', n);
    case 'mfa': return V.mfaPage(v, f.req?.ok ? f.req.options : [], n);
    case 'enrol': return V.enrolPage(v, f.req?.ok && f.req.enrol === 'offer', n);
    case 'enrol_passkey': return V.passkeyPage(v, f.identifier ?? '', 'register', n);
    case 'reset_start': return V.resetStartPage(v, f.identifier ?? '', n);
    case 'reset_code': return V.resetCodePage(v, n.reason || n.info ? n : undefined);
    default: return V.identifierPage(v, {}, n);
  }
}

// CSP: no inline script or style; forms post to us; after a form post we redirect only to the app (the auth
// request's redirect URI) or, for SSO, to the agency's identity provider. Never framed.
function csp(f?: Flow) {
  const t = tenant(f?.tenantId);
  // The neutral page's agency-code form restarts the login at the app, which redirects on to Zitadel.
  const targets = [f?.rpOrigin, t?.sso ? new URL(t.sso.issuer).origin : undefined,
    f && !f.tenantId ? new URL(process.env.ZITADEL_ISSUER ?? 'http://localhost:18080').origin : undefined].filter(Boolean).join(' ');
  return [`default-src 'none'`, `script-src 'self'`, `style-src 'self'`, `img-src 'self'`, `connect-src 'self'`,
    `form-action 'self'${targets ? ` ${targets}` : ''}`, `base-uri 'none'`, `frame-ancestors 'none'`].join('; ');
}
const SECURITY_HEADERS = { 'x-frame-options': 'DENY', 'referrer-policy': 'same-origin', 'x-content-type-options': 'nosniff',
  'cross-origin-opener-policy': 'same-origin' };

function refusalPage(req: IncomingMessage, res: ServerResponse, f: Flow | null, r: Refusal) {
  send(res, REASONS[r.code], V.errorPage(view(req, f), { reason: r.code, cause: r.params.cause as string | undefined }),
    { 'content-security-policy': csp(f ?? undefined), ...SECURITY_HEADERS });
}

// ---------- routes
async function startFlow(req: IncomingMessage, url: URL, res: ServerResponse) {
  const id = url.searchParams.get('authRequest') ?? '';
  if (!/^V2_\d+$/.test(id)) throw new Refusal('login.auth_request_unknown');
  const ar = await Z.authRequest(id).catch(() => { throw new Refusal('login.auth_request_unknown'); });
  // Tenant discovery: the app put what it discovered (invitation, custom domain, agency code, remembered choice)
  // into the redirect URI, which Zitadel validated against the app's registered URIs: /t/<tenant>/callback, or the
  // tenant's custom domain as host. Anything else is the neutral login.
  const ru = new URL(ar.redirectUri);
  const m = ru.pathname.match(/^\/t\/([a-z0-9-]+)\/callback$/);
  const tn = (m && tenant(m[1])) || tenantByDomain(ru.hostname);
  const f: Flow = { id: randomBytes(16).toString('base64url'), nonce: randomBytes(24).toString('base64url'), authRequestId: id,
    tenantId: tn?.id ?? '', rpOrigin: ru.origin, createdAt: Date.now(), step: 'identifier' };
  flows.set(f.id, f);
  send(res, 303, '', { location: `/f/${f.id}`,
    'set-cookie': `${flowCookie(f.id)}=${f.nonce}; Path=/; Max-Age=${cfg('login.flow.max_seconds')}; Secure; HttpOnly; SameSite=Lax` });
}

// Password rules are the platform organisation's (every password account lives there): checked before anything
// that depends on the account, so a weak password gets the same answer whether the account exists or not.
let complexity: { at: number; c: any } | undefined;
async function passwordAcceptable(pw: string) {
  if (!complexity || Date.now() - complexity.at > 60_000) complexity = { at: Date.now(), c: await Z.passwordComplexity(state().platformOrgId) };
  const c = complexity.c;
  return pw.length >= Number(c.minLength ?? 8) && (!c.requiresUppercase || /[A-Z]/.test(pw)) && (!c.requiresLowercase || /[a-z]/.test(pw))
    && (!c.requiresNumber || /[0-9]/.test(pw)) && (!c.requiresSymbol || /[^A-Za-z0-9]/.test(pw));
}

async function post(req: IncomingMessage, res: ServerResponse, f: Flow, action: string) {
  const form = await readForm(req);
  checkCsrf(req, f, form);
  const html = (status: number, page: string) => send(res, status, page, { 'content-security-policy': csp(f), ...SECURITY_HEADERS });
  const v = view(req, f);
  try {
    stepGuard(f, action);
    switch (action) {
      case 'identifier': {
        const identifier = String(form.identifier ?? '').trim();
        if (!identifier) throw new Refusal('request.invalid');
        // No identity-provider call here: the next page is the same whether the account exists or not.
        f.identifier = identifier;
        return go(res, f, form.method === 'passkey' ? 'passkey' : 'password');
      }
      case 'password': {
        const identifier = f.identifier ?? '';
        const userId = await resolveUser(identifier);
        await rateLimit(req, f, { name: identifier, userId });
        const session = await checkPassword(userId, String(form.password ?? ''));
        const r = await requirementFor(f, userId!, 'password');
        // Commit once, after every await of this action.
        Object.assign(f, { userId, session, first: 'password', req: r });
        return await afterFirstFactor(f, res);
      }
      case 'totp': {
        await rateLimit(req, f, { name: f.identifier, userId: f.userId });
        let token: string;
        try { token = (await Z.updateSession(f.session!, { totp: { code: String(form.code ?? '') } })).sessionToken; }
        catch (e) { if (e instanceof Z.ZitadelError) throw new Refusal('mfa.code_invalid'); throw e; }
        f.session = { ...f.session!, sessionToken: token };
        return await finish(f, res);
      }
      case 'enrol': {
        const r = f.req!;
        refuseUnmet(r);
        if (form.choice === 'skip') {
          if (r.enrol !== 'offer') throw new Refusal('login.step_invalid', { step: f.step });
          return await finish(f, res);
        }
        if (form.choice === 'passkey') return go(res, f, 'enrol_passkey');
        const reg = await Z.startTotp(f.userId!);
        const tn = tenant(f.tenantId) ?? NEUTRAL;
        const uri = new URL(reg.uri);
        uri.searchParams.set('issuer', tn.name);
        const label = `otpauth://totp/${encodeURIComponent(tn.name)}:${encodeURIComponent(f.identifier ?? '')}?${uri.searchParams}`;
        f.step = 'enrol_totp';
        return html(200, V.totpEnrolPage(v, reg.secret, label));
      }
      case 'enrol/totp': {
        await rateLimit(req, f, { name: f.identifier, userId: f.userId });
        try { await Z.verifyTotp(f.userId!, String(form.code ?? '')); }
        catch (e) { if (e instanceof Z.ZitadelError) throw new Refusal('enrol.code_invalid'); throw e; }
        return await afterEnrolment(f, res);
      }
      case 'reset/start': {
        const identifier = String(form.identifier ?? '').trim();
        if (!identifier) throw new Refusal('request.invalid');
        // Same page, same time whether the account exists or not.
        const userId = await floor(cfg('login.reset.response_floor_ms'), async () => {
          const uid = await resolveUser(identifier);
          await rateLimit(req, f, { name: identifier, userId: uid });
          if (uid) await sendResetCode(f, uid);
          return uid;
        });
        Object.assign(f, { identifier, reset: { userId, issuedAt: Date.now() } });
        return go(res, f, 'reset_code', { info: 'reset_sent' });
      }
      case 'reset/finish': {
        const password = String(form.password ?? '');
        if (!(await passwordAcceptable(password))) throw new Refusal('reset.password_rejected');
        const { userId, issuedAt } = f.reset!;
        await rateLimit(req, f, { name: f.identifier, userId });
        const t0 = performance.now();
        if (!userId) {
          // Same answers and the same time as a known account with a wrong code, including after the code's lifetime.
          await mimic('reset', t0);
          if (Date.now() - issuedAt > cfg('identity.reset.code_expiry_seconds') * 1000) throw new Refusal('reset.code_expired');
          throw new Refusal('reset.code_invalid');
        }
        try { await Z.setPasswordWithCode(userId, String(form.code ?? '').trim(), password); }
        catch (e) {
          if (!(e instanceof Z.ZitadelError)) throw e;
          record('reset', performance.now() - t0);
          if (/expired/i.test(JSON.stringify(e.body))) throw new Refusal('reset.code_expired');
          throw new Refusal('reset.code_invalid');
        }
        // The code proved control of the account's email or phone: lift a lockout. Zitadel applies the unlock
        // asynchronously; wait (bounded) until it reports the account active, or the next sign-in fails.
        const wasLocked = await Z.unlock(userId).then(() => true, () => false);
        for (let i = 0; wasLocked && i < 30; i++) {
          if ((await Z.getUser(userId)).state === 'USER_STATE_ACTIVE') break;
          await sleep(100);
        }
        f.reset = undefined;
        return go(res, f, 'password', { info: 'reset_done' });
      }
      case 'sso': {
        const t = tenant(f.tenantId);
        const idpId = t?.sso ? state().idps[t.id] : undefined;
        if (!idpId) throw new Refusal('sso.not_configured');
        const r = await Z.startIntent(idpId, `${ORIGIN}/sso/${f.id}/done`, `${ORIGIN}/sso/${f.id}/failed`);
        // The intent id is the state Zitadel sends to the agency IdP; the return must carry the same id.
        f.intentId = new URL(r.authUrl!).searchParams.get('state') ?? undefined;
        return send(res, 303, '', { location: r.authUrl! });
      }
      case 'agency': {
        const tn = tenantByCode(String(form.code ?? ''));
        if (!tn) throw new Refusal('login.tenant_unknown');
        // Restart the login at the app with the tenant in the redirect URI, so app and login agree on the tenant.
        flows.delete(f.id);
        return send(res, 303, '', { location: `${f.rpOrigin}/t/${tn.id}/login` });
      }
      default: throw new Refusal('request.invalid');
    }
  } catch (e) {
    if (e instanceof Refusal) {
      const status = REASONS[e.code];
      if (action === 'password') return html(status, V.passwordPage(v, f.identifier ?? '', { reason: e.code }));
      if (action === 'totp' && f.req?.ok) return html(status, V.mfaPage(v, f.req.options, { reason: e.code }));
      if (action === 'reset/start') return html(status, V.resetStartPage(v, f.identifier ?? '', { reason: e.code }));
      if (action === 'reset/finish' && f.step === 'reset_code') return html(status, V.resetCodePage(v, { reason: e.code }));
      if (action === 'agency') return html(status, V.identifierPage(v, {}, { reason: e.code }));
      return html(status, V.errorPage(v, { reason: e.code }));
    }
    throw e;
  }
}

// After enrolling a factor: if the policy required a second step, the person now proves the new factor; otherwise done.
async function afterEnrolment(f: Flow, res: ServerResponse, json = false) {
  const r = f.req!;
  refuseUnmet(r);
  if (!r.mfa) return finish(f, res, json);
  f.req = await requirementFor(f, f.userId!, f.first!);
  return afterFirstFactor(f, res, json);
}

// JSON endpoints for the WebAuthn script (CSRF token in a header).
async function webauthnApi(req: IncomingMessage, res: ServerResponse, f: Flow, action: string) {
  const body = await readForm(req);
  checkCsrf(req, f, body);
  try {
    stepGuard(f, action);
    if (action === 'passkey/options') {
      const identifier = f.identifier ?? '';
      const out = await floor(cfg('login.passkey.response_floor_ms'), async () => {
        const userId = await resolveUser(identifier);
        await rateLimit(req, f, { name: identifier, userId });
        if (!userId) return { options: fakeRequestOptions(), userId: null, session: undefined };
        try {
          const s = await Z.createSession({ user: { userId } },
            { webAuthN: { domain: RP_ID, userVerificationRequirement: 'USER_VERIFICATION_REQUIREMENT_REQUIRED' } });
          return { options: publicRequestOptions(s.challenges.webAuthN.publicKeyCredentialRequestOptions), userId,
            session: { sessionId: s.sessionId, sessionToken: s.sessionToken } };
        } catch (e) { if (e instanceof Z.ZitadelError) return { options: fakeRequestOptions(), userId: null, session: undefined }; throw e; }
      });
      Object.assign(f, { userId: out.userId, session: out.session, first: 'passkey', req: undefined });
      return send(res, 200, { options: out.options });
    }
    if (action === 'passkey/verify') {
      if (!f.session || !f.userId) throw new Refusal('passkey.failed');
      let token: string;
      try { token = (await Z.updateSession(f.session, { webAuthN: { credentialAssertionData: body.credential } })).sessionToken; }
      catch (e) { if (e instanceof Z.ZitadelError) throw new Refusal('passkey.failed'); throw e; }
      const r = await requirementFor(f, f.userId, 'passkey');
      Object.assign(f, { session: { ...f.session, sessionToken: token }, req: r });
      return await afterFirstFactor(f, res, true);
    }
    if (action === 'mfa/webauthn/options') {
      // Second step with a passkey or U2F key: the account is known by now (password checked), so the options may
      // name its credentials.
      // Zitadel offers passkeys for a challenge that requires user verification and U2F keys for one that does not:
      // ask for the account's passkeys first, then its U2F keys.
      let r;
      for (const uv of ['USER_VERIFICATION_REQUIREMENT_REQUIRED', 'USER_VERIFICATION_REQUIREMENT_DISCOURAGED']) {
        try { r = await Z.updateSession(f.session!, undefined, { webAuthN: { domain: RP_ID, userVerificationRequirement: uv } }); break; }
        catch (e) { if (!(e instanceof Z.ZitadelError)) throw e; }
      }
      if (!r) throw new Refusal('passkey.failed');
      f.session = { ...f.session!, sessionToken: r.sessionToken };
      return send(res, 200, { options: r.challenges.webAuthN.publicKeyCredentialRequestOptions });
    }
    if (action === 'mfa/webauthn/verify') {
      await rateLimit(req, f, { name: f.identifier, userId: f.userId });
      let token: string;
      try { token = (await Z.updateSession(f.session!, { webAuthN: { credentialAssertionData: body.credential } })).sessionToken; }
      catch (e) { if (e instanceof Z.ZitadelError) throw new Refusal('passkey.failed'); throw e; }
      f.session = { ...f.session!, sessionToken: token };
      return await finish(f, res, true);
    }
    if (action === 'enrol/passkey/options') {
      const r = await Z.startPasskey(f.userId!, RP_ID);
      f.passkeyId = r.passkeyId;
      // Zitadel does not ask for a discoverable credential. We need one: login options carry no credential ids.
      const o = r.publicKeyCredentialCreationOptions;
      o.publicKey.authenticatorSelection = { ...o.publicKey.authenticatorSelection, residentKey: 'required', requireResidentKey: true };
      return send(res, 200, { options: o });
    }
    if (action === 'enrol/passkey/verify') {
      if (!f.passkeyId) throw new Refusal('passkey.failed');
      try { await Z.verifyPasskey(f.userId!, f.passkeyId, body.credential, `${tenant(f.tenantId)?.name ?? 'passkey'}`); }
      catch (e) { if (e instanceof Z.ZitadelError) throw new Refusal('passkey.failed', { detail: e.id }); throw e; }
      return await afterEnrolment(f, res, true);
    }
    throw new Refusal('request.invalid');
  } catch (e) {
    if (e instanceof Refusal) return send(res, REASONS[e.code], { code: e.code, text: tr(view(req, f).locale, `reason.${e.code}`) });
    throw e;
  }
}

// Return from the agency IdP. Zitadel appends ?id=<intent>&token=<intent token>&user=<id>: the intent token is in
// the URL by Zitadel's design. It is bound to this flow (cookie nonce + the intent id we started), used at once, and
// the browser is redirected away (referrer policy same-origin), so it never reaches page source or another site.
async function ssoReturn(req: IncomingMessage, url: URL, res: ServerResponse, f: Flow, outcome: 'done' | 'failed') {
  const id = url.searchParams.get('id') ?? '', token = url.searchParams.get('token') ?? '';
  if (!f.intentId || !safeEqual(id, f.intentId)) throw new Refusal('login.state_mismatch');
  f.intentId = undefined;
  // Failure: Zitadel passes the agency provider's own error on (no intent token, so the intent cannot be read).
  // Shown escaped, only for the intent this browser's flow started.
  if (outcome === 'failed') {
    const err = url.searchParams.get('error'), desc = url.searchParams.get('error_description');
    throw new Refusal('sso.failed', { cause: [err, desc].filter(Boolean).join(': ').slice(0, 300) || 'unknown' });
  }
  let intent: any;
  try { intent = await Z.retrieveIntent(id, token); }
  catch (e) {
    if (!(e instanceof Z.ZitadelError)) throw e;
    throw new Refusal('sso.failed', { cause: String(e.body?.message ?? e.message).replace(/\s*\([A-Z]+-[\w]+\)$/, '') });
  }
  const userId = intent.userId as string | undefined;
  const t = tenant(f.tenantId);
  if (!userId || !t?.sso) throw new Refusal('sso.not_linked');
  // The linked account must live in this agency's own organisation (a second wall behind the IdP choice).
  const u = await Z.getUser(userId);
  if (u.details?.resourceOwner !== state().staffOrgs[t.id]) throw new Refusal('sso.not_linked');
  const s = await Z.createSession({ user: { userId }, idpIntent: { idpIntentId: id, idpIntentToken: token } });
  const r = await requirementFor(f, userId, 'idp');
  Object.assign(f, { userId, session: { sessionId: s.sessionId, sessionToken: s.sessionToken }, first: 'idp', req: r });
  return afterFirstFactor(f, res);
}

// ---------- static and branding
const brandCss = (b: { primary: string; background: string; text: string }) =>
  `:root{--brand:${b.primary};--bg:${b.background};--fg:${b.text}}\n`;
function staticFile(res: ServerResponse, path: string, type: string) {
  const body = readFileSync(path);
  res.writeHead(200, { 'content-type': type, 'cache-control': 'public, max-age=300', 'x-content-type-options': 'nosniff',
    ...(type.startsWith('image/svg') ? { 'content-security-policy': "default-src 'none'; style-src 'unsafe-inline'" } : {}) });
  res.end(body);
}

// ---------- test-only admin API (ADR 023: exists only in test builds; here, only with the admin token)
function admin(req: IncomingMessage) {
  if (!process.env.ADMIN_TOKEN || !safeEqual(String(req.headers['x-admin-token'] ?? ''), process.env.ADMIN_TOKEN)) throw new Refusal('request.invalid');
}

async function route(req: IncomingMessage, res: ServerResponse) {
  const url = new URL(req.url ?? '/', ORIGIN);
  const p = url.pathname;
  if (p === '/healthz') return send(res, 200, { ok: true });
  if (req.method === 'GET' && p === '/static/login.js') return staticFile(res, `${STATIC}login.js`, 'text/javascript; charset=utf-8');
  if (req.method === 'GET' && p === '/static/login.css') return staticFile(res, `${STATIC}login.css`, 'text/css; charset=utf-8');
  let m = p.match(/^\/brand\/([a-z0-9-]+)\.css$/);
  if (req.method === 'GET' && m) {
    const tn = m[1] === 'neutral' ? NEUTRAL : tenant(m[1]);
    if (!tn) return send(res, 404, { code: 'route.not_found' });
    res.writeHead(200, { 'content-type': 'text/css; charset=utf-8', 'cache-control': 'public, max-age=300' });
    return res.end(brandCss(tn.branding));
  }
  m = p.match(/^\/brand\/([a-z0-9-]+)\/logo\.svg$/);
  if (req.method === 'GET' && m) {
    const tn = m[1] === 'neutral' ? NEUTRAL : tenant(m[1]);
    if (!tn || !/^[a-z0-9-]+\.svg$/.test(tn.branding.logo)) return send(res, 404, { code: 'route.not_found' });
    return staticFile(res, `${LOGOS}${tn.branding.logo}`, 'image/svg+xml');
  }
  if (req.method === 'GET' && p === '/login') return startFlow(req, url, res);
  m = p.match(/^\/sso\/([\w-]+)\/(done|failed)$/);
  if (req.method === 'GET' && m) { const f = loadFlow(req, m[1]); return locked(f, () => ssoReturn(req, url, res, f, m![2] as 'done' | 'failed')); }
  m = p.match(/^\/f\/([\w-]+)(?:\/(.+))?$/);
  if (m) {
    const f = loadFlow(req, m[1]);
    const action = m[2] ?? '';
    if (req.method === 'GET' && !action) return send(res, 200, render(req, f), { 'content-security-policy': csp(f), ...SECURITY_HEADERS });
    return locked(f, async () => {
      if (req.method === 'GET' && (action === 'reset' || action === 'restart')) {
        stepGuard(f, action);
        if (action === 'reset') Object.assign(f, { step: 'reset_start', reset: undefined });
        else Object.assign(f, { step: 'identifier', identifier: undefined, session: undefined, userId: undefined, first: undefined, req: undefined });
        return send(res, 200, render(req, f), { 'content-security-policy': csp(f), ...SECURITY_HEADERS });
      }
      if (req.method === 'POST' && /^((enrol|mfa)\/)?(passkey|webauthn)\/(options|verify)$/.test(action)) return webauthnApi(req, res, f, action);
      if (req.method === 'POST') return post(req, res, f, action);
      return send(res, 404, { code: 'route.not_found' });
    });
  }
  if (p.startsWith('/admin/')) {
    admin(req);
    if (req.method === 'POST' && p === '/admin/config') {
      const b = await readForm(req);
      if (b.clear) clearOverrides(); else setOverride(String(b.key), b.value, b.tenant ? String(b.tenant) : undefined);
      return send(res, 200, { ok: true });
    }
    if (req.method === 'POST' && p === '/admin/limits/reset') { hits.clear(); return send(res, 200, { ok: true }); }
    if (req.method === 'GET' && p === '/admin/timings') return send(res, 200, Z.timings);
    // Finish a flow as it stands, skipping its remaining steps: proves the finish gate refuses a session that lacks
    // a required factor, whatever step logic would have done.
    const fm = p.match(/^\/admin\/flows\/([\w-]+)\/finish$/);
    if (req.method === 'POST' && fm) {
      const f = flows.get(fm[1]);
      if (!f) return send(res, 404, { code: 'login.state_unknown' });
      try { return await finish(f, res, true); }
      catch (e) { if (e instanceof Refusal) return send(res, REASONS[e.code], { code: e.code }); throw e; }
    }
  }
  send(res, 404, { code: 'route.not_found' });
}

createServer((req, res) => {
  route(req, res).catch((e) => {
    if (e instanceof Refusal) {
      const flowId = (req.url ?? '').match(/^\/(?:f|sso)\/([\w-]+)/)?.[1];
      const f = flowId ? flows.get(flowId) ?? null : null;
      // A refusal for someone else's flow is rendered without that flow's tenant, CSRF token or steps.
      return refusalPage(req, res, e.code === 'login.state_mismatch' ? null : f, e);
    }
    console.error(e);
    refusalPage(req, res, null, new Refusal('internal'));
  });
}).listen(PORT, '127.0.0.1', () => console.log('login listening'));

setInterval(() => {
  const cut = Date.now() - cfg('login.flow.max_seconds') * 1000;
  for (const [k, f] of flows) if (f.createdAt < cut) flows.delete(k);
}, 60_000).unref();
