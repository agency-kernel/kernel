// Overlay patches are tenant input: a patch path must never reach the prototype chain.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { expandPage } from '@s4/compiler';
import type { ReasonCode } from '@s4/schema';

const page = () => ({
  format: 'ui/1',
  id: 'page.x',
  route: '/x',
  title: 'x',
  layout: { type: 'stack', id: 'root', children: [{ type: 'block', id: 'b', block: 'tile@1', props: { label: 'x', value: 'v' } }] },
});

for (const path of ['__proto__.polluted', 'props.__proto__.polluted', 'constructor.prototype.polluted', 'props.constructor.prototype.polluted', 'prototype.polluted']) {
  test(`overlay set "${path}" is rejected and pollutes nothing`, () => {
    const errors: ReasonCode[] = [];
    const out = expandPage({ ...page(), patch: [{ set: { node: 'b', [path]: 'yes' } }] }, {}, errors);
    assert.equal(({} as any).polluted, undefined, 'Object.prototype polluted');
    assert.equal((Object.prototype as any).polluted, undefined);
    assert.deepEqual(errors.map((e) => e.code), ['ui.patch.forbidden_path']);
    assert.deepEqual(errors[0].params, { page: 'page.x', node: 'b', path });
    assert.equal(JSON.stringify(out.layout).includes('polluted'), false);
  });
}

test('overlay set walks own properties only (an inherited key is not followed)', () => {
  const errors: ReasonCode[] = [];
  const out = expandPage({ ...page(), patch: [{ set: { node: 'b', 'props.toString.x': 'y', 'props.hasOwnProperty': 'z' } }] }, {}, errors);
  assert.deepEqual(errors, []);
  const b = out.layout.children[0];
  assert.deepEqual(Object.keys(b.props).sort(), ['hasOwnProperty', 'label', 'toString', 'value']);
  assert.deepEqual(b.props.toString, { x: 'y' });
  assert.equal(typeof Object.prototype.toString, 'function');
});
