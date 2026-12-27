// G-PCL-31: a duration setting is shown as an amount and a unit people pick (G-PCL-30), so its label names no unit:
// "Minutes after the end when..." over "7 days" reads wrong. Every pack's keys that declare a `unit` have labels
// without a unit word, in every language the pack ships. A key without a unit (a plain number) may keep one.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parse } from 'yaml';

const PACKS = join(import.meta.dirname, '..', '..', '..', '..', 'packs');
/** Unit words, English and French, singular and plural, as whole words. */
const UNIT_WORD = /\b(minutes?|seconds?|hours?|days?|secondes?|heures?|jours?)\b/i;

/** Each pack's duration keys (those declaring a `unit`) and their label keys. */
function durationLabels(): { pack: string; key: string; label: string }[] {
  const out: { pack: string; key: string; label: string }[] = [];
  for (const pack of readdirSync(PACKS)) {
    const reg = join(PACKS, pack, 'config-registry.yaml');
    if (!existsSync(reg)) continue;
    for (const k of (parse(readFileSync(reg, 'utf8'))?.keys ?? []) as any[]) if (k?.unit && k.label) out.push({ pack, key: k.key, label: k.label });
  }
  return out;
}

test('G-PCL-31 DURATION LABELS: the packs declare duration keys, each with a label', () => {
  const d = durationLabels();
  assert.ok(d.length > 30, `found ${d.length}`);
  assert.ok(d.some((x) => x.key === 'occurrence.justify_window_minutes'));
});

test('G-PCL-31 DURATION LABELS: a key drawn as a duration names no unit in its label, in any language', () => {
  const bad: string[] = [];
  let seen = 0;
  for (const { pack, key, label } of durationLabels()) {
    const dir = join(PACKS, pack, 'i18n');
    for (const f of existsSync(dir) ? readdirSync(dir).filter((n) => /^[a-z]{2}\.yaml$/.test(n)) : []) {
      const text = (parse(readFileSync(join(dir, f), 'utf8')) ?? {})[label];
      if (typeof text !== 'string') continue;
      seen++;
      if (UNIT_WORD.test(text)) bad.push(`${pack}/${f} ${key}: ${text}`);
    }
  }
  assert.ok(seen > 60, `labels read: ${seen}`);
  assert.deepEqual(bad, [], 'A DURATION LABEL NAMES NO UNIT');
});

/** A unit's words in each language a pack ships, singular and plural. */
const UNIT_WORDS: Record<string, Record<string, RegExp>> = {
  seconds: { en: /\bseconds?\b/i, fr: /\bsecondes?\b/i },
  minutes: { en: /\bminutes?\b/i, fr: /\bminutes?\b/i },
  hours: { en: /\bhours?\b/i, fr: /\bheures?\b/i },
  days: { en: /\bdays?\b/i, fr: /\bjours?\b/i },
};

test('G-PCL-31 DURATION HELP: a duration key an agency sets names its unit in its help or its sentence, in every language', () => {
  // The agency console reads a key's label and help from /v1/settings/explain and draws a plain number box: with the
  // label free of units, the help (or the sentence) is where the console says what the number counts (rev6 #301).
  const bad: string[] = [];
  let seen = 0;
  for (const pack of readdirSync(PACKS)) {
    const reg = join(PACKS, pack, 'config-registry.yaml');
    const ui = join(PACKS, pack, 'config-registry.ui.yaml');
    if (!existsSync(reg) || !existsSync(ui)) continue;
    const shown = (parse(readFileSync(ui, 'utf8'))?.keys ?? {}) as Record<string, { help?: string }>;
    const dir = join(PACKS, pack, 'i18n');
    for (const lang of ['en', 'fr']) {
      const texts: Record<string, string> = {};
      for (const f of readdirSync(dir).filter((n) => n === `${lang}.yaml` || n === `registry.${lang}.yaml`)) Object.assign(texts, parse(readFileSync(join(dir, f), 'utf8')) ?? {});
      for (const k of (parse(readFileSync(reg, 'utf8'))?.keys ?? []) as any[]) {
        if (!k?.unit || !(k.scopes ?? []).includes('tenant')) continue;
        const words = UNIT_WORDS[k.unit];
        assert.ok(words, `unit ${k.unit} of ${k.key} has its words here`);
        seen++;
        const said = `${texts[shown[k.key]?.help ?? ''] ?? ''} ${texts[`registry.sentence.${k.key}`] ?? ''}`;
        if (!words[lang].test(said)) bad.push(`${pack} ${lang} ${k.key} (${k.unit})`);
      }
    }
  }
  assert.ok(seen > 40, `keys read: ${seen}`);
  assert.deepEqual(bad, [], 'A DURATION KEY AN AGENCY SETS NAMES ITS UNIT IN ITS HELP');
});
