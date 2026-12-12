//! C ABI над `lampa-core` для оболочки WinUI 3.
//!
//! Строки — UTF-8 с нулём в конце. Строка, полученная через out-указатель, принадлежит
//! Rust и освобождается через [`lampa_free`]. Функции с результатом `i32` и out-указателем
//! возвращают 0 при успехе (out — значение JSON) и 1 при ошибке (out — её текст).
//! События приходят как JSON в функцию, переданную в [`lampa_create`], из фонового потока.

use lampa_core::commands::Commands;
use lampa_core::player::Players;
use lampa_core::torrserver::{self, TorrServer};
use lampa_core::updater;
use lampa_core::{page, tray_settings, window_state};
use serde_json::{json, Value};
use std::ffi::{c_char, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Адрес страницы Tauri-версии. Менять нельзя: к нему привязаны настройки и история Lampa.
const PAGE_ORIGIN: &str = "http://tauri.localhost";

pub type EventCallback = extern "C" fn(event_json: *const c_char, user: *mut c_void);
/// Получено байт и полный размер (0, если неизвестен).
pub type ProgressCallback = extern "C" fn(received: u64, total: u64, user: *mut c_void);

pub struct Lampa {
    config_dir: PathBuf,
    data_dir: PathBuf,
    bridge: String,
    commands: Commands,
    torr: Arc<TorrServer>,
    runtime: tokio::runtime::Runtime,
    update_cancel: AtomicBool,
}

fn read_str<'a>(value: *const c_char) -> Option<&'a str> {
    if value.is_null() {
        return None;
    }
    unsafe { CStr::from_ptr(value) }.to_str().ok()
}

fn into_raw(text: String) -> *mut c_char {
    CString::new(text.replace('\0', ""))
        .unwrap_or_default()
        .into_raw()
}

fn guarded(out: *mut *mut c_char, body: impl FnOnce() -> Result<Value, String>) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(body))
        .unwrap_or_else(|_| Err("Внутренняя ошибка ядра Lampa".into()));
    let (code, text) = match result {
        Ok(value) => (0, value.to_string()),
        Err(err) => (1, err),
    };
    if !out.is_null() {
        unsafe { *out = into_raw(text) };
    }
    code
}

fn handle<'a>(lampa: *const Lampa) -> Result<&'a Lampa, String> {
    unsafe { lampa.as_ref() }.ok_or_else(|| "Ядро не создано".into())
}

/// Создаёт ядро. `config_dir` — настройки и данные TorrServer, `data_dir` — скачанные
/// обновления, `web_bridge` — текст моста страницы. Живёт до конца процесса.
/// При ошибке возвращает null.
#[no_mangle]
pub extern "C" fn lampa_create(
    config_dir: *const c_char,
    data_dir: *const c_char,
    web_bridge: *const c_char,
    torrserver_exe: *const c_char,
    callback: EventCallback,
    user: *mut c_void,
) -> *mut Lampa {
    let created = catch_unwind(|| {
        let config_dir = PathBuf::from(read_str(config_dir)?);
        let data_dir = PathBuf::from(read_str(data_dir)?);
        let bridge = read_str(web_bridge)?.to_owned();
        // Установщик прошлого обновления больше не нужен.
        updater::clear_downloads(&data_dir.join("updates"));
        let user = user as usize;
        let players = Players::new(Arc::new(move |id, code| {
            let event = json!({ "type": "process-exit", "id": id, "code": code });
            if let Ok(text) = CString::new(event.to_string()) {
                callback(text.as_ptr(), user as *mut c_void);
            }
        }));
        let torr = Arc::new(TorrServer::new(
            PathBuf::from(read_str(torrserver_exe)?),
            config_dir.join("torrserver"),
            torrserver::PORT,
        ));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .ok()?;
        Some(Box::into_raw(Box::new(Lampa {
            config_dir,
            data_dir,
            bridge,
            commands: Commands::new(players, torr.clone()),
            torr,
            runtime,
            update_cancel: AtomicBool::new(false),
        })))
    });
    created.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[no_mangle]
pub extern "C" fn lampa_free(text: *mut c_char) {
    if !text.is_null() {
        drop(unsafe { CString::from_raw(text) });
    }
}

/// Запускает TorrServer в фоне; ошибка видна в `torrserver_status`.
#[no_mangle]
pub extern "C" fn lampa_start_torrserver(lampa: *const Lampa) {
    if let Ok(lampa) = handle(lampa) {
        let torr = lampa.torr.clone();
        std::thread::spawn(move || {
            let _ = torr.start();
        });
    }
}

/// Останавливает TorrServer и загрузку обновления. Вызывается при выходе.
#[no_mangle]
pub extern "C" fn lampa_shutdown(lampa: *const Lampa) {
    if let Ok(lampa) = handle(lampa) {
        lampa.update_cancel.store(true, Ordering::Relaxed);
        let _ = catch_unwind(AssertUnwindSafe(|| lampa.torr.stop()));
    }
}

/// Команда страницы. Блокирует: вызывать не из потока интерфейса. Отправителя
/// сообщения проверяет оболочка.
#[no_mangle]
pub extern "C" fn lampa_invoke(
    lampa: *const Lampa,
    command: *const c_char,
    args_json: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    guarded(out, || {
        let lampa = handle(lampa)?;
        let command = read_str(command).ok_or("Нет команды")?;
        let args = match read_str(args_json) {
            Some(text) if !text.is_empty() => {
                serde_json::from_str(text).map_err(|err| err.to_string())?
            }
            _ => json!({}),
        };
        lampa.commands.handle(command, args)
    })
}

/// Скрипт, который внедряется в страницу до её загрузки (строка JSON).
#[no_mangle]
pub extern "C" fn lampa_page_script(lampa: *const Lampa, out: *mut *mut c_char) -> i32 {
    guarded(out, || {
        Ok(Value::from(page::script(
            &handle(lampa)?.bridge,
            PAGE_ORIGIN,
        )))
    })
}

#[no_mangle]
pub extern "C" fn lampa_window_load(lampa: *const Lampa, out: *mut *mut c_char) -> i32 {
    guarded(out, || {
        let state = window_state::load(&handle(lampa)?.config_dir.join("window.json"))?;
        serde_json::to_value(state).map_err(|err| err.to_string())
    })
}

#[no_mangle]
pub extern "C" fn lampa_window_save(
    lampa: *const Lampa,
    state_json: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    guarded(out, || {
        let state = serde_json::from_str(read_str(state_json).unwrap_or(""))
            .map_err(|err| err.to_string())?;
        window_state::save_atomic(&handle(lampa)?.config_dir.join("window.json"), &state)?;
        Ok(Value::Null)
    })
}

/// 1 — крестик прячет окно в трей (по умолчанию), 0 — закрывает Lampa.
#[no_mangle]
pub extern "C" fn lampa_tray_load(lampa: *const Lampa) -> i32 {
    handle(lampa)
        .ok()
        .and_then(|lampa| tray_settings::load(&lampa.config_dir.join("tray.json")).ok())
        .unwrap_or(true) as i32
}

#[no_mangle]
pub extern "C" fn lampa_tray_save(lampa: *const Lampa, enabled: i32, out: *mut *mut c_char) -> i32 {
    guarded(out, || {
        tray_settings::save(&handle(lampa)?.config_dir.join("tray.json"), enabled != 0)?;
        Ok(Value::Null)
    })
}

/// Читает `latest.json`: `{update: {version, notes, platforms} | null, installable, current,
/// releasePage}`. Блокирует.
#[no_mangle]
pub extern "C" fn lampa_update_check(lampa: *const Lampa, out: *mut *mut c_char) -> i32 {
    guarded(out, || {
        let update = handle(lampa)?
            .runtime
            .block_on(updater::check(CURRENT_VERSION))?;
        Ok(json!({
            "installable": update.as_ref().is_some_and(|update| update.installable().is_some()),
            "update": update,
            "current": CURRENT_VERSION,
            "releasePage": updater::RELEASE_PAGE,
        }))
    })
}

/// Перепроверяет манифест и, если выпуск тот же (`reviewed_json` — показанный объект
/// `update`), скачивает установщик и проверяет подпись. Результат: `{path}` либо
/// `{changed: update | null, installable}`, если выпуск сменился. Блокирует.
#[no_mangle]
pub extern "C" fn lampa_update_download(
    lampa: *const Lampa,
    reviewed_json: *const c_char,
    progress: ProgressCallback,
    user: *mut c_void,
    out: *mut *mut c_char,
) -> i32 {
    guarded(out, || {
        let lampa = handle(lampa)?;
        let reviewed: updater::UpdateInfo =
            serde_json::from_str(read_str(reviewed_json).unwrap_or(""))
                .map_err(|_| "Нет просмотренного обновления".to_owned())?;
        lampa.update_cancel.store(false, Ordering::Relaxed);
        let mut last: Option<Instant> = None;
        let report = |received: u64, total: Option<u64>| {
            let done = total == Some(received);
            if done || last.is_none_or(|at| at.elapsed() >= Duration::from_millis(100)) {
                last = Some(Instant::now());
                progress(received, total.unwrap_or(0), user);
            }
        };
        let outcome = lampa.runtime.block_on(updater::download_reviewed(
            &reviewed,
            CURRENT_VERSION,
            &lampa.data_dir.join("updates"),
            report,
            &lampa.update_cancel,
        ))?;
        Ok(match outcome {
            updater::Download::Ready(path) => json!({ "path": path }),
            updater::Download::Changed(update) => json!({
                "installable": update.as_ref().is_some_and(|update| update.installable().is_some()),
                "changed": update,
            }),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::Path;

    extern "C" fn ignore(_: *const c_char, _: *mut c_void) {}

    fn c(text: &str) -> CString {
        CString::new(text).unwrap()
    }

    fn create(dir: &Path) -> *mut Lampa {
        let path = |name: &str| c(dir.join(name).to_str().unwrap());
        let handle = lampa_create(
            path("Папка с пробелом").as_ptr(),
            path("данные").as_ptr(),
            c("/*мост*/").as_ptr(),
            path("нет TorrServer.exe").as_ptr(),
            ignore,
            std::ptr::null_mut(),
        );
        assert!(!handle.is_null());
        handle
    }

    fn take(call: impl FnOnce(*mut *mut c_char) -> i32) -> (i32, String) {
        let mut out = std::ptr::null_mut();
        let code = call(&mut out);
        assert!(!out.is_null());
        let text = unsafe { CStr::from_ptr(out) }.to_str().unwrap().to_owned();
        lampa_free(out);
        (code, text)
    }

    #[test]
    fn invoke_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let lampa = create(dir.path());
        let cmd = c("torrserver_status");
        let (code, text) = take(|out| lampa_invoke(lampa, cmd.as_ptr(), std::ptr::null(), out));
        assert_eq!(code, 0, "{text}");
        let status: Value = serde_json::from_str(&text).unwrap();
        assert!(status["state"].is_string());
        lampa_shutdown(lampa);
    }

    #[test]
    fn unicode_survives_the_abi() {
        let dir = tempfile::tempdir().unwrap();
        let lampa = create(dir.path());
        let cmd = c("lampa_spawn");
        let args = c(&json!({"path": "C:/Мой плеер/а б.exe", "args": []}).to_string());
        let (code, text) = take(|out| lampa_invoke(lampa, cmd.as_ptr(), args.as_ptr(), out));
        assert_eq!(
            (code, text.as_str()),
            (1, "not found: C:/Мой плеер/а б.exe")
        );
    }

    #[test]
    fn null_handle_is_an_error() {
        let cmd = c("torrserver_status");
        let (code, _) =
            take(|out| lampa_invoke(std::ptr::null(), cmd.as_ptr(), std::ptr::null(), out));
        assert_eq!(code, 1);
        lampa_shutdown(std::ptr::null());
    }

    #[test]
    fn window_state_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let lampa = create(dir.path());
        let state = c(r#"{"x":5,"y":6,"width":1000,"height":700,"maximized":true}"#);
        let (code, text) = take(|out| lampa_window_save(lampa, state.as_ptr(), out));
        assert_eq!(code, 0, "{text}");
        let (code, text) = take(|out| lampa_window_load(lampa, out));
        assert_eq!(code, 0);
        let loaded: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(loaded["width"], 1000);
        assert_eq!(loaded["maximized"], true);
        assert!(dir.path().join("Папка с пробелом/window.json").is_file());
    }

    #[test]
    fn tray_option_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let lampa = create(dir.path());
        assert_eq!(lampa_tray_load(lampa), 1);
        let (code, _) = take(|out| lampa_tray_save(lampa, 0, out));
        assert_eq!(code, 0);
        assert_eq!(lampa_tray_load(lampa), 0);
    }

    #[test]
    fn page_script_has_the_bridge_and_the_windows_origin() {
        let dir = tempfile::tempdir().unwrap();
        let lampa = create(dir.path());
        let (code, text) = take(|out| lampa_page_script(lampa, out));
        assert_eq!(code, 0);
        let script: String = serde_json::from_str(&text).unwrap();
        assert!(script.contains("\"http://tauri.localhost\""));
        assert!(script.contains("/*мост*/"));
    }

    #[test]
    fn old_installers_are_removed_at_start() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("данные/updates/Lampa_1.0.3_x64-setup.exe");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, b"old").unwrap();
        create(dir.path());
        assert!(!old.exists());
    }
}
