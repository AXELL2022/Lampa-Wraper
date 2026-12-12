import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readVersions } from '../scripts/set-version.mjs';

test('версия одинакова во всех файлах', () => {
  const versions = readVersions();
  const expected = versions['package.json'];
  assert.match(expected, /^\d+\.\d+\.\d+$/);
  assert.equal(Object.keys(versions).length, 13);
  assert.deepEqual(versions, Object.fromEntries(Object.keys(versions).map((name) => [name, expected])));
});
