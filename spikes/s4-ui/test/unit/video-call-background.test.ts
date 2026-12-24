// Row k-call-controls: what is behind the person in a call (web/src/blocks/video-call/background.ts): the pictures
// offered, the list's values, the processor's mode and where its files are. The browser tests show it on a camera.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { assetPaths, backdropOf, backdropValue, BLUR_RADIUS, NO_BACKDROP, offered, processorMode } from '../../web/src/blocks/video-call/background.ts';

const FILES = { classroom: 'brand/t/a/class.png', library: 'brand/t/a/lib.png' };
const BASE = 'https://app.example.test/app/?tenant=t#/page.call';

test('only the pictures the join answer names and the brand has a file for are offered, once each, in its order', () => {
  assert.deepEqual(offered(['library', 'garden', 'classroom', 'library'], FILES), ['library', 'classroom'], 'A PICTURE WITHOUT A FILE IS OFFERED');
  assert.deepEqual(offered(['classroom'], undefined), []);
  assert.deepEqual(offered([], FILES), [], 'A PICTURE THE AGENCY DOES NOT OFFER IS SHOWN');
});

test('the list values go back to the same backdrop; anything else is none', () => {
  for (const b of [NO_BACKDROP, { kind: 'blur' as const }, { kind: 'picture' as const, name: 'classroom' }]) assert.deepEqual(backdropOf(backdropValue(b)), b);
  assert.deepEqual(backdropOf('picture:'), NO_BACKDROP);
  assert.deepEqual(backdropOf('sepia'), NO_BACKDROP);
});

test('a blur, a picture from the app, or nothing (a picture without a file is nothing)', () => {
  assert.deepEqual(processorMode({ kind: 'blur' }, FILES, BASE), { mode: 'background-blur', blurRadius: BLUR_RADIUS });
  assert.deepEqual(processorMode({ kind: 'picture', name: 'classroom' }, FILES, BASE), { mode: 'virtual-background', imagePath: 'https://app.example.test/app/brand/t/a/class.png' });
  assert.deepEqual(processorMode({ kind: 'picture', name: 'garden' }, FILES, BASE), { mode: 'disabled' }, 'A PICTURE WITHOUT A FILE IS ASKED FOR');
  assert.deepEqual(processorMode(NO_BACKDROP, FILES, BASE), { mode: 'disabled' });
});

test('the segmentation files are the app\'s own, under its base, never a CDN', () => {
  assert.deepEqual(assetPaths(BASE), {
    tasksVisionFileSet: 'https://app.example.test/app/mediapipe/wasm',
    modelAssetPath: 'https://app.example.test/app/mediapipe/selfie_segmentation.tflite',
  }, "THE SEGMENTATION IS NOT THE APP'S OWN");
});
