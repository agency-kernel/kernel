// f-bo-list-tools part 1: table@2 `remember: session`. A list's controls are kept per tenant, person, page and list,
// in the tab's sessionStorage, and forgotten at sign-out.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { forgetRemembered, listMemory, principalOf, rememberKey, REMEMBER_PREFIX } from '@s4/runtime';
import { signOut } from '@s4/runtime/host';

function store() {
  const m = new Map<string, string>();
  return {
    m,
    get length() {
      return m.size;
    },
    key: (i: number) => [...m.keys()][i] ?? null,
    getItem: (k: string) => m.get(k) ?? null,
    setItem: (k: string, v: string) => void m.set(k, v),
    removeItem: (k: string) => void m.delete(k),
  };
}
const jwt = (sub: string) => `x.${btoa(JSON.stringify({ sub })).replace(/=+$/, '')}.y`;

test('remember: the person is the token subject, else the roles', () => {
  assert.equal(principalOf(jwt('a1'), ['tutor']), 'sub:a1');
  assert.equal(principalOf(undefined, ['tutor', 'manager']), 'roles:manager+tutor');
  assert.equal(principalOf('not-a-jwt', ['tutor']), 'roles:tutor');
});

test('remember: kept per tenant, person, page and list; empty values are not kept', () => {
  const s = store();
  listMemory(s, 't1', 'sub:a', 'page.learners').write('list', { q: 'mar', sort: '', 'f.status': 'active', page: '2' });
  assert.deepEqual(listMemory(s, 't1', 'sub:a', 'page.learners').read('list'), { q: 'mar', 'f.status': 'active', page: '2' });
  for (const [t, who, page, list] of [['t2', 'sub:a', 'page.learners', 'list'], ['t1', 'sub:b', 'page.learners', 'list'], ['t1', 'sub:a', 'page.sessions', 'list'], ['t1', 'sub:a', 'page.learners', 'other']])
    assert.equal(listMemory(s, t, who, page).read(list), null, `REMEMBER KEPT PER TENANT PERSON PAGE LIST: ${t} ${who} ${page} ${list}`);
  listMemory(s, 't1', 'sub:a', 'page.learners').write('list', { q: '' });
  assert.equal(s.m.size, 0, 'nothing set: the entry goes');
});

test('remember: sign-out forgets every kept list, and only those', () => {
  const s = store();
  listMemory(s, 't1', 'sub:a', 'page.learners').write('list', { q: 'x' });
  listMemory(s, 't1', 'sub:a', 'page.sessions').write('list', { q: 'y' });
  s.setItem('other.key', 'kept');
  forgetRemembered(s);
  assert.deepEqual([...s.m.keys()], ['other.key']);
  listMemory(s, 't1', 'sub:a', 'page.learners').write('list', { q: 'x' });
  let went = '';
  signOut({ sessionStorage: s, location: { pathname: '/', assign: (u: string) => void (went = u) } });
  assert.equal([...s.m.keys()].filter((k) => k.startsWith(REMEMBER_PREFIX)).length, 0, 'REMEMBER FORGOTTEN AT SIGN-OUT');
  assert.equal(went, '/');
});

test('remember: a refused or broken store keeps nothing and never throws', () => {
  const bad = { ...store(), getItem: () => '{not json', setItem: () => { throw new Error('quota'); } };
  const mem = listMemory(bad as any, 't', 'w', 'p');
  assert.equal(mem.read('list'), null);
  mem.write('list', { q: 'x' });
  assert.equal(listMemory(undefined, 't', 'w', 'p').read('list'), null);
});

// rev8 #51 NIT 3: a list narrowed to the page's record is kept apart per record; route arguments the list does not
// use are not in its key (a drawer opening keeps the same list).
test('remember: a list narrowed to a record is kept per record', () => {
  assert.notEqual(rememberKey('list', { learner_id: '1' }), rememberKey('list', { learner_id: '2' }), 'REMEMBER KEPT PER RECORD');
  assert.equal(rememberKey('list', null), 'list');
  assert.equal(rememberKey('list', {}), 'list');
  assert.equal(rememberKey('list', { learner_id: '1' }), 'list?learner_id=1');
  assert.equal(rememberKey('list', { b: '2', a: '1', c: '' }), 'list?a=1&b=2');
});
