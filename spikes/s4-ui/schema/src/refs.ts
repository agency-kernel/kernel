// Typed references and the schema walk that finds them.
import { z } from 'zod';
import { CommandId, PageId, QueryId } from './common.ts';

// ---- typed references (deny by default). Every prop that points at something access-controlled is
// declared with one of these, under its kind name. The compiler prunes and the validator checks every
// field declared this way, wherever it sits (props, fallbacks, actions, repeat templates, tabs, nav).
export const REF_KINDS = ['command', 'query', 'source', 'route', 'plugin', 'call', 'asset', 'binding'] as const;
export type RefKind = (typeof REF_KINDS)[number];
export const PluginId = z.string().regex(/^[a-z0-9-]+\.[a-z_]+$/);
export const CommandRef = CommandId.meta({ ref: 'command' });
export const QueryRef = QueryId.meta({ ref: 'query' });
export const RouteRef = PageId.meta({ ref: 'route' });
export const PluginRef = PluginId.meta({ ref: 'plugin' });
/** A declared module route a screen posts to, by the contract's name for it (`occurrences.edit`): its method, path,
 * action and entity come from the routes manifest, its input from `fixtures/core/calls.yaml`. Decided per role like a
 * command. */
export const CallId = z.string().regex(/^[a-z_]+\.[a-z_]+$/);
export const CallRef = CallId.meta({ ref: 'call' });
/** A file the pack ships (logo, favicon, font), by its path inside the pack: copied by the build, never fetched. */
export const AssetRef = z
  .string()
  .min(1)
  .max(300)
  // a relative path inside the pack: plain characters, no `..`, no leading `/`
  .regex(/^(?!\/)(?!.*\.\.)[a-z0-9_./-]+$/)
  .meta({ ref: 'asset' });
/** A value a form reads from the route or a row (`values`, G26), as the renderer reads it: `params.<name>` (a
 * parameter the page declares), `row.<field>` (a field of the form's record, read through its query) or a quoted
 * literal. Decided per principal like any reference: one it may not read denies the form. Not an access id: it sits
 * under the field name it fills. */
export const BindingRef = z
  .string()
  .max(200)
  .regex(/^(params\.[a-z][a-z0-9_]*|row\.[a-z][a-z0-9_]*|"[^"]*"|'[^']*')$/, 'a binding: params.<name>, row.<field> or a quoted literal')
  .meta({ ref: 'binding' });
/** Kinds the walk decides that are not access ids the document readers look up by key (brand files, bindings). */
export const NON_ACCESS_REF_KINDS = ['asset', 'binding'] as const;
/** Free-key maps by key name, for the readers of compiled documents that go by key (reachability, the runtime strings
 * and module routes a document ships, the query budget): their entries are names and bindings, never access ids, so
 * those readers skip them. The schema walk reads the `map` role instead; a fitness test (refs.test.ts) holds every
 * free map of every schema under one of these keys, and no reference under any of them. `fields_meta` is added by the
 * compiler (field metadata of a records form). */
export const REF_FREE_KEYS = ['args', 'labels', 'tone_map', 'params', 'values', 'fields_meta'] as const;
/** A page data entry (`page.data.<name>`), checked as the query it runs. */
export const SourceRef = z.string().meta({ ref: 'source' });

/**
 * Fields of a schema, found by walking the zod definition: ref fields (with their kind) or, with
 * `plain`, scalar fields that are not refs. Records (free keys such as `args`) are not walked.
 */
export function refFields(schema: z.ZodTypeAny, o: { plain?: boolean } = {}): { name: string; path: string; kind: string }[] {
  const out: { name: string; path: string; kind: string }[] = [];
  const seen = new Set<unknown>();
  const metaOf = (t: any): string | undefined => (z.globalRegistry.get(t) as any)?.ref;
  const visit = (t: any, name: string, path: string) => {
    let kind: string | undefined;
    for (;;) {
      kind ??= metaOf(t);
      const d = t?._zod?.def;
      if (!d) return;
      if (d.type === 'optional' || d.type === 'nullable' || d.type === 'default' || d.type === 'readonly') t = d.innerType;
      else if (d.type === 'lazy') t = t._zod.innerType ?? d.getter(); // cached: the getter builds the schema again
      else if (d.type === 'pipe') t = d.in;
      else break;
    }
    const d = t._zod.def;
    if (kind) {
      if (!o.plain) out.push({ name, path, kind });
      return;
    }
    if (seen.has(t)) return;
    if (d.type === 'object') {
      seen.add(t);
      for (const [k, v] of Object.entries<any>(d.shape)) visit(v, k, path ? `${path}.${k}` : k);
      seen.delete(t);
    } else if (d.type === 'array') visit(d.element, name, `${path}[]`);
    else if (d.type === 'union') for (const opt of d.options) visit(opt, name, path);
    else if (['string', 'number', 'boolean', 'enum', 'literal'].includes(d.type) && o.plain && name) out.push({ name, path, kind: d.type });
  };
  visit(schema, '', '');
  return out;
}
