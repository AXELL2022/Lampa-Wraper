import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

// Ключ из tauri.conf.json версий 1.0.x. Сменить его нельзя: установленные копии перестанут
// принимать обновления.
const PUBLISHED =
  'dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEEwMjZEQkYzQUVFQzgwRjAKUldUd2dPeXU4OXNtb0MrYjVUMzM3SHZLQnFicTNITU9PeWsyWFhuWEdPY282cDk3SE5rYlNGRWQK';

test('ядро проверяет обновления опубликованным ключом', () => {
  const core = readFileSync(new URL('../lampa-core/src/updater.rs', import.meta.url), 'utf8');
  assert.equal(core.match(/pub const UPDATE_PUBKEY: &str =\s*"([^"]+)"/)?.[1], PUBLISHED);
});
