// The app (relying party) for spike S9: stands in for the S7 token-exchange service on the browser side.
// Tenant discovery before login (invitation > custom domain > agency code > remembered choice, as in S7), then the
// authorization code + PKCE flow against Zitadel, whose login is our UI. The code is redeemed and the Zitadel access
// token verified by S7's own code (./s7/identity.ts), and the app session is issued by S7's session.ts. The session
// lives in an HttpOnly cookie: no token reaches a URL or the page.
import { createServer, type IncomingMessage, type ServerResponse } from 'node:http';
import { readFileSync } from 'node:fs';
import { createHash, randomBytes } from 'node:crypto';
import * as identity from './s7/identity.ts';
import * as session from './s7/session.ts';
import { Refusal, problem } from './s7/problems.ts';
import { tenant, tenantByCode, tenantByDomain, NEUTRAL, type Tenant } from '../shared/config.ts';
import { cookies, esc, host, safeEqual, send } from '../shared/http.ts';

const PORT = 18090;
const LOCAL = process.env.S9_LOCAL!;
const state = () => JSON.parse(readFileSync(`${LOCAL}/state/state.json`, 'utf8')) as {
  platformOrgId: string; staffOrgs: Record<string, string>; links: Record<string, string[]>; invitations?: Record<string, string> };
const sha256 = (s: string) => createHash('sha256').update(s).digest('hex');
const HEADERS = { 'content-security-policy': "default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
  'referrer-policy': 'no-referrer', 'x-frame-options': 'DENY' };

type Discovery = { tenant: Tenant | null; source: 'invitation' | 'domain' | 'agency_code' | 'remembered' | 'none' };
function discover(req: IncomingMessage, url: URL): Discovery {
  const ck = cookies(req);
  const inv = ck.ap_invite && state().invitations?.[sha256(ck.ap_invite)];
  if (inv && tenant(inv)) return { tenant: tenant(inv)!, source: 'invitation' };
  const d = tenantByDomain(host(req));
  if (d) return { tenant: d, source: 'domain' };
  const code = url.searchParams.get('code');
  if (code) {
    const t = tenantByCode(code);
    if (!t) throw new Refusal('tenant.not_found', { agency_code: code });
    return { tenant: t, source: 'agency_code' };
  }
  if (ck.ap_last_tenant && tenant(ck.ap_last_tenant)) return { tenant: tenant(ck.ap_last_tenant)!, source: 'remembered' };
  return { tenant: null, source: 'none' };
}

const page = (tn: Tenant | null, source: string, body: string) => {
  const b = (tn ?? NEUTRAL).branding;
  return `<!doctype html><html lang="en" data-tenant="${esc(tn?.id ?? '')}" data-source="${esc(source)}"><head><meta charset="utf-8">
<title>${esc((tn ?? NEUTRAL).name)}</title><link rel="stylesheet" href="/brand/${esc(tn?.id ?? 'neutral')}.css"></head>
<body><h1 id="brand">${esc((tn ?? NEUTRAL).name)}</h1>${body}</body></html>`;
};

// Pending logins bound to the browser (S7 fix 5): state -> PKCE verifier, cookie nonce.
type Pending = { verifier: string; redirectUri: string; nonce: string; tenant?: string; at: number };
const pending = new Map<string, Pending>();

async function startLogin(req: IncomingMessage, res: ServerResponse, tenantId?: string) {
  const redirectUri = `http://${req.headers.host}${tenantId ? `/t/${tenantId}` : ''}/callback`;
  const a = await identity.authorizeUrl(redirectUri, {});
  const nonce = randomBytes(18).toString('base64url');
  pending.set(a.state, { verifier: a.verifier, redirectUri, nonce, tenant: tenantId, at: Date.now() });
  send(res, 302, '', { location: a.url, 'set-cookie': `ap_rp_login=${nonce}; HttpOnly; Path=/; SameSite=Lax; Max-Age=600` });
}

async function callback(req: IncomingMessage, url: URL, res: ServerResponse) {
  const p = pending.get(url.searchParams.get('state') ?? '');
  if (!p || Date.now() - p.at > 600_000) throw new Refusal('login.state_unknown');
  if (!safeEqual(cookies(req).ap_rp_login ?? '', p.nonce)) throw new Refusal('login.state_mismatch');
  pending.delete(url.searchParams.get('state')!);
  const tok = await identity.redeemCode(url.searchParams.get('code') ?? '', p.verifier, p.redirectUri);
  const account = await identity.verifyAccessToken(tok.access_token);         // S7's checks, unchanged
  const linked = state().links[account.id] ?? [];
  const tenantId = p.tenant ?? (linked.length === 1 ? linked[0] : undefined);
  const headers: Record<string, string[]> = { 'set-cookie': ['ap_rp_login=; Path=/; Max-Age=0', 'ap_invite=; Path=/; Max-Age=0'] };
  if (!tenantId) return send(res, 200, page(null, 'none', `<p id="choose">${linked.map((t) => esc(t)).join(', ')}</p>`), { ...HEADERS, ...headers });
  // The exchange's tenant checks (S7): the account is linked to the tenant and comes from an allowed organisation.
  if (!linked.includes(tenantId)) throw new Refusal('tenant.no_membership', { tenant: tenantId });
  const allowed = [state().platformOrgId, state().staffOrgs[tenantId]];
  if (!allowed.includes(account.orgId)) throw new Refusal('identity.wrong_organisation');
  const s = await session.issue({ kind: 'account', ten: tenantId, acc: account.id, pty: null, act_for: null, org: account.orgId, uexp: account.exp });
  headers['set-cookie'].push(`ap_session=${s.token}; HttpOnly; Path=/; SameSite=Lax`, `ap_last_tenant=${tenantId}; Path=/; Max-Age=31536000; SameSite=Lax`);
  send(res, 200, page(tenant(tenantId)!, 'session', `<p id="signed-in" data-tenant="${esc(tenantId)}" data-account="${esc(account.id)}">Signed in</p>`),
    { ...HEADERS, ...headers });
}

async function route(req: IncomingMessage, res: ServerResponse) {
  const url = new URL(req.url ?? '/', `http://${req.headers.host}`);
  const p = url.pathname;
  if (p === '/healthz') return send(res, 200, { ok: true });
  let m = p.match(/^\/brand\/([a-z0-9-]+)\.css$/);
  if (m) {
    const b = (m[1] === 'neutral' ? NEUTRAL : tenant(m[1]))?.branding;
    if (!b) return send(res, 404, { code: 'route.not_found' });
    res.writeHead(200, { 'content-type': 'text/css' });
    return res.end(`body{background:${b.background};color:${b.text};font-family:sans-serif}h1{color:${b.primary}}`);
  }
  if (p === '/') {
    const d = discover(req, url);
    const login = d.tenant ? `/t/${d.tenant.id}/login` : `/login${url.searchParams.get('code') ? `?code=${encodeURIComponent(url.searchParams.get('code')!)}` : ''}`;
    return send(res, 200, page(d.tenant, d.source, `<a id="signin" href="${esc(login)}">Sign in</a>`), HEADERS);
  }
  m = p.match(/^\/i\/([\w-]{16,64})$/);
  if (m) {
    const ten = state().invitations?.[sha256(m[1])];
    if (!ten) throw new Refusal('invitation.not_found');
    return send(res, 303, '', { location: '/', 'set-cookie': `ap_invite=${m[1]}; HttpOnly; Path=/; SameSite=Lax; Max-Age=900` });
  }
  if (p === '/login') { const d = discover(req, url); return startLogin(req, res, d.tenant?.id); }
  m = p.match(/^\/t\/([a-z0-9-]+)\/login$/);
  if (m) { if (!tenant(m[1])) throw new Refusal('tenant.not_found'); return startLogin(req, res, m[1]); }
  if (p === '/callback' || /^\/t\/[a-z0-9-]+\/callback$/.test(p)) return callback(req, url, res);
  if (p === '/api/whoami') return send(res, 200, await session.verify(cookies(req).ap_session));
  send(res, 404, { code: 'route.not_found' });
}

createServer((req, res) => {
  route(req, res).catch((e) => {
    if (e instanceof Refusal) { const pr = problem(e); return send(res, pr.status, pr.body); }
    console.error(e);
    send(res, 500, { code: 'internal' });
  });
}).listen(PORT, '127.0.0.1', () => console.log('rp listening'));
