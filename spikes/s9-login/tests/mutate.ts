// Mutation check for spike S9 (AGENTS.md rule 4, lesson S13): each protection is removed in a copy of the sources,
// the services are restarted from that copy, and the protection's own test must FAIL. The same tests must pass on
// the unmutated code first (baseline). Results go to .local/results/mutation.json and the table in RESULTS.md.
import { cpSync, mkdirSync, readFileSync, rmSync, writeFileSync, symlinkSync, existsSync, openSync } from 'node:fs';
import { spawn, spawnSync } from 'node:child_process';
import { join } from 'node:path';
import { LOCAL, ZITADEL, http, writeJson } from './lib.ts';
import { exitCodeFor } from './mutate-exit.ts';

const ROOT = new URL('..', import.meta.url).pathname;
const S7 = join(ROOT, '../s7-identity');
type Edit = { file: string; find: string; replace: string };
type Mutation = { id: string; kind: 'protection' | 'hygiene'; protection: string; fails_with: string; edits?: Edit[]; zitadel?: 'lockout_off'; tests: string; files: string[] };
const L = 'src/login/server.ts', P = 'src/login/policy.ts';
const SEC = ['tests/security.test.ts'], FLOWS = ['tests/flows.test.ts'], FIT = ['tests/fitness.test.ts'], POL = ['tests/policy.test.ts'];
const needsServices = (m: Mutation) => m.files.some((f) => SEC.includes(f) || FLOWS.includes(f));

// kind 'protection': a security wall. kind 'hygiene': a UX or code-hygiene rule (reason codes, translations, config
// keys, no tenant names); its mutant is listed separately and not counted as a protection.
const MUTATIONS: Mutation[] = [
  { id: 'csrf-token', fails_with: 'form without its CSRF token refused', kind: 'protection', protection: 'CSRF token on every form', tests: 'CSRF: a form without', files: SEC,
    edits: [{ file: L, find: "if (!safeEqual(token, csrfFor(f))) throw new Refusal('request.csrf_invalid');", replace: '' }] },
  { id: 'csrf-origin', fails_with: 'post from another origin refused', kind: 'protection', protection: 'Origin check on every post', tests: 'post from another origin', files: SEC,
    edits: [{ file: L, find: "if (origin && origin !== ORIGIN) throw new Refusal('request.origin_invalid');", replace: '' }] },
  { id: 'flow-binding', fails_with: 'another browser cannot (open|post to) the flow', kind: 'protection', protection: 'Login state bound to the browser (pre-login cookie nonce)', tests: 'from another browser', files: SEC,
    edits: [{ file: L, find: "if (!safeEqual(cookies(req)[flowCookie(id)] ?? '', f.nonce)) throw new Refusal('login.state_mismatch');", replace: '' }] },
  { id: 'flow-lock', fails_with: 'second request while one is in flight refused', kind: 'protection', protection: 'One request at a time per flow', tests: 'one request at a time', files: SEC,
    edits: [{ file: L, find: "if (f.busy) throw new Refusal('login.busy');", replace: '' }] },
  { id: 'step-guard', fails_with: 'login\\.step_invalid', kind: 'protection', protection: 'Each action only from its own steps', tests: 'each action only from its own steps', files: SEC,
    edits: [{ file: L, find: "if (!ALLOWED[action]?.includes(f.step)) throw new Refusal('login.step_invalid', { step: f.step });", replace: '' }] },
  { id: 'finish-gate', fails_with: 'second factor missing', kind: 'protection', protection: "Finish gate: Zitadel's session must carry the required second factor", tests: 'finish gate', files: POL,
    edits: [{ file: P, find: 'if (req.mfa && !(at(factors.totp) || at(factors.webAuthN))) return false;', replace: '' }] },
  { id: 'finish-gate-user', fails_with: 'another user', kind: 'protection', protection: "Finish gate: Zitadel's session must be the flow's user", tests: 'finish gate', files: POL,
    edits: [{ file: P, find: 'factors.user?.id !== userId || ', replace: '' }] },
  { id: 'mfa-all-factors', fails_with: 'passkey second step offered|error: \\|-\\s+(U2F|PASSKEY)\\s', kind: 'protection', protection: 'Every enrolled second factor (U2F, OTP, passkey) requires a second step, not only TOTP', tests: '(every second factor|passkey registration and login)', files: [...POL, ...FLOWS],
    edits: [{ file: P, find: "const hasSecond = methods.some((m) => METHODS[m] === 'second' || METHODS[m] === 'strong');", replace: "const hasSecond = methods.includes('TOTP');" }] },
  { id: 'mfa-unknown-method', fails_with: 'unknown method types must fail closed', kind: 'protection', protection: 'Unknown authentication method types fail closed', tests: 'unknown method types', files: POL,
    edits: [{ file: P, find: "if (unknown.length) return { ok: false, reason: 'mfa.unknown_method', detail: unknown.join(',') };", replace: '' }] },
  { id: 'mfa-force', fails_with: 'forceMfa forces a second factor', kind: 'protection', protection: 'forceMfa from the login policy', tests: 'forceMfa', files: POL,
    edits: [{ file: P, find: "const forced = !!settings.forceMfa && !(first === 'idp' && settings.forceMfaLocalOnly);", replace: 'const forced = false;' }] },
  { id: 'mfa-forced-enrolment', fails_with: 'enrolment required|login\\.step_invalid', kind: 'protection', protection: 'A required enrolment cannot be skipped', tests: 'forceMfa in the organisation', files: SEC,
    edits: [{ file: L, find: "if (r.enrol !== 'offer') throw new Refusal('login.step_invalid', { step: f.step });", replace: '' }] },
  { id: 'rate-ip', fails_with: 'per-IP limit refuses the 4th attempt', kind: 'protection', protection: 'Rate limit per client IP', tests: 'rate limit per client IP', files: SEC,
    edits: [{ file: L, find: "if (limited(`ip|${clientIp(req)}`, cfg('login.rate.ip.max_attempts'), cfg('login.rate.ip.window_seconds'))) {\n    throw new Refusal('login.rate_limited');\n  }", replace: '' }] },
  { id: 'rate-account-name', fails_with: 'per-account limit for an unknown name', kind: 'protection', protection: 'Rate limit per account: normalised name (unknown names counted too)', tests: 'rate limit per account, from config', files: SEC,
    edits: [{ file: L, find: "keys.name ? `name|${normName(keys.name)}` : ''", replace: "''" }] },
  { id: 'rate-account-uid', fails_with: 'one budget per account across its names', kind: 'protection', protection: 'Rate limit per account: resolved account (user name and email share a budget)', tests: 'share one budget', files: SEC,
    edits: [{ file: L, find: "keys.userId ? `uid|${keys.userId}` : ''", replace: "''" }] },
  { id: 'rate-tenant-soft', fails_with: 'nobody is refused because of the tenant limit', kind: 'protection', protection: 'Tenant limit slows down instead of refusing everyone', tests: 'tenant limit slows', files: SEC,
    edits: [{ file: L, find: "await sleep(cfg('login.rate.tenant.delay_ms', f.tenantId));", replace: "throw new Refusal('login.rate_limited');" }] },
  { id: 'rate-tenant-off', fails_with: '4th attempt slowed', kind: 'protection', protection: 'Tenant limit applies at all', tests: 'tenant limit slows', files: SEC,
    edits: [{ file: L, find: "await sleep(cfg('login.rate.tenant.delay_ms', f.tenantId));", replace: '' }] },
  { id: 'enum-same-answer', fails_with: 'unknown (name|email) answers like a wrong password', kind: 'protection', protection: 'Same answer for unknown accounts', tests: 'same page for unknown', files: SEC,
    edits: [{ file: L, find: "if (!userId) { await mimic('password', t0); throw new Refusal('login.failed'); }", replace: "if (!userId) { await mimic('password', t0); throw new Refusal('request.invalid'); }" }] },
  { id: 'enum-password-timing', fails_with: 'unknown [0-9]+ ms vs wrong [0-9]+ ms', kind: 'protection', protection: 'Unknown and locked accounts take the time of a real password check', tests: 'similar timing', files: SEC,
    edits: [{ file: L, find: "if (!userId) { await mimic('password', t0); throw", replace: 'if (!userId) { throw' },
      { file: L, find: "else await mimic('password', t0);", replace: '' }] },
  { id: 'enum-reset-floor', fails_with: '(reset|passkey options) known [0-9]+ ms vs unknown [0-9]+ ms', kind: 'protection', protection: 'Response floor on reset requests', tests: 'similar timing', files: SEC,
    edits: [{ file: L, find: 'try { return await fn(); } finally { const left = ms - (Date.now() - t); if (left > 0) await sleep(left); }', replace: 'return await fn();' }] },
  { id: 'enum-reset-finish-timing', fails_with: 'reset finish known [0-9]+ ms vs unknown [0-9]+ ms', kind: 'protection', protection: 'Reset finish for unknown accounts takes the time of a real code check', tests: 'similar timing', files: SEC,
    edits: [{ file: L, find: "          await mimic('reset', t0);\n", replace: '' }] },
  { id: 'enum-reset-expiry', fails_with: 'expired code refused \\(unknown account\\)', kind: 'protection', protection: 'Unknown accounts get "expired" at the same moment as known ones', tests: 'expired reset code', files: SEC,
    edits: [{ file: L, find: "          if (Date.now() - issuedAt > cfg('identity.reset.code_expiry_seconds') * 1000) throw new Refusal('reset.code_expired');\n", replace: '' }] },
  { id: 'enum-reset-password-rules', fails_with: 'reset\\.password_rejected', kind: 'protection', protection: 'Password rules checked before anything account-dependent', tests: 'weak new password', files: SEC,
    edits: [{ file: L, find: "if (!(await passwordAcceptable(password))) throw new Refusal('reset.password_rejected');", replace: '' }] },
  { id: 'enum-passkey-options', fails_with: 'allowCredentials', kind: 'protection', protection: 'Passkey options without credential ids', tests: 'passkey options look the same', files: SEC,
    edits: [{ file: L, find: 'options: publicRequestOptions(s.challenges.webAuthN.publicKeyCredentialRequestOptions)', replace: 'options: s.challenges.webAuthN.publicKeyCredentialRequestOptions' }] },
  { id: 'org-scope', fails_with: 'account outside the platform organisation is not found', kind: 'protection', protection: 'Password accounts looked up in the platform organisation only', tests: 'platform organisation only', files: SEC,
    edits: [{ file: L, find: 'const found = await Z.findUsers([q, org]);', replace: 'const found = await Z.findUsers([q]);' }] },
  { id: 'sso-org-wall', fails_with: 'staff sign-in refused by the organisation wall', kind: 'protection', protection: "SSO account must live in the agency's own organisation", tests: 'SSO organisation wall', files: SEC,
    edits: [{ file: L, find: "if (u.details?.resourceOwner !== state().staffOrgs[t.id]) throw new Refusal('sso.not_linked');", replace: '' }] },
  { id: 'LockoutPolicy', fails_with: 'right password refused once locked', kind: 'protection', protection: "Zitadel's lockout policy (set from config by setup)", tests: "lockout from Zitadel's policy", files: SEC, zitadel: 'lockout_off' },
  { id: 'sso-binding', fails_with: 'forged intent refused', kind: 'protection', protection: 'SSO return bound to the started intent', tests: 'SSO return is bound', files: SEC,
    edits: [{ file: L, find: "if (!f.intentId || !safeEqual(id, f.intentId)) throw new Refusal('login.state_mismatch');", replace: '' }] },
  { id: 'csp-framing', fails_with: 'frame-ancestors \'none\'', kind: 'protection', protection: "frame-ancestors 'none' (and X-Frame-Options)", tests: 'CSP:', files: SEC,
    edits: [{ file: L, find: ", `frame-ancestors 'none'`", replace: '' }, { file: L, find: "'x-frame-options': 'DENY', ", replace: '' }] },
  { id: 'csp-inline', fails_with: 'script-src \'self\' only', kind: 'protection', protection: "CSP script-src 'self' (no inline script)", tests: 'CSP:', files: SEC,
    edits: [{ file: L, find: "`script-src 'self'`", replace: "`script-src 'self' 'unsafe-inline'`" }] },
  { id: 'token-in-page', fails_with: 'token-like value in the page', kind: 'protection', protection: 'No upstream token in the app page (S7 spike shortcut put it there)', tests: '(user name or email|no tokens)', files: FLOWS,
    edits: [{ file: 'src/rp/server.ts', find: '>Signed in</p>`)', replace: '>Signed in</p><script id="result" type="application/json">${JSON.stringify({ upstream_access_token: tok.access_token })}</script>`)' }] },
  { id: 'token-in-url', fails_with: 'token-like value in URL', kind: 'protection', protection: 'No Zitadel session token in a URL', tests: '(user name or email|no tokens)', files: FLOWS,
    edits: [{ file: L, find: "send(res, 303, '', { location: callbackUrl, 'set-cookie': clear });", replace: "send(res, 303, '', { location: `${callbackUrl}&st=${f.session!.sessionToken}`, 'set-cookie': clear });" }] },
  { id: 'ResetExpired', fails_with: 'expired code refused \\(known account\\)', kind: 'hygiene', protection: 'Expired reset code has its own reason', tests: 'expired reset code', files: SEC,
    edits: [{ file: L, find: "          if (/expired/i.test(JSON.stringify(e.body))) throw new Refusal('reset.code_expired');\n", replace: '' }] },
  { id: 'SsoCause', fails_with: 'the cause is shown', kind: 'hygiene', protection: "SSO error shows the provider's cause", tests: 'SSO error shows', files: SEC,
    edits: [{ file: L, find: "throw new Refusal('sso.failed', { cause: [err, desc].filter(Boolean).join(': ').slice(0, 300) || 'unknown' });", replace: "throw new Refusal('sso.failed');" }] },
  { id: 'I18nMissing', fails_with: 'no text for login\\.rate_limited', kind: 'hygiene', protection: 'Every reason code translated', tests: 'reason codes', files: FIT,
    edits: [{ file: 'config/i18n/fr.json', find: '  "reason.login.rate_limited": "Trop de tentatives. Attendez quelques minutes et réessayez.",\n', replace: '' }] },
  { id: 'ConfigLiteral', fails_with: 'declared keys = read keys', kind: 'hygiene', protection: 'Limits from declared config, not literals', tests: 'config keys', files: FIT,
    edits: [{ file: L, find: "cfg('login.rate.account.window_seconds')", replace: '300' }] },
  { id: 'TenantInCode', fails_with: 'names \\"cadence\\"|names "cadence"', kind: 'hygiene', protection: 'No tenant names in code', tests: 'no tenant ids', files: FIT,
    edits: [{ file: L, find: "tenant(f.tenantId)?.enrolment === 'offer'", replace: "f.tenantId !== 'cadence' && tenant(f.tenantId)?.enrolment === 'offer'" }] },
];

const env = { ...process.env, ZITADEL_ISSUER: ZITADEL, STATE_FILE: `${LOCAL}/state/state.json`, S7_DIR: S7 };
const pids: Record<string, number> = {};
function stopServices() {
  for (const n of ['login', 'rp']) {
    const f = `${LOCAL}/${n}.pid`;
    if (existsSync(f)) { try { process.kill(Number(readFileSync(f, 'utf8'))); } catch { /* gone */ } }
    if (pids[n]) { try { process.kill(pids[n]); } catch { /* gone */ } delete pids[n]; }
  }
}
async function startServices(dir: string) {
  stopServices();
  await new Promise((r) => setTimeout(r, 300));
  for (const [n, file, port] of [['login', 'src/login/server.ts', 18100], ['rp', 'src/rp/server.ts', 18090]] as const) {
    const out = openSync(`${LOCAL}/logs/${n}.mut.log`, 'a');
    const p = spawn('node', [join(dir, file)], { env, stdio: ['ignore', out, out], detached: true });
    p.unref();
    pids[n] = p.pid!;
    writeFileSync(`${LOCAL}/${n}.pid`, String(p.pid));
    for (let i = 0; i < 40; i++) {
      const ok = await fetch(`http://127.0.0.1:${port}/healthz`).then((r) => r.ok).catch(() => false);
      if (ok) break;
      await new Promise((r) => setTimeout(r, 150));
    }
  }
}
function copyTree(id: string, edits: Edit[] = []) {
  const dir = join(LOCAL, 'mut', id);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  for (const d of ['src', 'static', 'config', 'tests']) cpSync(join(ROOT, d), join(dir, d), { recursive: true });
  symlinkSync(join(ROOT, 'node_modules'), join(dir, 'node_modules'));
  for (const e of edits) {
    const p = join(dir, e.file);
    const s = readFileSync(p, 'utf8');
    const n = s.split(e.find).length - 1;
    if (n !== 1) throw new Error(`mutation ${id}: expected the snippet once in ${e.file}, found ${n}: ${e.find.slice(0, 80)}`);
    writeFileSync(p, s.replace(e.find, e.replace));
  }
  return dir;
}
function runTests(dir: string, pattern: string, files: string[]) {
  const t = Date.now();
  const r = spawnSync('node', ['--test', '--test-concurrency=1', `--test-name-pattern=${pattern}`, ...files.map((f) => join(dir, f))],
    { env, encoding: 'utf8', timeout: 600_000 });
  const out = `${r.stdout}${r.stderr}`;
  const pass = Number(out.match(/^# pass (\d+)/m)?.[1] ?? 0), fail = Number(out.match(/^# fail (\d+)/m)?.[1] ?? 0);
  const firstFailure = out.match(/^not ok \d+ - (.+)$/m)?.[1];
  // A load error, a crashed service or a refused connection never counts as the wall's test failing (as in
  // tests/mutations.d/spike-s9-login.yaml at the repository root: `fails_with` must match and the output must be clean).
  const broken = /SyntaxError|ERR_MODULE_NOT_FOUND|Cannot find module|ReferenceError|ECONNREFUSED|ERR_CONNECTION_REFUSED/.test(out);
  const why = out.match(/^\s+error: \|?-?\s*\n?\s*(.+)$/m)?.[1] ?? out.match(/^\s+error: '(.+)'$/m)?.[1];
  return { ok: r.status === 0, pass, fail, firstFailure, why: why?.slice(0, 200), seconds: (Date.now() - t) / 1000, out, broken };
}

// The selection is checked before anything reads the running stack (S9_LOCAL, the admin token): a bad argument
// must exit 2 on a machine with no stack, which tests/mutate-cli.test.ts runs.
// Optional argument: mutation ids (comma-separated), or `from:<id>` to resume a run.
const arg = process.argv[2];
const only = arg && !arg.startsWith('from:') ? arg.split(',') : undefined;
const from = arg?.startsWith('from:') ? MUTATIONS.findIndex((m) => m.id === arg.slice(5)) : 0;
// Refuse a selection that names an unknown id or `from:` value, or selects nothing: a typo must not read as a pass.
const unknownIds = (only ?? []).filter((id) => !MUTATIONS.some((m) => m.id === id));
const selected = MUTATIONS.slice(Math.max(from, 0)).filter((x) => !only || only.includes(x.id));
if (from < 0 || unknownIds.length || !selected.length) {
  console.error(`mutate: ${from < 0 ? `unknown from: ${arg}` : unknownIds.length ? `unknown ids: ${unknownIds.join(', ')}` : 'nothing selected'}`);
  process.exit(2);
}
const PAT = readFileSync(`${LOCAL}/bootstrap/admin.pat`, 'utf8').trim();
const platformOrgId = JSON.parse(readFileSync(`${LOCAL}/state/state.json`, 'utf8')).platformOrgId;
const KEYS = JSON.parse(readFileSync(join(ROOT, 'config/keys.json'), 'utf8'));
// Zitadel applies policy changes asynchronously: wait until it reports the new value, then a little more.
async function lockout(n: number) {
  const h = { authorization: `Bearer ${PAT}`, 'x-zitadel-orgid': platformOrgId };
  await http('PUT', `${ZITADEL}/management/v1/policies/lockout`, { maxPasswordAttempts: n, maxOtpAttempts: KEYS['identity.lockout.max_otp_attempts'].default }, h);
  for (let i = 0; i < 50; i++) {
    const cur = await http('GET', `${ZITADEL}/management/v1/policies/lockout`, undefined, h);
    if (Number(cur.body.policy?.maxPasswordAttempts ?? 0) === n) break;
    await new Promise((r) => setTimeout(r, 200));
  }
  await new Promise((r) => setTimeout(r, 2000));
}

const rows: Record<string, unknown>[] = [];
try {
  const base = copyTree('baseline');
  await startServices(base);
  for (const m of selected) {
    const baseline = runTests(base, m.tests, m.files);
    const dir = copyTree(m.id, m.edits);
    if (needsServices(m)) await startServices(dir);
    if (m.zitadel === 'lockout_off') await lockout(0);
    let mutated;
    try { mutated = runTests(dir, m.tests, m.files); } finally {
      if (m.zitadel === 'lockout_off') await lockout(KEYS['identity.lockout.max_password_attempts'].default);
      if (needsServices(m)) await startServices(base);
    }
    mkdirSync(join(LOCAL, 'results', 'mut-out'), { recursive: true });
    writeFileSync(join(LOCAL, 'results', 'mut-out', `${m.id}.baseline.txt`), baseline.out);
    writeFileSync(join(LOCAL, 'results', 'mut-out', `${m.id}.mutant.txt`), mutated.out);
    const matched = new RegExp(m.fails_with).test(mutated.out);
    const row = { id: m.id, kind: m.kind, protection: m.protection, test: m.tests, fails_with: m.fails_with, baseline_passes: baseline.ok,
      mutant_fails: !mutated.ok, fails_with_matched: matched, mutant_output_clean: !mutated.broken,
      killed: baseline.ok && !mutated.ok && matched && !mutated.broken, baseline: { pass: baseline.pass, fail: baseline.fail, first_failure: baseline.firstFailure, why: baseline.why }, mutant: { pass: mutated.pass, fail: mutated.fail,
        first_failure: mutated.firstFailure, why: mutated.why }, seconds: baseline.seconds + mutated.seconds };
    rows.push(row);
    console.log(`${row.killed ? 'KILLED  ' : 'SURVIVED'} ${m.id.padEnd(22)} baseline ${baseline.ok ? 'pass' : 'FAIL'} · mutant ${mutated.ok ? 'pass' : 'fail'} · fails_with ${matched ? 'matched' : 'NOT matched'}${mutated.broken ? ' · BROKEN OUTPUT' : ''}${mutated.firstFailure ? ` (${mutated.firstFailure})` : ''}`);
  }
} finally {
  stopServices();
  writeJson(`${LOCAL}/results/mutation${arg ? `-${arg.replace(':', '-')}` : ''}.json`, rows);
  const prot = rows.filter((r) => r.kind === 'protection'), hyg = rows.filter((r) => r.kind === 'hygiene');
  console.log(`protections: ${prot.filter((r) => r.killed).length}/${prot.length} mutants killed; hygiene: ${hyg.filter((r) => r.killed).length}/${hyg.length}; restart the services with ./run.sh services`);
  process.exitCode = exitCodeFor(rows, selected.length);
}
