// Dev JWT issuer for test users. Keys are generated at run time into .local/keys (git-ignored), never committed.
//   node tools/jwt-issuer.ts init                    RS256 key pair + JWKS, and renders .local/powersync/service.yaml
//   node tools/jwt-issuer.ts sign <sub> <tid> [ttl]  prints a token (default ttl 300 s)
//   node tools/jwt-issuer.ts revoke <sub>            the issuer refuses new tokens for <sub> (deny list)
// Claims: sub (user id), tid (tenant id, the only tenant source the sync config trusts), aud, iat, exp.
import { createPrivateKey, createPublicKey, generateKeyPairSync, randomBytes, sign, verify } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { LOCAL_DIR, SPIKE_DIR } from './blueprint.ts';

export const AUDIENCE = 'powersync-dev';
const KEY_DIR = join(LOCAL_DIR, 'keys');
const PRIVATE = join(KEY_DIR, 'private.pem');
const JWKS = join(KEY_DIR, 'jwks.json');
const REVOKED = join(KEY_DIR, 'revoked.json');

const b64url = (b: Buffer | string) => Buffer.from(b).toString('base64url');

export interface Claims {
  sub: string;
  tid: string;
  aud: string;
  iat: number;
  exp: number;
  [k: string]: unknown;
}

export function generateKeys(): { privatePem: string; jwks: { keys: Record<string, string>[] } } {
  const { privateKey, publicKey } = generateKeyPairSync('rsa', { modulusLength: 2048 });
  const jwk = publicKey.export({ format: 'jwk' }) as Record<string, string>;
  const kid = `dev-${randomBytes(6).toString('hex')}`;
  return {
    privatePem: privateKey.export({ format: 'pem', type: 'pkcs8' }).toString(),
    jwks: { keys: [{ kty: jwk.kty, n: jwk.n, e: jwk.e, alg: 'RS256', use: 'sig', kid }] },
  };
}

export function init(force = false): void {
  mkdirSync(KEY_DIR, { recursive: true, mode: 0o700 });
  if (force || !existsSync(PRIVATE)) {
    const { privatePem, jwks } = generateKeys();
    writeFileSync(PRIVATE, privatePem, { mode: 0o600 });
    writeFileSync(JWKS, JSON.stringify(jwks, null, 2));
    writeFileSync(REVOKED, '[]');
  }
  renderServiceConfig();
}

export function renderServiceConfig(): void {
  const jwks = readFileSync(JWKS, 'utf8');
  const template = readFileSync(join(SPIKE_DIR, 'powersync', 'service.template.yaml'), 'utf8');
  const dir = join(LOCAL_DIR, 'powersync');
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, 'service.yaml'), template.replace('__JWKS__', JSON.stringify(JSON.parse(jwks))));
}

function revoked(): string[] {
  return existsSync(REVOKED) ? (JSON.parse(readFileSync(REVOKED, 'utf8')) as string[]) : [];
}

export function revoke(sub: string): void {
  writeFileSync(REVOKED, JSON.stringify([...new Set([...revoked(), sub])]));
}

export function unrevoke(sub: string): void {
  writeFileSync(REVOKED, JSON.stringify(revoked().filter((s) => s !== sub)));
}

export function isRevoked(sub: string): boolean {
  return revoked().includes(sub);
}

// signWith lets tests forge a token with a foreign key; normal callers use signToken.
export function signWith(privatePem: string, kid: string, claims: Omit<Claims, 'iat' | 'exp' | 'aud'> & { ttl?: number; aud?: string }): string {
  const now = Math.floor(Date.now() / 1000);
  const { ttl = 300, ...rest } = claims;
  const header = { alg: 'RS256', typ: 'JWT', kid };
  const payload = { aud: AUDIENCE, ...rest, iat: now, exp: now + ttl };
  const data = `${b64url(JSON.stringify(header))}.${b64url(JSON.stringify(payload))}`;
  const sig = sign('sha256', Buffer.from(data), createPrivateKey(privatePem));
  return `${data}.${b64url(sig)}`;
}

export function signToken(sub: string, tid: string, ttl = 300, extra: Record<string, unknown> = {}): string {
  if (isRevoked(sub)) throw new Error(`issuer: ${sub} is revoked`);
  const jwks = JSON.parse(readFileSync(JWKS, 'utf8'));
  return signWith(readFileSync(PRIVATE, 'utf8'), jwks.keys[0].kid, { sub, tid, ttl, ...extra });
}

// Used by the stub API: signature, audience, expiry, deny list.
export function verifyToken(token: string): Claims {
  const [h, p, s] = token.split('.');
  if (!h || !p || !s) throw new Error('malformed token');
  const header = JSON.parse(Buffer.from(h, 'base64url').toString());
  const key = (JSON.parse(readFileSync(JWKS, 'utf8')).keys as Record<string, string>[]).find((k) => k.kid === header.kid);
  if (!key || header.alg !== 'RS256') throw new Error('unknown key');
  const ok = verify('sha256', Buffer.from(`${h}.${p}`), createPublicKey({ key, format: 'jwk' }), Buffer.from(s, 'base64url'));
  if (!ok) throw new Error('bad signature');
  const claims = JSON.parse(Buffer.from(p, 'base64url').toString()) as Claims;
  if (claims.aud !== AUDIENCE) throw new Error('bad audience');
  if (typeof claims.exp !== 'number' || !Number.isFinite(claims.exp)) throw new Error('no numeric exp claim');
  if (claims.exp < Date.now() / 1000) throw new Error('expired');
  if (isRevoked(claims.sub)) throw new Error('revoked');
  if (typeof claims.tid !== 'string' || !claims.tid) throw new Error('no tenant claim');
  return claims;
}

function main() {
  const [cmd, a, b, c] = process.argv.slice(2);
  if (cmd === 'init') init(a === '--force');
  else if (cmd === 'sign' && a && b) console.log(signToken(a, b, c ? Number(c) : 300));
  else if (cmd === 'revoke' && a) revoke(a);
  else {
    console.error('usage: jwt-issuer.ts init [--force] | sign <sub> <tid> [ttl] | revoke <sub>');
    process.exit(2);
  }
}

if (import.meta.url === `file://${process.argv[1]}`) main();
