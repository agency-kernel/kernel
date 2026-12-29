// f-app-language part 3: the language the apps open in, among the agency's (`GET /v1/languages`): the address's,
// then the person's kept choice, then the device's, then the agency's default. No list: no choice, as before.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { chooseLanguage, languageName, primary } from '@s4/runtime';

const langs = { offered: ['en', 'fr'], default: 'fr' };

test('f-app-language: the order is asked, kept, device, default', () => {
  assert.equal(chooseLanguage({ asked: 'en', kept: 'fr', device: ['fr-FR'], langs, fallback: 'en' }), 'en', 'THE ADDRESS WINS');
  assert.equal(chooseLanguage({ kept: 'en', device: ['fr-FR'], langs, fallback: 'en' }), 'en', 'THE KEPT CHOICE BEFORE THE DEVICE');
  assert.equal(chooseLanguage({ device: ['de-DE', 'en-GB'], langs, fallback: 'fr' }), 'en', 'THE FIRST OFFERED DEVICE LANGUAGE');
  assert.equal(chooseLanguage({ device: ['de-DE'], langs, fallback: 'en' }), 'fr', 'THE AGENCY DEFAULT LAST');
});

test('f-app-language: a language the agency does not offer is never taken', () => {
  assert.equal(chooseLanguage({ asked: 'de', kept: 'es', device: [], langs, fallback: 'en' }), 'fr', 'NO LANGUAGE OUTSIDE THE LIST');
  assert.equal(chooseLanguage({ device: [], langs: { offered: ['en'], default: 'fr' }, fallback: 'fr' }), 'en', 'A DEFAULT NOT OFFERED GIVES THE FIRST');
});

test('f-app-language: with no list the asked language stands', () => {
  const none = { offered: [], default: 'en' };
  assert.equal(chooseLanguage({ asked: 'fr', device: ['en'], langs: none, fallback: 'en' }), 'fr');
  assert.equal(chooseLanguage({ device: ['fr'], langs: none, fallback: 'en' }), 'en');
});

test('f-app-language: tags and names', () => {
  assert.equal(primary('fr-CA'), 'fr');
  assert.equal(primary('EN_us'), 'en');
  assert.equal(languageName('fr'), 'Français');
  assert.equal(languageName('en'), 'English');
});

// f-app-language part 5, web: a choice loads the page again, so with a form being filled the person is asked first,
// and a choice they take back is neither kept nor shown.
test('f-app-language: a switch over a form being filled asks first', async () => {
  const { chooseIn } = await import('../../web/src/shell/language.ts');
  const { holdPopups } = await import('@s4/runtime');
  const asked: string[] = [];
  const shown: string[] = [];
  let answer = false;
  // the device's store (`deviceStore` reads the page's localStorage)
  const kept = new Map<string, string>();
  (globalThis as any).window = { localStorage: { getItem: (k: string) => kept.get(k) ?? null, setItem: (k: string, v: string) => kept.set(k, v) } };
  const w = {
    location: { href: 'https://app.example.test/?locale=en#/page.team', replace: (u: string) => shown.push(u) },
    confirm: (t: string) => (asked.push(t), answer),
  } as unknown as Window;
  chooseIn(w, 'fr', 'en', 'lose it?');
  assert.deepEqual([asked, shown.length], [[], 1], 'f-app-language: NOTHING BEING FILLED, NOTHING ASKED');
  const release = holdPopups();
  chooseIn(w, 'fr', 'en', 'lose it?');
  assert.deepEqual([asked, shown.length], [['lose it?'], 1], 'f-app-language: A SWITCH LOST A FORM WITHOUT ASKING');
  assert.equal(kept.get('s4.language'), 'fr', 'the first choice, over no form, is kept');
  kept.clear();
  chooseIn(w, 'fr', 'en', 'lose it?');
  assert.equal(kept.size, 0, 'f-app-language: A CHOICE TAKEN BACK WAS KEPT');
  chooseIn(w, 'en', 'en', 'lose it?');
  assert.equal(asked.length, 2, 'f-app-language: THE SHOWN LANGUAGE ASKS NOTHING');
  answer = true;
  chooseIn(w, 'fr', 'en', 'lose it?');
  assert.equal(shown.length, 2, 'f-app-language: A SWITCH THE PERSON AGREED TO WAS NOT SHOWN');
  release();
  delete (globalThis as any).window;
});

// pre-review: the languages may answer after the person began typing; settling then would load the page again over it.
test('f-app-language: settling never reloads over typed input', async () => {
  const { settleLanguage } = await import('../../web/src/shell/language.ts');
  const { holdPopups } = await import('@s4/runtime');
  const shown: string[] = [];
  const w = {
    location: { href: 'https://app.example.test/#/page.team', replace: (u: string) => shown.push(u) },
    sessionStorage: { getItem: () => null },
    navigator: { languages: ['fr-FR'] },
  } as unknown as Window;
  const release = holdPopups();
  settleLanguage(w, langs, undefined, 'en');
  assert.equal(shown.length, 0, 'f-app-language: SETTLING RELOADED OVER TYPED INPUT');
  release();
  settleLanguage(w, langs, undefined, 'en');
  assert.equal(shown.length, 1, 'with nothing typed the language settles as before');
});
