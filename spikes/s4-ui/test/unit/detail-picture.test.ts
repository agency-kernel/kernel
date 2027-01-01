// k-person-picture: `detail@1`'s `picture` names a file field the query reads; the validator refuses a field the query
// does not read and one that is not a file (it would always show the initials).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { bundleFor } from './helpers.ts';

const T = 'oakridge-tutoring';
const codes = (picture: string) =>
  bundleFor(T, (f: any) => {
    const visit = (n: any) => {
      if (!n || typeof n !== 'object') return;
      if (n.block === 'detail@1' && n.props?.query === 'q.learner.one') n.props.picture = picture;
      for (const v of Object.values(n)) (Array.isArray(v) ? v : [v]).forEach(visit);
    };
    visit(f.pages['page.learners']);
  }).errors.map((e: any) => `${e.code}:${e.params?.field ?? ''}`);

test('k-person-picture the validator refuses a picture that is not a file field, or one the query does not read', () => {
  assert.ok(codes('first_name').includes('ui.detail.picture_not_file:first_name'), 'A PICTURE IS A FILE FIELD');
  assert.ok(codes('no_such_field').includes('ui.ref.unknown_field:no_such_field'), 'A PICTURE IS A FIELD THE QUERY READS');
  assert.deepEqual(codes('first_name').filter((c) => c.startsWith('ui.ref.unknown_field')), [], 'a field the query reads is known');
});
