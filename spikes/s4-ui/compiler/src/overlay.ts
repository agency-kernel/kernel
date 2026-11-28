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
