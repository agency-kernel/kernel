// Identity side: the only module that knows Zitadel. It turns a Zitadel token into an account id and organisation.
// Messaging never imports this module (fitness check in the tests): login identifiers are not contact points.
import { createRemoteJWKSet, jwtVerify } from 'jose';
import { readFile } from 'node:fs/promises';
import { createHash, randomBytes } from 'node:crypto';
import { Refusal } from './problems.ts';

export const ISSUER = process.env.ZITADEL_ISSUER!;
const jwks = createRemoteJWKSet(new URL(`${ISSUER}/oauth/v2/keys`), { cacheMaxAge: 10 * 60_000 });

export type SetupState = { platformOrgId: string; projectId: string; clientId: string };
let cached: SetupState | undefined;
export async function setupState(): Promise<SetupState> {
  if (!cached) cached = JSON.parse(await readFile(process.env.STATE_FILE!, 'utf8')) as SetupState;
  return cached;
}

export type Account = { id: string; orgId: string; exp: number };

// Verify a Zitadel access token (JWT type, set on the app) against the instance JWKS: RS256 only, our client as
// audience and as the token's client (an ID token or another app's token is refused), non-empty user and org.
export async function verifyAccessToken(token: string | undefined): Promise<Account> {
  if (!token) throw new Refusal('identity.token_missing');
  const { clientId } = await setupState();
  let payload: Record<string, unknown>;
  try {
    ({ payload } = await jwtVerify(token, jwks, { issuer: ISSUER, audience: clientId, algorithms: ['RS256'], requiredClaims: ['sub', 'exp'] }));
  } catch (e) {
    throw new Refusal('identity.token_invalid', { detail: (e as Error).name });
  }
  const orgId = String(payload['urn:zitadel:iam:user:resourceowner:id'] ?? '');
  // Zitadel signs ID and access tokens alike (typ "JWT", both carry client_id and the same aud), not RFC 9068's
  // "at+jwt". Token use is therefore told apart by claims: an access token has a jti and no ID-token claims.
  const idTokenClaims = ['at_hash', 'auth_time', 'amr', 'nonce'].filter((k) => k in payload);
  if (payload.client_id !== clientId || !payload.jti || idTokenClaims.length) {
    throw new Refusal('identity.token_invalid', { detail: 'not_an_access_token_for_this_client' });
  }
  if (!payload.sub || !orgId) throw new Refusal('identity.token_invalid', { detail: 'missing_subject_or_organisation' });
  return { id: String(payload.sub), orgId, exp: Number(payload.exp) };
}

// Authorization code + PKCE against the hosted login. Scopes pick branding (organisation) and the agency SSO.
export async function authorizeUrl(redirectUri: string, opts: { orgId?: string; idpId?: string; loginHint?: string }) {
  const { clientId, projectId } = await setupState();
  const verifier = randomBytes(32).toString('base64url');
  const challenge = createHash('sha256').update(verifier).digest('base64url');
  const state = randomBytes(16).toString('base64url');
  const scopes = ['openid', 'profile', 'email', 'phone', 'urn:zitadel:iam:user:resourceowner',
    `urn:zitadel:iam:org:project:id:${projectId}:aud`];
  if (opts.orgId) scopes.push(`urn:zitadel:iam:org:id:${opts.orgId}`);
  if (opts.idpId) scopes.push(`urn:zitadel:iam:org:idp:id:${opts.idpId}`);
  const u = new URL(`${ISSUER}/oauth/v2/authorize`);
  u.search = new URLSearchParams({
    client_id: clientId, redirect_uri: redirectUri, response_type: 'code', scope: scopes.join(' '),
    code_challenge: challenge, code_challenge_method: 'S256', state,
    ...(opts.loginHint ? { login_hint: opts.loginHint } : {}),
  }).toString();
  return { url: u.toString(), state, verifier };
}

export async function redeemCode(code: string, verifier: string, redirectUri: string) {
  const { clientId } = await setupState();
  const r = await fetch(`${ISSUER}/oauth/v2/token`, {
    method: 'POST',
    headers: { 'content-type': 'application/x-www-form-urlencoded' },
    body: new URLSearchParams({ grant_type: 'authorization_code', code, redirect_uri: redirectUri,
      client_id: clientId, code_verifier: verifier }),
  });
  const body = await r.json() as { access_token?: string; id_token?: string; error?: string };
  if (!r.ok || !body.access_token) throw new Refusal('identity.token_invalid', { detail: body.error ?? r.status });
  return body as { access_token: string; id_token: string };
}
