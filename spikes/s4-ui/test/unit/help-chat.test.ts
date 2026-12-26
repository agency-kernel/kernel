// f-ai-help-chat: the help panel holds the help chat only where the agency offers it (`chat` in `GET /v1/help`), with
// its note to leave names out; the mock answers like the server on the simulator.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { HelpBody } from '../../web/src/shell/help-body.tsx';

const s = (k: string) => k;
const helpChat = async () => ({ text: 'x', cut_short: false });
const body = (chat: boolean | undefined, withChat = true) =>
  renderToStaticMarkup(
    createElement(HelpBody, { got: { link: '', phone: '', texts: { tutor: 'Call us.' }, chat }, api: withChat ? { helpChat } : {}, s }),
  );

test('f-ai-help-chat: the panel offers the chat only where the agency switched it on', () => {
  assert.doesNotMatch(body(false), /help-chat/, 'A CHAT OFFERED WHERE IT IS OFF');
  assert.doesNotMatch(body(undefined), /help-chat/, 'a server that says nothing of the chat offers none');
  assert.doesNotMatch(body(true, false), /help-chat/, 'a client without the chat call offers none');
  const on = body(true);
  assert.match(on, /shell\.help\.chat\.title/, 'THE CHAT NOT OFFERED WHERE IT IS ON');
  assert.match(on, /shell\.help\.chat\.note/, 'THE CHAT WITHOUT ITS NOTE TO LEAVE NAMES OUT');
  assert.match(on, /Call us\./, 'the help text stays');
});
