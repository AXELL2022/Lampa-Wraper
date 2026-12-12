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
const TOKEN_MARK: &str = "__LAMPA_TOKEN__";
const FORBIDDEN: &str = "Недоступно для этой страницы";

/// Секрет запуска. Обработчик сообщений WebKit доступен и чужим фреймам внутри Lampa (видео,
/// реклама), а адрес отправителя WebKit не сообщает: свои сообщения отличает только секрет.
fn new_token() -> std::io::Result<String> {
    use std::io::Read;
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn page_script(token: &str) -> String {
    lampa_core::page::script(&BRIDGE.replace(TOKEN_MARK, token), PAGE_ORIGIN)
}

/// Адрес принадлежит самой Lampa, а не сайту, куда могла уйти страница.
pub fn is_app_url(url: &str) -> bool {
    url.strip_prefix(PAGE_ORIGIN)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
}

fn parse(message: &str, token: &str) -> Result<(String, Value), String> {
    let mut message: Value = serde_json::from_str(message).map_err(|err| err.to_string())?;
    if message["token"].as_str() != Some(token) {
        return Err(FORBIDDEN.into());
    }
    let command = message["cmd"].as_str().ok_or("Нет команды")?.to_owned();
    Ok((command, message["args"].take()))
}

/// Внедряет скрипт страницы и отвечает на её команды. Команды выполняются вне потока GTK.
pub fn install(webview: &WebView, commands: Arc<Commands>) {
    let Some(manager) = webview.user_content_manager() else {
        return;
    };
    let token = match new_token() {
        Ok(token) => token,
        Err(err) => {
            eprintln!("Нет случайных чисел, мост выключен: {err}");
            return;
        }
    };
    manager.add_script(&UserScript::new(
        &page_script(&token),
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
            reply.return_error_message(FORBIDDEN);
            return true;
        }
        let Some(context) = value.context() else {
            reply.return_error_message("Нет контекста JavaScript");
            return true;
        };
        let parsed = parse(&value.to_str(), &token);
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
        let message = r#"{"token":"т","cmd":"open_url","args":{"url":"https://а.рф"}}"#;
        let (command, args) = parse(message, "т").unwrap();
        assert_eq!(command, "open_url");
        assert_eq!(args["url"], "https://а.рф");
        assert!(parse(r#"{"token":"т"}"#, "т").is_err());
        assert!(parse("не json", "т").is_err());
    }

    /// Обработчик виден и чужим фреймам внутри Lampa, а секрет знает только её скрипт.
    #[test]
    fn messages_without_the_token_are_refused() {
        for message in [
            r#"{"cmd":"lampa_spawn","args":{"path":"/usr/bin/sh"}}"#,
            r#"{"token":"","cmd":"lampa_spawn"}"#,
            r#"{"token":null,"cmd":"lampa_spawn"}"#,
            r#"{"token":"__LAMPA_TOKEN__","cmd":"lampa_spawn"}"#,
        ] {
            assert_eq!(
                parse(message, "секрет").unwrap_err(),
                FORBIDDEN,
                "{message}"
            );
        }
    }

    #[test]
    fn every_launch_gets_its_own_token() {
        let (first, second) = (new_token().unwrap(), new_token().unwrap());
        assert_eq!(first.len(), 64);
        assert_ne!(first, second);
        assert!(page_script(&first).contains(&first));
        assert!(!page_script(&first).contains("__LAMPA_TOKEN__"));
    }
}
