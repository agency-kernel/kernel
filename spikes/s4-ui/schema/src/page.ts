// The node tree (model B), overlay patches and pages.
import { z } from 'zod';
import { At, Args, BlockRef, Cel, essential, IconName, Label, map, NodeId, PageId, PerClass } from './common.ts';
import { QueryRef, SourceRef } from './refs.ts';
import { NodeAction, RouteAction } from './actions.ts';
import { FILTER_OPS } from './blocks/filter-bar.ts';
import { Personal } from './personal.ts';

/** A records filter in its wire form (docs/filters.md): a term, or an AND / OR of filters. The validator holds each
 * term to the target list's filter contract; the server checks it again. */
export type WhereNode = { field: string; op: string; [k: string]: unknown } | { and: WhereNode[] } | { or: WhereNode[] };
export const Where: z.ZodType<WhereNode> = z.lazy(() =>
  z.union([
    z
      .object({
        field: z.string().regex(/^[a-z][a-z0-9_]*$/),
        op: z.enum(FILTER_OPS),
        value: z.union([z.string(), z.number(), z.boolean()]).optional(),
        values: z.array(z.union([z.string(), z.number(), z.boolean()])).min(1).max(50).optional(),
        from: z.string().optional(),
        to: z.string().optional(),
        span: z.string().optional(),
        n: z.number().int().min(1).max(366).optional(),
      })
      .strict(),
    z.object({ and: z.array(Where).min(1).max(10) }).strict(),
    z.object({ or: z.array(Where).min(1).max(10) }).strict(),
  ]),
);

/** Tabs as filter presets over one records table (G64): the strip's tabs are presets, the node's one tab holds the
 * table (and whatever goes with it), read once. The active preset's `where` is ANDed with the table's other filters
 * (its fixed one, a filter bar's); the preset sits in the address under the node's id. A renderer that does not
 * know presets shows the one tab, unfiltered. */
export const TabPresets = z
  .object({
    /** The records table the presets filter: a block inside the node's tab. */
    target: NodeId,
    items: z.array(z.object({ id: NodeId, label: Label, where: Where.optional() }).strict()).min(2).max(12),
  })
  .strict();

// ---- the node tree (model B)
const NodeCommon = {
  id: NodeId,
  at: At.optional(),
  show_if: Cel.optional(),
  span: PerClass(z.number().int().min(1).max(12)).optional(),
  order: z.number().int().optional(),
};
export type ConfigNode =
  | { type: 'stack'; id: string; gap?: number; children: ConfigNode[]; [k: string]: unknown }
  | { type: 'grid'; id: string; gap?: number; children: ConfigNode[]; [k: string]: unknown }
  | { type: 'split'; id: string; ratio?: string; labels?: { primary: Label; secondary: Label }; primary: ConfigNode[]; secondary: ConfigNode[]; [k: string]: unknown }
  | { type: 'tabs'; id: string; tabs: { id: string; label: Label; show_if?: string; children: ConfigNode[] }[]; presets?: z.infer<typeof TabPresets>; [k: string]: unknown }
  | { type: 'region'; id: string; label: Label; children: ConfigNode[]; [k: string]: unknown }
  | { type: 'repeat'; id: string; source: string; max?: number; template: ConfigNode; [k: string]: unknown }
  | { type: 'block'; id: string; block: string; props: Record<string, unknown>; actions?: NodeAction[]; requires?: { client: string[] }; fallback?: { block: string; props: Record<string, unknown> }; [k: string]: unknown };

export const Node: z.ZodType<ConfigNode> = z.lazy(() =>
  z.discriminatedUnion('type', [
    z.object({ type: z.literal('stack'), ...NodeCommon, gap: z.number().int().min(0).max(8).optional(), children: z.array(Node) }).strict(),
    z.object({ type: z.literal('grid'), ...NodeCommon, gap: z.number().int().min(0).max(8).optional(), personal: Personal.optional(), children: z.array(Node) }).strict(),
    z
      .object({
        type: z.literal('split'),
        ...NodeCommon,
        ratio: z.string().regex(/^\d+\/\d+$/).optional(),
        labels: z.object({ primary: Label, secondary: Label }).strict().optional(),
        primary: z.array(Node),
        secondary: z.array(Node),
      })
      .strict(),
    z
      .object({
        type: z.literal('tabs'),
        ...NodeCommon,
        tabs: z.array(z.object({ id: NodeId, label: Label, show_if: Cel.optional(), children: z.array(Node) }).strict()).min(1).max(12),
        presets: TabPresets.optional(),
        /** `scroll`: the tab strip scrolls sideways instead of wrapping, at every size (G-PCC-PW8). An `at` override's
         *  variant for a size class wins over it. */
        variant: z.enum(['scroll']).optional(),
      })
      .strict(),
    z
      .object({
        type: z.literal('region'),
        ...NodeCommon,
        label: Label,
        children: z.array(Node),
        /** A drawer over the page, open while the route argument `open_on` is set; closing goes to `close`. */
        drawer: z
          .object({
            open_on: z.string(),
            close: essential(RouteAction),
            /** G-UIK-1: `drawer` (default) slides over the page from its side; `inline` draws the region where the page
             *  lays it out (above a list), as a panel with its label as title, `subtitle`, a close link and an accent
             *  rule, opened and closed by the same route argument. */
            presentation: z.enum(['drawer', 'inline']).optional(),
            subtitle: Label.optional(),
          })
          .strict()
          .optional(),
        /** Folds the children behind a disclosure button named `label` ("See more"), folded at first when `collapsed`.
         *  Folded children are not drawn, so their blocks' own queries run only once the region is opened (G27).
         *  A drawer region ignores it; with `collapse: 'sheet'` too, `collapsible` wins (the sheet is not drawn). */
        collapsible: z.object({ label: Label, collapsed: z.boolean().optional() }).strict().optional(),
        /** G-PCL-10: the region draws its label as a section title, with a registry icon and the total of a query (a
         *  count or a list) after it, from the section-title tokens. A reader who may not run the query gets no
         *  `count` (the walk drops the object holding a denied reference); the title stays. */
        title: z.object({ icon: IconName.optional(), count: z.object({ query: QueryRef }).strict().optional() }).strict().optional(),
      })
      .strict(),
    z.object({ type: z.literal('repeat'), ...NodeCommon, source: SourceRef, max: z.number().int().min(1).max(50).optional(), template: Node }).strict(),
    z
      .object({
        type: z.literal('block'),
        ...NodeCommon,
        block: BlockRef,
        props: z.record(z.string(), z.unknown()),
        actions: z.array(NodeAction).max(6).optional(),
        requires: z.object({ client: z.array(BlockRef) }).strict().optional(),
        fallback: z.object({ block: BlockRef, props: z.record(z.string(), z.unknown()) }).strict().optional(),
      })
      .strict(),
  ]),
) as z.ZodType<ConfigNode>;

export const PatchOp = z.union([
  z.object({ set: z.object({ node: NodeId }).catchall(z.unknown()) }).strict(),
  z.object({ add: z.object({ after: NodeId.optional(), before: NodeId.optional(), into: NodeId.optional(), node: Node }).strict() }).strict(),
  z.object({ remove: z.object({ node: NodeId }).strict() }).strict(),
]);
export type PatchOp = z.infer<typeof PatchOp>;

export const Page = z
  .object({
    format: z.literal('ui/1'),
    id: PageId,
    route: z.string(),
    title: Label,
    params: z.record(z.string(), z.object({ type: z.string() })).optional(),
    preset: z.string().optional(),
    patch: z.array(PatchOp).optional(),
    data: map(z.object({ query: QueryRef, args: Args.optional() }).strict()).optional(),
    layout: Node.optional(),
  })
  .strict();
export type Page = z.infer<typeof Page>;
