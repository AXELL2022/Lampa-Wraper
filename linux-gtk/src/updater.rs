//! Обновление через GitHub Releases: проверка, вопрос, загрузка и установка пакета pacman.
//!
//! Ядро перед загрузкой перечитывает `latest.json` (сменившийся выпуск показывается снова) и
//! отдаёт пакет только с верной подписью. Ставит его `pkexec pacman -U`: пароль спрашивает
//! система. При запуске проверка тихая, из трея — с ответом в любом случае.

use gtk4::prelude::*;
use gtk4::{gio, glib};
use lampa_core::updater::{self as core, Download, UpdateInfo, RELEASE_PAGE};
use std::cell::Cell;
use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const NOTES_LIMIT: usize = 1500;

/// Ждёт, пока завершится процесс `$1`, и запускает `$2`: иначе новая программа передала бы
/// запуск ещё работающей старой.
const RELAUNCH_SCRIPT: &str = "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; exec \"$2\"";

thread_local! {
    static CHECKING: Cell<bool> = const { Cell::new(false) };
}

fn install_command(package: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = ["pkexec", "pacman", "-U", "--noconfirm"]
        .into_iter()
        .map(Into::into)
        .collect();
    args.push(package.as_os_str().to_owned());
    args
}

fn manual_command(package: &Path) -> String {
    format!("sudo pacman -U '{}'", package.display())
}

fn install_error(status: i32, stderr: &str) -> String {
    match status {
        126 => "Установка отменена: пароль не введён.".to_owned(),
        127 => "Нет прав на установку или polkit недоступен.".to_owned(),
        _ => {
            let detail: Vec<&str> = stderr
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .collect();
            let tail = detail[detail.len().saturating_sub(3)..].join(" ");
            if tail.is_empty() {
                format!("pacman завершился с ошибкой {status}.")
            } else {
                format!("pacman завершился с ошибкой {status}: {tail}")
            }
        }
    }
}

/// Заголовок и текст вопроса об обновлении.
fn question(update: &UpdateInfo, installable: bool) -> (String, String) {
    let heading = format!(
        "Доступна новая версия Lampa: {} (у вас {CURRENT}).",
        update.version
    );
    let action = if installable {
        "Установить сейчас? Приложение перезапустится."
    } else {
        "Автоматически её здесь не установить. Открыть страницу выпуска?"
    };
    let mut notes: String = update.notes.trim().chars().take(NOTES_LIMIT).collect();
    if notes.is_empty() {
        return (heading, action.to_owned());
    }
    if update.notes.trim().chars().count() > NOTES_LIMIT {
        notes.push('…');
    }
    (heading, format!("{notes}\n\n{action}"))
}

/// Пакет ставится только там, где Lampa установлена через pacman.
fn can_install(update: &UpdateInfo) -> bool {
    update.installable().is_some() && Path::new("/usr/bin/pacman").exists()
}

/// Сетевой код ядра асинхронный и требует tokio; поток GTK ждёт итог, не останавливаясь.
async fn in_background<T: Send + 'static>(
    task: impl Future<Output = Result<T, String>> + Send + 'static,
) -> Result<T, String> {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    gio::spawn_blocking(move || {
        RUNTIME
            .get_or_init(|| {
                tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(1)
                    .enable_all()
                    .build()
                    .expect("не удалось запустить фоновые задачи")
            })
            .block_on(task)
    })
    .await
    .unwrap_or_else(|_| Err("Фоновая задача завершилась аварийно".into()))
}

/// Показывает сообщение; `true` — нажата первая кнопка. Спрятанное в трей окно хозяином
/// диалога быть не может: диалог не появился бы.
async fn dialog(
    window: &gtk4::ApplicationWindow,
    heading: &str,
    text: &str,
    buttons: &[&str],
) -> bool {
    let dialog = gtk4::AlertDialog::builder()
        .message(heading)
        .detail(text)
        .buttons(buttons.to_vec())
        .default_button(0)
        .cancel_button(buttons.len() as i32 - 1)
        .build();
    let parent = window.is_visible().then_some(window);
    dialog.choose_future(parent).await == Ok(0)
}

async fn report(window: &gtk4::ApplicationWindow, heading: &str, text: &str) {
    dialog(window, heading, text, &["Закрыть"]).await;
}

fn downloads() -> PathBuf {
    glib::user_cache_dir().join(crate::APP_ID).join("updates")
}

/// Пакет прошлого обновления после запуска новой версии не нужен.
pub fn remove_old_packages() {
    core::clear_downloads(&downloads());
}

pub fn check(window: &gtk4::ApplicationWindow, manual: bool) {
    let window = window.clone();
    if CHECKING.replace(true) {
        if manual {
            glib::spawn_future_local(async move {
                report(&window, "Обновление Lampa", "Проверка обновлений уже идёт.").await;
            });
        }
        return;
    }
    glib::spawn_future_local(async move {
        run(&window, manual).await;
        window.set_title(Some("Lampa"));
        CHECKING.set(false);
    });
}

async fn run(window: &gtk4::ApplicationWindow, manual: bool) {
    let mut latest = match in_background(core::check(CURRENT)).await {
        Ok(Some(update)) => update,
        Ok(None) => {
            if manual {
                let text = format!("У вас последняя версия ({CURRENT}).");
                report(window, "Обновление Lampa", &text).await;
            }
            return;
        }
        Err(err) => {
            eprintln!("Обновление: {err}");
            if manual {
                report(window, "Не удалось проверить обновления", &err).await;
            }
            return;
        }
    };

    loop {
        let installable = can_install(&latest);
        let (heading, text) = question(&latest, installable);
        let accept = if installable {
            "Обновить"
        } else {
            "Открыть"
        };
        if !dialog(window, &heading, &text, &[accept, "Позже"]).await {
            return;
        }
        if !installable {
            if let Err(err) = lampa_core::commands::open_url(RELEASE_PAGE) {
                report(window, "Не удалось открыть страницу выпуска", &err).await;
            }
            return;
        }
        match download(window, latest).await {
            Ok(Download::Ready(package)) => return install(window, &package).await,
            // Пока окно было открыто, вышел другой выпуск: показываем уже его.
            Ok(Download::Changed(Some(changed))) => latest = changed,
            Ok(Download::Changed(None)) => {
                report(window, "Обновление Lampa", "Обновление больше не доступно.").await;
                return;
            }
            Err(err) => {
                report(window, "Не удалось скачать обновление", &err).await;
                return;
            }
        }
    }
}

async fn download(
    window: &gtk4::ApplicationWindow,
    update: UpdateInfo,
) -> Result<Download, String> {
    window.set_title(Some("Lampa — загрузка обновления…"));
    let (progress, percents) = async_channel::unbounded::<u64>();
    let ticker = glib::spawn_future_local(glib::clone!(
        #[weak]
        window,
        async move {
            while let Ok(percent) = percents.recv().await {
                window.set_title(Some(&format!("Lampa — загрузка обновления {percent}%")));
            }
        }
    ));
    let folder = downloads();
    let result = in_background(async move {
        let mut last = None;
        let report = |received: u64, total: Option<u64>| {
            let percent = total
                .filter(|total| *total > 0)
                .map(|total| (received * 100 / total).min(100));
            if percent != last {
                last = percent;
                if let Some(percent) = percent {
                    let _ = progress.try_send(percent);
                }
            }
        };
        // Отдельной отмены нет: при выходе загрузка обрывается вместе с процессом.
        let stop = AtomicBool::new(false);
        core::download_reviewed(&update, CURRENT, &folder, report, &stop).await
    })
    .await;
    // Последние проценты не должны появиться в заголовке уже после загрузки.
    let _ = ticker.await;
    window.set_title(Some("Lampa"));
    result
}

async fn install(window: &gtk4::ApplicationWindow, package: &Path) {
    let args = install_command(package);
    let argv: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    let error = match gio::Subprocess::newv(&argv, gio::SubprocessFlags::STDERR_PIPE) {
        Err(err) => format!("Не удалось запустить pkexec: {err}."),
        Ok(process) => {
            window.set_title(Some("Lampa — установка обновления…"));
            let output = process.communicate_utf8_future(None).await;
            window.set_title(Some("Lampa"));
            let status = if process.has_exited() {
                process.exit_status()
            } else {
                -1
            };
            if status == 0 {
                return relaunch(window).await;
            }
            let stderr = output.ok().and_then(|(_, stderr)| stderr);
            install_error(status, stderr.as_deref().unwrap_or_default())
        }
    };
    let text = format!(
        "{error}\n\nУстановить вручную:\n{}",
        manual_command(package)
    );
    report(window, "Обновление не установлено", &text).await;
}

/// Путь к программе; после замены файла Linux добавляет к нему « (deleted)».
fn current_binary() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let text = exe.to_str()?;
    Some(PathBuf::from(
        text.strip_suffix(" (deleted)").unwrap_or(text),
    ))
}

async fn relaunch(window: &gtk4::ApplicationWindow) {
    let pid = std::process::id().to_string();
    let started = current_binary().is_some_and(|binary| {
        let argv: [&OsStr; 6] = [
            "sh".as_ref(),
            "-c".as_ref(),
            RELAUNCH_SCRIPT.as_ref(),
            "lampa-relaunch".as_ref(),
            pid.as_ref(),
            binary.as_os_str(),
        ];
        gio::Subprocess::newv(&argv, gio::SubprocessFlags::NONE).is_ok()
    });
    if !started {
        report(
            window,
            "Обновление установлено",
            "Закройте Lampa и запустите её снова.",
        )
        .await;
        return;
    }
    if let Some(app) = window.application() {
        app.quit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn install_command_runs_pacman_through_pkexec() {
        let args = install_command(Path::new("/tmp/лампа gtk.pkg.tar.zst"));
        assert_eq!(
            args,
            [
                "pkexec",
                "pacman",
                "-U",
                "--noconfirm",
                "/tmp/лампа gtk.pkg.tar.zst"
            ]
        );
        assert_eq!(
            manual_command(Path::new("/tmp/a.pkg.tar.zst")),
            "sudo pacman -U '/tmp/a.pkg.tar.zst'"
        );
    }

    #[test]
    fn install_failures_explain_themselves() {
        assert!(install_error(126, "").contains("отменена"));
        assert!(install_error(127, "").contains("polkit"));
        assert_eq!(
            install_error(1, "\nerror: one\nerror: two\n"),
            "pacman завершился с ошибкой 1: error: one error: two"
        );
        assert_eq!(install_error(1, ""), "pacman завершился с ошибкой 1.");
    }

    #[test]
    fn question_has_versions_and_short_notes() {
        let info = |notes: &str| UpdateInfo {
            version: "9.1.0".into(),
            notes: notes.into(),
            platforms: Default::default(),
        };
        let (heading, text) = question(&info("  Новый трей  "), true);
        assert_eq!(
            heading,
            format!("Доступна новая версия Lampa: 9.1.0 (у вас {CURRENT}).")
        );
        assert_eq!(
            text,
            "Новый трей\n\nУстановить сейчас? Приложение перезапустится."
        );
        assert!(!question(&info(""), true).1.starts_with('\n'));
        let long = question(&info(&"я".repeat(5000)), false).1;
        assert!(long.chars().count() < 1700);
        assert!(long.contains("страницу выпуска"));
    }

    #[test]
    fn relaunch_waits_for_the_process_and_runs_the_binary() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("запущено");
        let target = dir.path().join("новая лампа.sh");
        std::fs::write(
            &target,
            format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
        )
        .unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut waited = std::process::Command::new("sleep")
            .arg("1")
            .spawn()
            .unwrap();
        let pid = waited.id();
        // `kill -0` видит и завершённый процесс, пока его не забрал родитель.
        let reaper = std::thread::spawn(move || waited.wait());
        let started = Instant::now();
        let status = std::process::Command::new("sh")
            .args(["-c", RELAUNCH_SCRIPT, "lampa-relaunch"])
            .arg(pid.to_string())
            .arg(&target)
            .status()
            .unwrap();
        assert!(status.success());
        assert!(started.elapsed() >= Duration::from_millis(800));
        assert!(marker.exists());
        reaper.join().unwrap().unwrap();
    }
}
