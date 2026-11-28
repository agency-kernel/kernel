// Unit tests of config resolution (src/shared/config.ts): bounds and tenant values that may only lower the platform's.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cfg, setOverride, clearOverrides, keyDecl } from '../src/shared/config.ts';

test('config: a tenant value can only lower the platform value', () => {
  clearOverrides();
  const key = 'login.rate.tenant.max_attempts', platform = keyDecl(key).default as number;
  setOverride(key, platform + 500, 'alpha');
  assert.equal(cfg(key, 'alpha'), platform, 'a tenant value above the platform value is not used');
  setOverride(key, 3, 'alpha');
  assert.equal(cfg(key, 'alpha'), 3, 'a tenant value below the platform value is used');
  clearOverrides();
});

test('config: values are clamped to the declared bounds', () => {
  clearOverrides();
  const key = 'login.rate.tenant.delay_ms', d = keyDecl(key);
  setOverride(key, 0, 'alpha');
  assert.equal(cfg(key, 'alpha'), d.min, 'a value below the minimum is raised to it');
  setOverride(key, 10 ** 9);
  assert.equal(cfg(key), d.max, 'a platform value above the maximum is lowered to it');
  clearOverrides();
});
