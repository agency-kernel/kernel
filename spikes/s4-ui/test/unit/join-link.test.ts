// A session's join link (G11): a `link_from` action whose URL the server gives per record (`GET
// /v1/occurrences/{id}/join`, answered only to a participant inside the join window). The compiler sends it only to
// whom may make the call, only for a GET route and only to a tenant that lists `link_hosts`; the renderer offers the
// URL only when it is https (http only to a loopback host) on one of those hosts.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen } from '@s4/compiler';
import { allowedLink } from '@s4/runtime';
import { bundleFor, core } from './helpers.ts';

const TENANT = 'oakridge-tutoring';
const CALL = 'occurrences.join';
const client = core.clients.find((c) => c.id === 'web-1')!;
const sessions = (roles: string[], mutate?: Parameters<typeof bundleFor>[1]) => {
  const { bundle, errors } = bundleFor(TENANT, mutate);
  return { doc: compileScreen(bundle, { roles, size: 'expanded', client, locale: 'en', route: 'page.sessions' }).doc as any, errors };
};
const joins = (doc: any) => {
  const out: any[] = [];
  const visit = (v: any) => {
    if (Array.isArray(v)) return v.forEach(visit);
    if (!v || typeof v !== 'object') return;
    if (v.kind === 'link_from') out.push(v);
    Object.values(v).forEach(visit);
  };
  visit(doc.root);
  return out;
};

test('a participant role gets the join action with its route and the tenant hosts', () => {
  for (const role of ['tutor', 'coordinator']) {
    const { doc, errors } = sessions([role]);
    assert.deepEqual(errors, [], role);
    assert.deepEqual(joins(doc), [
      { kind: 'link_from', call: CALL, field: 'join_url', args: { id: 'params.id' }, hosts: ['video.example.test', '127.0.0.1'], label: 'Join the session' },
    ], role);
    assert.deepEqual(doc.calls[CALL], { method: 'GET', path: '/v1/occurrences/{id}/join', input: [], at: {}, preview: false });
  }
});

test('a role Cedar does not let make the call gets no join action and no route', () => {
  const { doc } = sessions(['tutor'], (f: any) => {
    f.cedar.roles.tutor.calls = ['occurrences.edit'];
  });
  assert.deepEqual(joins(doc), [], 'a role without the call gets the join action');
  assert.equal(doc.calls[CALL], undefined);
});

test('a tenant without link hosts gets no join action, and the validator says why', () => {
  const { doc, errors } = sessions(['tutor'], (f: any) => {
    f.tenant.link_hosts = [];
  });
  assert.deepEqual(joins(doc), [], 'a tenant without link hosts gets a join action');
  assert.ok(errors.some((e) => e.code === 'ui.link.no_hosts' && e.params.call === CALL), `no ui.link.no_hosts: ${JSON.stringify(errors)}`);
});

test('a link_from on a route that is not a GET is refused at validation and never sent', () => {
  const { doc, errors } = sessions(['tutor'], (f: any) => {
    const detail = JSON.stringify(f.pages['page.sessions']).replace('"call":"occurrences.join","link_from"', '"call":"occurrences.edit","link_from"');
    f.pages['page.sessions'] = JSON.parse(detail);
  });
  assert.ok(errors.some((e) => e.code === 'ui.link.call_not_get' && e.params.call === 'occurrences.edit'), `no ui.link.call_not_get: ${JSON.stringify(errors)}`);
  assert.deepEqual(joins(doc), [], 'a link_from on a POST route is sent');
});

test('the URL the route gives is offered only on an allowed host, https or http to a loopback host', () => {
  const hosts = ['video.example.test', '127.0.0.1'];
  assert.equal(allowedLink('https://video.example.test/r/1', hosts), 'https://video.example.test/r/1');
  assert.equal(allowedLink('http://127.0.0.1:8092/join?tenant=t&session=o&party=p', hosts), 'http://127.0.0.1:8092/join?tenant=t&session=o&party=p');
  for (const bad of [
    'https://elsewhere.example.test/r/1', // a host the tenant does not list
    'http://video.example.test/r/1', // plain http to a remote host
    'https://video.example.test.elsewhere.example.test/r', // a suffix is not the host
    'https://video.example.test@elsewhere.example.test/r', // a user part naming the allowed host
    'https://user:pw@video.example.test/r', // any user part
    'javascript:alert(1)',
    '/relative/path',
    '',
    null,
    42,
  ])
    assert.equal(allowedLink(bad, hosts), null, `offered: ${String(bad)}`);
  assert.equal(allowedLink('https://video.example.test/r/1', []), null, 'no hosts, no link');
});
