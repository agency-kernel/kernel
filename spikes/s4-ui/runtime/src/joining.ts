// k-signup-screen part A: a person signed in at the identity provider who is no member of the agency opens the
// agency's sign-up page (the tenant file's `sign_up`), never the app's refusal; once their request is filed, its
// waiting page, on this visit and every later one until staff answer.
//
// - A member route is asked first (the unread inbox): a member's answer, a refusal of their access included, is the
//   app as before. GET /v1/sign-up is asked only for a person the server knows as nobody there
//   (`identity.not_member`, `identity.unknown_account`): it counts against the same attempt windows as a request, so
//   a member's every visit must not spend them.
// - GET /v1/sign-up answers the agency's terms version and the address of its text, both page params of the form (a
//   route-form@3 consent: the version is sent only once the person ticks it, and an empty address keeps the form
//   closed, kmob #147), and the person's own open request. Any refusal (the agency takes no sign-ups) is the app as
//   before: the server's own answer, never a form that cannot be sent.

/** The tenant file's sign-up: the role whose pages a person who is nobody there opens, the form and the waiting page. */
export type SignUpDecl = { role: string; page: string; waiting: string };
export type Visitor = { kind: 'member' } | { kind: 'newcomer'; terms: string; termsUrl: string; filed: string | null };

const NOBODY = new Set(['identity.not_member', 'identity.unknown_account']);
const MEMBER: Visitor = { kind: 'member' };

type Fetch = (url: string, init: { headers: Record<string, string> }) => Promise<Pick<Response, 'ok' | 'json'>>;

async function codeOf(r: Pick<Response, 'json'>): Promise<string | undefined> {
  try {
    const j = await r.json();
    return typeof j?.code === 'string' ? j.code : undefined;
  } catch {
    return undefined;
  }
}

/** Who opens the app: a member (anything the server answers a member, or no answer), or a person it knows as nobody
 *  there, with the terms to consent to and their own open request. */
export async function visitorOf(base: string, token: string, kernelTenant: string | undefined, f: Fetch = fetch as unknown as Fetch, waitMs = 8000): Promise<Visitor> {
  const headers: Record<string, string> = { authorization: `Bearer ${token}`, ...(kernelTenant ? { 'x-tenant': kernelTenant } : {}) };
  // a member's first page waits for this read: one that hangs is a member's after `waitMs` (rev6 kmob #142 NIT), the
  // app as before
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<Visitor>((ok) => (timer = setTimeout(() => ok(MEMBER), waitMs)));
  try {
    return await Promise.race([ask(base, headers, f), late]);
  } finally {
    clearTimeout(timer);
  }
}

async function ask(base: string, headers: Record<string, string>, f: Fetch): Promise<Visitor> {
  try {
    const m = await f(`${base}/v1/inbox?unread=true`, { headers });
    if (m.ok || !NOBODY.has((await codeOf(m)) ?? '')) return MEMBER;
    const s = await f(`${base}/v1/sign-up`, { headers });
    if (!s.ok) return MEMBER;
    const j = await s.json();
    if (typeof j?.terms_version !== 'string' || j.terms_version === '') return MEMBER;
    // the terms text's address: none (`null`) while the agency has published none, and the form then says it is not open
    const termsUrl = typeof j.terms_url === 'string' ? j.terms_url : '';
    return { kind: 'newcomer', terms: j.terms_version, termsUrl, filed: typeof j.open_request === 'string' ? j.open_request : null };
  } catch {
    return MEMBER;
  }
}

/** The page an applicant opens: the waiting page while their request is open, else the form, given the terms and the
 *  address of their text. */
export function newcomerPage(d: SignUpDecl, v: Extract<Visitor, { kind: 'newcomer' }>): { page: string; args: Record<string, string> } {
  return v.filed ? { page: d.waiting, args: {} } : { page: d.page, args: { terms_version: v.terms, terms_url: v.termsUrl } };
}

type At = { page: string; args: Record<string, string> };

/** Where the visitor must be instead of `at`, or null where they are (rev6 kmob #142). A newcomer is held on their one
 *  page: the form, or the waiting page once their request is filed (`filed`: in this tab as well, so Back never shows
 *  the form again). Any other address, Back included, leads there, and so does the form's own address with other
 *  terms than the server's (a stale reload, a crafted link). A member never stays on a sign-up page: staff
 *  accepted them, so the app's home. */
export function heldAt(d: SignUpDecl, v: Visitor, at: At, filed: boolean, home: string): At | null {
  if (v.kind === 'member') return at.page === d.page || at.page === d.waiting ? { page: home, args: {} } : null;
  const to = filed || v.filed ? { page: d.waiting, args: {} } : newcomerPage(d, v);
  // the arguments too (rev6 kmob #174): the terms named and linked are the server's, never an address's
  return at.page === to.page && Object.entries(to.args).every(([k, x]) => (at.args[k] ?? '') === x) ? null : to;
}
