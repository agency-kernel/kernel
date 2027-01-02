// Adapter from the screen document's query and command ids to the kernel's generic records API
// (`/v1/records/<entity>`, `/v1/meta/<entity>`). Entity-agnostic: a query id maps to its tenant declaration
// ({ entity, kind }), a command id `<entity>.<name>` maps to create / update / a blueprint command. Page-level
// decisions (`decide`) still come from the compile-time answers; row flags (`can`) come from the API.
import { fetchRetrying, type RetryOptions } from './retry.ts';
import { noteReached } from './network.ts';
import type { EntityForm, FieldFollows, FieldForm } from './form-rules.ts';
import { readsBlueprint, type LiveOverlay } from './overlay.ts';
import type { AppLanguages } from './languages.ts';
import { offersCreate } from './creates.ts';
import type { DiagnosticReport } from './diagnostics.ts';
import type { DocCall, ReasonCode } from '@s4/schema';
import { decide as decideMock, principalFor, type CedarFixture, type CommandResult, type Help, type HelpAnswer, type HelpSaid, type Inbox, type InboxAsk, type InboxMessage, type QueryResult, type Row } from './api.ts';
import type { InputMeta } from './preview.ts';
import { callPath } from './calls.ts';
import { filePath, type FileValue } from './files.ts';

/** Where a contact of a record is proved with a code (k-contact-unique); `/check` checks the one typed. */
const contactPath = (entity: string, id: string) => `/v1/records/${encodeURIComponent(entity)}/${encodeURIComponent(id)}/contact-code`;
import { flattened, nested, withTenantFields } from './own-fields.ts';
import { withControls } from './filters.ts';
import { formatOf } from './registry/formats.ts';
import type { Shorten } from './shorten.ts';
import type { Paging } from './pager.ts';
import { popupAnswerOf, type MarkAnswer, type PopupAnswer, type PopupMark } from './popups.ts';
import { DIRECTORY_REFUSED, peopleDirectory, presentOf, routeTransport, type DirectoryTransport } from './people.ts';
import { offlineSettingsOf, type OfflineSettings } from './offline.ts';
import { landingOf } from './landing.ts';

export type QueryDecl = { entity: string; kind?: 'list' | 'one' | 'count' | 'metric' | 'history' | 'settings' | 'directory' | 'inbox' | 'onboarding' | 'bookings'; metric?: string; measure?: string; fields: string[]; args?: Record<string, string> };
/** A tenant as the renderer knows it. `cedar` (the spike's mock Cedar answers) is the tests' only: the product app
 *  ships none, shows what the server compiled for the reader's roles, and lets the API refuse the rest. */
/** `kernel_tenant`: the agency's kernel id, sent as `X-Tenant` (the identity provider's sign-in needs it). */
export type RecordsTenant = { tenant: string; kernel_tenant?: string; commands: string[]; cedar?: CedarFixture; queries: Record<string, QueryDecl> };
export type FieldMeta = {
  name: string;
  type: string;
  nullable: boolean;
  required: boolean;
  label: string;
  /** Served for display (an email keyboard, a closed list); never evaluated here: forms validate by previewing the
   * write (`preview.ts`). */
  /** `scale`: a decimal field's decimals (0..6; x-decimal-ui). Its `min` and `max` are decimal text, checked by the
   *  server only (the UI never reads them as numbers). */
  rules: { min_len?: number | null; max_len?: number | null; options?: string[]; format?: string | null; min?: number | null; max?: number | null; multiple?: boolean; max_count?: number | null; scale?: number | null };
  /** `retired`: still shown where a record holds it, offered nowhere else. */
  options: { value: string; label: string; retired?: boolean }[];
  /** A field the tenant added (`x.<code>`, ADR 038). */
  tenant?: boolean;
  /** One of a tenant's that the record's own person may answer. */
  by_person?: boolean;
  /** A reference field: the target entity, and the read-model column holding the target's label. */
  ref?: string | null;
  label_column?: string | null;
  /** A text the agency keeps short (`shorten.ts`): the form says how many letters stay; the server cuts it. */
  shorten?: Shorten | null;
  /** Its form rules (ADR 033) for the reader's roles (`form-rules.ts`). */
  form?: FieldForm | null;
  /** What it copies from another record (ADR 046, `form-rules.ts`). */
  follows?: FieldFollows | null;
};
export type EntityMeta = {
  entity: string;
  label: string;
  fields: FieldMeta[];
  states: { value: string; label: string }[];
  status_field?: string | null;
  commands: Record<string, { label: string; from: string[]; fields: string[]; inputs?: InputMeta[] }>;
  messages?: Record<string, string>;
  /** What the form rules read besides the values (`form-rules.ts`). */
  form?: EntityForm | null;
  /** `{field}` template showing a record of this entity where another references it. */
  display?: string | null;
  /** The list contract; `operators` (per field) and `spans` when the server serves them. */
  list?: { search: string[]; filter: string[]; sort: string[]; default_sort?: string | null; operators?: Record<string, string[]>; spans?: string[] };
  /** What a file of this entity's records may be, as the agency set it: its columns (empty: the page's own), the
   *  fields that make a row a duplicate, and its most rows. Absent or null when the entity declares none. */
  import?: { columns: string[]; duplicates: string[]; max_rows: number } | null;
  /** The agency's zone and whether its pages show a reader their own time too (k-timezone-badge), the same in
   *  every entity's meta. */
  times?: AgencyTimes;
  /** ds-paging-web: the rows on a page of the entity's lists, the sizes a reader may choose and the largest one, as the
   *  agency set them; absent from an older server. */
  paging?: Paging;
  /** Read-model columns served with each row and never written (labels, computed values, counts, ratios, ages);
   *  `type` is the column's own, null when the server cannot tell it. */
  read_model?: ReadColumn[];
};
/** A read-model column as the meta lists it. */
export type ReadColumn = { name: string; kind: string; type?: string | null; label?: string | null; of?: string | null; /** A looked-up closed list or state: its values, worded. */ options?: { value: string; label: string }[] };
/** The agency's time zone (`tenant.time_zone`) and its both-times switch (`tenant.show_both_times`). */
export type AgencyTimes = { zone: string; both: boolean };

/** The agency's times for a page: the `times` of the meta of the first entity it reads (the records api caches metas,
 *  so this asks nothing new). Null when the page reads no entity, the meta has none or cannot be read: times then
 *  show as before. */
export async function agencyTimes(api: { meta(entity: string): Promise<EntityMeta | null> }, t: RecordsTenant, data: Record<string, { query: string }>, root?: unknown): Promise<AgencyTimes | null> {
  const e = timesEntity(t, data, root);
  if (!e) return null;
  try {
    const z = (await api.meta(e))?.times;
    return z && typeof z.zone === 'string' ? { zone: z.zone, both: z.both === true } : null;
  } catch {
    return null;
  }
}

/** Reads that are no entity's records, so have no meta: the agency's settings, the people directory and the
 *  signed-in member's inbox (kernel reads with shapes of their own; `/v1/meta/inbox` is refused). */
const NO_META = new Set(['settings', 'directory', 'inbox']);

/** The entity a page reads first, whose meta (cached) gives the agency's times: its data entries', else the query a
 *  block of its tree names in its own props (a history, a form's list), in document order. A read with no meta is
 *  passed over (rev8 kmob #136: a page whose first block is the inbox took no times at all). */
export function timesEntity(t: RecordsTenant, data: Record<string, { query: string }>, root?: unknown): string | undefined {
  const entityOf = (q: string) => {
    const d = t.queries[q];
    return d && !NO_META.has(d.kind ?? '') ? d.entity : undefined;
  };
  for (const b of Object.values(data)) {
    const e = entityOf(b.query);
    if (e) return e;
  }
  const walk = (n: unknown): string | undefined => {
    if (!n || typeof n !== 'object') return undefined;
    if (Array.isArray(n)) {
      for (const x of n) {
        const e = walk(x);
        if (e) return e;
      }
      return undefined;
    }
    const q = (n as { props?: { query?: unknown } }).props?.query;
    const e = typeof q === 'string' ? entityOf(q) : undefined;
    return e ?? walk(Object.values(n as Record<string, unknown>));
  };
  return walk(root);
}

/**
 * The entity's metadata with a list's own wording of option and state values (G-PCA-21: `option_labels`, by field then
 * value): a field's options, and the states when the field is the status field, take the list's label for a value it
 * names; every other label, and every value, stays. The same object when there is nothing to relabel.
 */
export function relabelMeta(meta: EntityMeta | null, labels: Record<string, Record<string, string>> | undefined): EntityMeta | null {
  if (!meta || !labels || !Object.keys(labels).length) return meta;
  const own = (field: string, o: { value: string; label: string }) => {
    const l = labels[field]?.[o.value];
    return typeof l === 'string' && l ? { ...o, label: l } : o;
  };
  return {
    ...meta,
    fields: meta.fields.map((f) => (labels[f.name] && f.options?.length ? { ...f, options: f.options.map((o) => own(f.name, o)) } : f)),
    states: meta.status_field && labels[meta.status_field] ? meta.states.map((s) => own(meta.status_field!, s)) : meta.states,
  };
}

/** A section title's count (G-PCL-10): a query's total, or a count query's `count`; nothing while unknown. */
export function sectionCount(res: { rows: readonly Record<string, unknown>[]; total?: number; error?: unknown } | null | undefined): number | undefined {
  if (!res || res.error) return undefined;
  if (typeof res.total === 'number') return res.total;
  const c = res.rows[0]?.count;
  return typeof c === 'number' ? c : undefined;
}

/** Fills a display template from a row (missing values are empty; spaces collapsed), like the kernel does. */
export function displayOf(template: string | null | undefined, row: Record<string, unknown>): string {
  if (!template) return String(row.id ?? '');
  return template
    .replace(/\{([a-z0-9_]+)\}/g, (_, f) => (row[f] === null || row[f] === undefined ? '' : String(row[f])))
    .split(/\s+/)
    .filter(Boolean)
    .join(' ');
}

/** A saved view as the server returns it (validated at read; `degraded` names what was dropped and why). */
export type SavedView = {
  id: string;
  name: string;
  role?: string | null;
  mine: boolean;
  definition: { filter?: unknown; columns?: string[]; sort?: unknown };
  degraded: ReasonCode[];
};
/** One config key the tenant may set, as `GET /v1/settings` serves it. `source`: the layer the value comes from. */
export type SettingItem = {
  key: string;
  type: string;
  label: string;
  value: unknown;
  source: 'platform' | 'pack' | 'tenant';
  default: unknown;
  min: number | null;
  max: number | null;
  options: { value: string; label: string }[];
  can_edit: boolean;
  /** G-PCL-30: a duration's unit (an `int` key); the value counts in it. Absent from an older server. */
  unit?: string | null;
};
export type Settings = { items: SettingItem[]; version: number };
export type SettingsWrite = { ok: true; settings: Settings | null } | { ok: false; conflict: boolean; error: ReasonCode; errors: ReasonCode[] };
export type ViewInput = { name?: string; role?: string | null; definition?: SavedView['definition'] };

/** One value the rows of a list hold in a field: `label` is a referenced record's display (else null). */
export type ValueInUse = { value: string; label: string | null; count: number };
/** Further tries of a values read the server is too busy for, each after one wait more than the last. */
const VALUES_TRIES = 3;
const VALUES_WAIT_MS = 400;

/** Args with these names are list controls (`filter`: the typed filter, JSON; `self`: `true` for the caller's own
 * records only, G89 "my profile"); `f.<field>` are equality filters; everything else is ignored by lists. */
// `distinct` (G-PCA2-7): a count of the distinct values of a field instead of rows (a chart series' args)
const LIST_KEYS = new Set(['q', 'sort', 'offset', 'limit', 'by', 'distinct', 'filter', 'self']);
// `audience` (`me`) and `audience_mode` (G108): only the rows meant for the reader (the blueprint's `list.audience`)
for (const k of ['audience', 'audience_mode']) LIST_KEYS.add(k);

/** `directoryTransport`: how the people directory is read (the server's route unless a test injects its fixture).
 *  `locale`: the reader's language, asked of the metadata so labels, options and states come in it (the server
 *  answers in English where the pack has no text in that language).
 *  `onAccessClosed` (p-access-closed-page): called when the server answers a call 403 `identity.access_closed` (the
 *  person's access ended: every call of theirs answers so, whatever the token), so the app shows its closed page.
 *  `retry`: how a GET refused for load (429) is asked again (retry.ts).
 *  `targets`: what the app knows of itself for the agency's live screen changes (ADR 030 decision 11), by targeting
 *  dimension: its platform (`web`, `mobile`), and any other the reader's targets name (a mode) when it has one. An
 *  entry made for one of them reaches the app only when it names it. */
export type RecordsApiOptions = {
  directoryTransport?: DirectoryTransport;
  locale?: string;
  liveWaitMs?: number;
  /** The first wait before a values read the server was too busy for is asked again (tests shorten it). */
  valuesWaitMs?: number;
  onAccessClosed?: () => void;
  retry?: RetryOptions;
  targets?: Record<string, string | undefined>;
};

/** The kernel's refusal of every call of a person whose access is closed (ADR 004, k-access-end). */
export const ACCESS_CLOSED = 'identity.access_closed';
/** Whether `r` is that refusal (its body is read from a clone: the caller still reads its own). */
export async function isAccessClosed(r: Response): Promise<boolean> {
  if (r.status !== 403) return false;
  const body = await r.clone().json().catch(() => null);
  return !!body && typeof body === 'object' && (body as { code?: unknown }).code === ACCESS_CLOSED;
}

/** How long the apps wait for the live screen changes before they show the page as compiled (ADR 030 d11). */
export const LIVE_WAIT_MS = 5000;
/** `p`, or null once `ms` have passed (its timer cleared either way). */
function within<T>(p: Promise<T | null>, ms: number): Promise<T | null> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const late = new Promise<null>((done) => (timer = setTimeout(() => done(null), ms)));
  return Promise.race([p, late]).finally(() => clearTimeout(timer));
}
/** One suggestion of an outside lookup: what the person reads, and the parts a form may fill. */
export type Suggestion = { label: string; street?: string | null; postcode?: string | null; town?: string | null };


/** The query of the live screen changes: the reader's language and the targets the app names (empty ones left out). */
export function liveParams(opts: Pick<RecordsApiOptions, 'locale' | 'targets'>): URLSearchParams {
  const q = new URLSearchParams();
  if (opts.locale) q.set('locale', opts.locale);
  for (const [k, v] of Object.entries(opts.targets ?? {})) {
    if (v) q.set(k, v);
  }
  return q;
}

/** k-offline-queue: a fresh replay key (`Idempotency-Key`): random, never derived from the person or the record. */
export function replayKey(c: Pick<Crypto, 'getRandomValues'> & Partial<Pick<Crypto, 'randomUUID'>> = globalThis.crypto): string {
  if (c.randomUUID) return c.randomUUID();
  // an address without TLS on the local network has no randomUUID: the same 122 random bits by hand
  const b = c.getRandomValues(new Uint8Array(16));
  b[6] = (b[6] & 0x0f) | 0x40;
  b[8] = (b[8] & 0x3f) | 0x80;
  const x = [...b].map((v) => v.toString(16).padStart(2, '0')).join('');
  return `${x.slice(0, 8)}-${x.slice(8, 12)}-${x.slice(12, 16)}-${x.slice(16, 20)}-${x.slice(20)}`;
}

export function createRecordsApi(t: RecordsTenant, roles: string[], base: string, token: string, opts: RecordsApiOptions = {}) {
  const directory = opts.directoryTransport ?? routeTransport;
  // p-access-closed-page: every call of this api, watched for the refusal of a closed access (the answer goes on to
  // its caller unchanged). k-ui-refused-read-no-crash: under it, the one wrapper that asks a refused read (429) again
  // after its Retry-After (runtime/src/retry.ts); writes pass through unchanged.
  const closed = opts.onAccessClosed;
  // how far the server's clock is ahead of the device's, by its newest answer (`now`); the server's time never goes
  // back, so one dated earlier is a kept copy, which would hold the clock back by its age
  let ahead = 0;
  let newest = 0;
  const fetch = (input: string, init?: RequestInit): Promise<Response> =>
    fetchRetrying(input, init, opts.retry).then(
      (r) => {
        noteReached(true);
        const at = Date.parse(r.headers.get('date') ?? '');
        if (at >= newest) {
          newest = at;
          ahead = at - Date.now();
        }
        if (closed) void isAccessClosed(r).then((yes) => yes && closed());
        return r;
      },
      (e) => {
        if (!init?.signal?.aborted) noteReached(false); // RULE-MOBUI-070
        throw e;
      },
    );
  // the reader's language, for the settings routes, whose own `opts` hide this one (`?locale=`)
  const locale = opts.locale;
  // without mock answers the server is the only one to decide (the documents it compiled hold only what the roles
  // may use; every request is checked again there)
  const decide = (c: CedarFixture | undefined, r: string[], kind: 'query' | 'command' | 'call', id: string) => (c ? decideMock(c, r, kind, id) : true);
  const metas = new Map<string, Promise<EntityMeta | null>>();
  const lives = new Map<string, Promise<LiveOverlay | null>>();
  let menuRead: Promise<LiveOverlay['menu'] | null> | null = null;
  // the agency the call is for, under the identity provider's sign-in (the server checks the person is a member there)
  const tenantHeader: Record<string, string> = t.kernel_tenant ? { 'x-tenant': t.kernel_tenant } : {};
  const headers = () => ({ authorization: `Bearer ${token}`, 'content-type': 'application/json', ...tenantHeader });
  // k-user-prefs: the person's preferences, read once (`prefs`)
  let prefsRead: Promise<Record<string, string> | null> | null = null;
  // the person's writes, one after another: the last change pressed is the last the server keeps
  let prefsWrites: Promise<unknown> = Promise.resolve();
  const toDevice = async (device: string, init: RequestInit): Promise<string | null> => {
    const r = await fetch(`${base}/v1/me/devices/${encodeURIComponent(device)}`, { ...init, headers: headers() });
    return r.ok ? null : (await problem(r)).code;
  };
  /** One `PUT /v1/me/prefs`; never throws: false when not kept. Its answer (the whole set) becomes the read's. */
  const putPrefs = async (change: Record<string, string | null>): Promise<boolean> => {
    try {
      const r = await fetch(`${base}/v1/me/prefs`, { method: 'PUT', headers: headers(), body: JSON.stringify(change) });
      if (r.ok) {
        const all = await r.json().catch(() => null);
        if (all && typeof all === 'object' && !Array.isArray(all)) prefsRead = Promise.resolve(all as Record<string, string>);
      }
      return r.ok;
    } catch {
      return false;
    }
  };
  const written = new Set<(command: string) => void>();
  const problem = async (r: Response): Promise<ReasonCode> => (await problems(r))[0];
  /** Every refusal of a problem document (`errors`, else the document's own code). */
  const problems = async (r: Response): Promise<ReasonCode[]> => {
    try {
      const j = await r.json();
      const one = { code: j.code ?? 'internal.error', params: Object.fromEntries(Object.entries(j.params ?? {}).map(([k, v]) => [k, String(v)])) };
      return Array.isArray(j.errors) && j.errors.length ? j.errors.map(reason) : [one];
    } catch {
      return [{ code: 'internal.error', params: {} }];
    }
  };
  const reason = (j: any): ReasonCode => ({ code: String(j?.code ?? 'internal.error'), params: Object.fromEntries(Object.entries(j?.params ?? {}).map(([k, v]) => [k, String(v)])) });
  const listParams = (args: Record<string, string>) => {
    const p = new URLSearchParams();
    for (const [k, v] of Object.entries(args)) if (v !== '' && (LIST_KEYS.has(k) || k.startsWith('f.'))) p.set(k, v);
    return p;
  };
  const settingsOf = (j: any): Settings => ({
    version: Number(j.version),
    items: (j.items ?? []).map((x: any) => ({
      ...x,
      options: (x.options ?? []).map((o: any) => (typeof o === 'object' && o ? { value: String(o.value), label: String(o.label ?? o.value) } : { value: String(o), label: String(o) })),
      can_edit: x.can_edit === true,
    })),
  });
  const inboxItemOf = (x: any): InboxMessage => ({
    id: String(x?.id ?? ''),
    entity: String(x?.entity ?? ''),
    record_id: String(x?.record_id ?? ''),
    template: String(x?.template ?? ''),
    params: Object.fromEntries(Object.entries(x?.params && typeof x.params === 'object' ? x.params : {}).map(([k, v]) => [k, String(v)])),
    ...(typeof x?.text === 'string' ? { text: x.text } : {}),
    sent_at: typeof x?.sent_at === 'string' ? x.sent_at : null,
    read_at: typeof x?.read_at === 'string' ? x.read_at : null,
    read: x?.read === true || typeof x?.read_at === 'string',
  });
  const rowOf = (entity: string, j: any): Row => {
    const { _can, ...rest } = j;
    const can: Record<string, boolean> = {};
    for (const [k, v] of Object.entries((_can ?? {}) as Record<string, boolean>)) can[k === 'edit' ? `${entity}.update` : `${entity}.${k}`] = v;
    return { ...flattened(rest), can } as Row;
  };
  return {
    kind: 'records' as const,
    /** Now by the server's clock (the device's before the first answer). */
    now: () => Date.now() + ahead,
    queries: t.queries,
    principal: principalFor(t.cedar ?? { roles: {} }, roles),
    decide: (kind: 'query' | 'command' | 'call', id: string) => decide(t.cedar, roles, kind, id),
    /** Suggestions of an outside lookup for a text typed in a form (ADR 035). Never an error: a form goes on without. */
    async lookup(kind: string, text: string): Promise<Suggestion[]> {
      const r = await fetch(`${base}/v1/lookups/${encodeURIComponent(kind)}`, { method: 'POST', headers: headers(), body: JSON.stringify({ text }) }).catch(() => null);
      const j = r?.ok ? await r.json().catch(() => null) : null;
      return Array.isArray(j?.items) ? j.items.filter((x: any) => typeof x?.label === 'string') : [];
    },
    /** The server this page reads from: a path one of its routes gives is a page of it. */
    origin: () => new URL(base || '/', globalThis.location?.href).origin,
    /**
     * Posts to a declared module route (`call`, as the screen document describes it): the path's `{name}` placeholders
     * from `args`, `body` as the request body (none for a GET). Refusals as problem documents, each with the input it names, if any.
     */
    async call(id: string, decl: DocCall, args: Record<string, string>, body: Record<string, unknown>, opts: { dryRun?: boolean } = {}): Promise<{ ok: true; body: any } | { ok: false; status: number; errors: ReasonCode[]; raw?: any }> {
      if (!decide(t.cedar, roles, 'call', id)) return { ok: false, status: 403, errors: [{ code: 'access.forbidden', params: {} }] };
      // A route the manifest does not mark as previewing would run the write for real: never ask it for a dry run.
      if (opts.dryRun && decl.preview !== true) return { ok: false, status: 0, errors: [{ code: 'ui.call.no_preview', params: {} }] };
      // the path's arguments come from the page's address: only plain id segments are ever sent
      const path = callPath(decl.path, args);
      if (path === null) return { ok: false, status: 0, errors: [{ code: 'record.not_found', params: {} }] };
      const r = await fetch(`${base}${path}${opts.dryRun ? '?dry_run=true' : ''}`, { method: decl.method, headers: headers(), ...(decl.method === 'GET' ? {} : { body: JSON.stringify(body) }) });
      if (!r.ok) {
        // the problem document as sent (a conflict list is an array), and its refusals as strings for messages
        const raw = await r.json().catch(() => null);
        const one = { code: String(raw?.code ?? 'internal.error'), params: Object.fromEntries(Object.entries(raw?.params ?? {}).map(([k, v]) => [k, String(v)])) };
        return { ok: false, status: r.status, errors: Array.isArray(raw?.errors) && raw.errors.length ? raw.errors.map(reason) : [one], raw };
      }
      return { ok: true, body: await r.json().catch(() => null) };
    },
    /** The entity's metadata, read once; null when it cannot be read. A refused read is never kept as the meta
     *  (k-ui-refused-read-no-crash): the next block that asks reads it again. */
    meta(entity: string): Promise<EntityMeta | null> {
      const lang = opts.locale ? `?locale=${encodeURIComponent(opts.locale)}` : '';
      if (!metas.has(entity))
        metas.set(
          entity,
          fetch(`${base}/v1/meta/${entity}${lang}`, { headers: headers() })
            .then((r) => (r.ok ? r.json() : null))
            .catch(() => null)
            .then((m) => {
              if (m) return withTenantFields(m as EntityMeta);
              metas.delete(entity);
              return null;
            }),
        );
      return metas.get(entity)!;
    },
    /** k-filter-ui (ADR 039): the values the rows the caller sees hold in `field`, the most used first, under the
     *  list's `filter` (a picked set, a parent's value); null when they cannot be read. */
    async values(entity: string, field: string, p: { filter?: string | null; limit?: number } = {}): Promise<{ values: { value: string; label: string; count?: number }[]; more: boolean } | null> {
      const q = new URLSearchParams({ field });
      if (p.filter) q.set('filter', p.filter);
      if (p.limit) q.set('limit', String(p.limit));
      // an agency has few such reads at a time: a busy answer (503 `filters.busy`) is asked again, twice, a little
      // later; a read that was too slow is not (each try would hold one of the agency's turns as long again)
      let r: Response | null = null;
      for (let i = 0; i < 3; i++) {
        r = await fetch(`${base}/v1/records/${encodeURIComponent(entity)}/values?${q}`, { headers: headers() }).catch(() => null);
        if (r?.status !== 503 || i === 2) break;
        const code = await r
          .clone()
          .json()
          .then((j: any) => j?.code)
          .catch(() => null);
        if (code !== 'filters.busy') break;
        await new Promise((ok) => setTimeout(ok, 250 * (i + 1)));
      }
      const j = r?.ok ? await r.json().catch(() => null) : null;
      if (!Array.isArray(j?.values)) return null;
      const values = j.values
        .filter((x: any) => x && x.value !== null && x.value !== undefined)
        .map((x: any) => ({ value: String(x.value), label: String(x.label ?? x.value), ...(typeof x.count === 'number' ? { count: x.count } : {}) }));
      return { values, more: j.more === true };
    },
    /** k-overlay-in-apps: the caller's live screen changes for the pages of `entity` (ADR 030 decision 11), read once
     *  per entity for this principal (this API's token); null when the read fails or takes over LIVE_WAIT_MS (the page
     *  then shows as compiled). A failure is not kept: the next page asks again. */
    liveOverlay(entity: string): Promise<LiveOverlay | null> {
      // not `q.size`: Safari before 17 (the web build's oldest target) has none, and the whole query would be dropped
      const qs = String(liveParams(opts));
      const inLang = qs ? `?${qs}` : '';
      if (!lives.has(entity)) {
        const stop = new AbortController();
        const timer = setTimeout(() => stop.abort(), opts.liveWaitMs ?? LIVE_WAIT_MS);
        const read = fetch(`${base}/v1/screens/${encodeURIComponent(entity)}/live${inLang}`, { headers: headers(), signal: stop.signal })
          .then((r) => (r.ok ? r.json() : null))
          .catch(() => null)
          .then((o: LiveOverlay | null) => {
            clearTimeout(timer);
            if (!o) lives.delete(entity);
            return o;
          });
        lives.set(entity, read);
      }
      return lives.get(entity)!;
    },
    /** The caller's live menu: the same in every entity's answer (only the routes the caller may open), so it is read
     *  once for this principal from the first entity of the tenant's queries that answers, and shown on every page,
     *  one that reads no records included. Null when none answers (not kept). One time limit (LIVE_WAIT_MS) holds for
     *  the whole search, not one per entity: a server that does not answer delays a page by that limit, never by the
     *  limit times the tenant's entities. */
    liveMenu(): Promise<LiveOverlay['menu'] | null> {
      if (!menuRead) {
        const entities = [...new Set(Object.values(t.queries).filter(readsBlueprint).map((q) => q.entity))];
        const until = Date.now() + (opts.liveWaitMs ?? LIVE_WAIT_MS);
        menuRead = (async () => {
          for (const e of entities) {
            const left = until - Date.now();
            if (left <= 0) break;
            const o = await within(this.liveOverlay(e), left);
            if (o) return o.menu ?? {};
          }
          menuRead = null;
          return null;
        })();
      }
      return menuRead;
    },
    /** The one record of `entity` whose fields equal `equals`, as the caller sees it (a form rule's relation): null for
     *  none, undefined when it could not be read. */
    async related(entity: string, equals: Record<string, unknown>): Promise<Record<string, unknown> | null | undefined> {
      const path = `${base}/v1/records/${encodeURIComponent(entity)}`;
      const { id, ...rest } = equals;
      const byId = id !== undefined && Object.keys(rest).length === 0;
      const q = new URLSearchParams([...Object.entries(equals).map(([k, v]) => [`f.${k}`, String(v)]), ['limit', '1']]);
      const r = await fetch(byId ? `${path}/${encodeURIComponent(String(id))}` : `${path}?${q}`, { headers: headers() });
      if (byId && r.status === 404) return null;
      if (!r.ok) return undefined;
      const j = await r.json();
      return byId ? j : (j.items?.[0] ?? null);
    },
    /** The values the rows of a list hold in `field`, the most used first (docs/filters.md, `/values`): the list as query
     *  `id` and `args` ask for it, so a filter among `args` narrows them. At most three more tries when the server is
     *  busy with other such reads (`filters.busy`). */
    async valuesInUse(id: string, field: string, args: Record<string, string>, o: { find?: string; offset?: number } = {}): Promise<{ ok: true; items: ValueInUse[]; more: boolean } | { ok: false; error: ReasonCode }> {
      const q = t.queries[id];
      if (!q || (q.kind ?? 'list') !== 'list' || !decide(t.cedar, roles, 'query', id)) return { ok: false, error: { code: 'access.query_denied', params: { query: id } } };
      const p = listParams(withControls(q.args ?? {}, args));
      for (const k of ['sort', 'offset', 'limit', 'by', 'distinct']) p.delete(k);
      p.set('field', field);
      if (o.find) p.set('find', o.find);
      if (o.offset) p.set('offset', String(o.offset));
      for (let again = 0; ; again++) {
        const r = await fetch(`${base}/v1/records/${encodeURIComponent(q.entity)}/values?${p}`, { headers: headers() }).catch(() => null);
        if (!r) return { ok: false, error: { code: 'network.unreachable', params: {} } };
        if (!r.ok) {
          const error = await problem(r);
          if (error.code !== 'filters.busy' || again >= VALUES_TRIES) return { ok: false, error };
          await new Promise((done) => setTimeout(done, (opts.valuesWaitMs ?? VALUES_WAIT_MS) * (again + 1)));
          continue;
        }
        const j = await r.json().catch(() => null);
        const items = (Array.isArray(j?.values) ? j.values : []).map((x: any) => ({ value: String(x?.value ?? ''), label: typeof x?.label === 'string' ? x.label : null, count: Number(x?.count) || 0 }));
        return { ok: true, items, more: j?.more === true };
      }
    },
    exportUrl(id: string, args: Record<string, string>, fields?: string[]): { url: string; headers: Record<string, string> } {
      const q = t.queries[id];
      const p = listParams(args);
      p.delete('offset');
      p.delete('limit');
      // the reader's language, for the headers and option labels
      if (opts.locale) p.set('locale', opts.locale);
      if (fields?.length) p.set('fields', fields.join(','));
      return { url: `${base}/v1/records/${q.entity}/export.csv?${p}`, headers: { authorization: `Bearer ${token}`, ...tenantHeader } };
    },
    /** The export's file, or why there is none (G-PCW-38): a refusal's body is a problem document, never the file. */
    async exportFile(id: string, args: Record<string, string>, fields?: string[]): Promise<{ ok: true; file: Blob } | { ok: false; error: ReasonCode }> {
      const e = this.exportUrl(id, args, fields);
      try {
        const r = await fetch(e.url, { headers: e.headers });
        return r.ok ? { ok: true, file: await r.blob() } : { ok: false, error: await problem(r) };
      } catch {
        return { ok: false, error: { code: 'internal.error', params: {} } };
      }
    },
    async query(id: string, args: Record<string, string> = {}): Promise<QueryResult & { total?: number; more?: boolean; to_book?: number }> {
      const q = t.queries[id];
      // The people directory: one refusal for whatever goes wrong, and no count, only whether another page follows.
      if (q?.kind === 'directory') {
        if (!decide(t.cedar, roles, 'query', id)) return { rows: [], can: {}, error: DIRECTORY_REFUSED };
        // the reader asks for text and a page; the query's own filters and sort win over anything asked
        const fixed = Object.fromEntries(Object.entries(q.args ?? {}).filter(([k]) => k !== 'limit'));
        const a: Record<string, string> = { ...(q.args ?? {}), ...args };
        for (const [k, v] of Object.entries(fixed)) a[k] = v;
        const filters = Object.fromEntries(Object.entries(a).flatMap(([k, v]) => (k.startsWith('f.') ? [[k.slice(2), v]] : [])));
        const r = await peopleDirectory(base, token, { entity: q.entity, filters, present: presentOf(a), sort: a.sort, q: a.q, offset: Number(a.offset ?? 0), limit: Number(a.limit ?? 0) || undefined }, directory, tenantHeader);
        if (!r.ok) return { rows: [], can: {}, error: r.error };
        // each person as the query declares it: a column it does not name never reaches a block
        const rows = r.page.items.map((x) => ({ ...Object.fromEntries(q.fields.filter((f) => f in x).map((f) => [f, (x as Record<string, unknown>)[f]])), can: {} }) as Row);
        return { rows, can: {}, more: r.page.more };
      }
      if (!q || !decide(t.cedar, roles, 'query', id)) return { rows: [], can: {}, error: { code: 'access.query_denied', params: { query: id } } };
      const all = withControls(q.args ?? {}, args); // a filter asked for narrows the query's own, never replaces it
      const kind = q.kind ?? 'list';
      // one record (or its trail) needs its id: a page left behind, whose route param is gone, asks for nothing
      if ((kind === 'one' || kind === 'history') && !all.id) return { rows: [], can: {} };
      // A person's onboarding dossier (ADR 032): the steps as rows, in the journey's order, the head beside them;
      // the labels come in the reader's language, as the metadata's do.
      if (kind === 'onboarding') {
        if (!all.id) return { rows: [], can: {} };
        const inLocale = opts.locale ? `?locale=${encodeURIComponent(opts.locale)}` : '';
        const r = await fetch(`${base}/v1/onboarding/${encodeURIComponent(all.id)}${inLocale}`, { headers: headers() });
        if (!r.ok) return { rows: [], can: {}, error: await problem(r) };
        const j = await r.json();
        const keep = (x: Record<string, unknown>) => Object.fromEntries(q.fields.filter((f) => f in x).map((f) => [f, x[f]]));
        const rows = (Array.isArray(j?.steps) ? j.steps : []).map((x: Record<string, unknown>) => ({ ...keep(x), can: {} }) as Row);
        return { rows, can: {}, dossier: { journey: String(j?.journey ?? ''), label: j?.label ?? null, status: String(j?.status ?? ''), status_label: j?.status_label ?? null } };
      }
      // The meetings the reader may book (k-meeting-booking): the server decides which, and how many places are left.
      if (kind === 'bookings') {
        const r = await fetch(`${base}/v1/bookings/open`, { headers: headers() });
        if (!r.ok) return { rows: [], can: {}, error: await problem(r) };
        const body = await r.json();
        const items: Record<string, unknown>[] = body?.items ?? [];
        // the route answers them all: the page asked for is cut here
        const from = Number(all.offset ?? 0);
        const page = items.slice(from, all.limit ? from + Number(all.limit) : undefined);
        return { rows: page.map((x) => ({ ...Object.fromEntries(q.fields.filter((f) => f in x).map((f) => [f, x[f]])), can: {} }) as Row), can: {}, total: items.length, to_book: Number(body?.to_book ?? 0) };
      }
      const url =
        kind === 'history'
          ? `${base}/v1/history/${q.entity}/${encodeURIComponent(all.id ?? '')}`
          : kind === 'one'
          ? `${base}/v1/records/${q.entity}/${encodeURIComponent(all.id ?? '')}${all.self === 'true' ? '?self=true' : ''}`
          : kind === 'metric'
          ? `${base}/v1/metrics/${q.entity}/${encodeURIComponent(q.metric ?? '')}?${listParams(all)}`
          : `${base}/v1/records/${q.entity}${kind === 'count' ? '/count' : ''}?${listParams(all)}`;
      const r = await fetch(url, { headers: headers() });
      if (!r.ok) return { rows: [], can: {}, error: await problem(r) };
      const j = await r.json();
      if (kind === 'one') return { rows: [rowOf(q.entity, j)], can: {} };
      // History: one row per trail entry, newest first (`truncated`: older entries exist).
      if (kind === 'history') return { rows: j.items.map((x: any) => ({ ...x, can: {} })), can: {}, total: j.truncated ? j.items.length + 1 : j.items.length };
      // One of the pack's figures (G-PCW-11): a number, or null when there is nothing to tell (a share of no record), never
      // a zero that would read as a result. The server names only the categories that have records: counted or summed,
      // a missing one is 0, as the kernel's own figure of no record.
      if (kind === 'metric') {
        const number = (v: unknown) => (v === null || v === undefined || v === '' || !Number.isFinite(Number(v)) ? null : Number(v));
        const none = q.measure === 'count' || q.measure === 'distinct' || q.measure === 'sum' ? 0 : null;
        const row: Record<string, unknown> = { can: {} };
        for (const f of q.fields) {
          const [g, v] = f.split('__');
          row[f] = v === undefined ? number(j[f]) : j.by?.[g]?.[v] ? number(j.by[g][v].value) : none;
        }
        return { rows: [row as Row], can: {} };
      }
      if (kind === 'count') {
        // Grouped counts (`by`): declared fields `<field>__<value>` read `by[field][value]`, 0 when absent.
        const row: Record<string, unknown> = { count: j.total, can: {} };
        for (const f of q.fields) {
          const [g, v] = f.split('__');
          if (v !== undefined) row[f] = j.by?.[g]?.[v] ?? 0;
        }
        return { rows: [row as Row], can: {}, total: j.total, groups: j.by ?? {} };
      }
      return { rows: j.items.map((x: any) => rowOf(q.entity, x)), can: { [`${q.entity}.create`]: offersCreate(j, all) }, total: j.total };
    },
    /** Saved views of an entity the caller may read (own, and shared with one of their roles). */
    async views(entity: string): Promise<{ items: SavedView[]; error?: ReasonCode }> {
      const r = await fetch(`${base}/v1/views/${encodeURIComponent(entity)}`, { headers: headers() });
      if (!r.ok) return { items: [], error: await problem(r) };
      const j = await r.json();
      return { items: (j.items ?? []).map((v: any) => ({ ...v, degraded: (v.degraded ?? []).map(reason) })) };
    },
    async saveView(entity: string, body: ViewInput, id?: string): Promise<{ ok: true; view: SavedView } | { ok: false; error: ReasonCode }> {
      const url = `${base}/v1/views/${encodeURIComponent(entity)}${id ? `/${encodeURIComponent(id)}` : ''}`;
      const r = await fetch(url, { method: id ? 'PATCH' : 'POST', headers: headers(), body: JSON.stringify(body) });
      if (!r.ok) return { ok: false, error: await problem(r) };
      return { ok: true, view: await r.json() };
    },
    async deleteView(entity: string, id: string): Promise<{ ok: boolean; error?: ReasonCode }> {
      const r = await fetch(`${base}/v1/views/${encodeURIComponent(entity)}/${encodeURIComponent(id)}`, { method: 'DELETE', headers: headers() });
      return r.ok ? { ok: true } : { ok: false, error: await problem(r) };
    },
    /**
     * The agency's settings, read through a query of kind `settings` (Cedar decides it like any query). `options` may
     * come as plain values or as `{ value, label }`.
     */
    async settings(id: string): Promise<{ settings: Settings } | { error: ReasonCode }> {
      if (t.queries[id]?.kind !== 'settings' || !decide(t.cedar, roles, 'query', id)) return { error: { code: 'access.query_denied', params: { query: id } } };
      // the labels in the reader's language, as the metadata takes it
      const lang = locale ? `?locale=${encodeURIComponent(locale)}` : '';
      const r = await fetch(`${base}/v1/settings${lang}`, { headers: headers() });
      if (!r.ok) return { error: await problem(r) };
      return { settings: settingsOf(await r.json()) };
    },
    /** A crash or a failed call of this app (k-client-diagnostics): the server scrubs it and keeps it without the person;
     *  `true` when kept (diagnostics off or the day's reports used up: `false`). */
    async diagnostic(report: DiagnosticReport): Promise<boolean> {
      const r = await fetch(`${base}/v1/diagnostics`, { method: 'POST', headers: headers(), body: JSON.stringify(report) });
      return r.ok && (await r.json().catch(() => null))?.kept === true;
    },
    /** The agency's app languages (`GET /v1/languages`, f-app-language): whoever the pack permits reads them. */
    async languages(): Promise<AppLanguages | { error: ReasonCode }> {
      const r = await fetch(`${base}/v1/languages`, { headers: headers() });
      if (!r.ok) return { error: await problem(r) };
      const j = await r.json().catch(() => null);
      const offered = Array.isArray(j?.offered) ? j.offered.filter((l: unknown): l is string => typeof l === 'string') : [];
      return { offered, default: typeof j?.default === 'string' ? j.default : 'en' };
    },
    /** k-deploy-refresh: the platform's oldest app version per platform (`GET /v1/me/client`); undefined when it
     *  cannot be read (offline, refused), which changes nothing. */
    async client(): Promise<Record<string, string> | undefined> {
      try {
        const r = await fetch(`${base}/v1/me/client`, { headers: headers() });
        if (!r.ok) return undefined;
        const m = (await r.json())?.min_version;
        if (!m || typeof m !== 'object' || Array.isArray(m)) return undefined;
        return Object.fromEntries(Object.entries(m).filter(([, v]) => typeof v === 'string')) as Record<string, string>;
      } catch {
        return undefined;
      }
    },
    /** k-push-register: this device with its push token, for the signed-in person (`PUT /v1/me/devices/{device}`); the
     *  reason's code when refused, null when done. */
    putDevice(device: string, token: string, platform: string): Promise<string | null> {
      return toDevice(device, { method: 'PUT', body: JSON.stringify({ token, platform }) });
    },
    /** Takes this device away (signing out); sent on although the page is leaving. */
    dropDevice(device: string): Promise<string | null> {
      return toDevice(device, { method: 'DELETE', keepalive: true });
    },
    /**
     * k-user-prefs: the signed-in person's own preferences (`GET /v1/me/prefs`: kept keys and their texts, the kernel
     * reads the caller's row only); null when they cannot be read (offline, refused), so the device's choice stays.
     */
    prefs(): Promise<Record<string, string> | null> {
      // read once per API (per person and tab): the shell and every list ask the same answer; a write updates it
      prefsRead ??= (async () => {
        try {
          const r = await fetch(`${base}/v1/me/prefs`, { headers: headers() });
          if (!r.ok) return null;
          const j = await r.json();
          if (!j || typeof j !== 'object' || Array.isArray(j)) return null;
          return Object.fromEntries(Object.entries(j).filter(([, v]) => typeof v === 'string')) as Record<string, string>;
        } catch {
          return null;
        }
      })();
      return prefsRead;
    },
    /** fx-scr-landing: the page the agency opens the app on for this person's sign-up state (`GET /v1/me/landing`; null:
     *  the home); undefined when the server does not say. */
    async landing(): Promise<string | null | undefined> {
      const r = await fetch(`${base}/v1/me/landing`, { headers: headers() });
      return r.ok ? landingOf(await r.json()) : undefined;
    },
    /** Keeps a change of the person's own preferences (`PUT /v1/me/prefs`: each key set, or removed with null); false
     *  when it was not kept, so the caller can keep it to send again. Each write goes once the one before it has
     *  ended, so two quick changes reach the server in the order they were made. */
    setPrefs(change: Record<string, string | null>): Promise<boolean> {
      const sent = prefsWrites.then(() => putPrefs(change));
      prefsWrites = sent;
      return sent;
    },
    /**
     * The signed-in person's own messages, newest first, through a query of kind `inbox` (Cedar decides it like any
     * query; the kernel decides whose rows and which records the reader still sees). `unread`: only those not read;
     * `before`: those older than that message.
     */
    async inbox(id: string, o: InboxAsk = {}): Promise<Inbox | { error: ReasonCode }> {
      if (t.queries[id]?.kind !== 'inbox' || !decide(t.cedar, roles, 'query', id)) return { error: { code: 'access.query_denied', params: { query: id } } };
      const q = new URLSearchParams();
      if (o.unread) q.set('unread', 'true');
      if (o.before?.sent_at) {
        q.set('before', o.before.sent_at);
        q.set('before_id', o.before.id);
      }
      const qs = String(q); // not `q.size` (Safari before 17): every message would be counted, and the first page read again
      const r = await fetch(`${base}/v1/inbox${qs ? `?${qs}` : ''}`, { headers: headers() });
      if (!r.ok) return { error: await problem(r) };
      const j = await r.json().catch(() => null);
      return { items: Array.isArray(j?.items) ? j.items.map(inboxItemOf) : [], more: j?.more === true, ...(typeof j?.refresh_seconds === 'number' ? { refresh_seconds: j.refresh_seconds } : {}), ...(typeof j?.badge_max === 'number' ? { badge_max: j.badge_max } : {}) };
    },
    /** Where the caller gets help (`GET /v1/help`), in the reader's language: the kernel answers only their own texts. */
    async help(mode?: string): Promise<Help | { error: ReasonCode }> {
      const asked = new URLSearchParams({ ...(locale ? { locale } : {}), ...(mode ? { mode } : {}) }).toString();
      const lang = asked && `?${asked}`;
      const r = await fetch(`${base}/v1/help${lang}`, { headers: headers() });
      if (!r.ok) return { error: await problem(r) };
      const j = await r.json().catch(() => null);
      const texts = j?.texts && typeof j.texts === 'object' ? Object.fromEntries(Object.entries(j.texts).filter(([, v]) => typeof v === 'string')) : {};
      return { link: typeof j?.link === 'string' ? j.link : '', phone: typeof j?.phone === 'string' ? j.phone : '', texts: texts as Record<string, string>, chat: j?.chat === true };
    },
    /** Asks the help assistant (`POST /v1/help/chat`): the whole conversation, oldest first, the last the person's. */
    async helpChat(messages: HelpSaid[]): Promise<HelpAnswer | { error: ReasonCode }> {
      const r = await fetch(`${base}/v1/help/chat`, { method: 'POST', headers: headers(), body: JSON.stringify({ messages }) });
      if (!r.ok) return { error: await problem(r) };
      const j = await r.json().catch(() => null);
      return { text: typeof j?.text === 'string' ? j.text : '', cut_short: j?.cut_short === true };
    },
    /** Marks one of the caller's own messages read (or unread again); the kernel refuses anyone else's as not found. */
    async markInbox(msg: string, read: boolean): Promise<{ ok: true; item: InboxMessage } | { ok: false; error: ReasonCode }> {
      const r = await fetch(`${base}/v1/inbox/${encodeURIComponent(msg)}/${read ? 'read' : 'unread'}`, { method: 'POST', headers: headers(), body: '{}' });
      if (!r.ok) return { ok: false, error: await problem(r) };
      return { ok: true, item: inboxItemOf(await r.json().catch(() => null)) };
    },
    /** Marks all of the caller's own messages sent at or before `until` read (the newest one shown: one that came since
     *  stays unread). `more`: the kernel stopped at its bound, ask again. */
    async readInbox(until?: string): Promise<{ ok: true; marked: number; more: boolean } | { ok: false; error: ReasonCode }> {
      const r = await fetch(`${base}/v1/inbox/read-all`, { method: 'POST', headers: headers(), body: JSON.stringify(until ? { until } : {}) });
      if (!r.ok) return { ok: false, error: await problem(r) };
      const j = await r.json().catch(() => null);
      return { ok: true, marked: Number(j?.marked) || 0, more: j?.more === true };
    },
    /**
     * Changes settings in one unit of work: `values` by key, `null` back to the pack or platform value, `version` the
     * one read. With `dryRun`, the same checks and refusals, nothing written. A stale `version` (`record.stale`) answers `conflict`.
     */
    async patchSettings(body: { version: number; values: Record<string, unknown> }, opts: { dryRun?: boolean } = {}): Promise<SettingsWrite> {
      const q = new URLSearchParams();
      if (opts.dryRun) q.set('dry_run', 'true');
      if (locale) q.set('locale', locale);
      const qs = String(q); // not `q.size` (Safari before 17): a dry run would be sent as a write
      const r = await fetch(`${base}/v1/settings${qs ? `?${qs}` : ''}`, { method: 'PATCH', headers: headers(), body: JSON.stringify(body) });
      if (!r.ok) {
        const errors = await problems(r);
        // Stale: the settings changed since `version` was read (other 409s, such as a refused module set, are refusals).
        return { ok: false, conflict: r.status === 409 && errors[0].code === 'record.stale', error: errors[0], errors };
      }
      const j = await r.json().catch(() => null);
      return { ok: true, settings: j && Array.isArray(j.items) ? settingsOf(j) : null };
    },
    /**
     * Whether the caller may create a record of `entity`: the list answer's `can.create` (the kernel's create
     * residual, false for a module's create), read from a one-row page. False when the list is refused or fails: a
     * block that only makes sense for a creator (`import@1`) stays hidden rather than guessing. The server refuses
     * the write itself either way.
     */
    async canCreate(entity: string): Promise<boolean> {
      const r = await fetch(`${base}/v1/records/${encodeURIComponent(entity)}?limit=1`, { headers: headers() }).catch(() => null);
      if (!r?.ok) return false;
      const j = await r.json().catch(() => null);
      return j?.can?.create === true;
    },
    /**
     * A bulk job (`POST /v1/bulk/{entity}/{command}`, blocks B3 and B5): one item per record (`id`, `inputs`,
     * `fields`), each run as the single command would be when the job runs; answers the job (202) or the refusal.
     * With `dryRun`, its preview: each item is tried and undone, and its result is what a real run would answer.
     */
    async bulk(entity: string, command: string, items: BulkItem[], opts: { dryRun?: boolean } = {}): Promise<{ ok: true; job: BulkJob } | { ok: false; error: ReasonCode }> {
      const r = await fetch(`${base}/v1/bulk/${encodeURIComponent(entity)}/${encodeURIComponent(command)}${opts.dryRun ? '?dry_run=true' : ''}`, { method: 'POST', headers: headers(), body: JSON.stringify({ items }) });
      if (!r.ok) return { ok: false, error: await problem(r) };
      return { ok: true, job: (await r.json()) as BulkJob };
    },
    /** A bulk job's progress and per-item results (answered to the caller who sent it only). */
    async bulkJob(entity: string, id: string): Promise<{ ok: true; job: BulkJob } | { ok: false; error: ReasonCode }> {
      const r = await fetch(`${base}/v1/bulk/${encodeURIComponent(entity)}/jobs/${encodeURIComponent(id)}`, { headers: headers() });
      if (!r.ok) return { ok: false, error: await problem(r) };
      return { ok: true, job: (await r.json()) as BulkJob };
    },
    /** Uploads a file field's bytes (ADR 031): the server sniffs the type and keeps the name as display text. */
    async putFile(entity: string, id: string, field: string, bytes: Blob | Uint8Array<ArrayBuffer>, name: string): Promise<{ ok: true; file: FileValue } | { ok: false; error: ReasonCode }> {
      const url = `${base}${filePath(entity, id, field)}?name=${encodeURIComponent(name)}`;
      const r = await fetch(url, { method: 'PUT', headers: { ...headers(), 'content-type': 'application/octet-stream' }, body: bytes });
      if (!r.ok) return { ok: false, error: await problem(r) };
      return { ok: true, file: (await r.json()) as FileValue };
    },
    /** Downloads a file field's bytes, with the caller's headers like every call (there is no public URL). */
    async getFile(entity: string, id: string, field: string): Promise<{ ok: true; blob: Blob } | { ok: false; error: ReasonCode }> {
      const r = await fetch(`${base}${filePath(entity, id, field)}`, { headers: headers() });
      if (!r.ok) return { ok: false, error: await problem(r) };
      return { ok: true, blob: await r.blob() };
    },
    /** Empties a file field and removes its bytes. */
    async deleteFile(entity: string, id: string, field: string): Promise<{ ok: boolean; error?: ReasonCode }> {
      const r = await fetch(`${base}${filePath(entity, id, field)}`, { method: 'DELETE', headers: headers() });
      return r.ok ? { ok: true } : { ok: false, error: await problem(r) };
    },
    /** k-offline-queue: what this person's phone may keep without network (`GET /v1/me/offline`); none when it cannot
     *  be read, and then nothing waits. */
    async offline(): Promise<OfflineSettings | null> {
      try {
        const r = await fetch(`${base}/v1/me/offline`, { headers: headers() });
        return r.ok ? offlineSettingsOf(await r.json()) : null;
      } catch {
        return null;
      }
    },
    /** Runs a write; with `dryRun`, its preview (`?dry_run=true`): the same checks and refusals, nothing written. */
    /** k-offline-queue: every write (never a preview) carries a replay key, `opts.key` or a fresh one, so a resend
     *  with the same key is written once. A refusal carries the answer's `status`; a lost network throws. */
    async command(
      id: string,
      args: Record<string, string>,
      body?: Record<string, unknown>,
      opts: { dryRun?: boolean; key?: string; replaces?: string } = {},
    ): Promise<CommandResult & { record?: Row; field?: string; errors?: ReasonCode[]; status?: number }> {
      if (!decide(t.cedar, roles, 'command', id)) return { ok: false, error: { code: 'access.command_denied', params: { command: id } } };
      const [entity, name] = id.split('.');
      const { id: rid, ...rest } = args;
      const payload = nested(body ?? rest);
      const [method, url] =
        name === 'create'
          ? ['POST', `${base}/v1/records/${entity}`]
          : name === 'update'
            ? ['PATCH', `${base}/v1/records/${entity}/${encodeURIComponent(rid ?? '')}`]
            : ['POST', `${base}/v1/records/${entity}/${encodeURIComponent(rid ?? '')}/${name}`];
      const keyed: Record<string, string> = opts.dryRun ? {} : { 'idempotency-key': opts.key ?? replayKey() };
      const r = await fetch(opts.dryRun ? `${url}?dry_run=true` : url, { method, headers: { ...headers(), ...keyed }, body: JSON.stringify(payload) });
      if (!r.ok) {
        const errors = await problems(r);
        const error = errors[0];
        return { ok: false, error, errors, field: error.params.field ?? error.params.input, status: r.status };
      }
      const j = await r.json();
      if (!opts.dryRun) written.forEach((f) => f(id));
      return { ok: true, record: rowOf(entity, opts.dryRun ? j.record : j) };
    },
    /** Calls `f` with each command that succeeded (never a preview); answers how to stop. */
    onWritten(f: (command: string) => void): () => void {
      written.add(f);
      return () => void written.delete(f);
    },
    /** What to put in front of the caller at a moment (ADR 036); a failed read is none. */
    async popupsNow(at: string, platform: string, seen: string[]): Promise<PopupAnswer> {
      const locale = opts.locale ?? 'en';
      const q = new URLSearchParams({ at, platform, locale, ...(seen.length ? { seen: seen.join(',') } : {}) });
      const r = await fetch(`${base}/v1/popups/now?${q}`, { headers: headers() });
      return popupAnswerOf(r.ok ? await r.json() : null, locale);
    },
    /** k-offline-queue: the answer of a write kept on this phone (its key from `offline.waiting`), once it is sent or
     *  dropped; none without an outbox, where no write is kept. `replaces` (in `command`) means nothing here either. */
    whenSent(_key: string): Promise<CommandResult & { record?: Row; status?: number }> | null {
      return null;
    },
    /** k-offline-queue: sends the writes kept on this phone now (a form pressed again on its kept save); nothing here. */
    sendKept(): void {},
    /** Sends a code to a contact of the caller's own record (k-contact-unique): the kernel sends it to what the record
     *  holds now, and answers who may. Never retried: each send counts against the record's hourly sends. */
    async sendContactCode(entity: string, id: string, field: string): Promise<{ ok: true } | { ok: false; error: ReasonCode }> {
      const r = await fetch(`${base}${contactPath(entity, id)}`, { method: 'POST', headers: headers(), body: JSON.stringify({ field }) });
      return r.ok ? { ok: true } : { ok: false, error: await problem(r) };
    },
    /** Checks the code typed for that contact: a right one marks it proved. */
    async checkContactCode(entity: string, id: string, field: string, code: string): Promise<{ ok: true } | { ok: false; error: ReasonCode }> {
      const r = await fetch(`${base}${contactPath(entity, id)}/check`, { method: 'POST', headers: headers(), body: JSON.stringify({ field, code }) });
      return r.ok ? { ok: true } : { ok: false, error: await problem(r) };
    },
    /** Marks a popup on the caller's own account, for the revision they saw. */
    async markPopup(id: string, revision: number, mark: PopupMark): Promise<MarkAnswer> {
      const r = await fetch(`${base}/v1/popups/${encodeURIComponent(id)}/${mark}`, { method: 'POST', headers: headers(), body: JSON.stringify({ revision }) });
      return r.ok ? { ok: true } : { ok: false, error: await problem(r) };
    },
  };
}
export type RecordsApi = ReturnType<typeof createRecordsApi>;
/** One item of a bulk job: the record (`id`; none for a create), the command's inputs, the fields it writes. */
export type BulkItem = { id?: string; inputs?: Record<string, unknown>; fields?: Record<string, unknown> };
/** A bulk job as the server answers it: per-item outcome in submission order (`item` is the item's index). */
export type BulkJob = {
  id: string;
  entity: string;
  command: string;
  state: string;
  total: number;
  processed: number;
  /** `blocked`: of a call's ok item, what it left out (G-PCW-33: the dates whose slot was taken). */
  results: { item: number; id?: string; outcome: 'ok' | 'refused'; code?: string; params?: Record<string, string>; errors?: ReasonCode[]; blocked?: { starts_at: string }[] }[];
};

/** The format a list card draws one of its fields in (G48), as the table draws that field: the format of the column
 *  that shows it; else, for a field no column shows, a date as a date and a timestamp as a date and time (never the
 *  raw ISO text); else none. */
export function cardFieldFormat(field: string, columns: readonly unknown[] | undefined, meta: EntityMeta | null | undefined): string | undefined {
  const col = (columns ?? []).find((c) => (typeof c === 'string' ? c : (c as { field?: unknown } | null)?.field) === field);
  if (col && typeof col === 'object' && typeof (col as { format?: unknown }).format === 'string') return (col as { format: string }).format;
  const type = meta?.fields.find((f) => f.name === field)?.type;
  return type === 'date' ? 'date' : type === 'timestamp' ? 'datetime' : undefined;
}

/** The format of a list card's badge text (G-UX-5): the format of the column showing that field (a date, a list of
 *  labels...), as the table cell draws it; the badge stays a pill around that text. No such format, or one that is
 *  itself a pill: the pill's own text. */
export function cardBadgeFormat(field: string, columns: readonly unknown[] | undefined, meta: EntityMeta | null | undefined): string {
  const f = cardFieldFormat(field, columns, meta);
  return f && formatOf(f) && formatOf(f)!.render !== 'pill' ? f : 'pill';
}

/** A list card's badge icons (G-PCA-20): the `icon_map` of the column showing that field, so the card's pill is the
 *  table cell's outlined pill with its icon (G-PCL-6); none: the plain pill. */
export function cardBadgeIcons(field: string, columns: readonly unknown[] | undefined): unknown {
  const col = (columns ?? []).find((c) => !!c && typeof c === 'object' && (c as { field?: unknown }).field === field);
  return col ? (col as { icon_map?: unknown }).icon_map : undefined;
}
