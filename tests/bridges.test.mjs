// Оба моста дают странице одно и то же: invoke(cmd, args) и on(event, fn).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const read = (path) => readFileSync(new URL('../' + path, import.meta.url), 'utf8');
const answer = (cmd) => (cmd === 'bad' ? { error: 'not found: /нет' } : { value: { got: cmd } });

const shells = {
  winui() {
    let receive;
    const webview = {
      addEventListener: (_, fn) => { receive = fn; },
      postMessage({ id, cmd }) {
        const { error, value } = answer(cmd);
        queueMicrotask(() => receive({ data: error ? { id, ok: false, error } : { id, ok: true, value } }));
      },
    };
    const window = { chrome: { webview } };
    vm.runInNewContext(read('windows-winui/scripts/bridge.js'), { window, Promise, Object, String });
    return { window, emit: (event, data) => receive({ data: { event, data } }) };
  },
  gtk() {
    const lampa = {
      postMessage(text) {
        const message = JSON.parse(text);
        assert.equal(message.token, 'секрет');
        const { error, value } = answer(message.cmd);
        // WebKitGTK оборачивает текст ошибки в Error
        return error ? Promise.reject(new Error(error)) : Promise.resolve(JSON.stringify(value));
      },
    };
    const window = { webkit: { messageHandlers: { lampa } } };
    const script = read('linux-gtk/scripts/bridge.js').replace('__LAMPA_TOKEN__', 'секрет');
    vm.runInNewContext(script, { window, Promise, Object, String, JSON });
    return { window, emit: (event, data) => window.__lampaShellEvent(event, data) };
  },
};

for (const [name, make] of Object.entries(shells)) {
  test(`${name}: ответ, ошибка строкой и событие`, async () => {
    const { window, emit } = make();
    const bridge = window.__lampaBridge;
    assert.equal((await bridge.invoke('status')).got, 'status');
    assert.equal(await bridge.invoke('bad', {}).catch((err) => err), 'not found: /нет');
    const seen = [];
    bridge.on('process-exit', (data) => seen.push(data));
    emit('process-exit', { id: 7, code: 0 });
    emit('unknown', {});
    assert.deepEqual(seen, [{ id: 7, code: 0 }]);
  });
}
