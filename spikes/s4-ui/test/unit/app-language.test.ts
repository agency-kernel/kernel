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
