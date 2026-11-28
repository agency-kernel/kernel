// Token-exchange service for spike S7: the kernel side of identity.
// Zitadel token -> (account, tenant, party, acting-for) session token; tenant discovery; profile and guest principals;
// a few kernel API routes that consume the session through a TenantTx (forced RLS).
import { createServer, type IncomingMessage, type ServerResponse } from 'node:http';
import { createHash, randomBytes, scryptSync, timingSafeEqual } from 'node:crypto';
import { owner, migrate, tenantTx } from './db.ts';
import { Refusal, problem } from './problems.ts';
import * as session from './session.ts';
import * as identity from './identity.ts';
import { resolveRecipient, type Channel } from './messaging.ts';

// Declared configuration (ADR 024): key, default, scope. Values would come from overlays; constants here.
const CONFIG = {
  'identity.profile.max_pin_attempts': { default: 5, scope: 'tenant' },
  'identity.guest.max_ttl_seconds': { default: 600, scope: 'tenant' },
  'identity.invitation.single_use': { default: true, scope: 'platform' },
  'identity.browser.idle_timeout_seconds': { default: 1800, scope: 'platform' },
  'identity.login.max_seconds': { default: 600, scope: 'platform' },
  // Names that packs and tenants own: never hard-coded in the queries below (AGENTS.md rule 2).
  'identity.guardian_relationship_types': { default: ['guardian_of'], scope: 'pack' },
  'identity.guest.mint_roles': { default: ['coordinator'], scope: 'tenant' },
  'messaging.resolve_roles': { default: ['coordinator', 'staff'], scope: 'tenant' },
} as const;
type Cfg = typeof CONFIG;
const cfg = <K extends keyof Cfg>(k: K): Cfg[K]['default'] => CONFIG[k].default;
const list = (k: keyof Cfg) => [...(cfg(k) as readonly string[])];

type Tenant = { id: string; name: string; agency_code: string | null; custom_domain: string | null;
  idp_org_id: string | null; idp_id: string | null; sso_required: boolean; branding: { primary: string; background: string; logo_text: string } };

// ---------- small HTTP helpers
const send = (res: ServerResponse, status: number, body: unknown, headers: Record<string, string | string[]> = {}) => {
  const isHtml = typeof body === 'string';
  res.writeHead(status, { 'content-type': isHtml ? 'text/html; charset=utf-8' : 'application/json', 'cache-control': 'no-store', ...headers });
  res.end(isHtml ? body : JSON.stringify(body));
};
const readJson = async (req: IncomingMessage) => {
  let s = '';
  for await (const ch of req) s += ch;
  if (!s) return {};
  try { return JSON.parse(s); } catch { throw new Refusal('request.invalid'); }
};
const cookies = (req: IncomingMessage) => Object.fromEntries((req.headers.cookie ?? '').split(';').map((p) => p.trim().split('=')).filter((p) => p[0]).map(([k, ...v]) => [k, decodeURIComponent(v.join('='))]));
const bearer = (req: IncomingMessage) => (req.headers.authorization ?? '').replace(/^Bearer\s+/i, '') || undefined;
const esc = (s: string) => s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
const sha256 = (s: string) => createHash('sha256').update(s).digest('hex');
const nowSec = () => Math.floor(Date.now() / 1000);
const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

// ---------- tenants and discovery
async function tenantById(id: string): Promise<Tenant> {
  const r = await owner.query('SELECT * FROM tenants WHERE id = $1', [id]);
  if (!r.rows[0]) throw new Refusal('tenant.not_found', { tenant: id });
  return r.rows[0];
}

type Discovery = { tenant: Tenant | null; source: 'invitation' | 'domain' | 'agency_code' | 'remembered' | 'none'; invitation?: string };

async function discover(req: IncomingMessage, url: URL, inviteToken?: string): Promise<Discovery> {
  const ck = cookies(req);
  const invite = inviteToken ?? ck.ap_invite;
  if (invite) {
    const r = await owner.query('SELECT tenant_id FROM invitations WHERE token_hash = $1', [sha256(invite)]);
    if (r.rows[0]) return { tenant: await tenantById(r.rows[0].tenant_id), source: 'invitation', invitation: invite };
    if (inviteToken) throw new Refusal('invitation.not_found');
  }
  const host = (req.headers.host ?? '').split(':')[0].toLowerCase();
  const byDomain = await owner.query('SELECT * FROM tenants WHERE custom_domain = $1', [host]);
  if (byDomain.rows[0]) return { tenant: byDomain.rows[0], source: 'domain' };
  const code = url.searchParams.get('code');
  if (code) {
    const r = await owner.query('SELECT * FROM tenants WHERE agency_code = upper($1)', [code]);
    if (!r.rows[0]) throw new Refusal('tenant.not_found', { agency_code: code });
    return { tenant: r.rows[0], source: 'agency_code' };
  }
  if (ck.ap_last_tenant) {
    const r = await owner.query('SELECT * FROM tenants WHERE id = $1', [ck.ap_last_tenant]);
    if (r.rows[0]) return { tenant: r.rows[0], source: 'remembered' };
  }
  return { tenant: null, source: 'none' };
}

const NEUTRAL = { primary: '#444444', background: '#ffffff', logo_text: 'Agency Platform' };
function shell(d: Discovery, extra = '') {
  const b = d.tenant?.branding ?? NEUTRAL;
  const login = d.tenant ? `/login?tenant=${encodeURIComponent(d.tenant.id)}` : '/login';
  return `<!doctype html><html lang="en" data-tenant="${esc(d.tenant?.id ?? '')}" data-source="${d.source}">
<head><meta charset="utf-8"><title>${esc(b.logo_text)}</title>
<style>:root{--brand:${esc(b.primary)}} body{background:${esc(b.background)};font-family:sans-serif} h1{color:var(--brand)}</style></head>
<body><h1 id="brand">${esc(b.logo_text)}</h1><a id="signin" href="${login}">Sign in</a>${extra}</body></html>`;
}

// ---------- login (authorization code + PKCE), kept server side
// Pending logins are bound to the browser that started them (pre-login cookie nonce) against login CSRF.
type Pending = { verifier: string; redirectUri: string; nonce: string; tenant?: string; invite?: string; at: number };
const pending = new Map<string, Pending>();
// Browser sessions: the verified account (with its upstream expiry), not the raw token. Refused after the upstream
// token expires or after the idle timeout; swept every minute.
type Upstream = { account: identity.Account; lastUsed: number };
const upstream = new Map<string, Upstream>();
function browserAccount(sid: string | undefined) {
  const u = sid ? upstream.get(sid) : undefined;
  if (!u) throw new Refusal('session.missing');
  if (u.account.exp <= nowSec()) { upstream.delete(sid!); throw new Refusal('identity.upstream_expired'); }
  if (Date.now() - u.lastUsed > cfg('identity.browser.idle_timeout_seconds') * 1000) { upstream.delete(sid!); throw new Refusal('session.idle_timeout'); }
  u.lastUsed = Date.now();
  return u.account;
}

async function loginRedirect(req: IncomingMessage, url: URL, res: ServerResponse) {
  const d = await discover(req, url);
  const tid = url.searchParams.get('tenant') ?? d.tenant?.id;
  const t = tid ? await tenantById(tid) : null;
  const { platformOrgId } = await identity.setupState();
  const redirectUri = `http://${req.headers.host}/callback`;
  const a = await identity.authorizeUrl(redirectUri, {
    orgId: t ? (t.idp_org_id ?? platformOrgId) : undefined,
    idpId: t?.sso_required ? t.idp_id ?? undefined : undefined,
  });
  const nonce = randomBytes(18).toString('base64url');
  pending.set(a.state, { verifier: a.verifier, redirectUri, nonce, tenant: t?.id, invite: d.invitation, at: Date.now() });
  send(res, 302, '', { location: a.url,
    'set-cookie': `ap_login=${nonce}; HttpOnly; Path=/callback; SameSite=Lax; Max-Age=${cfg('identity.login.max_seconds')}` });
}

async function accountTenants(account: identity.Account) {
  const r = await owner.query(
    `SELECT t.id, t.name, l.party_id FROM account_links l JOIN tenants t ON t.id = l.tenant_id
      WHERE l.account_id = $1 AND l.idp_org_id = $2 ORDER BY t.id`, [account.id, account.orgId]);
  return r.rows as { id: string; name: string; party_id: string }[];
}

async function acceptInvitation(account: identity.Account, token: string) {
  const c = await owner.connect();
  try {
    await c.query('BEGIN');
    const r = await c.query('SELECT * FROM invitations WHERE token_hash = $1 FOR UPDATE', [sha256(token)]);
    const inv = r.rows[0];
    if (!inv) throw new Refusal('invitation.not_found');
    if (inv.used_at) {
      if (inv.used_by === account.id) { await c.query('COMMIT'); return inv.tenant_id as string; }
      throw new Refusal('invitation.used');
    }
    if (new Date(inv.expires_at) < new Date()) throw new Refusal('invitation.expired');
    // Check the account can use this tenant before burning the invitation.
    const t = await tenantById(inv.tenant_id);
    if (t.sso_required && account.orgId !== t.idp_org_id) throw new Refusal('tenant.sso_required', { tenant: t.id });
    const member = await c.query('SELECT 1 FROM account_links WHERE account_id = $1 AND tenant_id = $2', [account.id, inv.tenant_id]);
    if (member.rowCount) throw new Refusal('invitation.already_member', { tenant: inv.tenant_id });
    const existing = await c.query('SELECT 1 FROM account_links WHERE tenant_id = $1 AND party_id = $2', [inv.tenant_id, inv.party_id]);
    if (existing.rowCount) throw new Refusal('invitation.wrong_account');
    await c.query('INSERT INTO account_links(account_id, tenant_id, party_id, idp_org_id) VALUES ($1,$2,$3,$4)',
      [account.id, inv.tenant_id, inv.party_id, account.orgId]);
    await c.query('UPDATE invitations SET used_at = now(), used_by = $2 WHERE token_hash = $1', [inv.token_hash, account.id]);
    await c.query('COMMIT');
    return inv.tenant_id as string;
  } catch (e) { await c.query('ROLLBACK').catch(() => {}); throw e; } finally { c.release(); }
}

// ---------- the exchange: account + tenant -> session
// Every check runs again on refresh and switch: upstream expiry, SSO organisation, account link, membership.
async function exchange(account: identity.Account, tenantId: string) {
  if (account.exp <= nowSec()) throw new Refusal('identity.upstream_expired');
  const t = await tenantById(tenantId);
  if (t.sso_required && account.orgId !== t.idp_org_id) throw new Refusal('tenant.sso_required', { tenant: t.id });
  const l = await owner.query('SELECT party_id, idp_org_id FROM account_links WHERE account_id = $1 AND tenant_id = $2', [account.id, t.id]);
  const link = l.rows[0];
  if (!link) throw new Refusal('tenant.no_membership', { tenant: t.id });
  if (link.idp_org_id !== account.orgId) throw new Refusal('identity.wrong_organisation');
  const ctx = { ten: t.id, acc: account.id, pty: link.party_id as string, act_for: link.party_id as string,
    kind: 'account' as const, org: account.orgId, uexp: account.exp };
  await tenantTx(ctx, (c) => assertActiveMembership(c, ctx.ten, ctx.pty));
  return session.issue(ctx);
}

async function assertActiveMembership(c: import('pg').PoolClient, ten: string, pty: string) {
  const m = await c.query(
    `SELECT bool_or(valid_from <= now() AND (valid_to IS NULL OR valid_to > now())) AS active, max(valid_to) AS ended
       FROM memberships WHERE party_id = $1`, [pty]);
  const row = m.rows[0];
  if (!row.active) {
    if (row.ended) throw new Refusal('membership.ended', { tenant: ten, ended_at: row.ended });
    throw new Refusal('tenant.no_membership', { tenant: ten });
  }
}

function resultPage(data: unknown) {
  return `<!doctype html><html><head><meta charset="utf-8"><title>Signed in</title></head><body>
<h1 id="done">Signed in</h1><script id="result" type="application/json">${JSON.stringify(data).replace(/</g, '\\u003c')}</script></body></html>`;
}

async function callback(req: IncomingMessage, url: URL, res: ServerResponse) {
  const state = url.searchParams.get('state') ?? '';
  const p = pending.get(state);
  if (!p || Date.now() - p.at > cfg('identity.login.max_seconds') * 1000) throw new Refusal('login.state_unknown');
  const n = Buffer.from(cookies(req).ap_login ?? '');
  if (n.length !== p.nonce.length || !timingSafeEqual(n, Buffer.from(p.nonce))) throw new Refusal('login.state_mismatch');
  pending.delete(state);
  if (url.searchParams.get('error')) {
    return send(res, 400, resultPage({ error: url.searchParams.get('error'), description: url.searchParams.get('error_description') }));
  }
  const tok = await identity.redeemCode(url.searchParams.get('code') ?? '', p.verifier, p.redirectUri);
  const account = await identity.verifyAccessToken(tok.access_token);
  let tenant = p.tenant;
  if (p.invite) tenant = await acceptInvitation(account, p.invite);
  const tenants = await accountTenants(account);
  const sid = randomBytes(24).toString('base64url');
  upstream.set(sid, { account, lastUsed: Date.now() });
  const headers: Record<string, string[]> = { 'set-cookie': [`ap_sid=${sid}; HttpOnly; Path=/; SameSite=Lax`,
    'ap_invite=; Path=/; Max-Age=0', 'ap_login=; Path=/callback; Max-Age=0'] };
  let s: Awaited<ReturnType<typeof exchange>> | undefined;
  let refusal: unknown;
  if (tenant) {
    try { s = await exchange(account, tenant); headers['set-cookie'].push(`ap_last_tenant=${tenant}; Path=/; Max-Age=31536000; SameSite=Lax`); }
    catch (e) { if (e instanceof Refusal) refusal = problem(e).body; else throw e; }
  }
  send(res, 200, resultPage({ account: account.id, org: account.orgId, tenants: tenants.map(({ id, name }) => ({ id, name })),
    // SPIKE ONLY: the upstream token is exposed so the API tests can act as a mobile client. A real web client
    // never sees it; a mobile client holds it in the app only.
    session: s, refusal, upstream_access_token: tok.access_token, upstream_id_token: tok.id_token }), headers);
}

// ---------- kernel API helpers
async function principal(req: IncomingMessage) { return session.verify(bearer(req)); }

async function openProfile(s: session.SessionClaims, childParty: string, pin: string) {
  if (s.kind !== 'account') throw new Refusal('principal.kind_not_allowed', { kind: s.kind });
  const max = cfg('identity.profile.max_pin_attempts');
  // Counter updates must commit even when the PIN is wrong, so the transaction returns an outcome, not a throw.
  const out = await tenantTx(s, async (c) => {
    await assertActiveMembership(c, s.ten, s.pty!);
    const g = await c.query(`SELECT 1 FROM relationships WHERE from_party = $1 AND to_party = $2 AND type = ANY($3)
      AND legal_authority AND (valid_to IS NULL OR valid_to > now())`, [s.pty, childParty, list('identity.guardian_relationship_types')]);
    if (!g.rowCount) return { refuse: new Refusal('profile.not_guardian') };
    const r = await c.query('SELECT * FROM profile_pins WHERE party_id = $1 FOR UPDATE', [childParty]);
    const p = r.rows[0];
    if (!p) return { refuse: new Refusal('profile.no_pin') };
    if (p.locked_at) return { refuse: new Refusal('profile.locked', { locked_at: p.locked_at }) };
    const got = scryptSync(pin, Buffer.from(p.salt, 'hex'), 32);
    if (timingSafeEqual(got, Buffer.from(p.pin_hash, 'hex'))) {
      await c.query('UPDATE profile_pins SET failed_attempts = 0 WHERE party_id = $1', [childParty]);
      return { ok: true };
    }
    const n = p.failed_attempts + 1;
    await c.query('UPDATE profile_pins SET failed_attempts = $2, locked_at = CASE WHEN $2::int >= $3::int THEN now() END WHERE party_id = $1',
      [childParty, n, max]);
    return { refuse: n >= max ? new Refusal('profile.locked', { attempts: n }) : new Refusal('profile.pin_invalid', { remaining: max - n }) };
  });
  if (out.refuse) throw out.refuse;
  return session.issue({ kind: 'profile', ten: s.ten, acc: s.acc, pty: s.pty, act_for: childParty, org: s.org, uexp: s.uexp },
    session.TTL, s.exp);
}

async function mintGuest(s: session.SessionClaims, recordId: string, ttl: number) {
  if (s.kind !== 'account') throw new Refusal('principal.kind_not_allowed', { kind: s.kind });
  if (!(ttl > 0) || ttl > cfg('identity.guest.max_ttl_seconds')) throw new Refusal('guest.ttl_too_long', { max: cfg('identity.guest.max_ttl_seconds') });
  await tenantTx(s, async (c) => {
    const m = await c.query(`SELECT 1 FROM memberships WHERE party_id = $1 AND role = ANY($2)
      AND valid_from <= now() AND (valid_to IS NULL OR valid_to > now())`, [s.pty, list('identity.guest.mint_roles')]);
    if (!m.rowCount) throw new Refusal('guest.not_allowed');
    const r = await c.query('SELECT 1 FROM records WHERE id = $1', [recordId]);
    if (!r.rowCount) throw new Refusal('record.not_found', { record: recordId });
  });
  return session.issue({ kind: 'guest', ten: s.ten, acc: null, pty: null, act_for: null, rec: recordId, org: null, uexp: s.uexp },
    ttl, s.exp);
}

// Who may resolve a Party's recipient: the Party itself, a guardian with legal authority, or staff of the tenant.
// Interim rule until the Cedar policy for messaging exists (ADR 004).
async function resolveForCaller(s: session.SessionClaims, body: any) {
  if (s.kind !== 'account') throw new Refusal('principal.kind_not_allowed', { kind: s.kind });
  const party = String(body.party_id ?? '');
  const channel = String(body.channel ?? '');
  if (!UUID.test(party)) throw new Refusal('request.invalid', { field: 'party_id' });
  if (channel !== 'email' && channel !== 'sms') throw new Refusal('request.invalid', { field: 'channel', allowed: ['email', 'sms'] });
  return tenantTx(s, async (c) => {
    if (party !== s.pty) {
      const ok = await c.query(`SELECT 1 WHERE EXISTS (SELECT 1 FROM relationships WHERE from_party = $1 AND to_party = $2
          AND type = ANY($3) AND legal_authority AND (valid_to IS NULL OR valid_to > now()))
        OR EXISTS (SELECT 1 FROM memberships WHERE party_id = $1 AND role = ANY($4)
          AND valid_from <= now() AND (valid_to IS NULL OR valid_to > now()))`,
        [s.pty, party, list('identity.guardian_relationship_types'), list('messaging.resolve_roles')]);
      if (!ok.rowCount) throw new Refusal('messaging.not_allowed', { party_id: party });
    }
    return resolveRecipient(c, party, channel as Channel, list('identity.guardian_relationship_types'));
  });
}

// ---------- test-only admin (compiled out of production per ADR 023)
function admin(req: IncomingMessage) {
  const a = Buffer.from(String(req.headers['x-admin-token'] ?? ''));
  const b = Buffer.from(process.env.ADMIN_TOKEN ?? '');
  if (!b.length || a.length !== b.length || !timingSafeEqual(a, b)) throw new Refusal('admin.forbidden');
}

async function seed(doc: any) {
  const c = await owner.connect();
  try {
    await c.query('BEGIN');
    await c.query('TRUNCATE invitations, account_links, records, profile_pins, contact_points, relationships, memberships, parties, tenants CASCADE');
    const ins = async (table: string, rows: any[]) => {
      for (const row of rows ?? []) {
        const keys = Object.keys(row);
        await c.query(`INSERT INTO ${table}(${keys.join(',')}) VALUES (${keys.map((_, i) => `$${i + 1}`).join(',')})`,
          keys.map((k) => (row[k] !== null && typeof row[k] === 'object' && !Array.isArray(row[k]) ? JSON.stringify(row[k]) : row[k])));
      }
    };
    await ins('tenants', doc.tenants);
    await ins('parties', doc.parties);
    await ins('account_links', doc.account_links);
    await ins('memberships', doc.memberships);
    await ins('relationships', doc.relationships);
    await ins('contact_points', doc.contact_points);
    await ins('records', doc.records);
    await ins('profile_pins', (doc.pins ?? []).map((p: any) => {
      const salt = randomBytes(16);
      return { party_id: p.party_id, tenant_id: p.tenant_id, salt: salt.toString('hex'), pin_hash: scryptSync(p.pin, salt, 32).toString('hex') };
    }));
    await ins('invitations', (doc.invitations ?? []).map((i: any) => ({ token_hash: sha256(i.token), tenant_id: i.tenant_id, party_id: i.party_id, expires_at: i.expires_at })));
    await c.query('COMMIT');
  } catch (e) { await c.query('ROLLBACK').catch(() => {}); throw e; } finally { c.release(); }
}

// ---------- router
async function route(req: IncomingMessage, res: ServerResponse) {
  const url = new URL(req.url ?? '/', `http://${req.headers.host}`);
  const m = `${req.method} ${url.pathname}`;
  if (m === 'GET /healthz') return send(res, 200, { ok: true });
  if (m === 'GET /.well-known/jwks.json') return send(res, 200, session.publicJwks);
  if (m === 'GET /') return send(res, 200, shell(await discover(req, url)));
  if (req.method === 'GET' && url.pathname.startsWith('/i/')) {
    const token = url.pathname.slice(3);
    const d = await discover(req, url, token);
    return send(res, 200, shell(d), { 'set-cookie': `ap_invite=${encodeURIComponent(token)}; HttpOnly; Path=/; SameSite=Lax; Max-Age=900` });
  }
  if (m === 'GET /discover') {
    const d = await discover(req, url, url.searchParams.get('invite') ?? undefined);
    return send(res, 200, { tenant: d.tenant && { id: d.tenant.id, name: d.tenant.name, branding: d.tenant.branding, sso: d.tenant.sso_required }, source: d.source });
  }
  if (m === 'GET /login') return loginRedirect(req, url, res);
  if (m === 'GET /callback') return callback(req, url, res);
  if (m === 'GET /switch') {
    const account = browserAccount(cookies(req).ap_sid);
    const s = await exchange(account, url.searchParams.get('tenant') ?? '');
    return send(res, 200, resultPage({ account: account.id, session: s }),
      { 'set-cookie': `ap_last_tenant=${s.claims.ten}; Path=/; Max-Age=31536000; SameSite=Lax` });
  }

  // Non-browser clients (mobile): Zitadel access token in, app session out.
  if (m === 'GET /tenants') {
    const a = await identity.verifyAccessToken(bearer(req));
    return send(res, 200, { account: a.id, tenants: (await accountTenants(a)).map(({ id, name }) => ({ id, name })) });
  }
  if (m === 'POST /exchange') {
    const a = await identity.verifyAccessToken(bearer(req));
    const body = await readJson(req);
    return send(res, 200, await exchange(a, String(body.tenant ?? '')));
  }
  if (m === 'POST /invitations/accept') {
    const a = await identity.verifyAccessToken(bearer(req));
    const b = await readJson(req);
    const tenant = await acceptInvitation(a, String(b.token ?? ''));
    return send(res, 200, await exchange(a, tenant));
  }
  if (m === 'POST /refresh') {
    // Same checks as the exchange, bounded by the upstream token's expiry carried in the session.
    const s = await principal(req);
    if (s.kind !== 'account') throw new Refusal('principal.kind_not_allowed', { kind: s.kind });
    return send(res, 200, await exchange({ id: s.acc!, orgId: s.org!, exp: s.uexp }, s.ten));
  }
  if (m === 'POST /profile/open') {
    const s = await principal(req);
    const b = await readJson(req);
    return send(res, 200, await openProfile(s, String(b.party_id ?? ''), String(b.pin ?? '')));
  }
  if (m === 'POST /guest') {
    const s = await principal(req);
    const b = await readJson(req);
    return send(res, 200, await mintGuest(s, String(b.record_id ?? ''), Number(b.ttl_seconds ?? 60)));
  }

  // Kernel API: tenant comes from the session token only; an X-Tenant header is ignored on purpose.
  if (m === 'GET /api/whoami') {
    const s = await principal(req);
    const names = await tenantTx(s, (c) => c.query('SELECT id, display_name FROM parties WHERE id = ANY($1::uuid[])', [[s.pty, s.act_for].filter(Boolean)]));
    return send(res, 200, { ...s, names: Object.fromEntries(names.rows.map((r) => [r.id, r.display_name])) });
  }
  if (m === 'GET /api/parties') {
    const s = await principal(req);
    if (s.kind === 'guest') throw new Refusal('guest.out_of_scope');
    const r = await tenantTx(s, (c) => c.query('SELECT id, tenant_id, display_name FROM parties ORDER BY display_name'));
    return send(res, 200, { tenant: s.ten, parties: r.rows });
  }
  if (req.method === 'GET' && url.pathname.startsWith('/api/records/')) {
    const s = await principal(req);
    const id = decodeURIComponent(url.pathname.slice('/api/records/'.length));
    if (s.kind === 'guest' && s.rec !== id) throw new Refusal('guest.out_of_scope', { record: id });
    const r = await tenantTx(s, (c) => c.query('SELECT id, tenant_id, party_id, title FROM records WHERE id = $1', [id]));
    if (!r.rows[0]) throw new Refusal('record.not_found', { record: id });
    return send(res, 200, r.rows[0]);
  }
  if (m === 'POST /api/messaging/resolve') {
    const s = await principal(req);
    if (s.kind !== 'account') throw new Refusal('principal.kind_not_allowed', { kind: s.kind });
    return send(res, 200, await resolveForCaller(s, await readJson(req)));
  }

  if (m === 'POST /admin/seed') { admin(req); await seed(await readJson(req)); return send(res, 200, { ok: true }); }
  if (m === 'POST /admin/memberships/end') {
    admin(req);
    const b = await readJson(req);
    const r = await owner.query('UPDATE memberships SET valid_to = now() WHERE tenant_id = $1 AND party_id = $2 AND valid_to IS NULL RETURNING valid_to',
      [b.tenant, b.party_id]);
    return send(res, 200, { ended: r.rowCount, at: r.rows[0]?.valid_to });
  }
  if (m === 'POST /admin/links/delete') {
    admin(req);
    const b = await readJson(req);
    const r = await owner.query('DELETE FROM account_links WHERE account_id = $1 AND tenant_id = $2', [b.account_id, b.tenant]);
    return send(res, 200, { deleted: r.rowCount });
  }
  send(res, 404, { code: 'route.not_found' });
}

await migrate();
createServer((req, res) => {
  route(req, res).catch((e) => {
    if (e instanceof Refusal) { const p = problem(e); return send(res, p.status, p.body); }
    console.error(e);
    send(res, 500, { code: 'internal' });
  });
}).listen(Number(process.env.PORT ?? 8090), () => console.log('tx listening'));
setInterval(() => {
  const loginCut = Date.now() - cfg('identity.login.max_seconds') * 1000;
  for (const [k, v] of pending) if (v.at < loginCut) pending.delete(k);
  const idleCut = Date.now() - cfg('identity.browser.idle_timeout_seconds') * 1000;
  for (const [k, v] of upstream) if (v.account.exp <= nowSec() || v.lastUsed < idleCut) upstream.delete(k);
}, 60_000).unref();
