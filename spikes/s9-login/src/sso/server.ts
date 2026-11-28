// Mock agency SSO for spike S9: a minimal OpenID provider with one realm per agency (from tenant config).
// Stands in for an agency's own identity provider (S7 used a container image that could not be pulled here).
// Interactive: the typed user name becomes the subject. "Deny" returns access_denied with a stated cause, so the
// login UI's error path can show the provider's real reason. Test-only; listens on 127.0.0.77 (Zitadel's SSRF deny
// list carves out exactly this address).
import { createServer } from 'node:http';
import { readFileSync } from 'node:fs';
import { randomBytes } from 'node:crypto';
import { SignJWT, generateKeyPair, exportJWK } from 'jose';
import { esc, readForm, send } from '../shared/http.ts';
import { TENANTS } from '../shared/config.ts';

const BASE = 'http://127.0.0.77:18081';
const REALMS = Object.values(TENANTS).flatMap((t) => (t.sso ? [t.sso.realm] : []));
const ALLOWED_REDIRECT = `${process.env.ZITADEL_ISSUER ?? 'http://localhost:18080'}/idps/callback`;
const DENY_CAUSE = 'user_not_assigned: the signed-in user is not assigned to a role for this application';
const { publicKey, privateKey } = await generateKeyPair('RS256');
const jwk = { ...(await exportJWK(publicKey)), kid: 'sso-1', alg: 'RS256', use: 'sig' };
const codes = new Map<string, { realm: string; sub: string; nonce?: string; clientId: string; at: number }>();
const access = new Map<string, { realm: string; sub: string }>();

const clients = (): Record<string, { client_id: string; secret: string }> =>
  JSON.parse(readFileSync(`${process.env.S9_LOCAL}/state/sso.json`, 'utf8'));

function clientAuth(req: any, form: Record<string, string>) {
  let id = form.client_id, secret = form.client_secret;
  const h = String(req.headers.authorization ?? '');
  if (h.startsWith('Basic ')) [id, secret] = Buffer.from(h.slice(6), 'base64').toString().split(':').map(decodeURIComponent);
  return { id, secret };
}

createServer(async (req, res) => {
  try {
    const url = new URL(req.url ?? '/', BASE);
    if (url.pathname === '/healthz') return send(res, 200, { ok: true });
    const [, realm, ...rest] = url.pathname.split('/');
    if (!REALMS.includes(realm)) return send(res, 404, { error: 'unknown_realm' });
    const iss = `${BASE}/${realm}`;
    const ep = `${req.method} /${rest.join('/')}`;
    if (ep === 'GET /.well-known/openid-configuration') {
      return send(res, 200, { issuer: iss, authorization_endpoint: `${iss}/authorize`, token_endpoint: `${iss}/token`,
        userinfo_endpoint: `${iss}/userinfo`, jwks_uri: `${iss}/jwks`, response_types_supported: ['code'],
        subject_types_supported: ['public'], id_token_signing_alg_values_supported: ['RS256'],
        token_endpoint_auth_methods_supported: ['client_secret_basic', 'client_secret_post'], scopes_supported: ['openid', 'profile', 'email'] });
    }
    if (ep === 'GET /jwks') return send(res, 200, { keys: [jwk] });
    if (ep === 'GET /authorize') {
      const p = url.searchParams;
      if (p.get('redirect_uri') !== ALLOWED_REDIRECT || clients()[realm]?.client_id !== p.get('client_id')) return send(res, 400, { error: 'invalid_request' });
      const hidden = ['client_id', 'redirect_uri', 'state', 'nonce'].map((k) => `<input type="hidden" name="${k}" value="${esc(p.get(k))}">`).join('');
      return send(res, 200, `<!doctype html><title>${esc(realm)} SSO</title><h1 id="sso-realm">${esc(realm)}</h1>
<form method="post" action="/${esc(realm)}/authorize">${hidden}<input name="username" id="sso-username"><button id="sso-login" name="action" value="login">Sign in</button><button id="sso-deny" name="action" value="deny">Deny</button></form>`);
    }
    if (ep === 'POST /authorize') {
      const f = await readForm(req);
      if (f.redirect_uri !== ALLOWED_REDIRECT) return send(res, 400, { error: 'invalid_request' });
      const back = new URL(f.redirect_uri);
      if (f.state) back.searchParams.set('state', f.state);
      if (f.action === 'deny') {
        back.searchParams.set('error', 'access_denied');
        back.searchParams.set('error_description', DENY_CAUSE);
      } else {
        const code = randomBytes(18).toString('base64url');
        codes.set(code, { realm, sub: f.username, nonce: f.nonce || undefined, clientId: f.client_id, at: Date.now() });
        back.searchParams.set('code', code);
      }
      return send(res, 302, '', { location: back.toString() });
    }
    if (ep === 'POST /token') {
      const f = await readForm(req);
      const { id, secret } = clientAuth(req, f);
      const c = clients()[realm];
      if (!c || c.client_id !== id || c.secret !== secret) return send(res, 401, { error: 'invalid_client' });
      const g = codes.get(f.code);
      codes.delete(f.code);
      if (!g || g.realm !== realm || g.clientId !== id || Date.now() - g.at > 60_000) return send(res, 400, { error: 'invalid_grant' });
      const now = Math.floor(Date.now() / 1000);
      const claims = { sub: g.sub, email: `${g.sub}@${realm}.example.test`, email_verified: true, name: g.sub, preferred_username: g.sub, ...(g.nonce ? { nonce: g.nonce } : {}) };
      const idToken = await new SignJWT(claims).setProtectedHeader({ alg: 'RS256', kid: 'sso-1' })
        .setIssuer(iss).setAudience(id).setIssuedAt(now).setExpirationTime(now + 300).sign(privateKey);
      const at = randomBytes(24).toString('base64url');
      access.set(at, { realm, sub: g.sub });
      return send(res, 200, { access_token: at, token_type: 'Bearer', expires_in: 300, id_token: idToken });
    }
    if (ep === 'GET /userinfo') {
      const a = access.get(String(req.headers.authorization ?? '').replace(/^Bearer /, ''));
      if (!a || a.realm !== realm) return send(res, 401, { error: 'invalid_token' });
      return send(res, 200, { sub: a.sub, email: `${a.sub}@${realm}.example.test`, email_verified: true, name: a.sub, preferred_username: a.sub });
    }
    send(res, 404, { error: 'not_found' });
  } catch (e) { console.error(e); send(res, 500, { error: 'server_error' }); }
}).listen(18081, '127.0.0.77', () => console.log('sso listening'));
