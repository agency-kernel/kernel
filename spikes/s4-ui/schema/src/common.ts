// Shared primitives of `ui/1`: size classes, ids, CEL, labels, argument bindings, per-class overrides.
import { z } from 'zod';

export const SIZE_CLASSES = ['compact', 'medium', 'expanded', 'large', 'xlarge'] as const;
export type SizeClass = (typeof SIZE_CLASSES)[number];
/** Lower bound of each size class on the width available to the shell (ADR 012 point 4). */
export const SIZE_CLASS_MIN: Record<SizeClass, number> = { compact: 0, medium: 600, expanded: 840, large: 1200, xlarge: 1600 };
export const OVERRIDE_KEYS = ['span', 'order', 'hidden', 'variant', 'collapse', 'columns', 'density', 'sticky'] as const;
export const PRIMITIVES = ['stack', 'grid', 'split', 'tabs', 'region', 'repeat'] as const;
export type PrimitiveType = (typeof PRIMITIVES)[number];

export const NodeId = z.string().regex(/^[a-z][a-z0-9_]*$/, 'node id: lower snake case');
export const QueryId = z.string().regex(/^q\.[a-z0-9_.]+$/);
export const CommandId = z.string().regex(/^[a-z_]+\.[a-z_]+$/);
export const PageId = z.string().regex(/^page\.[a-z0-9_.]+$/);
export const BlockRef = z.string().regex(/^(plugin:)?[a-z][a-z0-9-]*@\d+$/);
export const Cel = z.string().min(1).max(500);
// ---- prop roles (schema metadata). What a prop *is* is declared here once, on the schema, and every generic walk
// reads it: access pruning and the security oracle (`ref`, refs.ts), localisation (`label`), free-key maps whose keys
// are names (`map`), closed vocabularies checked against the runtime registries (`icon`, `tone`, `format`), and
// hosts a block may open, checked against the tenant's `link_hosts` (`host`).
// `essential` marks an optional sub-object whose loss denies its parent (a command's form: no form, no button).
export const PROP_ROLES = ['label', 'map', 'icon', 'tone', 'format', 'asset', 'host'] as const;
export type PropRole = (typeof PROP_ROLES)[number];
/** Declares a prop's role on its schema (zod metadata, read by `roleOf`). */
export const role = <T extends z.ZodTypeAny>(t: T, r: PropRole): T => t.meta({ is: r }) as T;
/** Declares that losing this optional prop to access pruning denies the object holding it. */
export const essential = <T extends z.ZodTypeAny>(t: T): T => t.meta({ essential: true }) as T;
/** A free-key map: its keys are names (never references or labels); its values keep their own schema. */
export const map = <V extends z.ZodTypeAny>(v: V) => role(z.record(z.string(), v), 'map');

export const Label = role(z.union([z.string(), z.object({ t: z.string() }).strict()]), 'label');
export type Label = z.infer<typeof Label>;
/** Argument bindings: CEL over the page scope (params, row, item, selection, view, form). */
export const Args = map(z.string());
/** A name from the runtime's icon registry (`isKnown('icon', name)`). */
export const IconName = role(z.string().max(48), 'icon');
/** A name from the runtime's tone registry. */
export const ToneName = role(z.string().max(48), 'tone');
/** A name from the runtime's format registry. */
export const FormatName = role(z.string().max(48), 'format');

export const Density = z.enum(['compact', 'comfortable', 'spacious']);
export const Override = z
  .object({
    span: z.number().int().min(1).max(12).optional(),
    order: z.number().int().min(-10).max(10).optional(),
    hidden: z.boolean().optional(),
    variant: z.string().max(32).optional(),
    collapse: z.enum(['stack', 'tabs', 'sheet', 'cards']).optional(),
    columns: z.number().int().min(1).max(12).optional(),
    density: Density.optional(),
    sticky: z.boolean().optional(),
  })
  .strict();
export type Override = z.infer<typeof Override>;
export const At = z.partialRecord(z.enum(SIZE_CLASSES), Override);
export type At = z.infer<typeof At>;
/** A value given per size class (mobile first, cascades upward) or once. */
export const PerClass = <T extends z.ZodTypeAny>(t: T) => z.union([t, z.partialRecord(z.enum(SIZE_CLASSES), t)]);
