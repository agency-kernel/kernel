// Row k-call-guests part 4: the guest's join page, its logic. A guest's address (`?guest=<name>#<agency>.<link>`) is
// read from the fragment only; anything that is not a link asks nothing. The join's answer is a room only when it
// says it is a guest's, and the room is camera and microphone only whatever else it says; every refusal is the same
// one, a server failure is said as one. The build writes the agency's languages and call words beside its look.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { guestAgency, guestAnswer, guestLanguage, guestOf, isGuestAddress } from '../../web/src/blocks/video-call/guest.ts';
import { guestStrings } from '../../compiler/src/guest.ts';
import { bundleFor } from './helpers.ts';

const TENANT = '0190d6f4-1c2b-7a3e-9f00-1234567890ab';
const ID = '0190d6f4-1c2b-7a3e-9f00-0000000000aa';
const SECRET = 'ab'.repeat(32);
const ROOM = (o: Record<string, unknown> = {}) => ({
  room: { service: 'livekit', url: 'wss://video.example.test', token: 'g-1', guest: true, expires_at: '2027-02-01T17:15:00Z', reconnect: { attempts: 3 }, ...o },
  until: '2027-02-01T17:15:00Z',
});

test('only the mark makes a guest address; its agency name is a name or nothing', () => {
  assert.equal(isGuestAddress('?guest=oakridge-tutoring'), true);
  assert.equal(isGuestAddress('?guest'), true);
  assert.equal(isGuestAddress('?tenant=oakridge-tutoring'), false, 'A SIGNED-IN ADDRESS READ AS A GUEST’S');
  assert.equal(isGuestAddress(''), false);
  assert.equal(guestAgency('?guest=oakridge-tutoring'), 'oakridge-tutoring');
  for (const q of ['?guest', '?guest=', '?guest=..%2Fx', '?guest=A B', `?guest=${'a'.repeat(70)}`]) assert.equal(guestAgency(q), '', `A NAME THAT IS NOT AN AGENCY’S IS READ: ${q}`);
});

test('the join sends the agency and the link from the fragment; anything else sends nothing', () => {
  assert.deepEqual(guestOf(`#${TENANT}.${ID}.${SECRET}`), { tenant: TENANT, link: `${ID}.${SECRET}` });
  assert.deepEqual(guestOf(`${TENANT}.${ID}.${SECRET.toUpperCase()}`), { tenant: TENANT, link: `${ID}.${SECRET}` }, 'AN UPPER-CASE LINK IS NOT SENT AS THE SERVER KEEPS IT');
  for (const h of ['', '#', `#${TENANT}`, `#${TENANT}.${ID}`, `#${TENANT}.${ID}.${SECRET}0`, `#${TENANT}.${ID}.${'zz'.repeat(32)}`, `#x.${ID}.${SECRET}`, `#/call?id=o1`])
    assert.equal(guestOf(h), null, `A FRAGMENT THAT IS NOT A LINK IS SENT: ${h}`);
  assert.equal(guestOf(`#${TENANT.toUpperCase()}.${ID}.${SECRET.toUpperCase()}`)?.link, `${ID}.${SECRET}`, 'AN UPPER-CASE LINK IS NOT SENT AS THE SERVER KEEPS IT');
});

test('a guest room is camera and microphone only, whatever the answer says', () => {
  const a = guestAnswer(200, ROOM({ screen_share: true, controls: ['hand', 'background', 'devices'], backgrounds: ['b'], hands: ['u1'], rating: true, watcher: true }));
  assert.ok(typeof a === 'object' && 'room' in a, JSON.stringify(a));
  const r = a.room.live;
  assert.equal(r.screenShare, false, 'A GUEST SHARES A SCREEN');
  assert.deepEqual(r.controls, [], 'A GUEST GETS CONTROLS');
  assert.deepEqual(r.backgrounds, []);
  assert.deepEqual(r.hands.hands, []);
  assert.equal(r.rating, false);
  assert.equal(r.watcher, false);
  assert.equal(r.shown, false, 'A GUEST TOLD STAFF IS WATCHING ON THE GUEST’S OWN SAY');
  assert.equal(r.token, 'g-1');
  assert.equal(r.url, 'wss://video.example.test');
  assert.equal(a.room.until, Date.parse('2027-02-01T17:15:00Z'));
  // controls a staff member's answer would carry, without the watcher flag that already clears them
  const c = guestAnswer(200, ROOM({ controls: ['raise_hand', 'people', 'devices', 'background', 'noise_reduction', 'mic_boost'] }));
  assert.ok(typeof c === 'object' && 'room' in c);
  assert.deepEqual(c.room.live.controls, [], 'A GUEST GETS CONTROLS THE ANSWER NAMES');
});

test('every refusal is the one same answer; a server failure is said as one; before the window, its start', () => {
  for (const [status, body] of [
    [404, { code: 'record.not_found' }],
    [429, { code: 'rate.limited' }],
    [400, null],
    [200, null],
    [200, { room: { ...ROOM().room, url: 'https://video.example.test' } }],
    [200, { room: { ...ROOM().room, url: 'wss://video.example.test/path' } }],
    [200, { room: { ...ROOM().room, token: '' } }],
    [200, { room: ROOM().room }],
  ] as const)
    assert.equal(guestAnswer(status, body), 'refused', `A REFUSAL NOT SAID AS THE ONE LINE: ${status} ${JSON.stringify(body)}`);
  for (const guest of [false, undefined, 'yes'])
    assert.equal(guestAnswer(200, ROOM({ guest })), 'refused', `A ROOM THAT IS NOT A GUEST’S IS TAKEN: ${String(guest)}`);
  for (const status of [0, 500, 502, 503]) assert.equal(guestAnswer(status, null), 'failed', `A SERVER FAILURE SAID AS A REFUSAL: ${status}`);
  assert.deepEqual(guestAnswer(200, { opens_at: '2027-02-01T16:50:00Z' }), { opensAt: Date.parse('2027-02-01T16:50:00Z') });
  const both = guestAnswer(200, { ...ROOM(), opens_at: '2027-02-01T16:50:00Z' });
  assert.ok(typeof both === 'object' && 'room' in both, 'A ROOM GIVEN IS TAKEN FOR A LATER START');
});

test('the page speaks the browser’s language among the agency’s, else the agency’s first', () => {
  assert.equal(guestLanguage(['en', 'fr'], ['fr-FR', 'en-GB']), 'fr');
  assert.equal(guestLanguage(['en', 'fr'], ['de-DE', 'en-US']), 'en');
  assert.equal(guestLanguage(['fr', 'en'], ['de-DE']), 'fr');
  assert.equal(guestLanguage([], ['fr-FR']), 'en');
});

test('the build writes the agency’s languages and its call words, nothing else', () => {
  const { bundle } = bundleFor('oakridge-tutoring', (f) => void (f.i18n.fr['video.join'] = 'Entrer'));
  const g = guestStrings(bundle);
  assert.deepEqual(g.locales, ['en', 'fr']);
  assert.equal(g.strings.fr['video.join'], 'Entrer', 'the agency’s own wording over the core’s');
  assert.equal(g.strings.en['video.guest.refused'], 'This link does not let you join a call. Ask the person who sent it for a new one.');
  for (const l of g.locales) assert.deepEqual(Object.keys(g.strings[l]).filter((k) => !k.startsWith('video.')), [], 'ANOTHER WORD THAN THE CALL’S IN THE GUEST FILE');
});
