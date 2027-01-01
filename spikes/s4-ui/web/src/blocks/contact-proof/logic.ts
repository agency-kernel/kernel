// `contact-proof@1` logic (k-contact-verify-screen), shared by the web and native renderers and the unit tests. No I/O.
import type { ReasonCode } from '@s4/schema';

/** Seconds before another code may be asked for, when the refusal names no wait of its own. */
export const RESEND_SECONDS = 30;

/** Whether the record's contact is proved: its proof column holds a time (the kernel clears it when the contact
 *  changes). No contact: nothing to prove. */
export const provedOf = (row: Record<string, unknown> | undefined, field: string, proven: string | undefined): 'none' | 'proved' | 'unproved' =>
  !row || row[field] === null || row[field] === undefined || row[field] === '' ? 'none' : proven && row[proven] ? 'proved' : 'unproved';

/** Whether the row is the reader's own (its `self_update` flag, as the self edit reads it): the kernel takes a code from
 *  the record's own person only, so on anyone else's record the block shows the contact's state and offers nothing. */
export const ownOf = (row: { can?: Record<string, boolean> } | undefined, entity: string | undefined): boolean =>
  !!entity && row?.can?.[`${entity}.self_update`] === true;

/** The wait a refusal asks for, in seconds: a rate limit's `retry_after` (edge), a code limit's a full resend wait. */
export function waitOf(error: ReasonCode | null): number {
  if (!error) return 0;
  if (error.code === 'edge.rate_limited') return Math.max(1, Math.ceil(Number(error.params?.retry_after) || RESEND_SECONDS));
  return error.code === 'identity.code_limit' ? RESEND_SECONDS : 0;
}

/** A code as typed, spaces and dashes dropped; checkable once it holds digits only. */
export const codeOf = (typed: string): string => typed.replace(/[\s-]/g, '');
export const checkable = (typed: string): boolean => /^\d{4,10}$/.test(codeOf(typed));
/** ADR 036: no popup over a code being typed, or over a check on its way. */
export const holdsPopups = (typed: string, busy: boolean): boolean => busy || codeOf(typed) !== '';
