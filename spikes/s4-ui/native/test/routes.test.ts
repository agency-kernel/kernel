// The usager app's path for every document route and back (native/src/shell/routes.ts): the role home is `/`, a page
// its id, a record its page and id; args other than the record's ride in the query; anything else is no route.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { locFor, pathFor } from '../src/shell/routes.ts';

test('every route has one path and comes back from it', () => {
  const cases = [
    [{ page: 'page.home', args: {} }, '/'],
    [{ page: 'page.home', args: { tab: 'x' } }, '/?tab=x'],
    [{ page: 'page.sessions', args: {} }, '/page.sessions'],
    [{ page: 'page.sessions', args: { day: '2027-03-01', view: 'week' } }, '/page.sessions?day=2027-03-01&view=week'],
    [{ page: 'page.report', args: { id: 'r 1/2' } }, '/page.report/r%201%2F2'],
    [{ page: 'page.report', args: { id: 'r1', write: 'r1' } }, '/page.report/r1?write=r1'],
  ] as const;
  for (const [loc, path] of cases) {
    assert.equal(pathFor({ page: loc.page, args: { ...loc.args } }), path);
    const [p, q] = path.split('?');
    const query = Object.fromEntries(new URLSearchParams(q ?? ''));
    // the router hands the path's segments back among its params: they are not args
    const params = { ...query, ...(p !== '/' ? { page: decodeURIComponent(p.split('/')[1]) } : {}) };
    assert.deepEqual(locFor(p, params), loc, path);
  }
});

test('empty args are left out and the query is sorted, so one route has one path', () => {
  assert.equal(pathFor({ page: 'page.x', args: { b: '2', a: '1', c: '' } }), '/page.x?a=1&b=2');
});

test('a path deeper than a record, or with a hidden or undecodable segment, is no route', () => {
  for (const p of ['/page.x/1/2', '/.env', '/page.x/..', '/page.x/%2e%2e', '/page.x/%ff', '/a%2Fb'])
    assert.equal(locFor(p, {}), null, p);
});
