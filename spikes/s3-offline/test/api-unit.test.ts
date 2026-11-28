// No stack needed (CI): token checks and the dev token endpoint. Needs dev keys (`node tools/jwt-issuer.ts init`).
import { after, test } from 'node:test';
import assert from 'node:assert/strict';
import { createPrivateKey, sign } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { LOCAL_DIR } from '../tools/blueprint.ts';
import { AUDIENCE, verifyToken } from '../tools/jwt-issuer.ts';
import { type StubApi, startApi } from '../api/stub-api.ts';

const apis: StubApi[] = [];
after(async () => {
  for (const a of apis) await a.close();
});

function rawToken(payload: Record<string, unknown>): string {
  const kid = JSON.parse(readFileSync(join(LOCAL_DIR, 'keys', 'jwks.json'), 'utf8')).keys[0].kid;
  const enc = (o: unknown) => Buffer.from(JSON.stringify(o)).toString('base64url');
  const data = `${enc({ alg: 'RS256', typ: 'JWT', kid })}.${enc(payload)}`;
  const key = createPrivateKey(readFileSync(join(LOCAL_DIR, 'keys', 'private.pem'), 'utf8'));
  return `${data}.${sign('sha256', Buffer.from(data), key).toString('base64url')}`;
}

const base = { sub: 'u', tid: 't', aud: AUDIENCE, iat: Math.floor(Date.now() / 1000) };

test('a token without a numeric exp is refused', () => {
  assert.throws(() => verifyToken(rawToken(base)), /exp/);
  assert.throws(() => verifyToken(rawToken({ ...base, exp: '9999999999' })), /exp/);
  assert.ok(verifyToken(rawToken({ ...base, exp: base.iat + 60 })));
});

test('POST /dev/token is off unless the DEV flag is set', async () => {
  const a = await startApi({ devTokens: false });
  apis.push(a);
  const res = await fetch(`${a.url}/dev/token`, { method: 'POST', body: JSON.stringify({ sub: 'x', tid: 'y' }) });
  assert.equal(res.status, 404);
});

test('POST /dev/token caps the ttl', async () => {
  const a = await startApi({ devTokens: true });
  apis.push(a);
  const res = await fetch(`${a.url}/dev/token`, { method: 'POST', body: JSON.stringify({ sub: 'x', tid: 'y', ttl: 999999 }) });
  assert.equal(res.status, 200);
  const { token } = (await res.json()) as { token: string };
  const p = JSON.parse(Buffer.from(token.split('.')[1], 'base64url').toString());
  assert.ok(p.exp - p.iat <= 900, `ttl ${p.exp - p.iat} s not capped`);
});
