// The gallery (ds-components) shows every block of the schema, in each look, from the same page files.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buildBundle, validateBundle } from '@s4/compiler';
import { BLOCK_PROPS } from '@s4/schema';
import { galleryFiles, LOOKS, PAGES } from '../gallery.ts';
import { core } from './helpers.ts';

/** Blocks no renderer draws, or an earlier or later version of one the gallery shows. */
const NOT_SHOWN = ['map@1', 'form@1', 'route-form@2'];

test('the gallery compiles in each look and shows every block of the schema', () => {
  for (const look of LOOKS) {
    const files = galleryFiles(look);
    const { bundle, errors } = buildBundle(core, files);
    assert.deepEqual(errors, [], look);
    // through the command's own check too: a chooser's `columns` is a number, not a list of fields
    assert.deepEqual(validateBundle(bundle), [], 'THE GALLERY PASSES THE COMPILER\'S CHECK');
    const used = new Set<string>();
    const visit = (x: any): void => {
      if (!x || typeof x !== 'object') return;
      if (x.type === 'block') used.add(x.block);
      Object.values(x).forEach(visit);
    };
    PAGES.forEach((p) => visit(files.pages[p]));
    assert.deepEqual(Object.keys(BLOCK_PROPS).filter((b) => !used.has(b)).sort(), [...NOT_SHOWN].sort(), 'EVERY BLOCK IS IN THE GALLERY: add a new one to a page of gallery/');
  }
});
