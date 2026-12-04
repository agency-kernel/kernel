// The native app uses no DOM (KN-3 guardrail): every file the native bundle compiles from this spike (native/src,
// native/app, native/entry.ts, and the native renderers that live with their web blocks, web/src/blocks/*/native.tsx)
// reads no `window`, `document`, `localStorage` or `sessionStorage`, nor `globalThis.<one of them, location or
// history>`, also through a cast (`(globalThis as any).document`), `self` or `global`, nor hands the global object on
// whole (`const g = globalThis`); a device has none of them. The only exceptions are browser-only `.web.ts(x)` files listed in
// native/web-only.json, each with its reason and a device sibling. The scan reads the TypeScript syntax tree, so comments,
// strings and property names (`node.document`) never count.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';

const ROOT = fileURLToPath(new URL('../..', import.meta.url));
const GLOBALS = new Set(['window', 'document', 'localStorage', 'sessionStorage']);
const VIA_GLOBAL_THIS = new Set([...GLOBALS, 'location', 'history']);
// the names of the global object itself: a device has globalThis, but a browser's window is reached through it
const GLOBAL_OBJECT = new Set(['globalThis', 'self', 'global']);

/** The expression under parentheses, `as`, `satisfies`, `<T>` and `!`. */
function bare(e: ts.Expression): ts.Expression {
  while (ts.isParenthesizedExpression(e) || ts.isAsExpression(e) || ts.isSatisfiesExpression(e) || ts.isNonNullExpression(e) || ts.isTypeAssertionExpression(e)) e = e.expression;
  return e;
}
/** The node that uses this expression, above any parentheses, casts and `!` around it. */
function user(n: ts.Node): ts.Node {
  let p = n.parent;
  while (p && (ts.isParenthesizedExpression(p) || ts.isAsExpression(p) || ts.isSatisfiesExpression(p) || ts.isNonNullExpression(p) || ts.isTypeAssertionExpression(p))) p = p.parent;
  return p;
}
const isGlobalObject = (e: ts.Expression) => {
  const b = bare(e);
  return ts.isIdentifier(b) && GLOBAL_OBJECT.has(b.text);
};

/** DOM uses in one source: `[line, what]`. */
export function domUses(src: string, name = 'x.tsx'): [number, string][] {
  const sf = ts.createSourceFile(name, src, ts.ScriptTarget.Latest, true, name.endsWith('x') ? ts.ScriptKind.TSX : ts.ScriptKind.TS);
  const out: [number, string][] = [];
  const at = (n: ts.Node, what: string) => out.push([sf.getLineAndCharacterOfPosition(n.getStart()).line + 1, what]);
  const visit = (n: ts.Node) => {
    if (ts.isIdentifier(n) && GLOBALS.has(n.text)) {
      const p = n.parent;
      // a property name, an object key, an import or export name, a declaration's own name: not the global
      const named =
        (ts.isPropertyAccessExpression(p) && p.name === n) ||
        ((ts.isPropertyAssignment(p) || ts.isPropertySignature(p) || ts.isPropertyDeclaration(p) || ts.isMethodDeclaration(p)) && p.name === n) ||
        ts.isJsxAttribute(p) ||
        ts.isImportSpecifier(p) ||
        ts.isExportSpecifier(p) ||
        ts.isQualifiedName(p);
      if (!named) at(n, n.text);
    }
    if (ts.isPropertyAccessExpression(n) && isGlobalObject(n.expression) && VIA_GLOBAL_THIS.has(n.name.text)) at(n, `globalThis.${n.name.text}`);
    if (ts.isElementAccessExpression(n) && isGlobalObject(n.expression)) at(n, 'globalThis[...]');
    // the global object handed on whole (`const g = globalThis`, `f(self)`): what is read from it can no longer be seen
    if (ts.isIdentifier(n) && GLOBAL_OBJECT.has(n.text) && ts.isExpression(n) && !(ts.isPropertyAccessExpression(n.parent) && n.parent.name === n)) {
      const u = user(n);
      const read = (ts.isPropertyAccessExpression(u) || ts.isElementAccessExpression(u)) && bare(u.expression) === n;
      const declared = (ts.isVariableDeclaration(u) || ts.isParameter(u) || ts.isPropertyAssignment(u) || ts.isBindingElement(u)) && (u as any).name === n;
      if (!read && !declared && !ts.isTypeQueryNode(u) && !ts.isQualifiedName(u)) at(n, `${n.text} handed on`);
    }
    ts.forEachChild(n, visit);
  };
  visit(sf);
  return out;
}

function files(dir: string): string[] {
  if (!existsSync(dir)) return [];
  return readdirSync(dir).flatMap((f) => {
    const p = join(dir, f);
    if (f === 'node_modules' || f.startsWith('.')) return [];
    return statSync(p).isDirectory() ? files(p) : /\.(ts|tsx)$/.test(f) && !f.endsWith('.d.ts') ? [p] : [];
  });
}

/** Every source the native bundle compiles from the spike, relative to it. */
export function nativeSources(): string[] {
  const blocks = files(join(ROOT, 'web/src/blocks')).filter((p) => /\/native\.tsx?$/.test(p));
  const entry = join(ROOT, 'native/entry.ts');
  return [...files(join(ROOT, 'native/src')), ...files(join(ROOT, 'native/app')), ...(existsSync(entry) ? [entry] : []), ...blocks].map((p) => relative(ROOT, p)).sort();
}

const declared: Record<string, string> = JSON.parse(readFileSync(join(ROOT, 'native/web-only.json'), 'utf8')).files;
const webOnly = (p: string) => /\.web\.tsx?$/.test(p);

test('the scan finds the DOM and nothing else', () => {
  const src = [
    '// window.x in a comment, document too',
    'const s = "window.document";',
    'const a = window.innerWidth;',
    'document.title = `x`;',
    'const o = { window: 1, document: 2 }; o.document;',
    'globalThis.location.hash;',
    'globalThis.fetch;',
    "const k = globalThis['document'];",
    'sessionStorage.getItem("k");',
    'type T = { window: number };',
  ].join('\n');
  assert.deepEqual(domUses(src), [
    [3, 'window'],
    [4, 'document'],
    [6, 'globalThis.location'],
    [8, 'globalThis[...]'],
    [9, 'sessionStorage'],
  ]);
});

test('the scan sees the global object through casts, `self`, `global` and aliases', () => {
  const src = [
    '(globalThis as any).localStorage.getItem("k");',
    '(globalThis as any).__route = 1;',
    'const g = globalThis;',
    'self.document;',
    '(global as any)!["x"];',
    '((globalThis satisfies object) as any).history.back();',
  ].join('\n');
  assert.deepEqual(domUses(src), [
    [1, 'globalThis.localStorage'],
    [3, 'globalThis handed on'],
    [4, 'globalThis.document'],
    [5, 'globalThis[...]'],
    [6, 'globalThis.history'],
  ]);
});

test('native code uses no DOM, except the declared browser-only files', () => {
  const srcs = nativeSources();
  assert.ok(srcs.includes('native/src/registry.tsx'), 'the scan reads the native sources');
  const found = srcs
    .filter((p) => !declared[p])
    .flatMap((p) => domUses(readFileSync(join(ROOT, p), 'utf8'), p).map(([line, what]) => `${p}:${line}: ${what}`));
  assert.deepEqual(found, [], 'a device has no DOM: move the use behind a declared .web.ts(x) file (native/web-only.json)');
});

test('every browser-only file is declared with a reason and a device sibling; no entry is stale', () => {
  const srcs = nativeSources();
  const undeclared = srcs.filter((p) => webOnly(p) && !declared[p]);
  assert.deepEqual(undeclared, [], 'declare each .web.ts(x) file in native/web-only.json, with its reason');
  for (const [p, why] of Object.entries(declared)) {
    assert.ok(webOnly(p), `${p}: only .web.ts(x) files may be declared`);
    assert.ok(srcs.includes(p), `${p}: declared but not there (stale entry)`);
    assert.ok(typeof why === 'string' && why.length >= 20, `${p}: give the reason`);
    const sibling = p.replace(/\.web(\.tsx?)$/, '$1');
    assert.ok(srcs.includes(sibling) || srcs.includes(sibling.replace(/\.ts$/, '.tsx')) || srcs.includes(sibling.replace(/\.tsx$/, '.ts')), `${p}: no device sibling ${sibling}`);
  }
});
