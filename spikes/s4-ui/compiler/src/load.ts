import { readFileSync, readdirSync, existsSync, realpathSync, statSync } from 'node:fs';
import { isAbsolute, join, sep } from 'node:path';
import { parse } from 'yaml';
import { MINUTES_WIDGET, type CallInput, type CheckTone, type ClientManifest, type ReasonCode } from '@s4/schema';
import type { CedarFixture } from '@s4/runtime';
import { decimalScale } from '@s4/runtime';
import { patchNavigation, patchScreens } from './overlay.ts';

export const FIXTURES = new URL('../../fixtures/', import.meta.url).pathname;

const y = (p: string) => parse(readFileSync(p, 'utf8'), { merge: true });
const j = (p: string) => JSON.parse(readFileSync(p, 'utf8'));

export type Core = {
  tokens: any;
  resolver: any;
  blocks: Record<string, { downgrade?: string; two_dimensional?: boolean; bound_to_targets?: boolean; silent?: boolean }>;
  clients: ClientManifest[];
  entities: Record<string, Record<string, { type: string; options?: string[] }>>;
  presets: Record<string, any>;
  i18n: Record<string, Record<string, string>>;
  /** Record contracts read from the pack blueprints (generic records API): one source with the kernel. */
  records: Record<string, RecordContract>;
  /** Module manifests read from the packs (`packs/<pack>/modules/*.yaml`): one source with the kernel. */
  modules: Record<string, ModuleDecl>;
  /** Module routes a screen may post to: `fixtures/core/calls.yaml` joined with the routes manifest. */
  calls: Record<string, CallDecl>;
};

/**
 * A module route a page may name: every write the kernel's routes manifest (`crates/server/routes.yaml`) gives an
 * `input:`, and the routes `fixtures/core/calls.yaml` names. Action, entity and input are the manifest's; what a screen
 * adds is in `calls.yaml`, matched by method and path. `declared: false` when the manifest has no such route (the
 * validator refuses it and the compiler never sends it). A call is offered to nobody by being here: the tenant lists
 * the ones it uses and Cedar decides per role.
 */
export type CallDecl = { method: string; path: string; input: CallInput[]; at: Record<string, string>; preview: boolean; affects?: string; conflicts?: string; checks?: Record<string, CheckTone>; generated?: true; action: string | null; entity: string | null; declared: boolean };

/** The kernel's route registry: every route the server mounts, with the action and entity it needs. */
export const ROUTES = new URL('../../../../crates/server/routes.yaml', import.meta.url).pathname;

export function loadCalls(file = join(FIXTURES, 'core', 'calls.yaml'), routes = ROUTES): Record<string, CallDecl> {
  const decls: Record<string, any> = existsSync(file) ? (y(file) ?? {}) : {};
  const reg: any[] = existsSync(routes) ? (y(routes)?.routes ?? []) : [];
  const out: Record<string, CallDecl> = {};
  const add = (id: string, decl: any, r: any) => {
    const d = { ...decl, input: callInputs(id, decl, r?.input) };
    // a time of day is an int the route reads (G-PCW-36): any other widget, or one on another type, is refused here
    for (const i of d.input ?? []) if (i.widget !== undefined && (i.widget !== MINUTES_WIDGET || i.type !== 'int')) throw new Error(`calls.yaml ${id}.${i.name}: widget ${i.widget} is for an int input only (minutes)`);
    out[id] = { method: String(d.method), path: String(d.path), input: d.input, at: d.at ?? {}, preview: r?.preview === true, ...(d.affects ? { affects: String(d.affects) } : {}), ...(d.conflicts ? { conflicts: String(d.conflicts) } : {}), ...(d.checks ? { checks: d.checks } : {}), action: r?.action ?? r?.command ?? null, entity: r?.entity ?? null, declared: !!r && !!(r.action ?? r.command) && !!r.entity };
  };
  for (const [id, d] of Object.entries(decls)) add(id, d, reg.find((x) => x.method === d.method && x.path === d.path));
  // every other write the manifest gives an input is a call too, by the name its path makes
  const named = new Set(Object.values(decls).map((d) => `${d.method} ${d.path}`));
  for (const r of reg) {
    if (r.method === 'GET' || !Array.isArray(r.input) || named.has(`${r.method} ${r.path}`)) continue;
    const id = callName(r.path);
    // a name already taken is no call (test/unit/calls.test.ts is red until `calls.yaml` names the route): no page breaks
    // for a route added on the server, and none stands in for another
    if (Object.hasOwn(out, id)) continue;
    add(id, { method: r.method, path: r.path }, r);
    out[id].generated = true;
  }
  return out;
}

/** The name of a route's call when `calls.yaml` gives none: the first word of its path, then the others
 * (`/v1/series/{id}/extend`: `series.extend`; `/v1/periods`: `periods.create`). */
export function callName(path: string): string {
  const [first, ...rest] = path.split('/').slice(2).filter((p) => !p.startsWith('{')).map((p) => p.replaceAll('-', '_'));
  return `${first}.${rest.join('_') || 'create'}`;
}

/** What a screen may say of an input its route declares: how it is drawn and asked for, never what it is. */
const DRAWN = ['only_if', 'widget', 'under', 'expected'] as const;

/** A call's inputs. The route's own (`input:` in the routes manifest) give each name, type, options and what is
 * required; `calls.yaml` picks the ones a form shows, in order (all of them when it lists none), says how each is drawn,
 * and may only ask for more: an input the route does not take, another type, an option it does not have or a required
 * input left out (but those the block sends itself, `sent`) is refused. A route without `input:` is described there. */
export function callInputs(id: string, d: any, route: any[] | undefined): CallInput[] {
  const refuse = (what: string): never => { throw new Error(`calls.yaml ${id}: ${what}`); };
  if (!route) return d.input ?? [];
  const listed: any[] = (d.input ?? route.map((r) => r.name)).map((i: any) => (typeof i === 'string' ? { name: i } : i));
  for (const r of route) if (r.required && !listed.some((i) => i.name === r.name) && !(d.sent ?? []).includes(r.name)) refuse(`the route requires ${r.name}`);
  return listed.map((i) => {
    const r = route.find((x) => x.name === i.name) ?? refuse(`the route takes no input ${i.name}`);
    const options: string[] | undefined = i.options ?? r.options;
    // a text the route checks itself may be asked for as a choice: a type is never changed otherwise
    const type = r.type === 'text' && i.options ? 'choice' : r.type;
    if (i.type !== undefined && i.type !== type) refuse(`${i.name} is ${r.type} in its route`);
    if (r.options && options?.some((o) => !r.options.includes(o))) refuse(`${i.name} has an option its route does not take`);
    if (r.required && i.required === false) refuse(`the route requires ${i.name}`);
    const drawn = Object.fromEntries(DRAWN.flatMap((k) => { const v = i[k] ?? (k === 'only_if' ? r[k] : undefined); return v === undefined ? [] : [[k, v]]; }));
    return { name: r.name, type, ...(r.required || i.required ? { required: true } : {}), ...(options ? { options } : {}), ...drawn } as CallInput;
  });
}

/** A blueprint field as far as lists care: its type, closed list, nullability and reference target. */
/** `scale`: a `decimal` field's declared decimals (`rules.scale`; x-decimal-ui), null for any other field. */
/** `list`: a list of references (G79: a json field with `ref` and `rules.multiple`): its picker chooses several. */
/** `depends`: the record's own fields its source's list depends on (ADR 035), when it has a source with any. */
export type RecordField = { options: string[]; type: string; nullable: boolean; ref: string | null; scale?: number | null; list?: boolean; depends?: string[] };

/** What disappears for a tenant when a module is off: its entities (their queries and commands) and its blocks. */
export type ModuleDecl = { id: string; entities: string[]; blocks: string[] };

export function loadModules(dir = PACKS): Record<string, ModuleDecl> {
  const out: Record<string, ModuleDecl> = {};
  if (!existsSync(dir)) return out;
  for (const pack of readdirSync(dir).sort()) {
    const mdir = join(dir, pack, 'modules');
    if (!existsSync(mdir)) continue;
    for (const f of readdirSync(mdir).sort()) {
      if (!f.endsWith('.yaml')) continue;
      const m = y(join(mdir, f));
      out[m.id] = { id: m.id, entities: m.provides?.entities ?? [], blocks: m.provides?.blocks ?? [] };
    }
  }
  return out;
}

/** What the kernel's generic records edge accepts for an entity, straight from its blueprint. */
export type RecordContract = {
  served: boolean;
  fields: Record<string, RecordField>;
  /** Read-model columns (labels, computed, counts): readable, never written. */
  read: string[];
  /** Placeholders of the display template (what a picker shows for a record). */
  display: string[];
  create: string[] | null;
  update: string[] | null;
  /** What the record's own person may always change themself (G89), empty when none: `access.self_update.fields`
   *  without its `until` ones, theirs for a while only and told by another flag of the row (`_can.self_answers`). */
  self_update: string[];
  /** Those `until` fields: the person's until the row holds the value that closes them. */
  self_answers: string[];
  /** Contacts its own person proves with a code (`unique_contacts`): each field and the column holding its proof. */
  contacts?: Record<string, string>;
  /** Blueprint commands: the fields each sets and its declared inputs (what a command form may lay out); each
   *  input's type, and the target of the reference field its `set` writes it to (G-PCW-50: asked with a picker). */
  /** `refs`: the target entity of each input set as is into a reference field, `refFields` that field; `fixed` the
   *  fields the command sets to a quoted literal text, whatever the input. */
  commands: Record<string, { fields: string[]; inputs: string[]; types: Record<string, string>; refs: Record<string, string>; refFields: Record<string, string>; fixed: string[] }>;
  /** What a form must ask for: the fields a create cannot do without (no null, no default), the fields a form rule may
   *  require (ADR 033), and per command the inputs it needs or may require. */
  needs: { create: string[]; ruled: string[]; commands: Record<string, string[]> };
  /** Fields whose visibility a form rule decides (ADR 033): a form's own `show_if` on one is refused. */
  ruled: string[];
  states: string[];
  status_field: string | null;
  list: { search: string[]; filter: string[]; sort: string[] };
  /** Filter operators per field, generated by the kernel (`packs/<pack>/generated/filter-operators.json`): the
   * kernel's own rule, never re-derived here. */
  operators: Record<string, string[]>;
  /** Fields it looks up in another record (`read_model.lookups`). */
  looked: string[];
  /** The figures the pack declares for it (`metrics.yaml`): what each measures (`share`, `sum`, ...) and the fields it
   *  may be cut by. */
  metrics: Record<string, { measure: string; by: string[] }>;
};

/** The repository's packs (blueprints live in `packs/<pack>/blueprints/*.yaml`). */
export const PACKS = new URL('../../../../packs/', import.meta.url).pathname;

/** The reference target of each input a command's `set` writes as is to a reference field (`field: inputs.<name>`). */
function inputRefs(b: any, c: any): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [field, src] of Object.entries<any>(c.set ?? {})) {
    const m = /^inputs\.([a-z0-9_]+)$/.exec(String(src).trim());
    const ref = (b.fields ?? []).find((f: any) => f.name === field)?.ref;
    if (m && ref) out[m[1]] = String(ref);
  }
  return out;
}

/** The reference field each input a command's `set` writes as is (`field: inputs.<name>`) is set into. */
function inputRefFields(b: any, c: any): Record<string, string> {
  const out: Record<string, string> = {};
  for (const [field, src] of Object.entries<any>(c.set ?? {})) {
    const m = /^inputs\.([a-z0-9_]+)$/.exec(String(src).trim());
    if (m && (b.fields ?? []).find((f: any) => f.name === field)?.ref) out[m[1]] = field;
  }
  return out;
}

/** See `RecordContract.needs`. */
export function needsOf(b: any): RecordContract['needs'] {
  const required = (rules: any[] | undefined): string[] => (rules ?? []).flatMap((r) => (r.required === undefined ? [] : (r.fields ?? [])));
  const cannotBeEmpty = (b.fields ?? []).filter((f: any) => f.nullable !== true && f.default === undefined).map((f: any) => f.name);
  return {
    create: cannotBeEmpty.filter((f: string) => (b.create?.fields ?? []).includes(f)),
    ruled: required(b.form_rules),
    commands: Object.fromEntries(
      Object.entries<any>(b.commands ?? {}).map(([n, c]) => [n, [...(c.inputs ?? []).filter((i: any) => i.required === true || i.required_when !== undefined).map((i: any) => i.name), ...required(c.form_rules)]]),
    ),
  };
}

export function loadRecordContracts(dir = PACKS): Record<string, RecordContract> {
  const out: Record<string, RecordContract> = {};
  if (!existsSync(dir)) return out;
  for (const pack of readdirSync(dir).sort()) {
    const bdir = join(dir, pack, 'blueprints');
    if (!existsSync(bdir)) continue;
    const opsFile = join(dir, pack, 'generated', 'filter-operators.json');
    const ops: Record<string, Record<string, string[]>> = existsSync(opsFile) ? j(opsFile) : {};
    const metricsFile = join(dir, pack, 'metrics.yaml');
    const metrics: any[] = existsSync(metricsFile) ? (y(metricsFile).metrics ?? []) : [];
    for (const f of readdirSync(bdir).sort()) {
      if (!f.endsWith('.yaml')) continue;
      const b = y(join(bdir, f));
      out[b.entity] = {
        served: b.generic_api === true,
        fields: Object.fromEntries((b.fields ?? []).map((x: any) => [x.name, { options: x.rules?.options ?? [], type: String(x.type), nullable: x.nullable === true, ref: x.ref ?? null, scale: x.type === 'decimal' ? decimalScale(x.rules) : null, ...(x.ref && x.type === 'json' && x.rules?.multiple ? { list: true } : {}), ...(x.source?.depends?.length ? { depends: x.source.depends.map((d: any) => String(d.on)) } : {}) }])),
        read: ['labels', 'computed', 'counts', 'lookups'].flatMap((k) => (b.read_model?.[k] ?? []).map((x: any) => x.name))
          // List labels (G-PCA-6), ratios and ages read as counts (G-PCA2-1), and fills (a matching status, ADR 022),
          // read under the reader's view like the counts they grade.
          .concat(['list_labels', 'ratios', 'ages', 'fills'].flatMap((k) => (b.read_model?.[k] ?? []).map((x: any) => x.name))),
        display: [...String(b.display ?? '').matchAll(/\{([a-z0-9_]+)\}/g)].map((m) => m[1]),
        create: b.create?.fields ?? null,
        update: b.update?.fields ?? null,
        self_update: (b.access?.self_update?.fields ?? []).filter((f: string) => !b.access.self_update.until?.fields?.includes(f)),
        self_answers: b.access?.self_update?.until?.fields ?? [],
        contacts: Object.fromEntries(Object.keys(b.unique_contacts?.fields ?? {}).flatMap((k) => (b.unique_contacts.proven?.[k] ? [[k, String(b.unique_contacts.proven[k])]] : []))),
        commands: Object.fromEntries(Object.entries<any>(b.commands ?? {}).map(([n, c]) => [n, { fields: c.fields ?? [], inputs: (c.inputs ?? []).map((i: any) => i.name), types: Object.fromEntries((c.inputs ?? []).map((i: any) => [i.name, String(i.type)])), refs: inputRefs(b, c), refFields: inputRefFields(b, c), fixed: Object.entries<any>(c.set ?? {}).filter(([, v]) => typeof v === 'string' && /^'.*'$/.test(v.trim())).map(([f]) => f) }])),
        needs: needsOf(b),
        ruled: (b.form_rules ?? []).flatMap((r: any) => (r.visible === undefined ? [] : (r.fields ?? []))),
        states: (b.lifecycle?.states ?? []).map((st: any) => st.id),
        status_field: b.lifecycle?.field ?? null,
        list: { search: b.list?.search ?? [], filter: b.list?.filter ?? [], sort: b.list?.sort ?? [] },
        operators: ops[b.entity] ?? {},
        looked: (b.read_model?.lookups ?? []).map((x: any) => String(x.name)),
        metrics: Object.fromEntries(metrics.filter((m) => m.entity === b.entity).map((m) => [m.id, { measure: String(m.measure), by: m.by ?? [] }])),
      };
      // The kernel's own last-change time, on every record it serves (G-PCB-2: a detail's system section).
      out[b.entity].read.push('updated_at');
    }
  }
  return out;
}

/** Raw (unvalidated) tenant config files, as authored. */
export type TenantFiles = {
  tenant: any;
  theme: any;
  /** The pack's theme (`packs/<pack>/ui/theme.yaml`) when the tenant names a pack that declares one. */
  packTheme: any | null;
  /** The pack `packTheme` was read from: `theme_pack` when the tenant names one, else the blueprint pack (or null). */
  packThemeId: string | null;
  /** The pack the tenant names, whether a pack root holds it, and which root (an external one or the kernel's). */
  pack: { id: string; exists: boolean; root?: string } | null;
  /** The `theme_pack` the tenant names when it is another pack than `pack`, and its root (G-PCB-12: its media are
   *  copied too); null otherwise. */
  themePack: { id: string; root: string } | null;
  navigation: any;
  screens: any;
  pages: Record<string, any>;
  i18n: Record<string, Record<string, string>>;
  cedar: CedarFixture;
  data: Record<string, Record<string, unknown>[]>;
};

export function loadCore(dir = join(FIXTURES, 'core')): Core {
  return {
    tokens: j(join(dir, 'tokens.core.tokens.json')),
    resolver: j(join(dir, 'tokens.resolver.json')),
    blocks: y(join(dir, 'blocks.yaml')),
    clients: y(join(dir, 'clients.yaml')),
    entities: y(join(dir, 'entities.yaml')),
    presets: y(join(dir, 'presets.yaml')),
    i18n: { en: y(join(dir, 'i18n.en.yaml')), fr: y(join(dir, 'i18n.fr.yaml')) },
    records: loadRecordContracts(),
    modules: loadModules(),
    calls: loadCalls(join(dir, 'calls.yaml')),
  };
}

// ---------------- pack roots
//
// A pack is a folder `<root>/<pack id>/` under one of the pack roots: the kernel's `packs/` and any external
// directory (a customer's own pack repository), searched in order. Every file read from a pack goes through
// `packFile`: the pack id and each path segment are plain names, and the file's real path (symlinks resolved)
// must stay inside the root's real path, so nothing outside the root is read, whatever a symlink in the pack says.

/** The default pack roots: the repository's packs only. */
export const DEFAULT_PACK_ROOTS: readonly string[] = [PACKS];

/** A pack could not be read as config: what is wrong, as reason codes (the build stops on them). */
export class PackResolveError extends Error {
  constructor(readonly reasons: ReasonCode[]) {
    super(reasons.map((r) => `${r.code} ${JSON.stringify(r.params)}`).join('; '));
    this.name = 'PackResolveError';
  }
}

const PACK_ID = /^[a-z][a-z0-9_-]*$/;
const SEGMENT = /^[A-Za-z0-9_][A-Za-z0-9_.-]*$/;

/** Whether `p` is `root` or inside it (both real paths). */
function inside(root: string, p: string): boolean {
  return p === root || p.startsWith(root.endsWith(sep) ? root : root + sep);
}

/**
 * The real path of `<root>/<pack>/<rel...>`, or null when it does not exist. Throws `ui.pack.path_escape` for a pack
 * id or segment that is not a plain name, a relative root, or a path whose real location is outside the root.
 */
export function packFile(root: string, pack: string, ...rel: string[]): string | null {
  const escape = (path: string) => new PackResolveError([{ code: 'ui.pack.path_escape', params: { pack, path } }]);
  if (!isAbsolute(root)) throw escape(root);
  if (!PACK_ID.test(pack)) throw escape(pack);
  for (const r of rel) if (!SEGMENT.test(r) || r === '.' || r === '..' || r.includes('..')) throw escape(rel.join('/'));
  let realRoot: string;
  try {
    realRoot = realpathSync(root);
  } catch {
    return null;
  }
  const candidate = join(realRoot, pack, ...rel);
  if (!existsSync(candidate)) return null;
  const real = realpathSync(candidate);
  if (!inside(realRoot, real) || real === realRoot) throw escape([pack, ...rel].join('/'));
  return real;
}

/** The first root holding the pack (a directory inside that root), or null. */
export function findPack(pack: string, roots: readonly string[] = DEFAULT_PACK_ROOTS): { root: string; dir: string } | null {
  for (const root of roots) {
    const dir = packFile(root, pack);
    if (dir && statSync(dir).isDirectory()) return { root, dir };
  }
  return null;
}

/** A YAML file of a pack (under the root that holds it), or null when the pack has none. */
function packYaml(found: { root: string } | null, pack: string, ...rel: string[]): any | null {
  if (!found) return null;
  const f = packFile(found.root, pack, ...rel);
  return f && statSync(f).isFile() ? y(f) : null;
}

/** A tenant file that names `base: pack`, resolved against the pack's base file; any other file as it is. */
function resolved(raw: any, base: any | null, what: 'navigation' | 'screens', pack: string | null, errors: ReasonCode[]): any {
  if (!raw || typeof raw !== 'object' || raw.base === undefined) return raw;
  if (raw.base !== 'pack' || !base) {
    errors.push({ code: 'ui.pack.no_base', params: { file: `${what}.yaml`, pack: pack ?? '' } });
    return raw;
  }
  return what === 'navigation' ? patchNavigation(base, raw, errors) : patchScreens(base, raw, errors);
}

/**
 * The pack a tenant takes its theme from: `theme_pack` when set (a plain name, found in the same roots through
 * `packFile`, or `ui.pack.unknown` with `key: theme_pack`; one without `ui/theme.yaml` is `ui.pack.no_theme`), else the
 * blueprint pack. A name that is not plain throws `ui.pack.path_escape` like any other pack path.
 */
function themePack(tenant: any, packId: string | null, found: { root: string } | null, roots: readonly string[], errors: ReasonCode[]): { id: string; found: { root: string } | null; named: boolean } | null {
  if (!Object.hasOwn(tenant, 'theme_pack')) return packId ? { id: packId, found, named: false } : null;
  const id = String(tenant.theme_pack);
  const hit = findPack(id, roots);
  if (!hit) errors.push({ code: 'ui.pack.unknown', params: { pack: id, key: 'theme_pack' } });
  return { id, found: hit, named: true };
}

export function loadTenant(name: string, dir = join(FIXTURES, 'tenants', name), roots: readonly string[] = DEFAULT_PACK_ROOTS): TenantFiles {
  const pages: Record<string, any> = {};
  for (const f of readdirSync(join(dir, 'pages')).sort()) {
    const p = y(join(dir, 'pages', f));
    pages[p.id] = p;
  }
  const tenant = y(join(dir, 'tenant.yaml'));
  const i18n: Record<string, Record<string, string>> = {};
  for (const l of tenant.locales) {
    const f = join(dir, `i18n.${l}.yaml`);
    i18n[l] = existsSync(f) ? y(f) : {};
  }
  const packId = typeof tenant.pack === 'string' && PACK_ID.test(tenant.pack) ? tenant.pack : null;
  const found = packId ? findPack(packId, roots) : null;
  const errors: ReasonCode[] = [];
  const navigation = resolved(y(join(dir, 'navigation.yaml')), packId ? packYaml(found, packId, 'ui', 'navigation.yaml') : null, 'navigation', packId, errors);
  const screens = resolved(y(join(dir, 'screens.yaml')), packId ? packYaml(found, packId, 'ui', 'routes.yaml') : null, 'screens', packId, errors);
  // the theme's pack: `theme_pack` when the tenant names one (same roots, same path guard), else the blueprint pack
  const theme = themePack(tenant, packId, found, roots, errors);
  // read through `packFile` like every pack file: a `ui/` or `theme.yaml` symlinked out of the root is a path escape
  const packTheme = theme ? packYaml(theme.found, theme.id, 'ui', 'theme.yaml') : null;
  // a named theme pack must have a theme: never a silent fall back to the core defaults
  if (theme?.named && theme.found && packTheme === null) errors.push({ code: 'ui.pack.no_theme', params: { pack: theme.id, key: 'theme_pack' } });
  if (errors.length) throw new PackResolveError(errors);
  return {
    tenant,
    theme: y(join(dir, 'theme.overlay.yaml')),
    packTheme,
    packThemeId: packTheme === null ? null : theme!.id,
    pack: packId ? { id: packId, exists: !!found, ...(found ? { root: found.root } : {}) } : null,
    themePack: theme?.named && theme.found && theme.id !== packId ? { id: theme.id, root: theme.found.root } : null,
    navigation,
    screens,
    pages,
    i18n,
    cedar: y(join(dir, 'cedar.yaml')),
    data: y(join(dir, 'data.yaml')),
  };
}

/** The tenants of a directory (one folder each): the fixtures' own unless another directory is given. */
export function listTenants(dir = join(FIXTURES, 'tenants')): string[] {
  return readdirSync(dir, { withFileTypes: true })
    .filter((e) => e.isDirectory())
    .map((e) => e.name)
    .sort();
}

export function loadYaml(p: string): any {
  return y(p);
}
