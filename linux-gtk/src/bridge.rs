//! Мост между страницей Lampa и ядром: скрипт страницы, команды и события.

use crate::PAGE_ORIGIN;
use gtk4::{gio, glib};
use lampa_core::commands::Commands;
use serde_json::{json, Value};
use std::sync::Arc;
use webkit6::prelude::*;
use webkit6::{UserContentInjectedFrames, UserScript, UserScriptInjectionTime, WebView};

const HANDLER: &str = "lampa";
const BRIDGE: &str = include_str!("../scripts/bridge.js");

/// Адрес принадлежит самой Lampa, а не сайту, куда могла уйти страница.
pub fn is_app_url(url: &str) -> bool {
    url.strip_prefix(PAGE_ORIGIN)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
}

fn parse(message: &str) -> Result<(String, Value), String> {
    let mut message: Value = serde_json::from_str(message).map_err(|err| err.to_string())?;
    let command = message["cmd"].as_str().ok_or("Нет команды")?.to_owned();
    Ok((command, message["args"].take()))
}

/// Внедряет скрипт страницы и отвечает на её команды. Команды выполняются вне потока GTK.
pub fn install(webview: &WebView, commands: Arc<Commands>) {
    let Some(manager) = webview.user_content_manager() else {
        return;
    };
    manager.add_script(&UserScript::new(
        &lampa_core::page::script(BRIDGE, PAGE_ORIGIN),
        UserContentInjectedFrames::TopFrame,
        UserScriptInjectionTime::Start,
        &[],
        &[],
    ));
    if !manager.register_script_message_handler_with_reply(HANDLER, None) {
        eprintln!("Не удалось зарегистрировать обработчик сообщений");
        return;
    }
    let view = webview.downgrade();
    manager.connect_script_message_with_reply_received(Some(HANDLER), move |_, value, reply| {
        let trusted = view
            .upgrade()
            .and_then(|view| view.uri())
            .is_some_and(|uri| is_app_url(&uri));
        if !trusted {
            reply.return_error_message("Недоступно для этой страницы");
            return true;
        }
        let Some(context) = value.context() else {
            reply.return_error_message("Нет контекста JavaScript");
            return true;
        };
        let parsed = parse(&value.to_str());
        let commands = commands.clone();
        let reply = reply.clone();
        glib::spawn_future_local(async move {
            let result = match parsed {
                Ok((command, args)) => gio::spawn_blocking(move || commands.handle(&command, args))
                    .await
                    .unwrap_or_else(|_| Err("Команда завершилась аварийно".into())),
                Err(err) => Err(err),
            };
            match result {
                Ok(value) => reply.return_value(&webkit6::javascriptcore::Value::new_string(
                    &context,
                    Some(&value.to_string()),
                )),
                Err(err) => reply.return_error_message(&err),
            }
        });
        true
    });
}

/// Сообщает странице, что внешний плеер закрыт.
pub fn process_exit(webview: &WebView, id: u32, code: Option<i32>) {
    if !webview.uri().is_some_and(|uri| is_app_url(&uri)) {
        return;
    }
    let data = json!({ "id": id, "code": code });
    let script =
        format!("window.__lampaShellEvent && window.__lampaShellEvent('process-exit', {data})");
    webview.evaluate_javascript(&script, None, None, gio::Cancellable::NONE, |_| {});
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_app_origin_is_trusted() {
        for url in [
            "http://127.0.0.1:38090",
            "http://127.0.0.1:38090/",
            "http://127.0.0.1:38090/?card=1",
        ] {
            assert!(is_app_url(url), "{url}");
        }
        for url in [
            "http://127.0.0.1:380901/",
            "http://127.0.0.1:38090@evil.example/",
            "http://127.0.0.1:38090.evil.example/",
            "https://127.0.0.1:38090/",
            "http://localhost:38090/",
            "about:blank",
            "",
        ] {
            assert!(!is_app_url(url), "{url}");
        }
    }

    #[test]
    fn messages_are_parsed() {
        let (command, args) = parse(r#"{"cmd":"open_url","args":{"url":"https://а.рф"}}"#).unwrap();
        assert_eq!(command, "open_url");
        assert_eq!(args["url"], "https://а.рф");
        assert!(parse("{}").is_err());
        assert!(parse("не json").is_err());
    }
}
