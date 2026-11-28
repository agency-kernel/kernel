// Server-rendered pages of the login UI. Every page carries the tenant's branding (logo, colours, name) from tenant
// config: one stylesheet per tenant (/brand/<id>.css), no inline style or script (CSP). Every form carries the
// flow's CSRF token. Nothing secret is rendered: no session token, no Zitadel token, no code.
import { esc } from '../shared/http.ts';
import { t as tr, NEUTRAL, type Tenant } from '../shared/config.ts';
import type { Reason } from '../shared/reasons.ts';

export type View = { tenant: Tenant | typeof NEUTRAL; locale: string; flowId?: string; csrf?: string };
export type Notice = { reason?: Reason; params?: Record<string, string | number>; info?: string; cause?: string };

const csrfField = (v: View) => `<input type="hidden" name="csrf" value="${esc(v.csrf)}">`;
const action = (v: View, path: string) => `/f/${esc(v.flowId)}/${path}`;

function layout(v: View, title: string, body: string, n: Notice = {}, data?: unknown) {
  const tn = v.tenant;
  const L = (k: string) => tr(v.locale, k);
  const notice = n.reason
    ? `<div class="refusal" id="refusal" role="alert" data-reason="${esc(n.reason)}">${esc(L(`reason.${n.reason}`))}${n.cause
      ? `<p class="cause" id="cause"><span>${esc(L('ui.sso_cause'))}:</span> <code>${esc(n.cause)}</code></p>` : ''}</div>`
    : n.info ? `<div class="info" id="info" role="status" data-info="${esc(n.info)}">${esc(L(`ui.${n.info}`))}</div>` : '';
  const brand = tn.id || 'neutral';
  return `<!doctype html><html lang="${esc(v.locale)}" data-tenant="${esc(tn.id)}">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="referrer" content="same-origin">
<title>${esc(title)} · ${esc(tn.name)}</title>
<link rel="stylesheet" href="/static/login.css"><link rel="stylesheet" href="/brand/${esc(brand)}.css">
${data !== undefined ? `<script id="page-data" type="application/json">${JSON.stringify(data).replace(/</g, '\\u003c')}</script><script src="/static/login.js" defer></script>` : ''}
</head><body><main class="card">
<header><img id="logo" src="/brand/${esc(brand)}/logo.svg" alt="${esc(tn.name)}" width="160" height="40"><p id="brand-name">${esc(tn.name)}</p></header>
<h1 id="step-title">${esc(title)}</h1>${notice}${body}</main></body></html>`;
}

export function identifierPage(v: View, opts: { identifier?: string; sso?: string } = {}, n: Notice = {}) {
  const L = (k: string) => tr(v.locale, k);
  const sso = opts.sso ? `<p class="or">${esc(L('ui.or'))}</p><form method="post" action="${action(v, 'sso')}">${csrfField(v)}
<button class="secondary" id="sso" type="submit">${esc(opts.sso)}</button></form>` : '';
  return layout(v, L('ui.title'), `<form method="post" action="${action(v, 'identifier')}" id="identifier-form">${csrfField(v)}
<label for="identifier">${esc(L('ui.identifier'))}</label>
<input id="identifier" name="identifier" autocomplete="username webauthn" required value="${esc(opts.identifier)}">
<button id="continue" name="method" value="password" type="submit">${esc(L('ui.continue'))}</button>
<button class="secondary" id="use-passkey" name="method" value="passkey" type="submit">${esc(L('ui.use_passkey'))}</button>
</form>${sso}${v.tenant.id ? '' : agencyForm(v)}`, n);
}

function agencyForm(v: View) {
  const L = (k: string) => tr(v.locale, k);
  return `<form method="post" action="${action(v, 'agency')}" id="agency-form">${csrfField(v)}<p class="hint">${esc(L('ui.agency_code_hint'))}</p>
<label for="agency-code">${esc(L('ui.agency_code'))}</label><input id="agency-code" name="code" required>
<button class="secondary" id="agency-go" type="submit">${esc(L('ui.continue'))}</button></form>`;
}

export function passwordPage(v: View, identifier: string, n: Notice = {}) {
  const L = (k: string) => tr(v.locale, k);
  return layout(v, L('ui.title'), `<p class="who" id="who">${esc(identifier)}</p>
<form method="post" action="${action(v, 'password')}" id="password-form">${csrfField(v)}
<input type="hidden" name="identifier" value="${esc(identifier)}" autocomplete="username">
<label for="password">${esc(L('ui.password'))}</label><input id="password" name="password" type="password" autocomplete="current-password" required>
<button id="sign-in" type="submit">${esc(L('ui.sign_in'))}</button></form>
<p class="links"><a id="forgot" href="${action(v, 'reset')}">${esc(L('ui.forgot'))}</a> · <a id="not-you" href="${action(v, 'restart')}">${esc(L('ui.not_you'))}</a></p>`, n);
}

export function passkeyPage(v: View, identifier: string, mode: 'login' | 'register', n: Notice = {}) {
  const L = (k: string) => tr(v.locale, k);
  const base = mode === 'login' ? 'passkey' : 'enrol/passkey';
  return layout(v, mode === 'login' ? L('ui.use_passkey') : L('ui.enrol_passkey'), `<p class="who" id="who">${esc(identifier)}</p>
<p>${esc(L('ui.passkey_wait'))}</p><button id="passkey-go" type="button">${esc(L('ui.continue'))}</button>
<p class="links"><a id="not-you" href="${action(v, 'restart')}">${esc(L('ui.not_you'))}</a></p>`, n,
  { mode, options: action(v, `${base}/options`), verify: action(v, `${base}/verify`), csrf: v.csrf, failed: { reason: 'passkey.failed', text: L('reason.passkey.failed') } });
}

// Second step: a TOTP code and/or a WebAuthn assertion (passkey or U2F key), whichever the account has.
export function mfaPage(v: View, options: ('totp' | 'webauthn')[], n: Notice = {}) {
  const L = (k: string) => tr(v.locale, k);
  const totp = options.includes('totp') ? `<form method="post" action="${action(v, 'totp')}" id="totp-form">${csrfField(v)}
<label for="code">${esc(L('ui.mfa_code'))}</label><input id="code" name="code" inputmode="numeric" autocomplete="one-time-code" required>
<button id="verify" type="submit">${esc(L('ui.verify'))}</button></form>` : '';
  const wa = options.includes('webauthn');
  const key = wa ? `<button class="secondary" id="passkey-go" type="button">${esc(L('ui.mfa_key'))}</button>` : '';
  return layout(v, L('ui.mfa_title'), totp + key, n, wa
    ? { mode: 'mfa', options: action(v, 'mfa/webauthn/options'), verify: action(v, 'mfa/webauthn/verify'), csrf: v.csrf,
      failed: { reason: 'passkey.failed', text: L('reason.passkey.failed') } }
    : undefined);
}

export function enrolPage(v: View, skip: boolean, n: Notice = {}) {
  const L = (k: string) => tr(v.locale, k);
  return layout(v, L('ui.enrol_title'), `<p>${esc(L('ui.enrol_text'))}</p><form method="post" action="${action(v, 'enrol')}" id="enrol-form">${csrfField(v)}
<button id="enrol-passkey" name="choice" value="passkey" type="submit">${esc(L('ui.enrol_passkey'))}</button>
<button class="secondary" id="enrol-totp" name="choice" value="totp" type="submit">${esc(L('ui.enrol_totp'))}</button>
${skip ? `<button class="link" id="enrol-skip" name="choice" value="skip" type="submit">${esc(L('ui.enrol_skip'))}</button>` : ''}</form>`, n);
}

// The TOTP key is shown once, on purpose: the person must copy it into an authenticator app. The otpauth URI's
// issuer is the agency's name, so the app lists the agency rather than the identity provider.
export function totpEnrolPage(v: View, key: string, uri: string, n: Notice = {}) {
  const L = (k: string) => tr(v.locale, k);
  return layout(v, L('ui.enrol_totp'), `<p>${esc(L('ui.totp_scan'))}</p>
<p class="key"><span>${esc(L('ui.totp_key'))}:</span> <code id="totp-key">${esc(key)}</code></p><p class="uri"><code id="totp-uri">${esc(uri)}</code></p>
<form method="post" action="${action(v, 'enrol/totp')}" id="totp-enrol-form">${csrfField(v)}
<label for="code">${esc(L('ui.mfa_code'))}</label><input id="code" name="code" inputmode="numeric" autocomplete="one-time-code" required>
<button id="verify" type="submit">${esc(L('ui.verify'))}</button></form>`, n);
}

export function resetStartPage(v: View, identifier: string, n: Notice = {}) {
  const L = (k: string) => tr(v.locale, k);
  return layout(v, L('ui.reset_title'), `<form method="post" action="${action(v, 'reset/start')}" id="reset-start-form">${csrfField(v)}
<label for="identifier">${esc(L('ui.identifier'))}</label><input id="identifier" name="identifier" autocomplete="username" required value="${esc(identifier)}">
<button id="reset-send" type="submit">${esc(L('ui.reset_send'))}</button></form>`, n);
}

export function resetCodePage(v: View, n: Notice = { info: 'reset_sent' }) {
  const L = (k: string) => tr(v.locale, k);
  return layout(v, L('ui.reset_title'), `<form method="post" action="${action(v, 'reset/finish')}" id="reset-finish-form">${csrfField(v)}
<label for="code">${esc(L('ui.reset_code'))}</label><input id="code" name="code" autocomplete="one-time-code" required>
<label for="new-password">${esc(L('ui.new_password'))}</label><input id="new-password" name="password" type="password" autocomplete="new-password" required>
<button id="reset-save" type="submit">${esc(L('ui.reset_save'))}</button></form>
<p class="links"><a id="reset-again" href="${action(v, 'reset')}">${esc(L('ui.reset_send'))}</a></p>`, n);
}

export function errorPage(v: View, n: Notice) {
  return layout(v, tr(v.locale, 'ui.title'), '', n);
}

// Branded message for a captured reset code (never really sent). Same branding as the pages.
export function resetMessage(tn: Tenant | typeof NEUTRAL, locale: string, code: string) {
  const subject = `${tn.name}: ${tr(locale, 'ui.reset_title')}`;
  const text = `${tn.name}\n${tr(locale, 'ui.reset_title')}\n${tr(locale, 'ui.reset_code')}: ${code}`;
  const html = `<div style="font-family:sans-serif;background:${esc(tn.branding.background)};color:${esc(tn.branding.text)}"><h1 style="color:${esc(tn.branding.primary)}">${esc(tn.name)}</h1><p>${esc(tr(locale, 'ui.reset_code'))}: <b>${esc(code)}</b></p></div>`;
  return { subject, text, html };
}
