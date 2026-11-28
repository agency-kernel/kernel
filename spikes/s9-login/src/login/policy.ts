// Which factors a sign-in needs, and whether a Zitadel session has them. Pure functions (unit-tested in
// tests/policy.test.ts); the login server calls them after the first factor and again, against the session Zitadel
// reports, right before finishing the auth request. Anything not understood fails closed.

// Zitadel's authentication method types (`AUTHENTICATION_METHOD_TYPE_<X>`), by what they can do for a sign-in.
export const METHODS = {
  PASSWORD: 'first',
  IDP: 'first',
  PASSKEY: 'strong',     // passwordless with user verification: a sign-in on its own, or a second step
  TOTP: 'second',
  U2F: 'second',
  OTP_SMS: 'second',
  OTP_EMAIL: 'second',
} as const;
type Method = keyof typeof METHODS;
// Second steps this login can run: a TOTP code, or a WebAuthn assertion (passkey or U2F key).
const SECOND_STEP: Partial<Record<Method, 'totp' | 'webauthn'>> = { TOTP: 'totp', U2F: 'webauthn', PASSKEY: 'webauthn' };

export type FirstFactor = 'password' | 'passkey' | 'idp';
export type LoginSettings = { forceMfa?: boolean; forceMfaLocalOnly?: boolean };
export type Requirement =
  | { ok: true; first: FirstFactor; mfa: boolean; options: ('totp' | 'webauthn')[]; enrol: 'none' | 'offer' | 'required' }
  | { ok: false; reason: 'mfa.unsupported' | 'mfa.unknown_method'; detail: string };

export function parseMethods(raw: string[]): { methods: Method[]; unknown: string[] } {
  const methods: Method[] = [], unknown: string[] = [];
  for (const r of raw) {
    const k = r.replace(/^AUTHENTICATION_METHOD_TYPE_/, '');
    if (Object.hasOwn(METHODS, k)) methods.push(k as Method); else unknown.push(r);
  }
  return { methods, unknown };
}

export function requirement(rawMethods: string[], settings: LoginSettings, first: FirstFactor, offerEnrolment: boolean): Requirement {
  const { methods, unknown } = parseMethods(rawMethods);
  if (unknown.length) return { ok: false, reason: 'mfa.unknown_method', detail: unknown.join(',') };
  const options = [...new Set(methods.flatMap((m) => (SECOND_STEP[m] ? [SECOND_STEP[m]!] : [])))];
  if (first === 'passkey') return { ok: true, first, mfa: false, options, enrol: 'none' };
  const hasSecond = methods.some((m) => METHODS[m] === 'second' || METHODS[m] === 'strong');
  const forced = !!settings.forceMfa && !(first === 'idp' && settings.forceMfaLocalOnly);
  // Password sign-in: any enrolled second factor or passkey is required, and the policy may force one.
  // IdP sign-in: the agency's provider is trusted for its own factors unless the policy forces local ones.
  const mfa = forced || (first === 'password' && hasSecond);
  if (mfa && !options.length) {
    if (hasSecond) return { ok: false, reason: 'mfa.unsupported', detail: methods.join(',') };
    return { ok: true, first, mfa: true, options, enrol: 'required' };
  }
  const passwordOnly = methods.every((m) => m === 'PASSWORD');
  return { ok: true, first, mfa, options, enrol: !mfa && first === 'password' && passwordOnly && offerEnrolment ? 'offer' : 'none' };
}

// Zitadel session factors as GET /v2/sessions/{id} returns them.
export type Factors = {
  user?: { id?: string; verifiedAt?: string };
  password?: { verifiedAt?: string };
  webAuthN?: { verifiedAt?: string; userVerified?: boolean };
  intent?: { verifiedAt?: string };
  totp?: { verifiedAt?: string };
};
const at = (x?: { verifiedAt?: string }) => !!x?.verifiedAt;

// The session may finish the auth request only if it is this flow's user and carries every required factor.
export function satisfies(factors: Factors | undefined, req: Requirement, userId: string | null | undefined): boolean {
  if (!req.ok || !factors || !userId || factors.user?.id !== userId || !at(factors.user)) return false;
  if (req.first === 'password' && !at(factors.password)) return false;
  if (req.first === 'idp' && !at(factors.intent)) return false;
  if (req.first === 'passkey' && !(at(factors.webAuthN) && factors.webAuthN?.userVerified === true)) return false;
  if (req.mfa && !(at(factors.totp) || at(factors.webAuthN))) return false;
  return true;
}
