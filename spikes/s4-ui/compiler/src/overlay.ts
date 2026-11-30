// Preset expansion + overlay patch by node id (ADR 011). Pure functions over the raw tree.
import type { ReasonCode } from '@s4/schema';

export function childLists(n: any): any[][] {
  if (!n || typeof n !== 'object') return [];
  const out: any[][] = [];
  if (Array.isArray(n.children)) out.push(n.children);
  if (Array.isArray(n.primary)) out.push(n.primary);
  if (Array.isArray(n.secondary)) out.push(n.secondary);
  if (Array.isArray(n.tabs)) for (const t of n.tabs) if (Array.isArray(t.children)) out.push(t.children);
  return out;
}

export function walk(n: any, fn: (node: any, depth: number, parent: any) => void, depth = 1, parent: any = null): void {
  if (!n) return;
  fn(n, depth, parent);
  for (const list of childLists(n)) for (const c of list) walk(c, fn, depth + 1, n);
  if (n.template) walk(n.template, fn, depth + 1, n);
}

function findWithList(root: any, id: string): { node: any; list: any[] | null; index: number } | null {
  if (root?.id === id) return { node: root, list: null, index: -1 };
  for (const list of childLists(root)) {
    for (let i = 0; i < list.length; i++) {
      if (list[i]?.id === id) return { node: list[i], list, index: i };
      const r = findWithList(list[i], id);
      if (r) return r;
    }
  }
  if (root?.template) {
    if (root.template.id === id) return { node: root.template, list: null, index: -1 };
    return findWithList(root.template, id);
  }
  return null;
}

/** Path segments that would reach the prototype chain: never valid in a patch. */
const FORBIDDEN_SEGMENTS = new Set(['__proto__', 'constructor', 'prototype']);
const isPlainObject = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);

/**
 * Set (or, with `null`, unset) a dotted path inside a node. Walks own properties only and creates
 * missing levels as fresh plain objects; returns false (nothing written) for a forbidden segment or when
 * the path runs through a non-object value.
 */
export function setPath(obj: Record<string, unknown>, path: string, value: unknown): boolean {
  const parts = path.split('.');
  if (parts.some((p) => p === '' || FORBIDDEN_SEGMENTS.has(p))) return false;
  let cur: Record<string, unknown> = obj;
  for (const p of parts.slice(0, -1)) {
    if (!Object.hasOwn(cur, p)) Object.defineProperty(cur, p, { value: {}, enumerable: true, writable: true, configurable: true });
    const next = cur[p];
    if (!isPlainObject(next)) return false;
    cur = next;
  }
  const last = parts[parts.length - 1];
  if (value === null) {
    if (Object.hasOwn(cur, last)) delete cur[last]; // `null` unsets
  } else Object.defineProperty(cur, last, { value, enumerable: true, writable: true, configurable: true });
  return true;
}

export function expandPage(page: any, presets: Record<string, any>, errors: ReasonCode[]): any {
  const out = structuredClone(page);
  if (out.preset) {
    const base = presets[out.preset];
    if (!base) {
      errors.push({ code: 'ui.ref.unknown_preset', params: { page: page.id, preset: out.preset } });
      return out;
    }
    out.layout = structuredClone(base);
  }
  for (const op of out.patch ?? []) {
    if (op.set) {
      const { node, ...paths } = op.set;
      const hit = findWithList(out.layout, node);
      if (!hit) errors.push({ code: 'ui.ref.unknown_patch_target', params: { page: page.id, node } });
      else
        for (const [p, v] of Object.entries(paths))
          if (!setPath(hit.node, p, structuredClone(v))) errors.push({ code: 'ui.patch.forbidden_path', params: { page: page.id, node, path: p } });
    } else if (op.add) {
      const target = op.add.after ?? op.add.before ?? op.add.into;
      const hit = findWithList(out.layout, target);
      if (!hit) errors.push({ code: 'ui.ref.unknown_patch_target', params: { page: page.id, node: target } });
      else if (op.add.into) (hit.node.children ??= []).push(structuredClone(op.add.node));
      else if (hit.list) hit.list.splice(hit.index + (op.add.after ? 1 : 0), 0, structuredClone(op.add.node));
      else errors.push({ code: 'ui.ref.unknown_patch_target', params: { page: page.id, node: target } });
    } else if (op.remove) {
      const hit = findWithList(out.layout, op.remove.node);
      if (!hit || !hit.list) errors.push({ code: 'ui.ref.unknown_patch_target', params: { page: page.id, node: op.remove.node } });
      else hit.list.splice(hit.index, 1);
    }
  }
  delete out.preset;
  delete out.patch;
  return out;
}

// ---------------- navigation and screens: a pack's base, patched by the tenant by stable id
//
// A tenant's navigation.yaml or screens.yaml with `base: pack` starts from the pack's own file (the pack's
// `ui/navigation.yaml`, `ui/routes.yaml`) and lists `patch` operations, applied in order, each naming an item or a
// route by id: `set` (change fields of one), `add` (one the base offers but does not show), `hide` (drop one) and,
// for navigation, `order` (these first, in this order, the rest after). Other top-level keys of the tenant's file
// (pattern, groups, quick_actions, home) replace the base's. The result is a plain navigation or screens file, so
// the schema and every later check see exactly what they would see had the tenant written it out.

const OPS = new Set(['set', 'add', 'hide', 'order']);
const own = (o: unknown, k: string) => isPlainObject(o) && Object.hasOwn(o, k);

/** The tenant's top-level keys over the base's (never `base`, `patch`, `offered` or the list being patched). */
function merged(base: Record<string, any>, tenant: Record<string, any>, list: string, errors: ReasonCode[], file: string) {
  const out: Record<string, any> = {};
  for (const [k, v] of Object.entries(base)) if (k !== 'offered' && !FORBIDDEN_SEGMENTS.has(k)) out[k] = structuredClone(v);
  for (const [k, v] of Object.entries(tenant)) {
    if (k === 'base' || k === 'patch' || k === 'offered' || FORBIDDEN_SEGMENTS.has(k)) continue;
    if (k === list) {
      errors.push({ code: 'ui.patch.base_and_list', params: { file, key: k } });
      continue;
    }
    out[k] = structuredClone(v);
  }
  return out;
}

function opOf(op: unknown, file: string, errors: ReasonCode[]): [string, any] | null {
  const keys = isPlainObject(op) ? Object.keys(op) : [];
  if (keys.length !== 1 || !OPS.has(keys[0])) {
    errors.push({ code: 'ui.patch.unknown_op', params: { file, op: keys.join(',') || typeof op } });
    return null;
  }
  return [keys[0], (op as any)[keys[0]]];
}

/** Navigation: the pack's base (`items`, and `offered` items a tenant may add) patched by the tenant's operations. */
export function patchNavigation(base: any, tenant: any, errors: ReasonCode[]): any {
  const file = 'navigation.yaml';
  const out = merged(base, tenant, 'items', errors, file);
  const items: any[] = Array.isArray(base.items) ? structuredClone(base.items) : [];
  const offered: any[] = Array.isArray(base.offered) ? base.offered : [];
  const at = (id: unknown) => items.findIndex((i) => i?.id === id);
  for (const raw of Array.isArray(tenant.patch) ? tenant.patch : []) {
    const op = opOf(raw, file, errors);
    if (!op) continue;
    const [kind, arg] = op;
    if (kind === 'order') {
      const ids: unknown[] = Array.isArray(arg) ? arg : [];
      const missing = ids.filter((id) => at(id) < 0);
      if (!Array.isArray(arg) || missing.length) {
        errors.push({ code: 'ui.ref.unknown_patch_target', params: { file, node: missing.map(String).join(',') || 'order' } });
        continue;
      }
      const repeated = ids.filter((id, k) => ids.indexOf(id) !== k);
      if (repeated.length) {
        errors.push({ code: 'ui.patch.duplicate', params: { file, node: [...new Set(repeated.map(String))].join(',') } });
        continue;
      }
      const first = ids.map((id) => items[at(id)]);
      const rest = items.filter((i) => !ids.includes(i.id));
      items.splice(0, items.length, ...first, ...rest);
      continue;
    }
    const id = own(arg, 'item') ? arg.item : undefined;
    if (kind === 'set') {
      const i = at(id);
      if (i < 0) {
        errors.push({ code: 'ui.ref.unknown_patch_target', params: { file, node: String(id) } });
        continue;
      }
      for (const [p, v] of Object.entries<any>(arg)) {
        if (p === 'item') continue;
        if (p === 'id' || p.startsWith('id.') || !setPath(items[i], p, structuredClone(v))) errors.push({ code: 'ui.patch.forbidden_path', params: { file, node: String(id), path: p } });
      }
    } else if (kind === 'add') {
      const o = offered.find((x) => x?.id === id);
      if (!o) errors.push({ code: 'ui.patch.not_offered', params: { file, node: String(id) } });
      else if (at(id) >= 0) errors.push({ code: 'ui.patch.duplicate', params: { file, node: String(id) } });
      else {
        const anchor = own(arg, 'after') ? arg.after : own(arg, 'before') ? arg.before : undefined;
        const j = anchor === undefined ? items.length : at(anchor);
        if (j < 0) errors.push({ code: 'ui.ref.unknown_patch_target', params: { file, node: String(anchor) } });
        else items.splice(anchor !== undefined && own(arg, 'after') ? j + 1 : j, 0, structuredClone(o));
      }
    } else {
      const i = at(id);
      if (i < 0) errors.push({ code: 'ui.ref.unknown_patch_target', params: { file, node: String(id) } });
      else items.splice(i, 1);
    }
  }
  out.items = items;
  return out;
}

/** Screens: the pack's routes (and `offered` routes a tenant may add) patched by the tenant's operations. */
export function patchScreens(base: any, tenant: any, errors: ReasonCode[]): any {
  const file = 'screens.yaml';
  const out = merged(base, tenant, 'routes', errors, file);
  const routes: Record<string, any> = {};
  for (const [k, v] of Object.entries<any>(isPlainObject(base.routes) ? base.routes : {})) if (!FORBIDDEN_SEGMENTS.has(k)) routes[k] = structuredClone(v);
  const offered = isPlainObject(base.offered) ? base.offered : {};
  for (const raw of Array.isArray(tenant.patch) ? tenant.patch : []) {
    const op = opOf(raw, file, errors);
    if (!op) continue;
    const [kind, arg] = op;
    const id = own(arg, 'route') ? String(arg.route) : '';
    if (kind === 'order') errors.push({ code: 'ui.patch.unknown_op', params: { file, op: kind } });
    else if (kind === 'add') {
      if (!Object.hasOwn(offered, id) || FORBIDDEN_SEGMENTS.has(id)) errors.push({ code: 'ui.patch.not_offered', params: { file, node: id } });
      else if (Object.hasOwn(routes, id)) errors.push({ code: 'ui.patch.duplicate', params: { file, node: id } });
      else routes[id] = structuredClone(offered[id]);
    } else if (!Object.hasOwn(routes, id)) errors.push({ code: 'ui.ref.unknown_patch_target', params: { file, node: id } });
    else if (kind === 'hide') delete routes[id];
    else
      for (const [p, v] of Object.entries<any>(arg)) {
        if (p === 'route') continue;
        if (!setPath(routes[id], p, structuredClone(v))) errors.push({ code: 'ui.patch.forbidden_path', params: { file, node: id, path: p } });
      }
  }
  out.routes = routes;
  return out;
}
