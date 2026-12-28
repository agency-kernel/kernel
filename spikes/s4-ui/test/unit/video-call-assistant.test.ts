// The session assistant beside the call (f-ai-assistant, part 2): what the page reads as an answer, and the
// suggested questions, each worded in both languages.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { answerOf, SUGGESTIONS } from '../../web/src/blocks/video-call/assistant-view.tsx';

test('only a text is an answer, cut short only when the server says so', () => {
  assert.deepEqual(answerOf({ text: 'Key points: ...', cut_short: false }), { text: 'Key points: ...', cut: false });
  assert.deepEqual(answerOf({ text: 'Key points', cut_short: true }), { text: 'Key points', cut: true });
  assert.deepEqual(answerOf({ text: 'x', cut_short: 'yes' }), { text: 'x', cut: false });
  for (const b of [null, undefined, {}, { text: 3 }, { text: '' }, { text: '  ' }, 'text', []]) assert.equal(answerOf(b), null, `NOT AN ANSWER TAKEN FOR ONE: ${JSON.stringify(b)}`);
});

test('four suggested questions, each worded in English and French', () => {
  assert.deepEqual([...SUGGESTIONS], ['exercises', 'key_points', 'revisit', 'tips']);
  for (const lang of ['en', 'fr']) {
    const t = readFileSync(new URL(`../../fixtures/core/i18n.${lang}.yaml`, import.meta.url), 'utf8');
    for (const k of SUGGESTIONS) assert.match(t, new RegExp(`^video\\.assistant\\.ask\\.${k}: `, 'm'), `A SUGGESTION WITHOUT ITS ${lang} WORDING: ${k}`);
  }
});
