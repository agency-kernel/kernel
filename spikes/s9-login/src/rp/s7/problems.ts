// Stable refusal codes (ADR 024): clients render by code, never by message text.
export const REASONS = {
  'identity.token_missing': 401,
  'identity.token_invalid': 401,
  'identity.wrong_organisation': 403,
  'identity.upstream_expired': 401,
  'login.state_unknown': 400,
  'login.state_mismatch': 400,
  'session.idle_timeout': 401,
  'tenant.not_found': 404,
  'tenant.not_discovered': 400,
  'tenant.no_membership': 403,
  'tenant.sso_required': 403,
  'membership.ended': 403,
  'session.missing': 401,
  'session.invalid': 401,
  'session.expired': 401,
  'principal.kind_not_allowed': 403,
  'profile.not_guardian': 403,
  'profile.no_pin': 404,
  'profile.pin_invalid': 403,
  'profile.locked': 423,
  'guest.not_allowed': 403,
  'guest.out_of_scope': 403,
  'guest.ttl_too_long': 400,
  'record.not_found': 404,
  'invitation.not_found': 404,
  'invitation.expired': 410,
  'invitation.used': 409,
  'invitation.wrong_account': 409,
  'invitation.already_member': 409,
  'messaging.no_contact_point': 422,
  'messaging.not_allowed': 403,
  'admin.forbidden': 403,
  'request.invalid': 400,
} as const;

export type Reason = keyof typeof REASONS;

export class Refusal extends Error {
  code: Reason;
  params: Record<string, unknown>;
  constructor(code: Reason, params: Record<string, unknown> = {}) {
    super(code);
    this.code = code;
    this.params = params;
  }
}

export function problem(r: Refusal) {
  return {
    status: REASONS[r.code],
    body: { type: `urn:ap:reason:${r.code}`, code: r.code, i18n: `reason.${r.code}`, params: r.params },
  };
}
