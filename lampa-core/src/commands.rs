//! Команды, которые страница Lampa вызывает через мост оболочки.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::player::{self, Players};
use crate::torrserver::TorrServer;

pub struct Commands {
    players: Players,
    torr: Arc<TorrServer>,
}

#[derive(Deserialize)]
struct Spawn {
    path: String,
    #[serde(default)]
    args: Vec<String>,
}

#[derive(Deserialize)]
struct Kill {
    id: u32,
}

#[derive(Deserialize)]
struct LocalGet {
    port: u16,
    path: String,
    #[serde(default)]
    headers: HashMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IpcExchange {
    path: String,
    data: String,
    timeout_ms: Option<u64>,
}

#[derive(Deserialize)]
struct OpenUrl {
    url: String,
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|err| err.to_string())
}

fn json(value: impl Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|err| err.to_string())
}

impl Commands {
    pub fn new(players: Players, torr: Arc<TorrServer>) -> Self {
        Self { players, torr }
    }

    /// Выполняет команду страницы. Блокирует: вызывать не из потока интерфейса.
    pub fn handle(&self, cmd: &str, args: Value) -> Result<Value, String> {
        match cmd {
            "lampa_spawn" => {
                let Spawn { path, args } = parse(args)?;
                json(self.players.spawn(&path, &args)?)
            }
            "lampa_kill" => {
                self.players.kill(parse::<Kill>(args)?.id);
                Ok(Value::Null)
            }
            "lampa_local_get" => {
                let request: LocalGet = parse(args)?;
                json(player::local_get(
                    request.port,
                    &request.path,
                    &request.headers,
                )?)
            }
            "lampa_ipc_exchange" => {
                let request: IpcExchange = parse(args)?;
                let timeout = Duration::from_millis(request.timeout_ms.unwrap_or(2000));
                json(player::ipc_exchange(&request.path, &request.data, timeout)?)
            }
            "torrserver_status" => json(self.torr.status()),
            "torrserver_restart" => {
                self.torr.restart()?;
                Ok(Value::Null)
            }
            "open_url" => {
                open_url(&parse::<OpenUrl>(args)?.url)?;
                Ok(Value::Null)
            }
            _ => Err(format!("Неизвестная команда: {cmd}")),
        }
    }
}

/// Открывает ссылку в браузере по умолчанию. Только http и https: иначе страница
/// могла бы запускать программы и файлы через системные обработчики.
pub fn open_url(url: &str) -> Result<(), String> {
    let url = url::Url::parse(url).map_err(|err| format!("Неверная ссылка: {err}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("Открываются только ссылки http и https".into());
    }
    launch_browser(url.as_str())
}

#[cfg(windows)]
fn launch_browser(url: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (verb, url) = (wide("open"), wide(url));
    let none = std::ptr::null();
    let code = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            url.as_ptr(),
            none,
            none,
            SW_SHOWNORMAL,
        )
    };
    if code as isize > 32 {
        Ok(())
    } else {
        Err(format!("Не удалось открыть браузер ({})", code as isize))
    }
}

#[cfg(not(windows))]
fn launch_browser(url: &str) -> Result<(), String> {
    let mut child = std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map_err(|err| format!("Не удалось открыть браузер: {err}"))?;
    // Дождаться завершения, чтобы не оставлять процесс-зомби
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn commands() -> Commands {
        let players = Players::new(Arc::new(|_, _| {}));
        let torr = TorrServer::new("нет".into(), "нет".into(), 1);
        Commands::new(players, Arc::new(torr))
    }

    #[test]
    fn unknown_command_is_an_error() {
        let err = commands().handle("format_disk", json!({})).unwrap_err();
        assert!(err.contains("format_disk"), "{err}");
    }

    #[test]
    fn open_url_accepts_only_http() {
        for url in [
            "file:///C:/Windows/notepad.exe",
            "javascript:1",
            "C:\\Windows\\notepad.exe",
            "ms-settings:",
            "",
        ] {
            assert!(
                commands()
                    .handle("open_url", json!({ "url": url }))
                    .is_err(),
                "{url}"
            );
        }
    }

    #[test]
    fn arguments_use_the_page_names() {
        let err = commands()
            .handle(
                "lampa_spawn",
                json!({"path": "C:/нет/vlc.exe", "args": ["a"]}),
            )
            .unwrap_err();
        assert_eq!(err, "not found: C:/нет/vlc.exe");
        assert!(commands().handle("lampa_spawn", json!({})).is_err());
        let err = commands()
            .handle(
                "lampa_ipc_exchange",
                json!({"path": "/нет/mpv.sock", "data": "", "timeoutMs": 200}),
            )
            .unwrap_err();
        assert!(!err.contains("missing field"), "{err}");
        let status = commands().handle("torrserver_status", Value::Null).unwrap();
        assert_eq!(status["state"], "stopped");
    }
}
