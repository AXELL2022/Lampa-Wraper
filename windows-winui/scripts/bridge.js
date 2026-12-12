// Мост страницы к ядру поверх сообщений WebView2 (chrome.webview).
// Оболочка отвечает {id, ok, value | error} и присылает события {event, data}.
// Она же проверяет, что сообщение пришло с адреса приложения.
(function () {
    var webview = window.chrome && window.chrome.webview;
    if (!webview || window.__lampaBridge) return;
    var post = webview.postMessage.bind(webview);
    var pending = {}, handlers = {}, nextId = 1;
    webview.addEventListener('message', function (e) {
        var message = e.data;
        if (!message || typeof message !== 'object') return;
        if (message.event) {
            (handlers[message.event] || []).forEach(function (fn) { fn(message.data); });
            return;
        }
        var call = pending[message.id];
        if (!call) return;
        delete pending[message.id];
        if (message.ok) call.resolve(message.value);
        else call.reject(String(message.error || 'Ошибка'));
    });
    Object.defineProperty(window, '__lampaBridge', {
        value: Object.freeze({
            invoke: function (cmd, args) {
                return new Promise(function (resolve, reject) {
                    var id = nextId++;
                    pending[id] = { resolve: resolve, reject: reject };
                    post({ id: id, cmd: String(cmd), args: args === undefined ? {} : args });
                });
            },
            on: function (event, fn) { (handlers[event] = handlers[event] || []).push(fn); }
        })
    });
})();
