// The only module of the login UI that talks to Zitadel: v2 session, user, OIDC and IdP intent APIs, with the login
// client's PAT (role IAM_LOGIN_CLIENT, created by Zitadel's first-instance setup). Every call is timed for RESULTS.md.
import { readFileSync } from 'node:fs';

const ISSUER = process.env.ZITADEL_ISSUER ?? 'http://localhost:18080';
const PAT = readFileSync(`${process.env.S9_LOCAL}/bootstrap/login-client.pat`, 'utf8').trim();

export class ZitadelError extends Error {
  status: number; zcode: number; id: string; body: any;
  constructor(status: number, body: any) {
    super(body?.message ?? `zitadel ${status}`);
    this.status = status; this.body = body; this.zcode = Number(body?.code ?? 0);
    this.id = String(body?.details?.[0]?.id ?? '');
  }
}

export const timings: Record<string, number[]> = {};
async function call(method: string, path: string, body?: unknown, label = path.replace(/\d{6,}|V2_\d+/g, ':id')) {
  const t = performance.now();
  const r = await fetch(`${ISSUER}${path}`, {
    method,
    headers: { authorization: `Bearer ${PAT}`, ...(body !== undefined ? { 'content-type': 'application/json' } : {}) },
    body: body !== undefined ? JSON.stringify(body) : undefined,
  });
  const text = await r.text();
  (timings[`${method} ${label}`] ??= []).push(performance.now() - t);
  let json: any = {};
  try { json = text ? JSON.parse(text) : {}; } catch { json = { raw: text.slice(0, 300) }; }
  if (!r.ok) throw new ZitadelError(r.status, json);
  return json;
}

export type Session = { sessionId: string; sessionToken: string };

export const authRequest = (id: string) => call('GET', `/v2/oidc/auth_requests/${encodeURIComponent(id)}`)
  .then((b) => b.authRequest as { id: string; clientId: string; redirectUri: string; scope: string[]; loginHint?: string });
export const finishAuthRequest = (id: string, s: Session) =>
  call('POST', `/v2/oidc/auth_requests/${encodeURIComponent(id)}`, { session: s }).then((b) => b.callbackUrl as string);

export const findUsers = (queries: unknown[]) => call('POST', '/v2/users', { queries }).then((b) => (b.result ?? []) as any[]);
export const getUser = (id: string) => call('GET', `/v2/users/${id}`).then((b) => b.user);
export const authMethods = (id: string) => call('GET', `/v2/users/${id}/authentication_methods`).then((b) => (b.authMethodTypes ?? []) as string[]);

export const createSession = (checks: unknown, challenges?: unknown): Promise<Session & { challenges?: any }> =>
  call('POST', '/v2/sessions', { checks, ...(challenges ? { challenges } : {}) });
export const updateSession = (s: Session, checks: unknown, challenges?: unknown): Promise<{ sessionToken: string; challenges?: any }> =>
  call('PATCH', `/v2/sessions/${s.sessionId}`, { sessionToken: s.sessionToken, ...(checks ? { checks } : {}), ...(challenges ? { challenges } : {}) });
export const getSession = (s: Session) => call('GET', `/v2/sessions/${s.sessionId}?sessionToken=${encodeURIComponent(s.sessionToken)}`).then((b) => b.session);

export const loginSettings = (orgId: string) => call('GET', `/v2/settings/login?ctx.orgId=${orgId}`).then((b) => b.settings ?? {});
export const passwordComplexity = (orgId: string) => call('GET', `/v2/settings/password/complexity?ctx.orgId=${orgId}`).then((b) => b.settings ?? {});

export const resetCode = (userId: string) => call('POST', `/v2/users/${userId}/password_reset`, { returnCode: {} }).then((b) => b.verificationCode as string);
export const setPasswordWithCode = (userId: string, code: string, password: string) =>
  call('POST', `/v2/users/${userId}/password`, { newPassword: { password, changeRequired: false }, verificationCode: code });
export const unlock = (userId: string) => call('POST', `/v2/users/${userId}/unlock`, {});

export const startTotp = (userId: string) => call('POST', `/v2/users/${userId}/totp`, {}) as Promise<{ uri: string; secret: string }>;
export const verifyTotp = (userId: string, code: string) => call('POST', `/v2/users/${userId}/totp/verify`, { code });

export const startPasskey = (userId: string, domain: string) => call('POST', `/v2/users/${userId}/passkeys`, { domain });
export const verifyPasskey = (userId: string, passkeyId: string, credential: unknown, name: string) =>
  call('POST', `/v2/users/${userId}/passkeys/${passkeyId}`, { publicKeyCredential: credential, passkeyName: name });

export const startIntent = (idpId: string, successUrl: string, failureUrl: string) =>
  call('POST', '/v2/idp_intents', { idpId, urls: { successUrl, failureUrl } }) as Promise<{ authUrl?: string; details: unknown }>;
export const retrieveIntent = (id: string, token: string) => call('POST', `/v2/idp_intents/${encodeURIComponent(id)}`, { idpIntentToken: token });
