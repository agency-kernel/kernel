// The call's chat (row k-call-chat-files, part 1): the chat as the server answers it, a refused send in words, and a
// message's author as the call shows them (`web/src/blocks/video-call/chat.ts`).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { authorOf, chatOf, messageOf, noticeOf, refusalOf, withSent } from '../../web/src/blocks/video-call/chat.ts';

const m = (id: string, by = 'p1', body = 'hello') => ({ id, by, body, sent_at: '2027-02-01T16:30:00+00:00' });

test('a read is taken as the server answers it, and nothing else', () => {
  const c = chatOf({ messages: [m('a'), { id: 'b' }, m('c', 'p2', 'hi')], may_write: true, max_chars: 1000 });
  assert.deepEqual(
    c?.messages.map((x) => [x.id, x.by, x.body]),
    [
      ['a', 'p1', 'hello'],
      ['c', 'p2', 'hi'],
    ],
    'A MESSAGE THAT IS NOT ONE SHOWN, OR THE ORDER CHANGED',
  );
  assert.equal(c?.mayWrite, true);
  assert.equal(c?.maxChars, 1000);
  // a watcher reads only: anything but true is no
  assert.equal(chatOf({ messages: [], may_write: 'yes', max_chars: 10 })?.mayWrite, false, 'A WATCHER MAY WRITE');
  for (const bad of [null, {}, { messages: [], max_chars: 0 }, { messages: 'x', max_chars: 10 }, { messages: [], max_chars: 1.5 }]) {
    assert.equal(chatOf(bad), null, `TAKEN AS A CHAT: ${JSON.stringify(bad)}`);
  }
  assert.equal(messageOf({ id: 'a', by: 'p', body: 3, sent_at: 'x' }), null);
});

test('a message just sent is shown once, even when a read brought it first', () => {
  const c = chatOf({ messages: [m('a')], may_write: true, max_chars: 10 })!;
  const sent = messageOf(m('b'))!;
  assert.deepEqual(withSent(c, sent).messages.map((x) => x.id), ['a', 'b']);
  assert.deepEqual(withSent(withSent(c, sent), sent).messages.map((x) => x.id), ['a', 'b'], 'A MESSAGE SHOWN TWICE');
});

test('a refused send says why: empty, too long with the limit, or not sent', () => {
  assert.equal(refusalOf([{ code: 'call.chat_empty' }]).key, 'video.chat.empty');
  const long = refusalOf([{ code: 'call.chat_too_long', params: { max: '10' } }]);
  assert.deepEqual([long.key, long.max], ['video.chat.too_long', '10'], 'THE LIMIT NOT SAID');
  assert.equal(refusalOf([]).key, 'video.chat.failed');
  assert.equal(refusalOf([{ code: 'call.something_else' }]).key, 'video.chat.failed');
});

test('an author is shown as the call shows them, never by a name the call does not show', () => {
  const people = [{ id: 'p2', label: 'Person 1' }];
  assert.equal(authorOf('p1', 'p1', people).key, 'video.chat.you', 'ONE’S OWN MESSAGE NOT SHOWN AS ONE’S OWN');
  assert.equal(authorOf('p2', 'p1', people).text, 'Person 1', 'NOT THE CALL’S LABEL');
  assert.equal(authorOf('p3', 'p1', people).key, 'video.chat.someone', 'A PERSON GONE NOT SHOWN AS GONE');
  // before the call says who this person is, no message is taken for theirs
  assert.equal(authorOf('p1', null, people).key, 'video.chat.someone');
});

test('a notice of a new message is the server’s {t:"message", id}; anything else on the topic is none', () => {
  assert.equal(noticeOf(JSON.stringify({ t: 'message', id: 'm1', sent_at: '2026-12-01T14:30:00Z' })), true);
  assert.equal(noticeOf(new TextEncoder().encode(JSON.stringify({ t: 'message', id: 'm1' }))), true, 'NOT READ FROM BYTES');
  for (const bad of ['', 'not json', 'null', '[]', JSON.stringify({ t: 'hands', id: 'm1' }), JSON.stringify({ t: 'message' }), JSON.stringify({ t: 'message', id: 7 })])
    assert.equal(noticeOf(bad), false, `TAKEN AS A NOTICE: ${bad}`);
});
