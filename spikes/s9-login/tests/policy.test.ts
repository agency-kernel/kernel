// Unit tests of the sign-in policy (src/login/policy.ts): MFA routing from the login policy and the account's
// methods, and the finish gate. No services needed.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { requirement, satisfies, type Requirement } from '../src/login/policy.ts';

const M = (...xs: string[]) => xs.map((x) => `AUTHENTICATION_METHOD_TYPE_${x}`);
const ok = (r: Requirement) => { assert.ok(r.ok, JSON.stringify(r)); return r as Extract<Requirement, { ok: true }>; };
const now = { verifiedAt: '2026-11-26T00:00:00Z' };

test('policy: every second factor counts, not only TOTP', () => {
  for (const [m, opt] of [['TOTP', 'totp'], ['U2F', 'webauthn'], ['PASSKEY', 'webauthn']] as const) {
    const r = ok(requirement(M('PASSWORD', m), {}, 'password', true));
    assert.equal(r.mfa, true, m);
    assert.deepEqual(r.options, [opt], m);
  }
  // Second factors this login cannot run: refused, never a password-only sign-in.
  for (const m of ['OTP_SMS', 'OTP_EMAIL']) {
    const r = requirement(M('PASSWORD', m), {}, 'password', true);
    assert.equal(r.ok, false, m);
    assert.equal((r as any).reason, 'mfa.unsupported');
  }
  assert.deepEqual(ok(requirement(M('PASSWORD', 'OTP_SMS', 'TOTP'), {}, 'password', true)).options, ['totp']);
});

test('policy: unknown method types fail closed', () => {
  const r = requirement(M('PASSWORD', 'SOMETHING_NEW'), {}, 'password', true);
  assert.equal(r.ok, false, 'unknown method types must fail closed');
  assert.equal((r as any).reason, 'mfa.unknown_method');
});

test('policy: forceMfa from the login policy', () => {
  const r = ok(requirement(M('PASSWORD'), { forceMfa: true }, 'password', true));
  assert.equal(r.mfa, true, 'forceMfa forces a second factor');
  assert.equal(r.enrol, 'required');
  assert.equal(ok(requirement(M('PASSWORD'), { forceMfa: false }, 'password', true)).enrol, 'offer');
  assert.equal(ok(requirement(M('IDP'), { forceMfa: true, forceMfaLocalOnly: true }, 'idp', true)).mfa, false);
  assert.equal(ok(requirement(M('IDP', 'TOTP'), { forceMfa: true }, 'idp', true)).mfa, true);
  assert.equal(ok(requirement(M('PASSKEY', 'PASSWORD'), { forceMfa: true }, 'passkey', true)).mfa, false, 'a verified passkey is multi-factor');
});

test('finish gate: right user and every required factor, else refused', () => {
  const pw = ok(requirement(M('PASSWORD'), {}, 'password', false));
  const pw2 = ok(requirement(M('PASSWORD', 'TOTP'), {}, 'password', false));
  const pk = ok(requirement(M('PASSKEY'), {}, 'passkey', false));
  const idp = ok(requirement(M('IDP'), {}, 'idp', false));
  const user = { id: 'u1', ...now };
  assert.equal(satisfies({ user, password: now }, pw, 'u1'), true);
  assert.equal(satisfies({ user, password: now }, pw, 'u2'), false, 'another user');
  assert.equal(satisfies({ user, password: now }, pw2, 'u1'), false, 'second factor missing');
  assert.equal(satisfies({ user, password: now, totp: now }, pw2, 'u1'), true);
  assert.equal(satisfies({ user, password: now, webAuthN: { ...now, userVerified: false } }, pw2, 'u1'), true, 'U2F as second step');
  assert.equal(satisfies({ user }, pk, 'u1'), false, 'user check only');
  assert.equal(satisfies({ user, webAuthN: { ...now, userVerified: false } }, pk, 'u1'), false, 'passkey without user verification');
  assert.equal(satisfies({ user, webAuthN: { ...now, userVerified: true } }, pk, 'u1'), true);
  assert.equal(satisfies({ user, password: now }, idp, 'u1'), false, 'IdP sign-in needs the intent');
  assert.equal(satisfies({ user, intent: now }, idp, 'u1'), true);
  assert.equal(satisfies(undefined, pw, 'u1'), false);
  assert.equal(satisfies({ user, password: now }, { ok: false, reason: 'mfa.unsupported', detail: '' }, 'u1'), false);
});
