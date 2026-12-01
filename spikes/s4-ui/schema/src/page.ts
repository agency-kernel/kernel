// The node tree (model B), overlay patches and pages.
import { z } from 'zod';
import { At, Args, BlockRef, Cel, essential, IconName, Label, map, NodeId, PageId, PerClass } from './common.ts';
import { QueryRef, SourceRef } from './refs.ts';
import { Action, RouteAction } from './actions.ts';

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
  | { type: 'tabs'; id: string; tabs: { id: string; label: Label; show_if?: string; children: ConfigNode[] }[]; [k: string]: unknown }
  | { type: 'region'; id: string; label: Label; children: ConfigNode[]; [k: string]: unknown }
  | { type: 'repeat'; id: string; source: string; max?: number; template: ConfigNode; [k: string]: unknown }
  | { type: 'block'; id: string; block: string; props: Record<string, unknown>; actions?: Action[]; requires?: { client: string[] }; fallback?: { block: string; props: Record<string, unknown> }; [k: string]: unknown };

export const Node: z.ZodType<ConfigNode> = z.lazy(() =>
  z.discriminatedUnion('type', [
    z.object({ type: z.literal('stack'), ...NodeCommon, gap: z.number().int().min(0).max(8).optional(), children: z.array(Node) }).strict(),
    z.object({ type: z.literal('grid'), ...NodeCommon, gap: z.number().int().min(0).max(8).optional(), children: z.array(Node) }).strict(),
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
      })
      .strict(),
    z
      .object({
        type: z.literal('region'),
        ...NodeCommon,
        label: Label,
        children: z.array(Node),
        /** A drawer over the page, open while the route argument `open_on` is set; closing goes to `close`. */
        drawer: z.object({ open_on: z.string(), close: essential(RouteAction) }).strict().optional(),
      })
      .strict(),
    z.object({ type: z.literal('repeat'), ...NodeCommon, source: SourceRef, max: z.number().int().min(1).max(50).optional(), template: Node }).strict(),
    z
      .object({
        type: z.literal('block'),
        ...NodeCommon,
        block: BlockRef,
        props: z.record(z.string(), z.unknown()),
        actions: z.array(Action).max(6).optional(),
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
