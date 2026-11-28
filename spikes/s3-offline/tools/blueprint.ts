// Blueprint types and loader shared by the generator, the checker, the stub API and the tests.
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

export type ConflictRule = 'last_write_wins' | 'field_merge' | 'server_decides';

export interface Scope {
  kind: string;
  column: string;
  where?: string;
}

export interface TableSpec {
  name: string;
  sync: boolean;
  partitioned?: boolean;
  parameter_table?: boolean;
  reason?: string;
  columns?: Record<string, 'text' | 'integer' | 'real'>;
  writable?: string[];
  scopes?: Scope[];
  conflict?: Record<string, ConflictRule>;
}

export interface Blueprint {
  tenant_column: string;
  tenant_claim: string;
  scope_table: string;
  scope_kinds: Record<string, string>;
  tables: TableSpec[];
}

export const SPIKE_DIR = join(dirname(fileURLToPath(import.meta.url)), '..');
export const LOCAL_DIR = join(SPIKE_DIR, '.local');

export function loadBlueprint(path = join(SPIKE_DIR, 'blueprint', 'tables.json')): Blueprint {
  return JSON.parse(readFileSync(path, 'utf8')) as Blueprint;
}

export function syncedTables(bp: Blueprint): TableSpec[] {
  return bp.tables.filter((t) => t.sync);
}

export function conflictRule(t: TableSpec, field: string): ConflictRule {
  return t.conflict?.[field] ?? t.conflict?.default ?? 'last_write_wins';
}
