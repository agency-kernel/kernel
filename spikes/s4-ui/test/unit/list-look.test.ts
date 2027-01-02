// ds-lists: what a look adds to a list.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { listLook } from '@s4/runtime';

test('a theme without the tokens draws the classic list', () => assert.deepEqual(listLook({}), { menu: false, fixed: false }));
