// The tenant file and client capability manifests.
import { z } from 'zod';
import { Args, BlockRef, CommandId, QueryId } from './common.ts';
import { CallId, PluginId } from './refs.ts';
import { PluginBlockDecl } from './blocks/index.ts';

export const Tenant = z
  .object({
    format: z.literal('ui/1'),
    tenant: z.string(),
    name: z.string(),
    locales: z.array(z.string()).min(1),
    roles: z.array(z.string()).min(1),
    role_sets: z.array(z.array(z.string()).min(1)).min(1),
    /** The pack the agency runs (`packs/<pack>/`): its theme is the base under the agency's overlay. */
    pack: z.string().regex(/^[a-z][a-z0-9_-]*$/).optional(),
    /**
     * The pack whose theme (`ui/theme.yaml`) is the base under the agency's overlay, when it is not `pack` (a private
     * pack's look on the platform's blueprints). Found in the build's pack roots like `pack`; absent: `pack`'s theme.
     */
    theme_pack: z.string().regex(/^[a-z][a-z0-9_-]*$/).optional(),
    link_hosts: z.array(z.string()).default([]),
    /**
     * The agency's id in the kernel (a UUID), sent as `X-Tenant` with every call of the records API: under the
     * identity provider the server takes the tenant from that header (`auth.tenant_missing` without it; a dev token
     * carries its own). One per tenant file, so a deployment serving several agencies never chooses for the person.
     */
    kernel_tenant: z.string().uuid().optional(),
    /**
     * k-signup-screen: who is signed in at the identity provider but nobody in the agency opens `page` (a route form
     * over `signups.request`, its params' `terms_version` sent fixed) as `role`, a role of its own with nothing else;
     * `waiting` once their request is open. Records API only: the server answers who is nobody (runtime joining.ts).
     */
    sign_up: z.object({ role: z.string(), page: z.string(), waiting: z.string() }).strict().optional(),
    clients: z.object({ min_version: z.record(z.string(), z.string()) }).strict(),
    queries: z.record(
      QueryId,
      z.object({ entity: z.string(), fields: z.array(z.string()), params: z.record(z.string(), z.string()).optional(), kind: z.enum(['list', 'one', 'count', 'history', 'settings', 'directory', 'inbox', 'onboarding']).optional(), args: Args.optional() }).strict(),
    ),
    /** Where data comes from: the spike's mock API or the kernel's generic records API. */
    api: z.enum(['mock', 'records']).optional(),
    /**
     * The modules switched on for the tenant (the kernel's `modules.enabled` value, gap 4). Queries and commands on
     * an entity of a module that is off, and blocks such a module provides, are pruned. Absent: none is on.
     */
    modules: z.array(z.string()).default([]),
    commands: z.array(CommandId),
    plugins: z.array(PluginId).default([]),
    /** Declared module routes the tenant's screens may post to (`fixtures/core/calls.yaml`). */
    calls: z.array(CallId).default([]),
    plugin_blocks: z.record(z.string().regex(/^plugin:[a-z][a-z0-9-]*@\d+$/), PluginBlockDecl).default({}),
  })
  .strict();
export type Tenant = z.infer<typeof Tenant>;

/** Client capability manifest (ADR 012 amendment 26 Nov): what a build can render. */
export const ClientManifest = z
  .object({
    id: z.string(),
    platform: z.enum(['web', 'ios', 'android']),
    app_version: z.string(),
    ui_format: z.tuple([z.number(), z.number()]),
    blocks: z.array(BlockRef),
    widgets: z.array(BlockRef),
    native: z.array(z.string()).default([]),
  })
  .strict();
export type ClientManifest = z.infer<typeof ClientManifest>;
