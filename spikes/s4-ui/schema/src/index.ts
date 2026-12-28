// Format `ui/1`: the tenant-authored UI config (input of the compiler) and the compiled documents (output, what
// clients render). In production these types are generated from the Rust kernel types; here zod is the source and
// `scripts/emit-json-schema.ts` emits the JSON Schema. One module per concern; this file only re-exports.
export * from './common.ts';
export * from './refs.ts';
export * from './actions.ts';
export * from './targets.ts';
export * from './blocks/index.ts';
export * from './page.ts';
export * from './personal.ts';
export * from './nav.ts';
export * from './theme.ts';
export * from './tenant.ts';
export * from './doc.ts';
export * from './walk.ts';
export * from './hosts.ts';
