// Reason codes of the login UI (ADR 024): every refusal is a code with translated text (config/i18n/*.json).
export const REASONS = {
  'request.csrf_invalid': 403,
  'request.origin_invalid': 403,
  'request.invalid': 400,
  'login.auth_request_unknown': 400,
  'login.state_unknown': 400,
  'login.state_mismatch': 400,
  'login.failed': 401,
  'login.rate_limited': 429,
  'login.tenant_unknown': 404,
  'login.busy': 409,
  'login.step_invalid': 409,
  'login.incomplete': 403,
  'mfa.unsupported': 403,
  'mfa.unknown_method': 403,
  'mfa.code_invalid': 401,
  'passkey.failed': 401,
  'reset.code_invalid': 400,
  'reset.code_expired': 410,
  'reset.password_rejected': 400,
  'sso.failed': 502,
  'sso.not_linked': 403,
  'sso.not_configured': 404,
  'enrol.code_invalid': 400,
  'internal': 500,
} as const;
export type Reason = keyof typeof REASONS;

export class Refusal extends Error {
  code: Reason;
  params: Record<string, string | number>;
  constructor(code: Reason, params: Record<string, string | number> = {}) {
    super(code);
    this.code = code;
    this.params = params;
  }
}
