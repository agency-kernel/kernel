// Shared React host: loads the screen document for the current size class, runs page queries through the
// API, dispatches actions, and renders nodes through a platform registry. Web and native only differ in
// their registries (and shell).
export { useAppLanguages } from './use-languages.ts';
export { useReports } from './use-reports.ts';
export { useRecordNames } from './history-hook.ts';
export { useDeploy } from './use-deploy.ts';
export { useOffline } from './use-offline.ts';
import { setReportSink } from './diagnostics.ts';
import { forgetDevice, usePushDevice } from './push-device.ts';
import { forgetOffline, type Flushed } from './offline.ts';
import { flushedText, mergeFlushed, outboxApi, sentToastKept } from './offline-host.ts';
import { fetchRetrying } from './retry.ts';
import { forgetLanding, homeDoc, landingPage } from './landing.ts';
import { forgetRemembered, listMemory, principalOf, tabStore, type ListMemory } from './remember.ts';
import { createContext, createElement, Fragment, useCallback, useContext, useEffect, useMemo, useRef, useState, type ComponentType, type ReactNode } from 'react';
import type { DocAction, DocNode, PrimitiveType, ScopeRoot, ScreenDoc, SizeClass, UpdateRequiredDoc } from '@s4/schema';
import { createMockApi, type MockApi, type QueryResult, type TenantData } from './api.ts';
import { agencyTimes, createRecordsApi, relabelMeta, type AgencyTimes, type EntityMeta, type RecordsApi } from './records.ts';
import { contextMode } from './mode.ts';
import { evalArgs, interpolate, sizeClassFor, withTimes } from './core.ts';
import { entryArgs, narrowArgs, timeframeState, withControls } from './filters.ts';
import { idleEntries, openerWording, type ValueWording } from './drawers.ts';
import { useLiveDoc } from './overlay-live.ts';
import { listParams, splitLists, typedState, withTyped, type AddressLists, type ListAddress } from './list-address.ts';

/** A file the shell reads (tenant data, screen, theme): asked again after a 429, refused unless it answers 2xx. */
function readJson(url: string): Promise<any> {
  return fetchRetrying(url).then((r) => (r.ok ? r.json() : Promise.reject(new Error(`${r.status} ${url}`))));
}

export { useFormRules } from './form-rules-hook.ts';
export { useRepeatRows, useTaken, useToldValues, withRoom } from './repeat-hook.ts';
export { useHoldPopups, usePopups } from './popups-hook.ts';
export { useMore } from './use-more.ts';
export { PICTURE_TYPES, pictureFile, usePicture } from './picture-hook.ts';
export { useRestedSearch } from './use-rested-search.ts';

/** `auto` follows the device: dark when it prefers dark, otherwise light. Any named scheme is taken as is. */
export function resolveScheme(scheme: string, prefersDark: boolean): string {
  return scheme === 'auto' ? (prefersDark ? 'dark' : 'light') : scheme;
}

/** The device's colour-scheme preference, live (web: prefers-color-scheme; elsewhere false until a native hook). */
function usePrefersDark(): boolean {
  const mq = typeof window !== 'undefined' && typeof window.matchMedia === 'function' ? window.matchMedia('(prefers-color-scheme: dark)') : null;
  const [dark, setDark] = useState(mq?.matches ?? false);
  useEffect(() => {
    if (!mq) return;
    const on = () => setDark(mq.matches);
    mq.addEventListener?.('change', on);
    return () => mq.removeEventListener?.('change', on);
  }, [mq?.media]);
  return dark;
}

export type Selection = { tenant: string; roles: string[]; client: string; locale: string; scheme?: string; density?: string; token?: string };
/** The data door: the spike's synchronous mock, or the kernel's records API (asynchronous). */
export type DataApi = MockApi | RecordsApi;
export type Loc = { page: string; args: Record<string, string> };

/** The lists part of an address: read it, and put it in place of the current one (no new history entry). `owner`: whose
 *  typed text it holds. */
export type LocationLists = { get(owner: string): AddressLists; replace(l: Loc, lists: AddressLists, owner: string): void };

/** The shown page's lists in the address. Only while the address still names that page: a list of the page being left
 *  never writes into the next one's. */
function listAddress(location: { get(): Loc; lists?: LocationLists }, shown: Loc, owner: string): ListAddress | undefined {
  const { lists } = location;
  if (!lists) return undefined;
  const here = () => {
    const l = location.get();
    return l.page === shown.page && JSON.stringify(l.args) === JSON.stringify(shown.args);
  };
  return {
    read: (list) => (here() ? (lists.get(owner)[list] ?? null) : null),
    write: (list, v) => {
      if (here()) lists.replace(shown, { ...lists.get(owner), [list]: v }, owner);
    },
  };
}

export interface RenderCtx {
  doc: ScreenDoc;
  api: DataApi;
  /** Bumped after every command so bound blocks read again. */
  tick: number;
  /** Re-reads every live binding after a write that did not go through `run` (forms). */
  refresh?: () => void;
  /** k-list-refresh: how often a refresh action asked each block (by node id) to read again. */
  ticks?: Record<string, number>;
  /** The count of the block being drawn (`renderNode` sets it): a binding reads again when it moves. */
  nodeTick?: number;
  data: Record<string, QueryResult>;
  /** G-UX-1: the page data entries are still being fetched (records API): a block reading one (`source`) shows its
   *  loading state, not an empty value. */
  pageLoading?: boolean;
  /** Page state shared between blocks of the page (a filter bar and its target tables), reset on navigation. */
  state: Record<string, string>;
  setState(key: string, value: string | null): void;
  scope: Record<string, unknown>;
  locale: string;
  sizeClass: SizeClass;
  theme: Record<string, string>;
  navigate(route: string, args?: Record<string, string>): void;
  run(action: DocAction, scope?: Record<string, unknown>): void;
  /** Renders `node` with keys added to the page scope: only reserved scope roots (`SCOPE_ROOTS`), never a name a
   *  page data entry could take. */
  render(node: DocNode, scope?: Partial<Record<ScopeRoot, unknown>>): ReactNode;
  /** The context the children of a node render with, its page state seen through `state` (tab presets, G64: the
   * active preset's filter on its table); their own `render` keeps it. */
  derive?(patch: { state: Record<string, string> }): RenderCtx;
  s(key: string, fallback?: string): string;
  /** f-bo-list-tools: what this page's lists keep for the session (table@2 `remember: session`), per tenant and person. */
  memory?: ListMemory;
  /** ds-paging-web: this page's lists in the address (page, sort, filters, page size); none where the app has no
   *  address of its own (native). */
  address?: ListAddress;
}
export type NodeProps<N = any> = { node: N; ctx: RenderCtx };
export interface Registry {
  platform: 'web' | 'native';
  /** Must equal the client manifest's `blocks` (checked by the unit tests). */
  blocks: Record<string, ComponentType<NodeProps>>;
  primitives: Record<PrimitiveType, ComponentType<NodeProps>>;
  /** Renderer-side safety net: a block the document names but this build does not know. */
  Fallback: ComponentType<NodeProps>;
}

function derived(reg: Registry, base: RenderCtx, patch: { state: Record<string, string> }): RenderCtx {
  const c: RenderCtx = { ...base, ...patch };
  c.render = (node, extra) => renderNode(reg, node, extra ? { ...c, scope: { ...c.scope, ...extra } } : c);
  c.derive = (p) => derived(reg, c, p);
  return c;
}

export function renderNode(reg: Registry, node: DocNode, ctx: RenderCtx): ReactNode {
  if (node.type === 'block') {
    const C = reg.blocks[node.block] ?? reg.Fallback;
    // k-list-refresh: the block's own count, so a refresh action reads it again and no other block
    const t = ctx.ticks?.[node.id] ?? 0;
    return createElement(C, { key: node.id, node, ctx: t === (ctx.nodeTick ?? 0) ? ctx : { ...ctx, nodeTick: t } });
  }
  const P = reg.primitives[node.type as PrimitiveType];
  if (!P) return createElement(reg.Fallback, { key: node.id, node, ctx });
  return createElement(P, { key: node.id, node, ctx });
}

export function parseHash(hash: string, home: string): Loc {
  const m = /^#\/([^?]+)(?:\?(.*))?$/.exec(hash || '');
  if (!m) return { page: home, args: {} };
  // a list's own controls (`<list>.page`) are not the page's parameters (`splitLists`)
  return { page: decodeURIComponent(m[1]), args: splitLists(new URLSearchParams(m[2] ?? '')).args };
}
export function toHash(page: string, args: Record<string, string> = {}): string {
  const q = new URLSearchParams(args).toString();
  return `#/${page}${q ? `?${q}` : ''}`;
}
export function rolesKey(roles: string[]): string {
  return [...roles].sort().join('+');
}

const EMPTY: QueryResult = { rows: [], can: {} };

/** The query a block reads: its own, or the query of the page data entry it names (`source`). A block's metadata (the
 *  pack's reason texts, labels) comes from that query's entity. */
export function bindingQuery(props: Record<string, any>, ctx: { doc: { data?: Record<string, { query: string }> } }): string | undefined {
  if (typeof props.source === 'string') return ctx.doc.data?.[props.source]?.query;
  return typeof props.query === 'string' ? props.query : undefined;
}

/** Block data: a page data entry (`source`) or the block's own query (mock API only: synchronous). */
export function bindingResult(props: Record<string, any>, ctx: RenderCtx): QueryResult {
  if (typeof props.source === 'string') return ctx.data[props.source] ?? EMPTY;
  if (props.query && ctx.api.kind !== 'records') {
    const args = bindingArgs(props, ctx);
    return args ? (ctx.api as MockApi).query(props.query, args) : EMPTY;
  }
  return EMPTY;
}

/** A block's query args: its fixed args, its own list controls (`extra`, `withControls`), then the filters narrowing it
 * to the page's record (`filter_from`, G81), which no control replaces. `null` while a narrowing value is empty: the
 * block asks nothing then (never its list unfiltered). Its export asks with the same args. */
export function bindingArgs(props: Record<string, any>, ctx: RenderCtx, extra?: Record<string, string>): Record<string, string> | null {
  const narrow = narrowArgs(props.filter_from, ctx.scope);
  return narrow && { ...withControls(evalArgs(props.args, ctx.scope), extra), ...narrow };
}

/** Block data for any API: synchronous for the mock, fetched (and re-fetched on `extra` or after a command) for
 * the records API. `extra` carries the block's own list controls (search, filters, sort, page); its `filter` is ANDed
 * with a fixed `filter` arg, never put in its place (`withControls`). */
/**
 * k-list-refresh: what a block's data read is keyed on, beside its own inputs: the page-wide tick (a command, a
 * Retry) and the block's own count (a refresh action naming it). Every read of a block's data keys on this, so a
 * refresh reaches whatever reads the block's query.
 */
export function readTick(ctx: Pick<RenderCtx, 'tick' | 'nodeTick'>): string {
  return `${ctx.tick}:${ctx.nodeTick ?? 0}`;
}

export function useBinding(props: Record<string, any>, ctx: RenderCtx, extra?: Record<string, string>, query?: string): { res: QueryResult & { total?: number; more?: boolean }; loading: boolean } {
  const q = query ?? props.query;
  // a query given here (a picker's, an action input's) is another list: the block's own args do not apply to it
  const args = query ? withControls({}, extra) : bindingArgs(props, ctx, extra);
  const live = ctx.api.kind === 'records' && !!q && !(typeof props.source === 'string' && !query) && args !== null;
  const key = JSON.stringify([q, args, readTick(ctx)]);
  const [st, setSt] = useState<{ key: string; res: QueryResult & { total?: number; more?: boolean } } | null>(null);
  useEffect(() => {
    if (!live) return;
    let on = true;
    (ctx.api as RecordsApi)
      .query(q, args!)
      .then((res) => on && setSt({ key, res }))
      // G37: a read that never answers (server unreachable) is an error the block shows with a retry, not loading
      .catch(() => on && setSt({ key, res: { ...EMPTY, error: { code: 'network.unreachable', params: {} } } }));
    return () => {
      on = false;
    };
  }, [live, key]);
  if (!live) {
    const fromPage = typeof props.source === 'string' && !query;
    return { res: !args ? EMPTY : query ? (ctx.api.kind === 'records' ? EMPTY : (ctx.api as MockApi).query(query, args)) : bindingResult(props, ctx), loading: fromPage && !!ctx.pageLoading };
  }
  return { res: st?.res ?? EMPTY, loading: st?.key !== key };
}

type State =
  | { status: 'loading' }
  | { status: 'error'; message: string; retry: () => void }
  | { status: 'update'; doc: UpdateRequiredDoc }
  // p-access-closed-page: the server refused the person (their access is closed): one page that says so, with sign-out
  // only (`endSession`: the document's end-session address, when one was read)
  | { status: 'access_closed'; endSession?: string }
  | { status: 'ready'; doc: ScreenDoc; theme: Record<string, string>; ctx: RenderCtx };

export function useScreenHost(opts: {
  base: string;
  sel: Selection;
  width: number;
  registry: Registry;
  home: string;
  location: { get(): Loc; set(l: Loc): void; subscribe(fn: () => void): () => void; lists?: LocationLists };
  openLink?: (href: string) => void;
}): State & { toast: string | null; toastId: number; loc: Loc } {
  const { base, sel, width, registry, location } = opts;
  const sizeClass = sizeClassFor(width);
  const [loc, setLoc] = useState<Loc>(() => location.get());
  const [tenantData, setTenantData] = useState<TenantData | null>(null);
  const [theme, setTheme] = useState<Record<string, string> | null>(null);
  const [rawdoc, setDoc] = useState<ScreenDoc | UpdateRequiredDoc | null>(null);
  // G-PCM2-DRAWER: the page the document on screen was fetched for. Until the next page's document arrives, the page
  // on screen keeps its own route (`shown`): a route action to another page with the same param name (`id`) must not
  // make the page being left read the next page's args (its drawer re-read the record with the other id: a 404).
  // (rev9 #347) the page of the document really on screen: the joined one, which can still be the page being left while
  // the next document's texts load
  const [rawPage, setDocPage] = useState<string | null>(null);
  const held = useRef<Loc>(loc);
  const [error, setError] = useState<string | null>(null);
  // p-access-closed-page: once a call is refused for a closed access, the app shows only the closed page. It never
  // resets while the page lives, even if the token changes (rev1 kmob #275 NIT): the only way out is its Sign out, which
  // leaves the page; a reopened access is seen at the next opening.
  const [closed, setClosed] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  // one per command result: the same text twice is still two results (the shell's toast stack keys on this)
  const [toastId, setToastId] = useState(0);
  // k-offline-queue: what a send of kept writes did outlives the next page (a form sent goes to its next page, and
  // this toast is all the person gets of it)
  const sentToast = useRef(0);
  const [tick, setTick] = useState(0);
  const [ticks, setTicks] = useState<Record<string, number>>({});
  const [pageState, setPageState] = useState<{ page: string; vals: Record<string, string> }>({ page: '', vals: {} });
  // G37: the shell's Retry fetches the tenant data, document and theme again in place (no page reload: native has none)
  const [attempt, setAttempt] = useState(0);

  useEffect(() => location.subscribe(() => setLoc(location.get())), [location]);
  useEffect(() => {
    // k-ui-refused-read-no-crash: a refused read is asked again (429) and never kept as the data, screen or theme
    readJson(`${base}/data/${sel.tenant}.json`).then(setTenantData, (e) => setError(String(e)));
  }, [base, sel.tenant, attempt]);
  const urlOf = (page: string) => `${base}/docs/${sel.tenant}/${sel.client}/${sel.locale}/${rolesKey(sel.roles)}/${page}/${sizeClass}.json`;
  // fx-scr-landing: the home opens on the page the agency names for the person's sign-up state. Asked once per opening
  // of the home, of the records API, which comes with the tenant data (`landing.api`); `landed`: what the home shows
  const landing = useRef<{ api: Promise<DataApi>; ready(a: DataApi): void; asked: { loc: Loc; page: Promise<string | null> } | null }>(null!);
  if (!landing.current) {
    let ready = (_: DataApi) => {};
    landing.current = { api: new Promise((ok) => (ready = ok)), ready, asked: null };
  }
  const [landed, setLanded] = useState<string | null>(null);
  const [relanded, setRelanded] = useState(0);
  // a home that goes on to another page is another address to read (the fragment is never sent)
  const docUrl = urlOf(loc.page) + (relanded ? `#${relanded}` : '');
  const askLanding = async (waitMs?: number) => {
    const api = await landing.current.api;
    return api.kind === 'records' ? landingPage(() => (api as RecordsApi).landing(), sel.tenant, principalOf(sel.token, sel.roles), { waitMs }) : null;
  };
  useEffect(() => {
    let live = true;
    const asked = loc.page;
    const own = readJson(docUrl);
    const at = landing.current;
    if (asked === opts.home && at.asked?.loc !== loc) at.asked = { loc, page: askLanding() };
    (asked === opts.home ? homeDoc(own, at.asked!.page, (page) => readJson(urlOf(page))).then((h) => (live && setLanded(h.landed), h.doc)) : own)
      .then(
        (d) => {
          if (!live) return;
          setDoc(d);
          setDocPage(asked);
          // only a page opened while that toast still shows keeps it (not one opened much later)
          if (!sentToastKept(sentToast.current, Date.now())) setToast(null);
          sentToast.current = 0;
        },
        (e) => live && setError(String(e)),
      );
    return () => {
      live = false;
    };
  }, [docUrl, attempt]);
  const prefersDark = usePrefersDark();
  const scheme = rawdoc && rawdoc.kind === 'screen' ? resolveScheme(sel.scheme ?? rawdoc.theme.scheme, prefersDark) : null;
  // a size class the theme sets values for has its own file (G-THEME-28): `<scheme>-<density>-<size>`
  const themeRef = rawdoc && rawdoc.kind === 'screen' ? `${scheme}-${sel.density ?? rawdoc.theme.density}${rawdoc.theme.sizes?.includes(sizeClass) ? `-${sizeClass}` : ''}` : null;
  useEffect(() => {
    if (!themeRef) return;
    readJson(`${base}/theme/${sel.tenant}/${themeRef}.json`).then(setTheme, (e) => setError(String(e)));
  }, [base, sel.tenant, themeRef, attempt]);
  // G-PCW-58: a built document leaves its locale's fixed runtime texts to one file (`texts`), read once per locale and
  // joined under the document's own strings; a document without `texts` carries them all
  const textsRef = rawdoc && rawdoc.kind === 'screen' ? rawdoc.texts ?? null : null;
  const [texts, setTexts] = useState<{ ref: string; strings: Record<string, string> } | null>(null);
  useEffect(() => {
    if (!textsRef) return;
    let live = true;
    readJson(`${base}/texts/${sel.tenant}/${textsRef}.json`).then((t) => live && setTexts({ ref: textsRef, strings: t as Record<string, string> }), (e) => live && setError(String(e)));
    return () => {
      live = false;
    };
  }, [base, sel.tenant, textsRef, attempt]);
  // while the next document's texts load (a language change), the last joined document stays on screen, as a document
  // did until the next one arrived
  const lastJoined = useRef<{ doc: typeof rawdoc; page: string | null }>({ doc: null, page: null });
  const { doc: joined, page: docPage } = useMemo(() => {
    const now = rawdoc && rawdoc.kind === 'screen' && rawdoc.texts ? (texts?.ref === rawdoc.texts ? { ...rawdoc, strings: { ...texts.strings, ...rawdoc.strings } } : null) : rawdoc;
    if (now) lastJoined.current = { doc: now, page: rawPage };
    return lastJoined.current;
  }, [rawdoc, rawPage, texts]);
  if (docPage === null || docPage === loc.page) held.current = loc;
  const shown = held.current;

  const api = useMemo<DataApi | null>(
    () =>
      !tenantData
        ? null
        : (tenantData as any).api === 'records'
          ? createRecordsApi(tenantData as any, sel.roles, '', sel.token ?? '', {
              locale: sel.locale,
              onAccessClosed: () => setClosed(true),
              // #268: the live screen changes made for this platform reach the app (the popups' names: web, mobile)
              targets: { platform: registry.platform === 'native' ? 'mobile' : 'web' },
            })
          : createMockApi(tenantData, sel.roles),
    [tenantData, sel.roles.join('+'), sel.token, sel.locale, registry.platform],
  );
  useEffect(() => {
    if (api) landing.current.ready(api);
  }, [api]);
  // a write on the landing page may be the step that ends it: the home then goes on by itself, without a reload.
  // Nothing waits on this answer, so it may be slow: given up after 1.5 s, the person would stay on a step that is done
  const written = useRef(tick);
  useEffect(() => {
    if (written.current === tick) return;
    written.current = tick;
    if (!landed || loc.page !== opts.home) return;
    let live = true;
    void askLanding(60_000).then((page) => {
      if (!live || page === landed) return;
      landing.current.asked = { loc, page: Promise.resolve(page) };
      setRelanded((n) => n + 1);
    });
    return () => {
      live = false;
    };
  }, [tick]);
  // k-push-register: this device, for the person shown; nobody is signed in on a public page (a sign-up)
  usePushDevice(sel.token && api?.kind === 'records' ? (api as RecordsApi) : undefined, `${sel.tenant}/${principalOf(sel.token, sel.roles)}`);
  // k-offline-queue: a write of a form the agency lets wait is kept on the phone without network and sent when it is
  // back (or at the next start); what such a send did is told once, a dropped write with its reason.
  const [flushed, setFlushed] = useState<Flushed | null>(null);
  const outbox = useMemo(
    () =>
      api && api.kind === 'records'
        ? outboxApi(api as RecordsApi, sel.tenant, principalOf(sel.token, sel.roles), {
            idb: globalThis.indexedDB,
            target: typeof window === 'undefined' ? undefined : window,
            networked: () => typeof navigator === 'undefined' || navigator.onLine !== false,
            onFlushed: (f) => setFlushed((was) => mergeFlushed(was, f)),
          })
        : null,
    [api],
  );
  useEffect(() => () => outbox?.dispose(), [outbox]);
  const writer: DataApi | null = outbox?.api ?? api;
  // k-overlay-in-apps: the agency's published screen changes over the compiled page
  const doc = useLiveDoc(joined, api);
  const [pageData, setPageData] = useState<{ key: string; data: Record<string, QueryResult> } | null>(null);
  // The agency's times (k-timezone-badge) from the meta of the first entity the page reads (cached by the records
  // api): every reader of a page gets them, the settings stay closed. Until they come, times show as before.
  const [times, setTimes] = useState<AgencyTimes | null>(null);
  useEffect(() => {
    if (times || !api || api.kind !== 'records' || !doc || doc.kind !== 'screen') return;
    let live = true;
    agencyTimes(api as RecordsApi, tenantData as any, doc.data, doc.root).then((z) => live && z && setTimes(z));
    return () => {
      live = false;
    };
  }, [api, doc, times]);
  const navigate = useCallback((page: string, args: Record<string, string> = {}) => location.set({ page, args }), [location]);

  const ctx = useMemo<RenderCtx | null>(() => {
    if (!api || !doc || doc.kind !== 'screen' || !theme) return null;
    const scope = pageScope(doc, shown.args, api.principal, sel.client);
    const dataKey = JSON.stringify([doc.key, doc.page, shown.args, scope.context, tick]);
    // f-stats-period: a `timeframe@1`'s choice is in the address; its targets' terms join the page state
    const periods = timeframeState(doc.root, shown.args);
    let data: Record<string, QueryResult> = {};
    const pageLoading = api.kind === 'records' && pageData?.key !== dataKey && Object.keys(doc.data).length > 0;
    if (api.kind === 'records') {
      data = pageData?.key === dataKey ? pageData.data : {};
    } else {
      const idle = idleEntries(doc.root, doc.data, shown.args);
      for (const [name, b] of Object.entries(doc.data)) {
        data[name] = idle.has(name) ? EMPTY : (api as MockApi).query(b.query, entryArgs(evalArgs(b.args, scope), periods, name));
      }
    }
    for (const name of Object.keys(doc.data)) scope[name] = data[name]?.rows[0] ?? {};
    const s = (key: string, fallback?: string) => doc.strings[key] ?? fallback ?? key;
    const state = { ...(pageState.page === shown.page ? pageState.vals : {}), ...periods };
    const ctx: RenderCtx = {
      doc: withTimes(doc, times),
      api: writer ?? api,
      tick,
      ticks,
      state,
      setState: (key, value) =>
        setPageState((cur) => {
          const vals = { ...(cur.page === shown.page ? cur.vals : {}) };
          if (value === null || value === '') delete vals[key];
          else vals[key] = value;
          return { page: shown.page, vals };
        }),
      refresh: () => setTick((t) => t + 1),
      data,
      pageLoading,
      scope,
      locale: doc.key.locale,
      memory: listMemory(tabStore(), sel.tenant, principalOf(sel.token, sel.roles), shown.page),
      address: listAddress(location, shown, JSON.stringify([sel.tenant, principalOf(sel.token, sel.roles)])),
      sizeClass,
      theme,
      navigate,
      s,
      render: (node, extra) => renderNode(registry, node, extra ? { ...ctx, scope: { ...ctx.scope, ...extra } } : ctx),
      derive: (patch) => derived(registry, ctx, patch),
      run: (action, extra) => {
        const sc = { ...scope, ...(extra ?? {}) };
        if (action.kind === 'route') return navigate(action.route, evalArgs(action.args, sc));
        if (action.kind === 'link') return opts.openLink?.(action.href);
        // k-list-refresh: only the named blocks read again; what the reader set on them is their own state, kept
        if (action.kind === 'refresh')
          return setTicks((t) => Object.fromEntries([...Object.entries(t), ...action.nodes.map((id) => [id, (t[id] ?? 0) + 1] as const)]));
        // a command with a form (G21): the button opens the form on its route; the form runs the command
        if (action.kind === 'command' && action.form) return navigate(action.form.route, evalArgs(action.form.args, sc));
        if (action.kind === 'command') {
          const done = (res: { ok: true } | { ok: false; error: { code: string; params: Record<string, string> } }) => {
            setToast(res.ok ? s('toast.done') : interpolate(s(`reason.${res.error.code}`), res.error.params));
            setToastId((n) => n + 1);
            setTick((t) => t + 1);
            const os = (action as any).on_success;
            if (res.ok && os && typeof os === 'object') navigate(os.route, evalArgs(os.args, sc));
          };
          const res = (writer ?? api).command(action.command, { ...evalArgs(action.args, sc), ...((extra as any)?.input ?? {}) });
          if (res instanceof Promise) res.then(done);
          else done(res);
        }
      },
    };
    return ctx;
  }, [api, writer, doc, times, theme, shown, sizeClass, registry, tick, ticks, pageData, pageState, location]);
  useEffect(() => {
    if (!flushed || !doc || doc.kind !== 'screen') return;
    const s = (key: string) => doc.strings[key] ?? key;
    setFlushed(null);
    // each dropped write says what it was (the command's label), so the person knows what to enter again
    const labelOf = async (command: string) => {
      const [entity, name] = command.split('.');
      const m = await (api as RecordsApi).meta(entity).catch(() => null);
      return m?.commands?.[name]?.label ?? m?.label ?? command;
    };
    void flushedText(flushed, s, labelOf, interpolate).then((t) => {
      sentToast.current = Date.now();
      setToast(t);
      setToastId((n) => n + 1);
      setTick((n) => n + 1);
    });
  }, [flushed, doc, api]);

  // Page data through the records API: fetched, then the context is rebuilt.
  useEffect(() => {
    if (!api || api.kind !== 'records' || !doc || doc.kind !== 'screen') return;
    const scope = pageScope(doc, shown.args, api.principal, sel.client);
    const key = JSON.stringify([doc.key, doc.page, shown.args, scope.context, tick]);
    let on = true;
    // G9: an entry that waits on a closed drawer is not fetched (`idleEntries`).
    const idle = idleEntries(doc.root, doc.data, shown.args);
    const periods = timeframeState(doc.root, shown.args);
    Promise.all(Object.entries(doc.data).map(async ([n, b]) => [n, idle.has(n) ? EMPTY : await api.query(b.query, entryArgs(evalArgs(b.args, scope), periods, n))] as const)).then(
      (es) => on && setPageData({ key, data: Object.fromEntries(es) }),
    );
    return () => {
      on = false;
    };
  }, [api, doc, shown, tick]);

  if (closed) return { status: 'access_closed', endSession: rawdoc && rawdoc.kind === 'screen' ? rawdoc.nav.sign_out?.end_session : undefined, toast: null, toastId, loc };
  if (error) return { status: 'error', message: error, retry: () => (setError(null), setAttempt((a) => a + 1)), toast, toastId, loc };
  if (doc && doc.kind === 'update_required') return { status: 'update', doc, toast, toastId, loc };
  if (!ctx || !doc || doc.kind !== 'screen' || !theme) return { status: 'loading', toast, toastId, loc };
  // test hook: which document is on screen (key, fallbacks), read by the Playwright specs
  (globalThis as any).__s4 = { key: doc.key, page: doc.page, fallbacks: doc.fallbacks };
  return { status: 'ready', doc, theme, ctx, toast, toastId, loc };
}

export function hashLocation(home: string) {
  return {
    get: () => parseHash(globalThis.location?.hash ?? '', home),
    set: (l: Loc) => {
      globalThis.location.hash = toHash(l.page, l.args);
    },
    subscribe: (fn: () => void) => {
      globalThis.addEventListener?.('hashchange', fn);
      return () => globalThis.removeEventListener?.('hashchange', fn);
    },
    lists: {
      get: (owner: string) => withTyped(splitLists(new URLSearchParams(/^#\/[^?]+\?(.*)$/.exec(globalThis.location?.hash ?? '')?.[1] ?? '')).lists, globalThis.history?.state, owner),
      replace: (l: Loc, lists: AddressLists, owner: string) => {
        const { location: at, history } = globalThis;
        const params = [...Object.entries(l.args), ...listParams(lists)];
        const hash = `#/${l.page}${params.length ? `?${new URLSearchParams(params)}` : ''}`;
        try {
          history.replaceState(typedState(history.state, lists, owner), '', `${at.pathname}${at.search}${hash}`);
        } catch {
          // the browser limits how often a page may change its address: the next change writes it
        }
      },
    },
  };
}

export function memoryLocation(home: string) {
  let cur: Loc = { page: home, args: {} };
  const subs = new Set<() => void>();
  return {
    get: () => cur,
    set: (l: Loc) => {
      cur = l;
      subs.forEach((f) => f());
    },
    subscribe: (fn: () => void) => {
      subs.add(fn);
      return () => subs.delete(fn);
    },
  };
}

/** The URL names the tenant and the role set: renderer code knows no agency and no role (rule H1). It never
 *  carries the bearer token (GA25: no token in URLs, which servers, proxies and the browser history keep) nor
 *  the API's address: the API is always the page's own origin. */
export function readSelection(search: string): Selection {
  const p = new URLSearchParams(search);
  return {
    tenant: p.get('tenant') ?? '',
    roles: (p.get('roles') ?? '').split('+').filter(Boolean),
    client: p.get('client') ?? 'web-1',
    locale: p.get('locale') ?? 'en',
    scheme: p.get('scheme') ?? undefined,
    density: p.get('density') ?? undefined,
  };
}

/** Where the bearer token is kept for the tab's life (never in localStorage: it ends with the tab). */
export const TOKEN_KEY = 's4.token';

/**
 * The bearer token of this tab. A sign-in hands it over in the URL fragment (`#token=<t>`, optionally
 * `&to=<route>`: the hash route to open), which never reaches a server; it is kept in sessionStorage and removed from
 * the address bar at once (history.replaceState), so it is in no history entry, bookmark or shared link. Later loads
 * read it from sessionStorage. `links: false` takes no token from a link (GA22: a link is not tied to a sign-in this
 * tab started).
 */
export function takeToken(w: { location: Location; history: History; sessionStorage: Storage }, opts: { links?: boolean } = {}): string | undefined {
  const link = readLink(w.location.hash);
  if (link) {
    // Whatever the fragment holds, it leaves the address bar first: a malformed one (an undecodable escape) is
    // dropped, never left in the URL or the history.
    w.history.replaceState(null, '', `${w.location.pathname}${w.location.search}${link.route ? `#${link.route}` : ''}`);
    // links off (`links: false`, the web app without a testkit server): the fragment still leaves the address, and
    // the tab keeps the token it already had, never the link's
    if (opts.links === false) return stored(w);
    if (!link.token) return undefined;
    try {
      w.sessionStorage.setItem(TOKEN_KEY, link.token);
    } catch {
      // storage refused (a private window): the token lives in this page only
    }
    return link.token;
  }
  return stored(w);
}

/** A sign-in link's fragment (`#token=<t>&to=<route>`), decoded (null: an undecodable part); none: not a link. */
export function readLink(hash: string): { token: string | null; route: string | null } | undefined {
  const m = /^#token=([^&]*)(?:&to=(.*))?$/.exec(hash);
  if (!m) return undefined;
  const decode = (s: string) => {
    try {
      return decodeURIComponent(s);
    } catch {
      return null;
    }
  };
  return { token: decode(m[1]), route: m[2] ? decode(m[2]) : null };
}

function stored(w: { sessionStorage: Storage }): string | undefined {
  try {
    return w.sessionStorage.getItem(TOKEN_KEY) ?? undefined;
  } catch {
    return undefined;
  }
}

/**
 * G105: sign out of this tab. The token (and any other `keys` the app keeps for the tab) is forgotten first, so nothing
 * signed in is left even if the next page never loads; then the identity provider's end-session URL is opened (it ends
 * the provider's own session and sends the person back to sign in), or, without one, the app's start page.
 */
export function signOut(w: { sessionStorage: Pick<Storage, 'removeItem'>; location: { pathname: string; assign(url: string): void } }, endSession?: string, keys: readonly string[] = [], start?: string): void {
  setReportSink(null); // k-client-diagnostics: no report leaves with the API of who signed out (rev6 kmob #265 NIT 3)
  forgetLanding();
  void forgetDevice(); // k-push-register: no message of who signed out reaches this device
  void forgetOffline(); // k-offline-queue: no write of who signed out waits on the phone
  forgetRemembered(w.sessionStorage);
  for (const k of [TOKEN_KEY, ...keys]) {
    try {
      w.sessionStorage.removeItem(k);
    } catch {
      // storage refused (a private window): the token lived in the page only, and the page is left below
    }
  }
  w.location.assign(endSession ?? start ?? w.location.pathname);
}

/** G-PCC-SIGNOUT: the query mark of the app's own signed-out page. */
export const SIGNED_OUT = 'signed_out';

/**
 * G-PCC-SIGNOUT: the app's signed-out page, where a sign-out with no end-session URL lands: this app's path with the
 * tenant, client and locale it showed (so the page keeps the agency's look and language) and the signed-out mark;
 * never the roles nor the token (GA25), and no route.
 */
export function signedOutAddress(pathname: string, sel: Pick<Selection, 'tenant' | 'client' | 'locale'>): string {
  const p = new URLSearchParams();
  if (sel.tenant) p.set('tenant', sel.tenant);
  p.set('client', sel.client);
  p.set('locale', sel.locale);
  p.set(SIGNED_OUT, '1');
  return `${pathname}?${p.toString()}`;
}

/** G-PCC-SIGNOUT (rev8 #134): where the tab keeps the way back to the app for its signed-out page: the tenant and the
 *  roles it showed. In this tab's sessionStorage only, never in the address; read for the same tenant only. */
export const WAY_BACK_KEY = 's4.way_back';

/** Keeps the way back before a sign-out (storage refused: the page then offers the address without roles). */
export function keepWayBack(store: Pick<Storage, 'setItem'>, sel: Pick<Selection, 'tenant' | 'roles'>): void {
  try {
    store.setItem(WAY_BACK_KEY, JSON.stringify({ tenant: sel.tenant, roles: sel.roles }));
  } catch {
    // storage refused: the way back has no roles
  }
}

/** The roles of the way back kept for `tenant` (another tenant, nothing kept, or unreadable: none). */
export function wayBackRoles(store: Pick<Storage, 'getItem'>, tenant: string): string[] {
  try {
    const j = JSON.parse(store.getItem(WAY_BACK_KEY) ?? 'null');
    return j && j.tenant === tenant && Array.isArray(j.roles) ? j.roles.filter((r: unknown) => typeof r === 'string' && r) : [];
  } catch {
    return [];
  }
}

/** G-PCC-SIGNOUT: the address the signed-out page's "Sign in again" opens: the same without the mark, with the roles
 *  of the way back (rev8 #134: without them there is no document to open). */
export function signInAgainAddress(pathname: string, search: string, roles: readonly string[] = []): string {
  const p = new URLSearchParams(search);
  p.delete(SIGNED_OUT);
  // the roles joined by `+`, which the address carries as `%2B`: a plain `+` in a query reads as a space (rev8 #137)
  if (roles.length) p.set('roles', roles.join('+'));
  const q = p.toString();
  return `${pathname}${q ? `?${q}` : ''}`;
}

/** G-PCC-SIGNOUT: whether the address is the signed-out page. */
export function isSignedOut(search: string): boolean {
  return new URLSearchParams(search).get(SIGNED_OUT) === '1';
}

export const Frag = Fragment;

/** G-PCL-16: the wording of the list that opened the drawer around a block (its entity and `option_labels`). */
type Wording = { entity: string; labels: ValueWording };
const WordingContext = createContext<Wording | null>(null);

/** The opener's wording for a drawer region (`openerWording`), its query read as the entity it lists; null when none. */
export function drawerWording(ctx: RenderCtx, openOn: string): Wording | null {
  const w = openerWording(ctx.doc.root, openOn);
  const queries = (ctx.api as { queries?: Record<string, { entity?: string }> }).queries;
  // every opener lists the same entity, else the drawer keeps the entity's own labels
  const entities = new Set((w?.queries ?? []).map((q) => queries?.[q]?.entity));
  const entity = entities.size === 1 ? [...entities][0] : undefined;
  return w && entity ? { entity, labels: w.labels } : null;
}

/** A drawer's body, worded as the list that opened it (G-PCL-16); the body alone when that list words nothing. */
export function WordedBy({ wording, children }: { wording: Wording | null; children: ReactNode }) {
  return wording ? createElement(WordingContext.Provider, { value: wording }, children) : createElement(Fragment, null, children);
}

/** An entity's metadata as the enclosing drawer's opener words its values: relabelled when the entity is the one the
 *  opening list shows, unchanged otherwise (another entity, or no drawer). */
export function useWordedMeta(meta: EntityMeta | null, entity: string | undefined): EntityMeta | null {
  const w = useContext(WordingContext);
  return useMemo(() => (w && entity && w.entity === entity ? relabelMeta(meta, w.labels) : meta), [meta, w, entity]);
}

/**
 * The page scope a document's bindings and query args read: the route's args (`params`), the reader (`principal`),
 * the client (`client.id`) and the shell's context (`context.mode`, k-query-context-args: the mode the shell's mode
 * switch marks current, '' without one). The mode is part of the page's data key: a reader who changes the mode and
 * comes back before the other page's data arrived must not see the data of the mode before.
 */
function pageScope(doc: ScreenDoc, params: Record<string, string>, principal: unknown, client: string): Record<string, unknown> {
  const base: Record<string, unknown> = { params, principal, client: { id: client } };
  return { ...base, context: { mode: contextMode(doc.nav as any, doc.route, base) } };
}
