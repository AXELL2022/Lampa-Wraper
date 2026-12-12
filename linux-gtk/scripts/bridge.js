// Мост страницы к ядру поверх обработчика сообщений WebKit «lampa» (src/bridge.rs).
// Обработчик виден всем фреймам, поэтому каждое сообщение несёт секрет этого запуска. Он
// остаётся в замыкании: в window и в тексте доступных странице функций его нет.
// Ответ приходит промисом: JSON при успехе или Error с текстом ошибки. События оболочка
// передаёт вызовом window.__lampaShellEvent(event, data).
(function () {
    var handler = window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.lampa;
    if (!handler || window.__lampaBridge) return;
    var post = handler.postMessage.bind(handler);
    var token = '__LAMPA_TOKEN__';
    var handlers = {};
    Object.defineProperty(window, '__lampaShellEvent', {
        value: function (event, data) {
            (handlers[event] || []).forEach(function (fn) { fn(data); });
        }
    });
    Object.defineProperty(window, '__lampaBridge', {
        value: Object.freeze({
            invoke: function (cmd, args) {
                return post(JSON.stringify({ token: token, cmd: String(cmd), args: args === undefined ? {} : args })).then(
                    function (text) { return JSON.parse(text); },
                    function (err) { return Promise.reject(String((err && err.message) || err)); }
                );
            },
            on: function (event, fn) { (handlers[event] = handlers[event] || []).push(fn); }
        })
    });
})();
