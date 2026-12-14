// Card tokens (lane KG-PPL, G-THEME-29): a list card reads `card.{radius,padding,shadow,border}`, its title
// `card.title.text` and its accent stripe `card.accent.width` (the colour is the tone of its badge value). Each
// defaults to what the `.card` rule read before, in every tenant, scheme and density, so a tenant that sets none
// renders as before; a pack or tenant overlay sets them like any other token.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { compileTheme, listTenants, loadTenant, validateTheme } from '@s4/compiler';
import { core } from './helpers.ts';
import { cardAccent, cardTones } from '../../web/src/formats.tsx';

const SPIKE = join(import.meta.dirname, '..', '..');
const SCHEMES = Object.keys(core.resolver.modifiers.scheme);
const DENSITIES = Object.keys(core.resolver.modifiers.density);
const CARD_WAS: Record<string, string> = {
  'card.radius': 'radius.card',
  'card.padding': 'space.3',
  'card.border': 'color.surface.border',
  'card.title.text': 'color.text.default',
  'card.accent.width': 'space.0',
};

test('card tokens default to what the card rule read before them, in every tenant, scheme and density', () => {
  const diff: string[] = [];
  for (const name of listTenants()) {
    const f = loadTenant(name);
    for (const scheme of SCHEMES)
      for (const density of DENSITIES) {
        const t = compileTheme(core.tokens, core.resolver, f.theme, scheme, density, f.packTheme);
        for (const [tok, was] of Object.entries(CARD_WAS)) if (t[tok] !== t[was]) diff.push(`${name} ${scheme} ${density} ${tok}=${t[tok]} was ${was}=${t[was]}`);
        // no shadow: the one the card draws is fully transparent and has no extent
        if (t['card.shadow'] !== '0 0 0 transparent') diff.push(`${name} ${scheme} ${density} card.shadow=${t['card.shadow']}`);
      }
  }
  assert.deepEqual(diff, []);
});

test('card padding follows density like the space token it aliases', () => {
  const at = (density: string) => compileTheme(core.tokens, core.resolver, { set: {} }, 'light', density);
  assert.deepEqual(DENSITIES.map((d) => at(d)['card.padding']), DENSITIES.map((d) => at(d)['space.3']));
});

test('a tenant overlay sets the card tokens; an unknown card token is refused', () => {
  const set = { 'card.radius': '{radius.lg}', 'card.padding': '{space.5}', 'card.shadow': '{shadow.raised}', 'card.accent.width': '{space.1}', 'card.title.text': '{color.brand.text}' };
  const t = compileTheme(core.tokens, core.resolver, { set }, 'light', 'comfortable');
  assert.deepEqual(['card.radius', 'card.padding', 'card.accent.width'].map((k) => t[k]), ['12px', '20px', '4px']);
  assert.equal(t['card.shadow'], t['shadow.raised']);
  assert.deepEqual(validateTheme(core.tokens, core.resolver, { set }), []);
  const codes = validateTheme(core.tokens, core.resolver, { set: { 'card.gap': '4px' } }).map((e) => `${e.code}:${e.params.token}`);
  assert.ok(codes.includes('ui.theme.unknown_token:card.gap'), codes.join(' '));
});

test('a card reads the card tokens in the web renderer', () => {
  const css = readFileSync(join(SPIKE, 'web', 'src', 'styles.css'), 'utf8');
  const decls = (selector: string) => {
    const at = css.indexOf(`\n${selector} {`);
    assert.ok(at >= 0, `rule ${selector}`);
    return css.slice(at + selector.length + 3, css.indexOf('}', at)).split(';').map((d) => d.trim());
  };
  const card = decls('.card');
  for (const d of ['border: 1px solid var(--card-border)', 'border-radius: var(--card-radius)', 'padding: var(--card-padding)'])
    assert.ok(card.includes(d), `.card sets ${d}`);
  assert.ok(card.includes('box-shadow: var(--card-shadow)'), '.card reads card.shadow');
  assert.ok(decls('.card-title').includes('color: var(--card-title-text)'), 'card title reads card.title.text');
});

test('a card stripe takes the tone of its badge value, none for neutral or no badge', () => {
  const ctx: any = { locale: 'en', tz: 'UTC' };
  const tones = { overdue: 'danger', done: 'success' };
  assert.equal(cardAccent('overdue', tones, ctx).style?.boxShadow, 'inset var(--card-accent-width) 0 0 0 var(--color-status-danger), var(--card-shadow)', 'the stripe is card.accent.width wide, over the card shadow');
  assert.equal(cardAccent('done', tones, ctx).tone, 'success');
  assert.match(cardAccent('done', tones, ctx).style?.boxShadow ?? '', /var\(--color-status-success\)/, 'the stripe colour follows the value\'s tone');
  assert.deepEqual(cardAccent('unknown', tones, ctx), { tone: 'neutral' }, 'an unknown value gets the neutral tone');
  assert.deepEqual(cardAccent(undefined, tones, ctx), { tone: 'neutral' }, 'no badge, no stripe');
});

test('a card badge and its stripe take the tone_map of the column that shows the badge field', () => {
  const ctx: any = { locale: 'en', tz: 'UTC' };
  const columns = ['title', { field: 'state', format: 'pill', tone_map: { late: 'danger', ok: 'success' } }];
  const tones = cardTones({ title: 'title', badge: 'state' }, columns);
  assert.deepEqual(tones, { late: 'danger', ok: 'success' }, 'the badge column\'s tone_map');
  assert.equal(cardAccent('late', tones, ctx).tone, 'danger', 'the stripe follows the column\'s tone_map');
  assert.equal(cardTones({ title: 'title', badge: 'other' }, columns), undefined, 'no column for the badge field: plain pill tones');
  assert.equal(cardTones({ title: 'title' }, columns), undefined, 'no badge: no tones');
});
