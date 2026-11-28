import { SignJWT, jwtVerify, generateKeyPair, exportJWK, errors } from 'jose';
import { randomUUID } from 'node:crypto';
import { Refusal } from './problems.ts';

// The app's own short-lived session token. Signed by the kernel (Ed25519), verified statelessly by the API.
export type PrincipalKind = 'account' | 'profile' | 'guest';
export type SessionClaims = {
  sid: string;          // session id
  kind: PrincipalKind;
  ten: string;          // tenant
  acc: string | null;   // identity account (null for a guest)
  pty: string | null;   // actor Party in this tenant (null for a guest)
  act_for: string | null; // subject Party: same as pty, the child in a profile session, null for a guest
  rec?: string;         // guest only: the one record it may open
  org: string | null;   // identity organisation of the account (re-checked on refresh)
  uexp: number;         // expiry of the upstream identity token: no session (or derived token) outlives it
  exp: number;
  iat: number;
};

export const ISSUER = 'http://tx.s7.test';
export const TTL = Number(process.env.SESSION_TTL_SECONDS ?? 300);
const { publicKey, privateKey } = await generateKeyPair('EdDSA', { crv: 'Ed25519' });
export const publicJwks = { keys: [{ ...(await exportJWK(publicKey)), kid: 's7-1', alg: 'EdDSA', use: 'sig' }] };

// exp = min(now + ttl, notAfter): derived tokens never outlive their parent session or the upstream token.
export async function issue(c: Omit<SessionClaims, 'sid' | 'exp' | 'iat'>, ttl = TTL, notAfter = Infinity) {
  const now = Math.floor(Date.now() / 1000);
  const exp = Math.min(now + ttl, notAfter, c.uexp);
  if (exp <= now) throw new Refusal('identity.upstream_expired');
  ttl = exp - now;
  const claims = { ...c, sid: randomUUID() };
  const token = await new SignJWT(claims)
    .setProtectedHeader({ alg: 'EdDSA', kid: 's7-1', typ: 'ap-session+jwt' })
    .setIssuer(ISSUER).setAudience('kernel').setIssuedAt(now).setExpirationTime(now + ttl)
    .sign(privateKey);
  return { token, expires_at: now + ttl, claims: { ...claims, iat: now, exp: now + ttl } };
}

export async function verify(token: string | undefined): Promise<SessionClaims> {
  if (!token) throw new Refusal('session.missing');
  try {
    const { payload } = await jwtVerify(token, publicKey, {
      issuer: ISSUER, audience: 'kernel', typ: 'ap-session+jwt', clockTolerance: 0,
    });
    return payload as unknown as SessionClaims;
  } catch (e) {
    if (e instanceof errors.JWTExpired) throw new Refusal('session.expired');
    throw new Refusal('session.invalid');
  }
}
