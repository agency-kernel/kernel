// G-PCL-14: a two-line cell (a column's `secondary` field). An empty second field draws no second line, never a dash;
// a long address breaks after its `@` and before its dots or slashes on a narrow screen, not mid-word.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement, Fragment } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { blankValue } from '@s4/runtime';
import { breakable, CellFrame, secondLine } from '../../web/src/formats.tsx';

const ctx = { locale: 'en' } as never;
const html = (node: unknown) => renderToStaticMarkup(createElement(Fragment, null, node as never));

test('G-PCL-14: an empty second field gives no second line, so no dash under the value', () => {
  for (const v of [undefined, null, '', '   ', []]) {
    assert.equal(blankValue(v), true, `blank: ${JSON.stringify(v)}`);
    assert.equal(secondLine(v, '—', undefined, ctx), undefined, `no second line for ${JSON.stringify(v)}`);
  }
  for (const v of [0, false, 'x', ['a']]) assert.equal(blankValue(v), false, `not blank: ${JSON.stringify(v)}`);
  const cell = html(createElement(CellFrame, { secondary: secondLine(null, '—', undefined, ctx), children: 'Ana Martin' }));
  assert.equal(cell, 'Ana Martin', 'an empty second field leaves the value alone');
  assert.doesNotMatch(cell, /—|cell-secondary/);
});

test('G-PCL-14: a second line with text keeps it, under the value', () => {
  const cell = html(createElement(CellFrame, { secondary: secondLine('INV-7', 'INV-7', undefined, ctx), children: 'Ana Martin' }));
  assert.match(cell, /<span class="cell-secondary">INV-7<\/span>/);
});

test('G-PCL-14: an address may break after its @ and before its dots, nowhere else', () => {
  assert.equal(html(breakable('ana.martin@example.test')), 'ana<wbr/>.martin@<wbr/>example<wbr/>.test');
  assert.equal(html(breakable('docs/terms.pdf')), 'docs<wbr/>/terms<wbr/>.pdf');
  assert.equal(html(secondLine('a@example.test', 'a@example.test', undefined, ctx)), 'a@<wbr/>example<wbr/>.test');
  // the text a reader copies is unchanged: <wbr> adds no character
  assert.equal(html(breakable('ana.martin@example.test')).replaceAll('<wbr/>', ''), 'ana.martin@example.test');
});

test('G-PCL-14: plain text and sentences are left as they are', () => {
  assert.equal(breakable('Ana Martin'), 'Ana Martin');
  assert.equal(breakable('Paid on 3 Jan. Thanks'), 'Paid on 3 Jan. Thanks');
  assert.equal(breakable('12'), '12');
  // rev5 #197: a number or an abbreviation with a dot or a slash is no address
  assert.equal(breakable('3.5'), '3.5');
  assert.equal(breakable('N/A'), 'N/A');
  assert.equal(breakable('v1.2'), 'v1.2');
});
