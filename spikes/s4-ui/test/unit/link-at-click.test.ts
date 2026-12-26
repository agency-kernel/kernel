// A `link_from` action with `offered` (ADR 043): the learning content of a learner's class, whose link lives a
// minute. Both routes are GET routes the role may make, or the action is not sent; a path the route gives is a page of
// the server that answered, never of another host.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { serverLink } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';

const client = core.clients.find((c) => c.id === 'web-1')!;
const learners = (roles: string[], mutate?: Parameters<typeof bundleFor>[1]) => {
  const { bundle, errors } = bundleFor('oakridge-tutoring', mutate);
  return { doc: compileScreen(bundle, { roles, size: 'expanded', client, locale: 'en', route: 'page.learners' }).doc as any, errors };
};
const sent = (doc: any) => JSON.stringify(doc.root).includes('"link_from"');

test('a role that may make both calls gets the action and both routes', () => {
  for (const role of ['manager', 'coordinator']) {
    const { doc, errors } = learners([role]);
    assert.deepEqual(errors, [], role);
    assert.ok(JSON.stringify(doc.root).includes('"kind":"link_from","call":"content.link","field":"url","offered":{"call":"content.offered"},"args":{"id":"params.id"}'), `${role}: no action`);
    assert.equal(doc.calls['content.link'].path, '/v1/individuals/{id}/learning-content');
    assert.equal(doc.calls['content.offered']?.path, '/v1/individuals/{id}/learning-content/offered', 'the route that says whether there is a link is not sent');
  }
});

test('a role that may not make one of the two calls gets no action', () => {
  for (const kept of ['content.link', 'content.offered']) {
    const { doc } = learners(['coordinator'], (f: any) => {
      f.cedar.roles.coordinator.calls = [kept];
    });
    assert.equal(sent(doc), false, `the action is sent with ${kept} alone`);
    assert.deepEqual(Object.keys(doc.calls ?? {}).filter((c) => c.startsWith('content.')), []);
  }
});

test('an `offered` route that is not a GET is refused at validation and never sent', () => {
  const { doc, errors } = learners(['coordinator'], (f: any) => {
    f.pages['page.learners'] = JSON.parse(JSON.stringify(f.pages['page.learners']).replace('"offered":{"call":"content.offered"}', '"offered":{"call":"occurrences.edit"}'));
  });
  assert.ok(errors.some((e) => e.code === 'ui.link.call_not_get' && e.params.call === 'occurrences.edit'), `a POST is accepted as offered: ${JSON.stringify(errors)}`);
  assert.equal(sent(doc), false, 'a POST asked when the page is shown is sent');
});

test('a path is a page of the server that answered; nothing else that starts with a slash is', () => {
  const server = 'https://api.example.test';
  const hosts = ['content.example.test'];
  assert.equal(serverLink('/test/content/t?page=p&until=1&signature=s', hosts, server), `${server}/test/content/t?page=p&until=1&signature=s`);
  assert.equal(serverLink('https://content.example.test/p', hosts, server), 'https://content.example.test/p');
  for (const bad of ['//elsewhere.example.test/p', '/\\elsewhere.example.test/p', '/\t/elsewhere.example.test/p', '/\n/elsewhere.example.test', 'https://elsewhere.example.test/p', 'http://content.example.test/p', 'javascript:alert(1)', 'p', '', null, 42])
    assert.equal(serverLink(bad, hosts, server), null, `LINK TO ANOTHER HOST: ${JSON.stringify(bad)}`);
  assert.equal(serverLink('/p', hosts, ''), null, 'no server, no path');
});
