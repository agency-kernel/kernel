// Row k-call-guests part 3: an organiser's guest links on the call page. The list is read without ever a secret; a
// made link becomes the guest's address with the agency's id and the link after `#` only (never in the path or the
// query, so no server log keeps it), and an answer that is not a link gives no address. The compiler sends the
// guest-link routes only to the roles that may make them.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { compileScreen, walkDoc } from '@s4/compiler';
import type { ScreenDoc } from '@s4/schema';
import { guestAddress, guestLinks } from '../../web/src/blocks/video-call/logic.ts';
import { addCallPage, CALL_NODE, CALL_PAGE_ID } from '../video-call.ts';
import { bundleFor, core } from './helpers.ts';

const T = 'oakridge-tutoring';
const TENANT = '0190d6f4-1c2b-7a3e-9f00-1234567890ab';
const ID = '0190d6f4-1c2b-7a3e-9f00-0000000000aa';
const SECRET = 'ab'.repeat(32);
const made = (o: Record<string, unknown> = {}) => ({ id: ID, tenant: TENANT, link: `${ID}.${SECRET}`, expires_at: '2027-02-01T17:15:00Z', ...o });

test('a made link is the guest address: the agency and the link after # only', () => {
  const a = guestAddress('https://app.example.test/web/?tenant=oakridge#/call?id=o1', made());
  assert.ok(a);
  const u = new URL(a.address);
  assert.ok(!u.pathname.includes(SECRET) && !u.search.includes(SECRET), 'THE SECRET IS IN A PART OF THE ADDRESS A SERVER SEES');
  assert.equal(a.address, `https://app.example.test/web/?guest=oakridge#${TENANT}.${ID}.${SECRET}`);
  assert.equal(u.search, '?guest=oakridge', "the page's own query is not carried over, only the agency's name (its look)");
  // no agency name, or one that is not a name: the mark alone
  assert.equal(new URL(guestAddress('https://app.example.test/web/#/call', made())!.address).search, '?guest');
  assert.equal(new URL(guestAddress('https://app.example.test/web/?tenant=..%2Fx#/call', made())!.address).search, '?guest');
  assert.equal(a.expiresAt, Date.parse('2027-02-01T17:15:00Z'));
  assert.equal(a.id, ID);
});

test('an answer that is not a link gives no address', () => {
  for (const o of [{ tenant: 'oakridge' }, { tenant: undefined }, { link: ID }, { link: `${ID}.${SECRET}x` }, { link: `${ID}.${SECRET.toUpperCase()}` }, { link: `x.${SECRET}` }, { expires_at: 'soon' }, { id: undefined }])
    assert.equal(guestAddress('https://app.example.test/', made(o)), null, JSON.stringify(o));
  for (const b of [null, undefined, 'link', 42, []]) assert.equal(guestAddress('https://app.example.test/', b), null, String(b));
});

test('the list reads ends, revokes and joins, and leaves out what it cannot read', () => {
  const l = guestLinks({
    items: [
      { id: 'a', created_by: 'u', created_at: '2027-02-01T16:00:00Z', expires_at: '2027-02-01T17:15:00Z', revoked_at: null, joins: 2 },
      { id: 'b', expires_at: '2027-02-01T17:00:00Z', revoked_at: '2027-02-01T16:30:00Z', joins: 0 },
      { id: 'c', expires_at: 'never' },
      { expires_at: '2027-02-01T17:00:00Z' },
    ],
  });
  assert.deepEqual(l, [
    { id: 'a', expiresAt: Date.parse('2027-02-01T17:15:00Z'), revoked: false, joins: 2 },
    { id: 'b', expiresAt: Date.parse('2027-02-01T17:00:00Z'), revoked: true, joins: 0 },
  ]);
  for (const b of [null, {}, { items: 'x' }]) assert.deepEqual(guestLinks(b), []);
});

function compile(b: any, roles: string[]) {
  return compileScreen(b, { roles, size: 'medium', client: core.clients.find((c) => c.id === 'web-1')!, locale: 'en', route: CALL_PAGE_ID }).doc as ScreenDoc;
}
function block(d: ScreenDoc) {
  let found: any = null;
  walkDoc(d.root, (n: any) => void (n.type === 'block' && n.block === 'video-call@1' && (found = n)));
  return found;
}

test('the guest-link routes go only to the roles that may make them', () => {
  const all = bundleFor(T, (f) => addCallPage(f)).bundle;
  for (const role of ['tutor', 'coordinator']) {
    const d = compile(all, [role]);
    assert.deepEqual(block(d).props.guests, CALL_NODE.props.guests, role);
    assert.equal(d.calls?.['occurrences.guest_link_revoke']?.path, '/v1/occurrences/{id}/guest-links/{link}/revoke', role);
  }
  const none = bundleFor(T, (f) => (addCallPage(f), (f.cedar.roles.coordinator.calls = f.cedar.roles.coordinator.calls!.filter((c: string) => c !== 'occurrences.guest_link_make')))).bundle;
  const d = compile(none, ['coordinator']);
  assert.ok(block(d), 'the call page stays');
  assert.equal(d.calls?.['occurrences.guest_link_make'], undefined, 'A ROLE THAT MAY NOT MAKE GUEST LINKS GETS THE ROUTE');
});
