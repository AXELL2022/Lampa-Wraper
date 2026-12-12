import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const source = readFileSync(new URL('../page/lampa-shell.js', import.meta.url), 'utf8');
const tick = () => new Promise(resolve => setImmediate(resolve));

/** Страница с поддельным мостом; replies: команда → значение или функция(args). */
function load({ replies = {}, storage = {} } = {}) {
  const calls = [];
  const listeners = {};
  const nativeFetches = [];
  const window = {
    __lampaBridge: {
      invoke(cmd, args) {
        calls.push({ cmd, args });
        const reply = replies[cmd];
        return Promise.resolve(typeof reply === 'function' ? reply(args) : reply);
      },
      on(event, fn) { listeners[event] = fn; },
    },
    fetch(url) { nativeFetches.push(url); return Promise.resolve('native'); },
  };
  window.top = window;
  const localStorage = {
    getItem: key => storage[key] ?? null,
    setItem: (key, value) => { storage[key] = String(value); },
  };
  vm.runInNewContext(source, {
    window, localStorage, console, Response, Headers,
    navigator: { userAgent: 'Mozilla/5.0 (Windows NT 10.0)' },
    document: { createElement: () => ({}), addEventListener() {}, querySelector: () => null },
    setTimeout, clearTimeout, setInterval: () => 0, clearInterval() {},
  });
  return { window, calls, listeners, storage, nativeFetches };
}

test('exit before the spawn reply still reaches Lampa', async () => {
  let reply;
  const page = load({ replies: { lampa_spawn: () => new Promise(resolve => { reply = resolve; }) } });
  const codes = [];
  const child = page.window.require('child_process').spawn('C:/vlc.exe', ['a']);
  child.on('exit', code => codes.push(code));
  page.listeners['process-exit']({ id: 7, code: 0 });
  reply(7);
  await tick();
  assert.deepEqual(codes, [0]);
  assert.equal(child.exitCode, 0);
});

test('exit after the spawn reply is delivered once', async () => {
  const page = load({ replies: { lampa_spawn: 3 } });
  const codes = [];
  page.window.require('child_process').spawn('C:/vlc.exe', []).on('exit', code => codes.push(code));
  await tick();
  page.listeners['process-exit']({ id: 3, code: 5 });
  page.listeners['process-exit']({ id: 3, code: 5 });
  assert.deepEqual(codes, [5]);
});

test('links go through open_url', () => {
  const page = load();
  page.window.nw.Shell.openExternal('https://x.y');
  assert.deepEqual(page.calls.map(c => [c.cmd, c.args.url]), [['open_url', 'https://x.y']]);
});

test('existing TorrServer address is kept', () => {
  const kept = load({ storage: { torrserver_url: 'http://nas:8090' } });
  assert.equal(kept.storage.torrserver_url, 'http://nas:8090');
  const empty = load();
  assert.equal(empty.storage.torrserver_url, 'http://127.0.0.1:8090');
});

test('player status fetch is proxied', async () => {
  const page = load({ replies: { lampa_local_get: { status: 200, body: '{"time":1}' } } });
  const response = await page.window.fetch('http://localhost:3999/requests/status.json', {
    headers: { Authorization: 'Basic x' },
  });
  assert.equal(await response.text(), '{"time":1}');
  assert.equal(page.calls[0].cmd, 'lampa_local_get');
  assert.equal(page.calls[0].args.port, 3999);
  assert.equal(page.calls[0].args.path, '/requests/status.json');
  assert.equal(page.calls[0].args.headers.Authorization, 'Basic x');

  assert.equal(await page.window.fetch('https://api.example/a'), 'native');
  assert.deepEqual(page.nativeFetches, ['https://api.example/a']);
});
