// Idempotent Zitadel setup for spike S9, through Zitadel's APIs only (admin PAT from first-instance setup).
// Test users are deleted and recreated on every run, so lockouts, passkeys and TOTP start from a clean slate.
// Generated secrets go to .local/ (git-ignored).
import { randomBytes, createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { ZITADEL, LOCAL, http, writeJson, freshTotp, readJson } from './lib.ts';

const t0 = Date.now();
const PAT = readFileSync(`${LOCAL}/bootstrap/admin.pat`, 'utf8').trim();
const KEYS = readJson(new URL('../config/keys.json', import.meta.url).pathname);
const TEN = readJson(new URL('../config/tenants.json', import.meta.url).pathname).tenants as Record<string, any>;
const LOGIN_BASE = 'http://login.s9.localhost:18100/';
const RP_HOSTS = ['app.s9.localhost:18090', 'learn.alpha.localhost:18090'];
const pw = () => `Aa1!${randomBytes(12).toString('base64url')}`;

async function z(method: string, path: string, body?: unknown, orgId?: string, ok: number[] = []) {
  const r = await http(method, `${ZITADEL}${path}`, body, { authorization: `Bearer ${PAT}`, ...(orgId ? { 'x-zitadel-orgid': orgId } : {}) });
  if (r.status >= 300 && !ok.includes(r.status)) throw new Error(`${method} ${path} -> ${r.status} ${JSON.stringify(r.body).slice(0, 400)}`);
  return r.body;
}
const nameEq = (name: string) => ({ name, method: 'TEXT_QUERY_METHOD_EQUALS' });

// ---------- organisations: platform (first instance org) and one agency-owned org per SSO agency
// Zitadel's /debug/ready can answer before its API accepts calls (503 "connection refused" from its own gateway):
// retry the first call, bounded.
let me: any;
for (let i = 0; ; i++) {
  try { me = await z('GET', '/management/v1/orgs/me'); break; }
  catch (e) { if (i >= 60 || !/-> 503 |ECONNREFUSED|fetch failed/.test(`${e} ${(e as any)?.cause ?? ''}`)) throw e; await new Promise((r) => setTimeout(r, 500)); }
}
const platformOrgId: string = me.org.id;
async function ensureOrg(name: string) {
  const s = await z('POST', '/admin/v1/orgs/_search', { queries: [{ nameQuery: nameEq(name) }] });
  return (s.result?.[0]?.id ?? (await z('POST', '/v2/organizations', { name })).organizationId) as string;
}
// An agency-owned organisation that allows passwords (instance default login policy), for the look-up scope test.
const passwordOrgId = await ensureOrg('s9-password-agency');
const staffOrgs: Record<string, string> = {};
for (const [id, t] of Object.entries(TEN)) if (t.sso) staffOrgs[id] = await ensureOrg(t.sso.org);

// ---------- project + app; the app's login is our UI (Login V2 base URI)
async function ensureProject() {
  const s = await z('POST', '/management/v1/projects/_search', { queries: [{ nameQuery: nameEq('agency-platform') }] }, platformOrgId);
  return (s.result?.[0]?.id ?? (await z('POST', '/management/v1/projects', { name: 'agency-platform' }, platformOrgId)).id) as string;
}
const projectId = await ensureProject();
const redirectUris = RP_HOSTS.flatMap((h) => [`http://${h}/callback`, ...Object.keys(TEN).map((t) => `http://${h}/t/${t}/callback`)]);
const oidcConfig = {
  redirectUris, postLogoutRedirectUris: RP_HOSTS.map((h) => `http://${h}/`),
  responseTypes: ['OIDC_RESPONSE_TYPE_CODE'], grantTypes: ['OIDC_GRANT_TYPE_AUTHORIZATION_CODE', 'OIDC_GRANT_TYPE_REFRESH_TOKEN'],
  appType: 'OIDC_APP_TYPE_USER_AGENT', authMethodType: 'OIDC_AUTH_METHOD_TYPE_NONE', devMode: true,
  accessTokenType: 'OIDC_TOKEN_TYPE_JWT', accessTokenRoleAssertion: false, idTokenUserinfoAssertion: true,
  loginVersion: { loginV2: { baseUri: LOGIN_BASE } },
};
async function ensureApp() {
  const s = await z('POST', `/management/v1/projects/${projectId}/apps/_search`, { queries: [{ nameQuery: nameEq('kernel-web') }] }, platformOrgId);
  const app = s.result?.[0];
  if (app) {
    await z('PUT', `/management/v1/projects/${projectId}/apps/${app.id}/oidc_config`, oidcConfig, platformOrgId, [400]);
    return app.oidcConfig.clientId as string;
  }
  return (await z('POST', `/management/v1/projects/${projectId}/apps/oidc`, { name: 'kernel-web', ...oidcConfig }, platformOrgId)).clientId as string;
}
const clientId = await ensureApp();

// ---------- policies from our declared config: lockout (platform org) and reset code expiry
async function setOrgPolicy(kind: string, orgId: string, policy: Record<string, unknown>) {
  const cur = await z('GET', `/management/v1/policies/${kind}`, undefined, orgId);
  if (cur.policy?.isDefault ?? cur.isDefault) await z('POST', `/management/v1/policies/${kind}`, policy, orgId);
  else await z('PUT', `/management/v1/policies/${kind}`, policy, orgId, [400]);
}
await setOrgPolicy('lockout', platformOrgId, {
  maxPasswordAttempts: KEYS['identity.lockout.max_password_attempts'].default,
  maxOtpAttempts: KEYS['identity.lockout.max_otp_attempts'].default,
});
await z('PUT', '/admin/v1/secretgenerators/SECRET_GENERATOR_TYPE_PASSWORD_RESET_CODE', {
  length: 8, expiry: `${KEYS['identity.reset.code_expiry_seconds'].default}s`, includeUpperLetters: true, includeLowerLetters: false,
  includeDigits: true, includeSymbols: false,
}, undefined, [400]);

// The platform organisation uses the instance's default login policy (the forceMfa test sets and removes its own).
await z('DELETE', '/management/v1/policies/login', undefined, platformOrgId, [400, 404]);

// ---------- agency SSO: one generic OIDC IdP per agency-owned org (the mock SSO realm)
const prevSso = (() => { try { return readJson(`${LOCAL}/state/sso.json`); } catch { return {}; } })();
const sso: Record<string, { client_id: string; secret: string }> = {};
for (const [id, t] of Object.entries(TEN)) if (t.sso) sso[t.sso.realm] = prevSso[t.sso.realm] ?? { client_id: `zitadel-${t.sso.realm}`, secret: randomBytes(16).toString('hex') };
writeJson(`${LOCAL}/state/sso.json`, sso);
const idps: Record<string, string> = {};
for (const [id, t] of Object.entries(TEN)) {
  if (!t.sso) continue;
  const org = staffOrgs[id];
  const s = await z('POST', '/management/v1/idps/templates/_search', {}, org);
  const name = `${t.name} SSO`;
  const found = (s.result ?? []).find((i: any) => i.name === name);
  idps[id] = found?.id ?? (await z('POST', '/management/v1/idps/generic_oidc', {
    name, issuer: t.sso.issuer, clientId: sso[t.sso.realm].client_id, clientSecret: sso[t.sso.realm].secret,
    scopes: ['openid', 'profile', 'email'], isIdTokenMapping: true,
    providerOptions: { isLinkingAllowed: true, isCreationAllowed: false, isAutoCreation: false, isAutoUpdate: true },
  }, org)).id;
  await setOrgPolicy('login', org, {
    allowUsernamePassword: false, allowRegister: false, allowExternalIdp: true, forceMfa: false,
    passwordlessType: 'PASSWORDLESS_TYPE_NOT_ALLOWED', hidePasswordReset: true, ignoreUnknownUsernames: true,
    passwordCheckLifetime: '864000s', externalLoginCheckLifetime: '864000s', mfaInitSkipLifetime: '0s',
    secondFactorCheckLifetime: '64800s', multiFactorCheckLifetime: '43200s',
  });
  await z('POST', '/management/v1/policies/login/idps', { idpId: idps[id], ownerType: 'IDP_OWNER_TYPE_ORG' }, org, [400, 409]);
}

// An instance-level IdP on the first SSO agency's realm: lets the tests configure a tenant with an IdP whose links
// are not limited to the agency's organisation (the misconfiguration the login's SSO organisation wall exists for).
const wallTenant = Object.keys(TEN).find((t) => TEN[t].sso)!;
const shared = await z('POST', '/admin/v1/idps/templates/_search', {});
let sharedIdp: string = (shared.result ?? []).find((i: any) => i.name === 'Shared SSO (test)')?.id;
if (!sharedIdp) sharedIdp = (await z('POST', '/admin/v1/idps/generic_oidc', {
  name: 'Shared SSO (test)', issuer: TEN[wallTenant].sso.issuer, clientId: sso[TEN[wallTenant].sso.realm].client_id,
  clientSecret: sso[TEN[wallTenant].sso.realm].secret, scopes: ['openid', 'profile', 'email'], isIdTokenMapping: true,
  providerOptions: { isLinkingAllowed: true, isCreationAllowed: false, isAutoCreation: false, isAutoUpdate: true },
})).id;

// ---------- users: deleted and recreated every run
type U = { id: string; username: string; password?: string; email?: string; phone?: string; totp?: string; tenant?: string };
async function recreate(username: string, orgId: string, body: Record<string, unknown>): Promise<string> {
  const s = await z('POST', '/v2/users', { queries: [{ userNameQuery: { userName: username, method: 'TEXT_QUERY_METHOD_EQUALS' } }] });
  for (const u of s.result ?? []) await z('DELETE', `/v2/users/${u.userId}`);
  return (await z('POST', '/v2/users/human', { username, organization: { orgId }, ...body })).userId;
}
const users: Record<string, U> = {};
async function human(key: string, tenantId: string | undefined, opts: { email?: string; phone?: string; password?: boolean; totp?: boolean; org?: string; idpLink?: { idpId: string; userId: string } }) {
  const username = key;
  const password = opts.password === false ? undefined : pw();
  const id = await recreate(username, opts.org ?? platformOrgId, {
    profile: { givenName: key.split('.')[0], familyName: key.split('.')[1] ?? 'User', displayName: key },
    email: { email: opts.email ?? `${key}@login.accounts.invalid`, isVerified: true },
    ...(opts.phone ? { phone: { phone: opts.phone, isVerified: true } } : {}),
    ...(password ? { password: { password, changeRequired: false } } : {}),
    ...(opts.idpLink ? { idpLinks: [{ idpId: opts.idpLink.idpId, userId: opts.idpLink.userId, userName: opts.idpLink.userId }] } : {}),
  });
  const u: U = { id, username, password, email: opts.email, phone: opts.phone, tenant: tenantId };
  if (opts.totp) {
    const reg = await z('POST', `/v2/users/${id}/totp`, {});
    await z('POST', `/v2/users/${id}/totp/verify`, { code: await freshTotp(reg.secret) });
    u.totp = reg.secret;
  }
  users[key] = u;
}
// Phone numbers in the reserved fictional range; emails on reserved test domains (GQ6).
const phones: Record<string, string> = { alpha: '+33639980001', cadence: '+33639980002' };
for (const ten of Object.keys(TEN)) {
  await human(`pw.${ten}`, ten, { email: `pw.${ten}@example.test` });
  await human(`totp.${ten}`, ten, { email: `totp.${ten}@example.test`, totp: true });
  await human(`pk.${ten}`, ten, { email: `pk.${ten}@example.test` });
  await human(`enrol.${ten}`, ten, { email: `enrol.${ten}@example.test` });
  await human(`lock.${ten}`, ten, { email: `lock.${ten}@example.test` });
  await human(`reset.${ten}`, ten, { email: `reset.${ten}@example.test` });
  // Phone-only account: synthetic `.invalid` login email (S17), so the reset code must go by SMS.
  await human(`phone.${ten}`, ten, { phone: phones[ten] });
  await human(`expire.${ten}`, ten, { email: `expire.${ten}@example.test` });
  await human(`rate.${ten}`, ten, { email: `rate.${ten}@example.test` });
  if (TEN[ten].sso) await human(`staff.${ten}`, ten, { email: `staff.${ten}@${TEN[ten].sso.realm}.example.test`, password: false,
    org: staffOrgs[ten], idpLink: { idpId: idps[ten], userId: `staff.${ten}` } });
  await human(`force.${ten}`, ten, { email: `force.${ten}@example.test` });
  // Wall: a password account outside the platform organisation must not be found by password sign-in (personal
  // accounts live there). Its organisation allows passwords (instance default), so only our look-up scope stops it.
  await human(`orgscope.${ten}`, ten, { email: `orgscope.${ten}@example.test`, org: passwordOrgId });
}
await human(`staffwrong.${wallTenant}`, wallTenant, { email: `staffwrong.${wallTenant}@example.test`, password: false,
  idpLink: { idpId: sharedIdp, userId: `staffwrong.${wallTenant}` } });

// ---------- state for the services (no secrets) and for the tests (passwords, TOTP keys: git-ignored)
const invitations: Record<string, string> = {}, invitationTokens: Record<string, string> = {};
for (const ten of Object.keys(TEN)) {
  invitationTokens[ten] = randomBytes(18).toString('base64url');
  invitations[createHash('sha256').update(invitationTokens[ten]).digest('hex')] = ten;
}
const links: Record<string, string[]> = {};
for (const u of Object.values(users)) if (u.tenant) links[u.id] = [u.tenant];
writeJson(`${LOCAL}/state/state.json`, { platformOrgId, projectId, clientId, staffOrgs, idps, sharedIdp, links, invitations });
writeJson(`${LOCAL}/users.json`, { ...users, _invitations: invitationTokens });
console.log(JSON.stringify({ setup_ms: Date.now() - t0, platformOrgId, projectId, clientId, idps, users: Object.keys(users).length }));
