import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync, existsSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';
import { loadRecordContracts, PACKS } from '../../compiler/src/load.ts';

// G107: every named read_model field a blueprint declares (labels, computed, counts, lookups) is a field a query may
// ask for; a kind left out makes the compiler refuse a field the server serves (ui.query.unknown_field).
test('every read_model field kind of every blueprint is readable in queries', () => {
  const contracts = loadRecordContracts();
  let checked = 0;
  for (const pack of readdirSync(PACKS)) {
    const dir = join(PACKS, pack, 'blueprints');
    if (!existsSync(dir)) continue;
    for (const f of readdirSync(dir).filter((x) => x.endsWith('.yaml'))) {
      const b = parse(readFileSync(join(dir, f), 'utf8'));
      for (const [kind, items] of Object.entries<any>(b.read_model ?? {})) {
        if (!Array.isArray(items)) continue;
        for (const x of items) {
          if (!x?.name) continue;
          checked++;
          assert.ok(contracts[b.entity].read.includes(x.name), `G107: ${b.entity}.${x.name} (read_model ${kind}) is readable in queries`);
        }
      }
    }
  }
  assert.ok(checked > 0, 'some read_model fields were checked');
});

test('membership lookups (G73) are readable: person_label and org_unit_label', () => {
  const read = loadRecordContracts().membership.read;
  assert.ok(read.includes('person_label') && read.includes('org_unit_label'), 'G107: membership lookups person_label and org_unit_label are readable in queries');
});

test('the kernel last-change time is readable on every served entity (G-PCB-2)', () => {
  const contracts = loadRecordContracts();
  assert.ok(contracts.ref_item.read.includes('updated_at'), 'G-PCB-2: ref_item.updated_at is readable in queries');
  assert.ok('created_at' in contracts.ref_item.fields, 'G-PCB-2: ref_item.created_at is a field');
});
