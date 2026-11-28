// CI-style check of the sync config (replication bypasses RLS, so this file is the read boundary).
// Fails when:
//   - a tenant table in the schema is missing from the blueprint (no sync decision taken)
//   - a synced table is not in exactly one stream, or a server-only table appears in any stream
//   - a query lacks the top-level tenant predicate from the signed token, or has a top-level OR
//   - a query has no Cedar-derived scope subquery, or a subquery is not bound to auth.user_id() and the tenant
//   - a query uses client-controlled or unscoped parameters (subscription./connection. parameters, auth.parameters())
//   - a query selects * or a column the blueprint does not list
//   - the publication does not list exactly the synced and parameter tables
//   - the committed client schemas are stale
// Usage: node tools/check-sync-config.ts [sync-config.yaml]   (default: .local/powersync/sync-config.yaml)
import { existsSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { type Blueprint, LOCAL_DIR, SPIKE_DIR, loadBlueprint, syncedTables } from './blueprint.ts';
import { generateClientSchema, publishedTables, scopeSubquery, tenantPredicate } from './gen-sync-config.ts';

const norm = (s: string) => s.replace(/\s+/g, ' ').trim();

// Splits on a keyword at parenthesis depth 0, outside quotes.
export function splitTopLevel(expr: string, keyword: 'AND' | 'OR'): string[] {
  const parts: string[] = [];
  let depth = 0;
  let quote: string | null = null;
  let start = 0;
  const kw = ` ${keyword} `;
  for (let i = 0; i < expr.length; i++) {
    const c = expr[i];
    if (quote) {
      if (c === quote) quote = null;
      continue;
    }
    if (c === "'" || c === '"') quote = c;
    else if (c === '(') depth++;
    else if (c === ')') depth--;
    else if (depth === 0 && expr.slice(i, i + kw.length).toUpperCase() === kw) {
      parts.push(expr.slice(start, i).trim());
      start = i + kw.length;
      i += kw.length - 1;
    }
  }
  parts.push(expr.slice(start).trim());
  return parts;
}

const QUERY_RE = /^SELECT (.+?) FROM ("?)([A-Za-z_][A-Za-z0-9_%]*)\2(?: AS ([A-Za-z_][A-Za-z0-9_]*))? WHERE (.+)$/i;
const FORBIDDEN = [/subscription\.parameter/i, /connection\.parameter/i, /auth\.parameters\s*\(/i, /request\.parameters/i, /bucket\./i];

export function tenantTablesInSchema(schemaSql: string): string[] {
  const out: string[] = [];
  for (const m of schemaSql.matchAll(/CREATE TABLE (\w+) \(([\s\S]*?)\n\)/g)) {
    if (/^\s*tenant_id\s/m.test(m[2])) out.push(m[1]);
  }
  return out;
}

export interface CheckInput {
  bp: Blueprint;
  yamlText: string;
  schemaSql: string;
  publicationSql?: string;
  clientSchemas?: Record<string, { text: string; pkg: string }>;
}

export function checkSyncConfig({ bp, yamlText, schemaSql, publicationSql, clientSchemas }: CheckInput): string[] {
  const errors: string[] = [];
  const byName = new Map(bp.tables.map((t) => [t.name, t]));

  for (const t of tenantTablesInSchema(schemaSql)) {
    if (!byName.has(t)) errors.push(`schema table ${t} has tenant_id but no blueprint entry (sync decision missing)`);
  }

  let doc: any;
  try {
    doc = parse(yamlText);
  } catch (e) {
    return [...errors, `sync config is not valid YAML: ${(e as Error).message}`];
  }
  if (doc?.config?.edition !== 3) errors.push('config.edition must be 3 (sync streams)');
  if (doc?.bucket_definitions) errors.push('legacy bucket_definitions are not allowed; generate streams only');
  const streams: Record<string, any> = doc?.streams ?? {};

  const seen = new Map<string, string[]>(); // output table -> streams
  const tenant = norm(tenantPredicate(bp));
  for (const [name, s] of Object.entries(streams)) {
    const queries: string[] = s.queries ?? (s.query ? [s.query] : []);
    if (!queries.length) errors.push(`stream ${name}: no query`);
    const outputs = new Set<string>();
    for (const raw of queries) {
      const sql = norm(String(raw));
      const where = `stream ${name}: ${sql.slice(0, 80)}...`;
      for (const f of FORBIDDEN) if (f.test(sql)) errors.push(`${where} uses forbidden parameter source ${f.source}`);
      const m = QUERY_RE.exec(sql);
      if (!m) {
        errors.push(`${where} does not match SELECT cols FROM table [AS name] WHERE ...`);
        continue;
      }
      const [, cols, , src, alias, cond] = m;
      const out = alias ?? src;
      outputs.add(out);
      const spec = byName.get(out);
      if (!spec) {
        errors.push(`${where} reads unknown table ${out}`);
        continue;
      }
      if (!spec.sync) errors.push(`${where} reads server-only table ${out}`);
      const expectedSrc = spec.partitioned ? `${out}_p%` : out;
      if (src !== expectedSrc) errors.push(`${where} source ${src} should be ${expectedSrc}`);
      const colList = cols.split(',').map((c) => c.trim());
      if (colList.includes('*')) errors.push(`${where} selects *`);
      for (const c of colList) if (c !== '*' && !(c in (spec.columns ?? {}))) errors.push(`${where} selects undeclared column ${c}`);
      if (!colList.includes('id')) errors.push(`${where} must select id`);
      if (splitTopLevel(cond, 'OR').length > 1) errors.push(`${where} has a top-level OR`);
      const conj = splitTopLevel(cond, 'AND').map(norm);
      if (!conj.includes(tenant)) errors.push(`${where} lacks top-level "${tenant}"`);
      const scoped = conj.filter((c) => /\bIN \(/i.test(c));
      if (!scoped.length) errors.push(`${where} has no Cedar-derived scope subquery`);
      for (const c of scoped) {
        const sm = /^(\w+) IN (\(.+\))$/i.exec(c);
        const kinds = Object.keys(bp.scope_kinds);
        if (!sm || !kinds.some((k) => norm(scopeSubquery(bp, k)) === sm[2])) {
          errors.push(`${where} subquery is not a scope lookup bound to auth.user_id() and the tenant: ${c}`);
        }
      }
    }
    for (const o of outputs) seen.set(o, [...(seen.get(o) ?? []), name]);
    if (outputs.size > 1) errors.push(`stream ${name} mixes tables ${[...outputs].join(', ')}`);
  }
  for (const t of syncedTables(bp)) {
    const ss = seen.get(t.name) ?? [];
    if (ss.length !== 1) errors.push(`tenant table ${t.name} must appear in exactly one stream, found ${ss.length} (${ss.join(', ')})`);
  }

  if (publicationSql !== undefined) {
    const { partitioned, plain } = publishedTables(bp);
    const arrays = [...publicationSql.matchAll(/ARRAY\[([^\]]*)\]/g)].map((m) =>
      m[1].split(',').map((x) => x.trim().replace(/'/g, '')).filter(Boolean).sort(),
    );
    const same = (a: string[], b: string[]) => a.join() === [...b].sort().join();
    if (arrays.length !== 2 || !same(arrays[0], partitioned) || !same(arrays[1], plain)) {
      errors.push(`publication must list exactly partitioned [${partitioned}] and plain [${plain}] tables`);
    }
  }
  for (const [file, { text, pkg }] of Object.entries(clientSchemas ?? {})) {
    if (text !== generateClientSchema(bp, pkg)) errors.push(`${file} is stale: run ./run.sh gen`);
  }
  return errors;
}

function main() {
  const path = process.argv[2] ?? join(LOCAL_DIR, 'powersync', 'sync-config.yaml');
  const pubPath = join(LOCAL_DIR, 'powersync', 'publication.sql');
  const read = (p: string) => readFileSync(p, 'utf8');
  const errors = checkSyncConfig({
    bp: loadBlueprint(),
    yamlText: read(path),
    schemaSql: read(join(SPIKE_DIR, 'sql', '01-schema.sql')),
    publicationSql: existsSync(pubPath) ? read(pubPath) : undefined,
    clientSchemas: {
      'app/src/schema.generated.ts': { text: read(join(SPIKE_DIR, 'app/src/schema.generated.ts')), pkg: '@powersync/react-native' },
      'test/schema.generated.ts': { text: read(join(SPIKE_DIR, 'test/schema.generated.ts')), pkg: '@powersync/node' },
    },
  });
  if (errors.length) {
    for (const e of errors) console.error(`[check] FAIL ${e}`);
    process.exit(1);
  }
  console.log('[check] sync config OK: every tenant table decided, each synced table in one stream, every query tenant- and scope-filtered');
}

if (import.meta.url === `file://${process.argv[1]}`) main();
