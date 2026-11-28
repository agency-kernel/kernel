// Idempotent Zitadel + kernel setup for spike S7, through the Zitadel APIs only (management v1 and v2).
// Generated secrets (user passwords, PINs, invitation token) go to /local (git-ignored .local/ on the host).
import { randomBytes, randomInt } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { ZITADEL, TX, LOCAL, http, uid, writeJson, readJson, exists } from './lib.ts';

const t0 = Date.now();
const PAT = readFileSync(`${LOCAL}/bootstrap/admin.pat`, 'utf8').trim();
const secretsPath = `${LOCAL}/users.json`;
const prev = exists(secretsPath) ? readJson(secretsPath) : {};
const pw = (k: string) => prev.passwords?.[k] ?? `Aa1!${randomBytes(12).toString('base64url')}`;

async function z(method: string, path: string, body?: unknown, orgId?: string, okCodes: number[] = []) {
  const r = await http(method, `${ZITADEL}${path}`, body, {
    authorization: `Bearer ${PAT}`, ...(orgId ? { 'x-zitadel-orgid': orgId } : {}),
  });
  if (r.status >= 300 && !okCodes.includes(r.status)) {
    throw new Error(`${method} ${path} -> ${r.status} ${JSON.stringify(r.body).slice(0, 400)}`);
  }
  return r;
}
const nameEq = (name: string) => ({ name, method: 'TEXT_QUERY_METHOD_EQUALS' });

// ---------- organisations
const me = (await z('GET', '/management/v1/orgs/me')).body.org;
const platformOrgId: string = me.id;

async function ensureOrg(name: string) {
  const s = await z('POST', '/admin/v1/orgs/_search', { queries: [{ nameQuery: nameEq(name) }] });
  const found = s.body.result?.[0]?.id;
  if (found) return found as string;
  return (await z('POST', '/v2/organizations', { name })).body.organizationId as string;
}
const brightOrgId = await ensureOrg('bright-care');

// ---------- project + app (in the platform organisation)
async function ensureProject() {
  const s = await z('POST', '/management/v1/projects/_search', { queries: [{ nameQuery: nameEq('agency-platform') }] }, platformOrgId);
  if (s.body.result?.[0]) return s.body.result[0].id as string;
  return (await z('POST', '/management/v1/projects', { name: 'agency-platform' }, platformOrgId)).body.id as string;
}
const projectId = await ensureProject();

const hosts = ['app.s7.test:8090', 'learn.alpha.test:8090', 'portal.bright.test:8090'];
const oidcConfig = {
  redirectUris: hosts.map((h) => `http://${h}/callback`),
  postLogoutRedirectUris: hosts.map((h) => `http://${h}/`),
  responseTypes: ['OIDC_RESPONSE_TYPE_CODE'],
  grantTypes: ['OIDC_GRANT_TYPE_AUTHORIZATION_CODE', 'OIDC_GRANT_TYPE_REFRESH_TOKEN'],
  appType: 'OIDC_APP_TYPE_USER_AGENT',
  authMethodType: 'OIDC_AUTH_METHOD_TYPE_NONE',
  devMode: true,
  accessTokenType: 'OIDC_TOKEN_TYPE_JWT',
  accessTokenRoleAssertion: false,
  idTokenUserinfoAssertion: true,
};
async function ensureApp() {
  const s = await z('POST', `/management/v1/projects/${projectId}/apps/_search`, { queries: [{ nameQuery: nameEq('kernel-web') }] }, platformOrgId);
  const app = s.body.result?.[0];
  if (app) {
    await z('PUT', `/management/v1/projects/${projectId}/apps/${app.id}/oidc_config`, oidcConfig, platformOrgId, [400]); // 400 = no change
    return app.oidcConfig.clientId as string;
  }
  return (await z('POST', `/management/v1/projects/${projectId}/apps/oidc`, { name: 'kernel-web', ...oidcConfig }, platformOrgId)).body.clientId as string;
}
const clientId = await ensureApp();

// ---------- branding per organisation (label policy), activated
async function ensureBranding(orgId: string, primary: string, background: string) {
  const policy = { primaryColor: primary, backgroundColor: background, warnColor: '#cd3d56', fontColor: '#000000',
    primaryColorDark: primary, backgroundColorDark: '#111111', warnColorDark: '#ff3b5b', fontColorDark: '#ffffff',
    hideLoginNameSuffix: true, disableWatermark: true };
  const cur = await z('GET', '/management/v1/policies/label', undefined, orgId);
  if (cur.body.isDefault ?? cur.body.policy?.isDefault) await z('POST', '/management/v1/policies/label', policy, orgId);
  else await z('PUT', '/management/v1/policies/label', policy, orgId, [400]);
  await z('POST', '/management/v1/policies/label/_activate', {}, orgId, [400]);
}
await ensureBranding(platformOrgId, '#444444', '#fafafa');
await ensureBranding(brightOrgId, '#0a5cd6', '#eef4ff');

// ---------- agency SSO: generic OIDC identity provider inside the agency-owned organisation
const SSO_ISSUER = 'http://sso.bright.test:8080/bright';
async function ensureIdp() {
  const s = await z('POST', '/management/v1/idps/templates/_search', {}, brightOrgId);
  const found = (s.body.result ?? []).find((i: any) => i.name === 'Bright SSO');
  const body = {
    name: 'Bright SSO', issuer: SSO_ISSUER, clientId: 'zitadel-bright', clientSecret: prev.ssoClientSecret ?? randomBytes(16).toString('hex'),
    scopes: ['openid', 'profile', 'email'], isIdTokenMapping: true,
    providerOptions: { isLinkingAllowed: true, isCreationAllowed: false, isAutoCreation: false, isAutoUpdate: true },
  };
  if (found) return { id: found.id as string, secret: body.clientSecret };
  return { id: (await z('POST', '/management/v1/idps/generic_oidc', body, brightOrgId)).body.id as string, secret: body.clientSecret };
}
const idp = await ensureIdp();

async function ensureSsoLoginPolicy() {
  const policy = {
    allowUsernamePassword: false, allowRegister: false, allowExternalIdp: true, forceMfa: false,
    passwordlessType: 'PASSWORDLESS_TYPE_NOT_ALLOWED', hidePasswordReset: true, ignoreUnknownUsernames: false,
    defaultRedirectUri: '', passwordCheckLifetime: '864000s', externalLoginCheckLifetime: '864000s',
    mfaInitSkipLifetime: '0s', secondFactorCheckLifetime: '64800s', multiFactorCheckLifetime: '43200s',
  };
  const cur = await z('GET', '/management/v1/policies/login', undefined, brightOrgId);
  if (cur.body.policy?.isDefault) await z('POST', '/management/v1/policies/login', { ...policy, idps: [{ idpId: idp.id, ownerType: 'IDP_OWNER_TYPE_ORG' }] }, brightOrgId);
  else {
    await z('PUT', '/management/v1/policies/login', policy, brightOrgId, [400]);
    await z('POST', '/management/v1/policies/login/idps', { idpId: idp.id, ownerType: 'IDP_OWNER_TYPE_ORG' }, brightOrgId, [400, 409]);
  }
}
await ensureSsoLoginPolicy();

// Personal accounts in the platform organisation: no second-factor setup prompt in the spike.
{
  const cur = await z('GET', '/management/v1/policies/login', undefined, platformOrgId);
  const p = cur.body.policy;
  const policy = {
    allowUsernamePassword: true, allowRegister: false, allowExternalIdp: false, forceMfa: false,
    passwordlessType: 'PASSWORDLESS_TYPE_NOT_ALLOWED', hidePasswordReset: true, ignoreUnknownUsernames: false,
    defaultRedirectUri: '', passwordCheckLifetime: '864000s', externalLoginCheckLifetime: '864000s',
    mfaInitSkipLifetime: '0s', secondFactorCheckLifetime: '64800s', multiFactorCheckLifetime: '43200s',
  };
  if (p?.isDefault) await z('POST', '/management/v1/policies/login', policy, platformOrgId);
  else await z('PUT', '/management/v1/policies/login', policy, platformOrgId, [400]);
}

// ---------- users (created through the API; passwords generated here)
type U = { id: string; loginName: string; password?: string };
async function ensureHuman(key: string, orgId: string, body: Record<string, unknown>, password: boolean): Promise<U> {
  const username = body.username as string;
  const s = await z('POST', '/v2/users', { queries: [{ userNameQuery: { userName: username, method: 'TEXT_QUERY_METHOD_EQUALS' } },
    { organizationIdQuery: { organizationId: orgId } }] });
  let id: string = s.body.result?.find((u: any) => u.username === username)?.userId;
  const pass = password ? pw(key) : undefined;
  if (!id) {
    id = (await z('POST', '/v2/users/human', {
      ...body, organization: { orgId },
      ...(pass ? { password: { password: pass, changeRequired: false } } : {}),
    })).body.userId;
  } else if (pass) {
    await z('POST', `/v2/users/${id}/password`, { newPassword: { password: pass, changeRequired: false } });
  }
  const u = (await z('GET', `/v2/users/${id}`)).body.user;
  return { id, loginName: u.preferredLoginName, password: pass };
}
const profile = (g: string, f: string) => ({ givenName: g, familyName: f, displayName: `${g} ${f}` });
const verifiedEmail = (e: string) => ({ email: e, isVerified: true });

const users: Record<string, U> = {};
users.multi = await ensureHuman('multi', platformOrgId, { username: 'mina.multi', profile: profile('Mina', 'Multi'), email: verifiedEmail('mina@example.test') }, true);
users.parent = await ensureHuman('parent', platformOrgId, { username: 'paul.parent', profile: profile('Paul', 'Parent'), email: verifiedEmail('paul@example.test') }, true);
users.invitee = await ensureHuman('invitee', platformOrgId, { username: 'ivy.invitee', profile: profile('Ivy', 'Invitee'), email: verifiedEmail('ivy@example.test') }, true);

// Phone-only person: first try without an email (does Zitadel allow it?), then with a synthetic login email.
let phoneOnlyWithoutEmail: { status: number; body: unknown } | undefined;
{
  const s = await z('POST', '/v2/users', { queries: [{ userNameQuery: { userName: 'pat.phone', method: 'TEXT_QUERY_METHOD_EQUALS' } }] });
  if (!s.body.result?.length) {
    const r = await http('POST', `${ZITADEL}/v2/users/human`, {
      username: 'pat.phone', organization: { orgId: platformOrgId }, profile: profile('Pat', 'Phone'),
      phone: { phone: '+33600000001', isVerified: true }, password: { password: pw('phoneonly'), changeRequired: false },
    }, { authorization: `Bearer ${PAT}` });
    phoneOnlyWithoutEmail = { status: r.status, body: r.body };
  } else phoneOnlyWithoutEmail = prev.phoneOnlyWithoutEmail;
}
users.phoneonly = await ensureHuman('phoneonly', platformOrgId, {
  username: 'pat.phone', profile: profile('Pat', 'Phone'),
  email: verifiedEmail(`pat.phone@login.accounts.invalid`), // synthetic login identifier: must never receive mail
  phone: { phone: '+33600000001', isVerified: true },
}, true);

// Agency staff: account in the agency-owned organisation, linked to the agency SSO subject; no password at all.
users.staffb = await ensureHuman('staffb', brightOrgId, {
  username: 'sam.staff', profile: profile('Sam', 'Staff'), email: verifiedEmail('sam@bright.example.test'),
  idpLinks: [{ idpId: idp.id, userId: 'staff.b', userName: 'staff.b' }],
}, false);

// ---------- kernel seed (Parties, Memberships, links) through the token-exchange service's test API
const P = (k: string) => uid(`party:${k}`);
const party = (k: string, tenant: string, name: string) => ({ id: P(k), tenant_id: tenant, kind: 'person', display_name: name });
const mem = (k: string, tenant: string, unit: string, role: string) => ({ id: uid(`mem:${k}`), tenant_id: tenant, party_id: P(k), org_unit: unit, role });
const pins = { child1: String(randomInt(0, 10000)).padStart(4, '0'), child2: String(randomInt(0, 10000)).padStart(4, '0') };
const invitation = randomBytes(18).toString('base64url');
const invitation2 = randomBytes(18).toString('base64url');
const invitationBright = randomBytes(18).toString('base64url');

const seed = {
  tenants: [
    { id: 'alpha', name: 'Atelier Alpha', agency_code: 'ALPHA', custom_domain: 'learn.alpha.test', idp_org_id: null, idp_id: null, sso_required: false,
      branding: { primary: '#1b7f3b', background: '#f2fbf4', logo_text: 'Atelier Alpha' } },
    { id: 'cadence', name: 'Cadence Tutoring', agency_code: 'CADENCE', custom_domain: null, idp_org_id: null, idp_id: null, sso_required: false,
      branding: { primary: '#c25e00', background: '#fff6ee', logo_text: 'Cadence Tutoring' } },
    { id: 'bright', name: 'Bright Care', agency_code: 'BRIGHT', custom_domain: 'portal.bright.test', idp_org_id: brightOrgId, idp_id: idp.id, sso_required: true,
      branding: { primary: '#0a5cd6', background: '#eef4ff', logo_text: 'Bright Care' } },
  ],
  parties: [
    party('multi_a', 'alpha', 'Mina Multi'), party('parent_a', 'alpha', 'Paul Parent'), party('child1', 'alpha', 'Kid One'),
    party('child2', 'alpha', 'Kid Two'), party('invitee_a', 'alpha', 'Ivy Invitee'), party('other_a', 'alpha', 'Olga Other'),
    party('multi_c', 'cadence', 'Mina Multi'), party('phone_c', 'cadence', 'Pat Phone'), party('other_c', 'cadence', 'Cleo Cadence'),
    party('staff_b', 'bright', 'Sam Staff'), party('invitee2_a', 'alpha', 'Ines Second'), party('staff2_b', 'bright', 'Sol Second'),
  ],
  account_links: [
    { account_id: users.multi.id, tenant_id: 'alpha', party_id: P('multi_a'), idp_org_id: platformOrgId },
    { account_id: users.multi.id, tenant_id: 'cadence', party_id: P('multi_c'), idp_org_id: platformOrgId },
    { account_id: users.parent.id, tenant_id: 'alpha', party_id: P('parent_a'), idp_org_id: platformOrgId },
    { account_id: users.phoneonly.id, tenant_id: 'cadence', party_id: P('phone_c'), idp_org_id: platformOrgId },
    { account_id: users.staffb.id, tenant_id: 'bright', party_id: P('staff_b'), idp_org_id: brightOrgId },
  ],
  memberships: [
    mem('multi_a', 'alpha', 'site-1', 'tutor'), mem('parent_a', 'alpha', 'site-1', 'family'), mem('invitee_a', 'alpha', 'site-1', 'family'),
    mem('other_a', 'alpha', 'site-1', 'tutor'), mem('multi_c', 'cadence', 'hq', 'coordinator'), mem('phone_c', 'cadence', 'hq', 'tutor'),
    mem('other_c', 'cadence', 'hq', 'tutor'), mem('staff_b', 'bright', 'north', 'coordinator'),
    mem('invitee2_a', 'alpha', 'site-1', 'family'), mem('staff2_b', 'bright', 'north', 'tutor'),
  ],
  relationships: [
    { id: uid('rel:1'), tenant_id: 'alpha', from_party: P('parent_a'), to_party: P('child1'), type: 'guardian_of', legal_authority: true },
    { id: uid('rel:2'), tenant_id: 'alpha', from_party: P('parent_a'), to_party: P('child2'), type: 'guardian_of', legal_authority: true },
    // Deliberately wrong row: an alpha guardian link whose guardian is a cadence Party. Only RLS keeps a cadence
    // session from using it (flow d).
    { id: uid('rel:x'), tenant_id: 'alpha', from_party: P('multi_c'), to_party: P('child2'), type: 'guardian_of', legal_authority: true },
  ],
  contact_points: [
    { id: uid('cp:1'), tenant_id: 'alpha', party_id: P('multi_a'), channel: 'email', value: 'mina@example.test', verified: true, purposes: ['general'] },
    { id: uid('cp:2'), tenant_id: 'cadence', party_id: P('multi_c'), channel: 'email', value: 'mina.work@example.test', verified: true, purposes: ['general'] },
    { id: uid('cp:3'), tenant_id: 'alpha', party_id: P('parent_a'), channel: 'email', value: 'paul@example.test', verified: true, purposes: ['general', 'billing'] },
    { id: uid('cp:4'), tenant_id: 'cadence', party_id: P('phone_c'), channel: 'sms', value: '+33600000001', verified: true, purposes: ['general'] },
  ],
  records: [
    { id: 'rec-a1', tenant_id: 'alpha', party_id: P('parent_a'), title: 'Alpha room of the parent' },
    { id: 'rec-k1', tenant_id: 'alpha', party_id: P('child1'), title: 'Alpha room of child 1' },
    { id: 'rec-k2', tenant_id: 'alpha', party_id: P('child2'), title: 'Alpha room of child 2' },
    { id: 'rec-c1', tenant_id: 'cadence', party_id: null, title: 'Cadence video room 1' },
    { id: 'rec-c2', tenant_id: 'cadence', party_id: null, title: 'Cadence video room 2' },
  ],
  pins: [
    { party_id: P('child1'), tenant_id: 'alpha', pin: pins.child1 },
    { party_id: P('child2'), tenant_id: 'alpha', pin: pins.child2 },
  ],
  invitations: [
    { token: invitation, tenant_id: 'alpha', party_id: P('invitee_a'), expires_at: new Date(Date.now() + 86400_000).toISOString() },
    { token: invitation2, tenant_id: 'alpha', party_id: P('invitee2_a'), expires_at: new Date(Date.now() + 86400_000).toISOString() },
    { token: invitationBright, tenant_id: 'bright', party_id: P('staff2_b'), expires_at: new Date(Date.now() + 86400_000).toISOString() },
  ],
};
// The token-exchange service may still be starting.
for (let i = 0; ; i++) {
  const r = await http('POST', `${TX}/admin/seed`, seed, { 'x-admin-token': process.env.TX_ADMIN_TOKEN! }).catch((e) => ({ status: 0, body: String(e) }));
  if (r.status === 200) break;
  if (i > 30) throw new Error(`seed failed: ${JSON.stringify(r)}`);
  await new Promise((r) => setTimeout(r, 1000));
}

writeJson(`${LOCAL}/state/state.json`, { platformOrgId, brightOrgId, projectId, clientId, idpId: idp.id });
writeJson(secretsPath, {
  passwords: Object.fromEntries(Object.entries(users).filter(([, u]) => u.password).map(([k, u]) => [k, u.password])),
  users: Object.fromEntries(Object.entries(users).map(([k, u]) => [k, { id: u.id, loginName: u.loginName }])),
  partyIds: Object.fromEntries(['multi_a', 'parent_a', 'child1', 'child2', 'invitee_a', 'other_a', 'multi_c', 'phone_c', 'other_c',
    'staff_b', 'invitee2_a', 'staff2_b'].map((k) => [k, P(k)])),
  pins, invitation, invitation2, invitationBright, ssoClientSecret: idp.secret, phoneOnlyWithoutEmail,
  ids: { platformOrgId, brightOrgId, projectId, clientId, idpId: idp.id },
});
console.log(JSON.stringify({ setup_ms: Date.now() - t0, platformOrgId, brightOrgId, projectId, clientId, idpId: idp.id,
  phoneOnlyWithoutEmail: phoneOnlyWithoutEmail && { status: phoneOnlyWithoutEmail.status } }));
