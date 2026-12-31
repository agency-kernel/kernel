// Where a person lands (fx-scr-landing): the agency may name a page per role and sign-up state
// (`identity.landing_by_state`, `GET /v1/me/landing`), so somebody whose sign-up is not done opens the app on it. It
// stands in for the home only, never for an address the person followed, and only while it holds something for them:
// anything else (no pair, no answer in time, a page that is not there) is the compiled home, as before.
import type { ScreenDoc, UpdateRequiredDoc } from '@s4/schema';

type Doc = ScreenDoc | UpdateRequiredDoc;
type Kept = Pick<Storage, 'getItem' | 'setItem' | 'removeItem' | 'key' | 'length'>;

/** How long the home waits for the answer: later, the last one kept on the device, else the compiled home. */
export const LANDING_WAIT_MS = 1500;
const PREFIX = 's4.landing.';
const PAGE = /^page\.[a-z0-9_.]+$/;

function device(): Kept | undefined {
  try {
    return (globalThis as { localStorage?: Kept }).localStorage;
  } catch {
    return undefined;
  }
}

/** The page of `GET /v1/me/landing`: a page id, null for none, undefined for an answer that is not one. */
export function landingOf(j: unknown): string | null | undefined {
  if (!j || typeof j !== 'object' || !('page' in j)) return undefined;
  const page = (j as { page: unknown }).page;
  return page === null ? null : typeof page === 'string' && PAGE.test(page) ? page : undefined;
}

/** The person's landing page (null: the home), kept on the device for an opening without network. */
export async function landingPage(ask: () => Promise<string | null | undefined>, tenant: string, who: string, o: { store?: Kept; waitMs?: number } = {}): Promise<string | null> {
  const store = 'store' in o ? o.store : device();
  const key = PREFIX + [tenant, who].map(encodeURIComponent).join('.');
  const answer = ask().then((page) => {
    try {
      if (page) store?.setItem(key, page);
      else if (page === null) store?.removeItem(key);
    } catch {
      // storage refused: asked again at the next opening
    }
    return page;
  }, () => undefined);
  let timer: unknown;
  const late = new Promise<undefined>((done) => (timer = setTimeout(done, o.waitMs ?? LANDING_WAIT_MS)));
  const page = await Promise.race([answer, late]);
  clearTimeout(timer as number);
  if (page !== undefined) return page;
  try {
    return store?.getItem(key) ?? null;
  } catch {
    return null;
  }
}

/** Sign-out: no landing page of anybody stays on the device. */
export function forgetLanding(store: Kept | undefined = device()): void {
  try {
    const keys = Array.from({ length: store?.length ?? 0 }, (_, i) => store!.key(i));
    for (const k of keys) if (k?.startsWith(PREFIX)) store!.removeItem(k);
  } catch {
    // storage refused: nothing was kept
  }
}

/** Whether anything of a page is left for this reader: the compiler takes out every block they may not read. A page of
 *  words alone counts (what to do while an account waits). */
export function holdsSomething(doc: Doc): boolean {
  const found = (v: unknown): boolean => (Array.isArray(v) ? v.some(found) : !!v && typeof v === 'object' && ((v as { type?: unknown }).type === 'block' || Object.values(v).some(found)));
  return doc.kind === 'screen' && found(doc.root);
}

/** The document the home opens on: the landing page's while there is one that holds something, else the home's own
 *  (`own`, asked for at the same time, so a home without a landing page opens as fast as before). */
export async function homeDoc(own: Promise<Doc>, landing: Promise<string | null>, read: (page: string) => Promise<Doc>): Promise<{ doc: Doc; landed: string | null }> {
  own.catch(() => {}); // awaited below, after the landing page
  const page = await landing;
  if (page) {
    const doc = await read(page).catch(() => null);
    if (doc && holdsSomething(doc)) return { doc, landed: page };
  }
  return { doc: await own, landed: null };
}
