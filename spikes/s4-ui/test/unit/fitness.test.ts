// Fitness test for the UI code (rules H1 and H6 of docs/lessons.md, guard GA1): no compiler, runtime, schema, web,
// native or console source names an entity, role, relationship, status or site declared in a pack, or in the spike's
// own agencies (fixtures/), and none compares a role, type or status with a literal.
// Pack names come from the one extraction the Rust scanner makes (crates/fitness/generated/pack-names.json, kept
// fresh by `pack_names_json_is_fresh`); sources are read with the TypeScript parser, so comments, regex literals
// and template literals are told apart exactly. Matching is per identifier word, case- and number-insensitive,
// like the Rust scan. Exceptions only through fitness.allow.json, each covering at most `max` findings, and
// fitness.console.json for the console.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync, statSync, existsSync } from 'node:fs';
import { join, relative } from 'node:path';
import { parse } from 'yaml';
import ts from 'typescript';

const SPIKE = join(import.meta.dirname, '..', '..');
const REPO = join(SPIKE, '..', '..');
const SOURCES = ['compiler/src', 'runtime/src', 'schema/src', 'web/src', 'native/src', 'native/App.tsx', 'native/index.ts', 'console/src', 'console/vite.config.ts'];

function walk(p: string, exts: string[]): string[] {
  if (!existsSync(p)) return [];
  if (statSync(p).isFile()) return [p];
  return readdirSync(p)
    .flatMap((n) => (['node_modules', 'dist', 'out'].includes(n) ? [] : walk(join(p, n), exts)))
    .filter((f) => exts.some((e) => f.endsWith(e)));
}

/** Identifier words, as `words` in crates/fitness: camelCase split, `-` read as `_`, lower case. */
export function words(text: string): string[] {
  const out: string[] = [];
  for (const run of text.match(/[A-Za-z0-9_-]+/g) ?? []) {
    const w = run
      .replace(/([a-z0-9])([A-Z])/g, '$1_$2')
      .replace(/-/g, '_')
      .toLowerCase()
      .replace(/^_+|_+$/g, '');
    if (w) out.push(w);
  }
  return out;
}

/** Case- and number-insensitive form, as `fold` in crates/fitness. */
export function fold(w: string): string {
  w = w.toLowerCase().replace(/-/g, '_');
  if (w.endsWith('ies')) return `${w.slice(0, -3)}y`;
  if (['sses', 'xes', 'ches', 'shes'].some((e) => w.endsWith(e))) return w.slice(0, -2);
  if (w.endsWith('s') && !w.endsWith('ss') && w.length > 1) return w.slice(0, -1);
  return w;
}

type Names = Map<string, { name: string; kind: string }>; // folded -> declared

export function packNames(namesJson: string, fixturesDir?: string): Names {
  const n: Names = new Map();
  const add = (kind: string, v: unknown) => {
    if (typeof v === 'string' && v && !n.has(fold(v))) n.set(fold(v), { name: v, kind });
  };
  for (const [kind, list] of Object.entries<string[]>(JSON.parse(readFileSync(namesJson, 'utf8')))) {
    list.forEach((v) => add(kind, v));
  }
  if (fixturesDir) {
    for (const f of walk(join(fixturesDir, 'tenants'), ['cedar.yaml'])) {
      for (const [role, r] of Object.entries<any>(parse(readFileSync(f, 'utf8'))?.roles ?? {})) {
        add('role', role);
        (r?.attributes?.org_units ?? []).forEach((s: string) => add('site', s));
      }
    }
    for (const e of Object.keys(parse(readFileSync(join(fixturesDir, 'core', 'entities.yaml'), 'utf8')) ?? {})) {
      add('entity', e);
    }
  }
  return n;
}

const NAMES_JSON = join(REPO, 'crates', 'fitness', 'generated', 'pack-names.json');

type Finding = { rule: string; file: string; line: number; what: string; detail: string };
type Text = { line: number; text: string };

/** Texts a source can carry a name in: string, template and JSX text, unquoted keys of object literals and types,
 * enum members. Variable, class member and function names are code, not data. */
export function texts(file: string, src: string): Text[] {
  const sf = ts.createSourceFile(file, src, ts.ScriptTarget.Latest, true, file.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const out: Text[] = [];
  const at = (n: ts.Node) => sf.getLineAndCharacterOfPosition(n.getStart(sf)).line + 1;
  const visit = (n: ts.Node) => {
    // `from './draft'` names a source file, not data.
    if (ts.isStringLiteral(n) && (ts.isImportDeclaration(n.parent) || ts.isExportDeclaration(n.parent))) return;
    if (ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n) || ts.isTemplateHead(n) || ts.isTemplateMiddle(n) || ts.isTemplateTail(n)) {
      out.push({ line: at(n), text: n.text });
    } else if (ts.isJsxText(n)) {
      out.push({ line: at(n), text: n.text });
    } else if ((ts.isPropertyAssignment(n) || ts.isPropertySignature(n)) && ts.isIdentifier(n.name)) {
      out.push({ line: at(n.name), text: n.name.text });
    } else if (ts.isEnumMember(n) && ts.isIdentifier(n.name)) {
      out.push({ line: at(n.name), text: n.name.text });
    }
    ts.forEachChild(n, visit);
  };
  visit(sf);
  return out;
}

/** Label keys declared in i18n files (the spike's and the packs'): read as a whole, like the declared reason codes
 * and config keys in the Rust scan. `runtime.signed` is a label key, not the status `signed` written into code. */
export function declaredKeys(): Set<string> {
  const files = [
    ...walk(join(SPIKE, 'fixtures', 'core'), ['.yaml']).filter((f) => /i18n\.[a-z]+\.yaml$/.test(f)),
    ...readdirSync(join(REPO, 'packs')).flatMap((p) => walk(join(REPO, 'packs', p, 'i18n'), ['.yaml'])),
  ];
  return new Set(files.flatMap((f) => Object.keys(parse(readFileSync(f, 'utf8')) ?? {})));
}
const DECLARED = declaredKeys();
/** The console's own dotted label keys, for its own sources only: they hide nothing in the renderer, and a key of one
 * bare word is still read as a word. */
const CONSOLE_KEYS = ['i18n', 'screens'].flatMap((d) => Object.keys(JSON.parse(readFileSync(join(SPIKE, 'console', 'src', d, 'en.json'), 'utf8')))).filter((k) => k.includes('.'));
const CONSOLE_DECLARED = new Set([...DECLARED, ...CONSOLE_KEYS]);

export function scanNames(file: string, src: string, names: Names, declared: Set<string> = DECLARED): Finding[] {
  const out: Finding[] = [];
  for (const t of texts(file, src)) {
    if (declared.has(t.text)) continue;
    const seen = new Set<string>();
    for (const w of words(t.text)) {
      const hit = names.get(fold(w));
      if (hit && !seen.has(hit.name)) {
        seen.add(hit.name);
        out.push({ rule: 'H1', file, line: t.line, what: w, detail: `${hit.kind} name ${hit.name} in ${JSON.stringify(t.text)}` });
      }
    }
  }
  return out;
}

// `type`, `kind` and ARIA `role` are the ui/1 and platform vocabulary; pack data reaches the renderer as role sets,
// entity types and statuses, which are never compared with a literal (pack names are caught by scanNames).
const SUBJECT = /\b(roles|principal|entity|entity_type|entityType|record_status|recordStatus|lifecycle)\b/;
const isText = (n: ts.Node) => ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n) || ts.isTemplateExpression(n);
const EQ = new Set([ts.SyntaxKind.EqualsEqualsEqualsToken, ts.SyntaxKind.ExclamationEqualsEqualsToken, ts.SyntaxKind.EqualsEqualsToken, ts.SyntaxKind.ExclamationEqualsToken]);

export function scanComparisons(file: string, src: string): Finding[] {
  const sf = ts.createSourceFile(file, src, ts.ScriptTarget.Latest, true, file.endsWith('.tsx') ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const out: Finding[] = [];
  const push = (n: ts.Node) =>
    out.push({ rule: 'H6', file, line: sf.getLineAndCharacterOfPosition(n.getStart(sf)).line + 1, what: n.getText(sf).replace(/\s+/g, ' '), detail: 'comparison of a role, type or status with a literal' });
  const visit = (n: ts.Node) => {
    if (ts.isBinaryExpression(n) && EQ.has(n.operatorToken.kind)) {
      const [a, b] = [n.left, n.right];
      if ((isText(b) && SUBJECT.test(a.getText(sf))) || (isText(a) && SUBJECT.test(b.getText(sf)))) push(n);
    } else if (ts.isCallExpression(n) && ts.isPropertyAccessExpression(n.expression) && ['includes', 'startsWith', 'endsWith', 'has'].includes(n.expression.name.text)) {
      if (n.arguments[0] && isText(n.arguments[0]) && SUBJECT.test(n.expression.expression.getText(sf))) push(n);
    } else if (ts.isSwitchStatement(n) && SUBJECT.test(n.expression.getText(sf))) {
      for (const c of n.caseBlock.clauses) if (ts.isCaseClause(c) && isText(c.expression)) push(c.expression);
    }
    ts.forEachChild(n, visit);
  };
  visit(sf);
  return out;
}

/** `pending`: the open pull request whose code the entry is for. Until that code lands the entry matches nothing and is
 * not stale, so the two may land in either order; the next edit of the list drops the mark. */
type Allow = { rule: string; file: string; what: string; max?: number; reason: string; pending?: string };
export const stale = (entries: Allow[], found: Finding[]): Allow[] => entries.filter((a) => !a.pending && !found.some((f) => matches(a, f)));
const read = (f: string) => JSON.parse(readFileSync(join(import.meta.dirname, f), 'utf8'));
const consoleOnly: { words: { what: string; reason: string }[]; allow: Allow[] } = read('fitness.console.json');
const allow: Allow[] = [...read('fitness.allow.json').allow, ...consoleOnly.allow];
/** A word the console uses for something of the platform or the page (fitness.console.json `words`). */
const isConsoleWord = (f: Finding) => f.rule === 'H1' && f.file.startsWith('console/') && consoleOnly.words.some((w) => fold(w.what) === fold(f.what));
const matches = (a: Allow, f: Finding) =>
  a.rule === f.rule && a.file === f.file && (f.rule === 'H1' ? fold(a.what) === fold(f.what) : a.what === f.what);

/** Findings not covered: each entry covers at most `max` (default 1) findings, in file order. */
export function unallowed(entries: Allow[], found: Finding[]): Finding[] {
  const left = entries.map((a) => a.max ?? 1);
  const sorted = [...found].sort((x, y) => x.file.localeCompare(y.file) || x.line - y.line);
  return sorted.filter((f) => {
    const i = entries.findIndex((a, k) => left[k] > 0 && matches(a, f));
    if (i < 0) return true;
    left[i]--;
    return false;
  });
}

function scanAll() {
  const names = packNames(NAMES_JSON, join(SPIKE, 'fixtures'));
  const files = SOURCES.flatMap((s) => walk(join(SPIKE, s), ['.ts', '.tsx']));
  const found: Finding[] = [];
  for (const f of files) {
    const rel = relative(SPIKE, f);
    const src = readFileSync(f, 'utf8');
    found.push(...scanNames(rel, src, names, rel.startsWith('console/') ? CONSOLE_DECLARED : DECLARED), ...scanComparisons(rel, src));
  }
  return { names, files, found };
}

test('H1/H6: renderer, compiler, schema and console code hold no pack names and no comparisons with type literals', () => {
  const { names, files, found } = scanAll();
  assert.ok(names.size > 20, `pack names were not read (${names.size})`);
  assert.ok(files.length > 15, `sources were not read (${files.length})`);
  for (const s of SOURCES) assert.ok(files.some((f) => relative(SPIKE, f).startsWith(s)), `${s}: no source was read`);
  const bad = unallowed(allow, found.filter((f) => !isConsoleWord(f)));
  assert.deepEqual(bad, [], bad.map((f) => `${f.rule} ${f.file}:${f.line}: ${f.what} (${f.detail})`).join('\n'));
});

test('fitness.allow.json entries have a reason and still match', () => {
  const { found } = scanAll();
  for (const a of allow) {
    assert.ok(a.reason.length > 10, `${a.file} ${a.what}: no reason`);
    if (a.pending !== undefined) assert.match(a.pending, /^#\d+$/, `${a.file} ${a.what}: pending names a pull request`);
  }
  assert.deepEqual(stale(allow, found).map((a) => `${a.file} ${a.what}`), [], 'stale entries');
});

test('a console word has a reason, is used, and is never a role or an entity', () => {
  const { found } = scanAll();
  const json = JSON.parse(readFileSync(NAMES_JSON, 'utf8'));
  const kinds = new Set(['status', 'command', 'relationship']);
  for (const w of consoleOnly.words) {
    assert.ok(w.reason.length > 10, `${w.what}: no reason`);
    assert.ok(found.some((f) => isConsoleWord(f) && fold(f.what) === fold(w.what)), `unused word: ${w.what}`);
    for (const [kind, list] of Object.entries<string[]>(json)) if (!kinds.has(kind)) assert.ok(!list.some((v) => fold(v) === fold(w.what)), `${w.what} is a ${kind} name: use a counted entry`);
  }
  const f = (file: string, what: string): Finding => ({ rule: 'H1', file, line: 1, what, detail: '' });
  assert.ok(isConsoleWord(f('console/src/x.tsx', 'drafts')));
  assert.ok(!isConsoleWord(f('web/src/x.tsx', 'draft')) && !isConsoleWord(f('console/src/x.tsx', 'tutor')));
});

test('pack names come from the Rust extraction, lists in pack YAML included', () => {
  const json = JSON.parse(readFileSync(NAMES_JSON, 'utf8'));
  for (const k of ['entity', 'status', 'role', 'relationship']) assert.ok(json[k]?.length, `${k} missing in pack-names.json`);
  const names = packNames(NAMES_JSON);
  for (const list of Object.values<string[]>(json)) for (const v of list) assert.ok(names.has(fold(v)), v);
});

test('the scanners report a broken renderer', () => {
  const names = packNames(NAMES_JSON, join(SPIKE, 'fixtures'));
  const src = [
    '// a comment naming tutor is ignored',
    'export function Row({ p }: any) {',
    "  if (p.role === 'coordinator') return null;",
    '  const label = p.status == "planned" ? \'Soon\' : \'Later\';',
    "  return p.roles.includes('some_future_role') ? label : 'Occurrence';",
    "  // p.entity_type === 'x' in a comment is ignored",
    '}',
    'function g(r: any) {',
    "  return r.entity_type !== 'visit' && r.principal.roles.includes('night_nurse');",
    '}',
  ].join('\n');
  const n = scanNames('x.tsx', src, names).map((f) => fold(f.what));
  assert.deepEqual(n.sort(), ['coordinator', 'occurrence', 'planned']);
  const c = scanComparisons('x.tsx', src).map((f) => f.what);
  assert.equal(c.length, 3, c.join('\n'));
  assert.ok(c.some((w) => w.includes("'visit'")));
  assert.ok(c.some((w) => w.includes('some_future_role')));
});

test('H1 matches words in any case or number, template literals and unquoted keys', () => {
  const names = packNames(NAMES_JSON);
  for (const [src, name] of [
    ["const a = 'Coordinator';", 'coordinator'],
    ["const a = 'tutors';", 'tutor'],
    ["const a = '/occurrences/{id}';", 'occurrence'],
    ["const a = 'coordinator,tutor';", 'tutor'],
    ["const a = 'occurrence.status';", 'occurrence'],
    ["const a = 'role:tutor';", 'tutor'],
    ['const a = `${base}/tutors/${id}`;', 'tutor'],
    ['const a = `coordinator`;', 'coordinator'],
    ['const m = { coordinator: 1 };', 'coordinator'],
    ['type T = { tutor?: string };', 'tutor'],
    ['const x = <b>Tutor</b>;', 'tutor'],
    // Planted cases of the back-office scan (H1): an entity in a dotted command key, a lifecycle command in a path.
    ["const a = 'learner.update';", 'learner'],
    ['const a = `/v1/records/learner/${id}/reactivate`;', 'reactivate'],
  ] as const) {
    const found = scanNames('x.tsx', src, names);
    assert.ok(found.some((f) => fold(f.what) === fold(name)), `${src}: ${name} not reported ${JSON.stringify(found)}`);
  }
  for (const src of ["const a = 'tutor_id';", "const a = 'fail-closed';", 'const tutorName = 1;', "const a = 'runtime.signed';", 'class C { private inProgress = 1; }']) {
    assert.deepEqual(scanNames('x.tsx', src, names), [], src);
  }
});

test('an import path is a file name, and a console label key is declared for the console only', () => {
  const names = packNames(NAMES_JSON);
  assert.deepEqual(scanNames('x.ts', "import { a } from './draft'; export { b } from '../draft';", names), []);
  assert.deepEqual(scanNames('x.ts', "import { a } from './x'; const b = './draft';", names).map((f) => f.what), ['draft']);
  assert.ok(CONSOLE_KEYS.length > 100, `console keys were not read (${CONSOLE_KEYS.length})`);
  const src = "t('lists.archive');";
  assert.deepEqual(scanNames('console/src/x.tsx', src, names, CONSOLE_DECLARED), []);
  assert.deepEqual(scanNames('console/src/x.tsx', "f('archive');", names, CONSOLE_DECLARED).map((f) => f.what), ['archive']);
  assert.deepEqual(scanNames('web/src/x.tsx', src, names).map((f) => f.what), ['archive']);
});

test('a regex literal with a quote does not hide what follows it', () => {
  const names = packNames(NAMES_JSON);
  const src = "const re=/it's/; const r='coordinator'; x.split('//'); const s = 'tutor';";
  assert.deepEqual(scanNames('x.ts', src, names).map((f) => f.what), ['coordinator', 'tutor']);
});

test('an entry that matches nothing is stale unless it waits for a named pull request', () => {
  const e: Allow = { rule: 'H1', file: 'a.ts', what: 'draft', reason: 'one reviewed use' };
  assert.deepEqual(stale([e, { ...e, pending: '#1' }], []), [e]);
  assert.deepEqual(stale([e], [{ rule: 'H1', file: 'a.ts', line: 1, what: 'draft', detail: '' }]), []);
});

test('an allow entry covers at most its count', () => {
  const f = (line: number, what: string): Finding => ({ rule: 'H1', file: 'a.ts', line, what, detail: '' });
  const entries: Allow[] = [{ rule: 'H1', file: 'a.ts', what: 'draft', reason: 'one reviewed use' }];
  assert.equal(unallowed(entries, [f(1, 'draft'), f(9, 'Drafts')]).length, 1);
  assert.equal(unallowed([{ ...entries[0], max: 2 }], [f(1, 'draft'), f(9, 'Drafts')]).length, 0);
});
