// G12 on /app/: where a principal lands when the address names no route (`page.home`): the declared home
// (`screens.home`) when it shows them something they may read, else the first navigation item that does; never a
// page that does not exist.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { HOME_ROUTE } from '@s4/schema';
import { bundleFor, core } from './helpers.ts';

const client = core.clients.find((c) => c.id === 'web-1')!;
const landing = (home: string, roles: string[]) => {
  const { bundle } = bundleFor('oakridge-tutoring', (f: any) => (f.screens.home = home));
  return (compileScreen(bundle, { roles, size: 'expanded', client, locale: 'en', route: HOME_ROUTE }).doc as any).page;
};

test('the declared home, for whom it shows something', () => {
  assert.equal(landing('page.learners', ['coordinator']), 'page.learners');
  assert.equal(landing('page.learners', ['manager']), 'page.learners');
});

test('a home the principal cannot read gives way to the first navigation item they can', () => {
  // tutors read no learners: their first readable item is the sessions page
  assert.equal(landing('page.learners', ['tutor']), 'page.sessions');
});

test('a home that names no page never breaks the landing: the first readable navigation item', () => {
  for (const home of [HOME_ROUTE, 'page.nowhere']) {
    assert.equal(landing(home, ['tutor']), 'page.sessions', home);
    assert.equal(landing(home, ['coordinator']), 'page.sessions', home);
  }
});

test('screens that declare page.home keep choosing by their own variants', () => {
  const { bundle } = bundleFor('brightpath');
  const page = (roles: string[]) => (compileScreen(bundle, { roles, size: 'expanded', client, locale: 'en', route: HOME_ROUTE }).doc as any).page;
  assert.deepEqual([page(['planner']), page(['tutor']), page(['finance'])], ['page.planning', 'page.my_week', 'page.invoices']);
});
