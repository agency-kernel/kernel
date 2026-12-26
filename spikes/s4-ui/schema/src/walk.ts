// The one generic walk over a value and its schema. Every rule that depends on what a prop *is* (a reference, a
// label, a free-key map, an icon, a tone, a format) reads the role metadata declared on the schema, never a key name
// or a per-feature list: access pruning, localisation, the validator's checks and the documentation all go through
// here. A prop the schema does not declare with a role is plain data.
import { z } from 'zod';
import type { PropRole } from './common.ts';
import type { RefKind } from './refs.ts';

export type PropMeta = { ref?: RefKind; is?: PropRole; essential?: boolean };

type Unwrapped = { t: any; meta: PropMeta; optional: boolean };

/** The schema under its wrappers (optional, nullable, default, lazy...), with the meta declared on any layer. */
export function unwrap(schema: any): Unwrapped {
  const meta: PropMeta = {};
  let optional = false;
  let t = schema;
  for (;;) {
    const m = z.globalRegistry.get(t) as any;
    if (m?.ref && !meta.ref) meta.ref = m.ref;
    if (m?.is && !meta.is) meta.is = m.is;
    if (m?.essential) meta.essential = true;
    const d = t?._zod?.def;
    if (!d) break;
    if (d.type === 'optional' || d.type === 'default') {
      optional = true;
      t = d.innerType;
    } else if (d.type === 'nullable' || d.type === 'readonly') t = d.innerType;
    else if (d.type === 'lazy') t = t._zod.innerType ?? d.getter(); // cached: the getter builds the schema again
    else if (d.type === 'pipe') t = d.in;
    else break;
  }
  return { t, meta, optional };
}

/** Marker a hook returns to remove a value; it propagates as the walk describes. */
export const DENY: unique symbol = Symbol('deny');
export type Deny = typeof DENY;

export type WalkHooks = {
  /** A reference (`ref` role): keep it (true) or deny it. A denied reference denies the object holding it. */
  ref?(kind: RefKind, id: string, path: string): boolean;
  /** A label: what it becomes (the localised text when compiling; unchanged when only checking). */
  label?(value: unknown, path: string): unknown;
  /** Any other role (icon, tone, format, asset, map): seen, never changed. */
  role?(role: PropRole, value: unknown, path: string): void;
};

/**
 * Walks `value` against `schema` (which it must already match) and returns it with denied references pruned and labels
 * rewritten, or DENY. Denial propagates by the schema, not by key names:
 * - a denied reference denies the object or map that holds it (an action, a drag slot, an `on_success`, a block's
 *   props, a form's `values`);
 * - a denied object is removed from its parent: an array element or a map entry goes alone; an optional field goes
 *   alone unless it is `essential`; a required or essential field denies the parent in turn.
 * The top-level value denied is returned as DENY (the caller drops the block, the item, the action).
 */
export function walkValue(schema: z.ZodTypeAny, value: unknown, hooks: WalkHooks, path = ''): unknown | Deny {
  const { t, meta } = unwrap(schema);
  if (value === null && meta.ref) return DENY; // deny by default: a reference is a string id, never null
  if (value === undefined || value === null) return value;
  if (meta.ref) {
    if (typeof value !== 'string') return DENY; // deny by default: a reference is a string id
    return !hooks.ref || hooks.ref(meta.ref, value, path) ? value : DENY;
  }
  if (meta.is === 'label') return hooks.label ? hooks.label(value, path) : value;
  if (meta.is && meta.is !== 'map') hooks.role?.(meta.is, value, path);
  const d = t?._zod?.def;
  if (!d) return value;
  switch (d.type) {
    case 'object': {
      if (typeof value !== 'object' || Array.isArray(value)) return DENY; // deny by default: not the object the schema says
      if (meta.is === 'map') hooks.role?.('map', value, path);
      const out: Record<string, unknown> = {};
      for (const [k, x] of Object.entries(value as Record<string, unknown>)) {
        const field = (Object.hasOwn(d.shape, k) ? d.shape[k] : undefined) ?? (d.catchall && d.catchall._zod?.def?.type !== 'never' ? d.catchall : undefined);
        if (!field) {
          // deny by default: a key a strict schema does not declare means the value is not what the schema says
          if (!d.catchall || d.catchall._zod?.def?.type === 'never') return DENY;
          out[k] = x; // a loose object's undeclared key: plain data
          continue;
        }
        const y = walkValue(field, x, hooks, path ? `${path}.${k}` : k);
        if (y !== DENY) {
          out[k] = y;
          continue;
        }
        const f = unwrap(field);
        if (f.meta.ref || !f.optional || f.meta.essential) return DENY;
      }
      return out;
    }
    case 'array': {
      if (!Array.isArray(value)) return DENY; // deny by default: not a list
      // a list of essential items (a bulk action's asks): one denied denies the list, never a shorter list
      if (unwrap(d.element).meta.essential && value.some((x, i) => walkValue(d.element, x, hooks, `${path}[${i}]`) === DENY)) return DENY;
      return value.map((x, i) => walkValue(d.element, x, hooks, `${path}[${i}]`)).filter((x) => x !== DENY);
    }
    case 'record': {
      if (!value || typeof value !== 'object' || Array.isArray(value)) return DENY; // deny by default: not a map
      if (meta.is === 'map') hooks.role?.('map', value, path);
      const out: Record<string, unknown> = {};
      // a denied reference held directly by the map denies the map, as it denies an object holding it (a form's
      // `values`: no value the principal may not read); a denied object entry goes alone
      // (a union with a reference option counts: G-PCA-1's `values` take a binding or a list of options)
      const vt = unwrap(d.valueType);
      const refEntries = !!vt.meta.ref || (vt.t?._zod?.def?.type === 'union' && vt.t._zod.def.options.some((o: any) => !!unwrap(o).meta.ref));
      for (const [k, x] of Object.entries(value as Record<string, unknown>)) {
        const y = walkValue(d.valueType, x, hooks, `${path}.${k}`);
        if (y !== DENY) out[k] = y;
        else if (refEntries) return DENY;
      }
      return out;
    }
    case 'union': {
      const opt = pickOption(d, value);
      return opt ? walkValue(opt, value, hooks, path) : DENY; // matches no option: deny by default
    }
    case 'tuple': {
      if (!Array.isArray(value)) return DENY; // deny by default: not a tuple
      const out = value.map((x, i) => walkValue(d.items[i] ?? d.rest, x, hooks, `${path}[${i}]`));
      return out.includes(DENY) ? DENY : out;
    }
    default:
      return value;
  }
}

/** The union option a value matches: by discriminator when the union has one, else the first that parses. */
function pickOption(d: any, value: unknown): z.ZodTypeAny | undefined {
  if (d.discriminator && value && typeof value === 'object') {
    const tag = (value as any)[d.discriminator];
    return d.options.find((o: any) => {
      const s = unwrap(o).t._zod.def.shape?.[d.discriminator];
      const v = s?._zod?.def?.values ?? (s?._zod?.def?.value !== undefined ? [s._zod.def.value] : undefined);
      return Array.isArray(v) ? v.includes(tag) : false;
    });
  }
  // objects: the options whose keys fit the value (every key declared, every required key there); one fit is the
  // answer, several are told apart by a parse
  if (value && typeof value === 'object' && !Array.isArray(value)) {
    const keys = Object.keys(value);
    const fits = d.options.filter((o: any) => {
      const sh = unwrap(o).t._zod.def.shape;
      return !!sh && keys.every((k) => k in sh) && Object.entries<any>(sh).every(([k, f]) => k in (value as any) || unwrap(f).optional);
    });
    if (fits.length === 1) return fits[0];
    if (fits.length > 1) return fits.find((o: any) => o.safeParse(value).success);
  }
  return d.options.find((o: any) => o.safeParse(value).success);
}

/** Every role-bearing field of a schema, by path (`[]` for array elements, `{}` for map values): for documentation,
 *  the catalogue, and the fitness checks on how references are named. */
export function roleFields(schema: z.ZodTypeAny): { path: string; name: string; meta: PropMeta }[] {
  const out: { path: string; name: string; meta: PropMeta }[] = [];
  const seen = new Set<unknown>();
  const visit = (s: any, name: string, path: string) => {
    const { t, meta } = unwrap(s);
    if (meta.ref || (meta.is && meta.is !== 'map')) out.push({ path, name, meta });
    if (meta.ref || meta.is === 'label') return;
    if (seen.has(t)) return;
    const d = t?._zod?.def;
    if (!d) return;
    seen.add(t);
    if (d.type === 'object') for (const [k, v] of Object.entries<any>(d.shape)) visit(v, k, path ? `${path}.${k}` : k);
    else if (d.type === 'array') visit(d.element, name, `${path}[]`);
    else if (d.type === 'record') visit(d.valueType, name, `${path}{}`);
    else if (d.type === 'union') for (const o of d.options) visit(o, name, path);
    seen.delete(t);
  };
  visit(schema, '', '');
  return out;
}
