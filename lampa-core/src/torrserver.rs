//! Встроенный TorrServer (MatriX): отдельная программа рядом с Lampa.
//!
//! Запускается скрыто на 127.0.0.1. Если на порту уже отвечает чужой TorrServer, свой не
//! запускаем и чужой не трогаем. Свой завершается вместе с Lampa даже при её падении:
//! на Windows через Job Object, на Linux через PR_SET_PDEATHSIG.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde::Serialize;

pub const PORT: u16 = 8090;

pub struct TorrServer {
    exe: PathBuf,
    data_dir: PathBuf,
    port: u16,
    child: Mutex<Option<Child>>,
    last_error: Mutex<Option<String>>,
    /// Не даёт двум одновременным запускам породить два процесса.
    starting: Mutex<()>,
}

#[derive(Debug, Serialize)]
pub struct Status {
    /// running — отвечает наш процесс; external — отвечает чужой TorrServer на порту;
    /// starting — процесс жив, но ещё не отвечает; stopped — не работает
    pub state: &'static str,
    pub version: Option<String>,
    pub port: u16,
    pub error: Option<String>,
}

impl TorrServer {
    pub fn new(exe: PathBuf, data_dir: PathBuf, port: u16) -> Self {
        Self {
            exe,
            data_dir,
            port,
            child: Mutex::default(),
            last_error: Mutex::default(),
            starting: Mutex::default(),
        }
    }

    pub fn start(&self) -> Result<(), String> {
        let _guard = self.starting.lock().unwrap();
        self.start_locked()
    }

    pub fn restart(&self) -> Result<(), String> {
        let _guard = self.starting.lock().unwrap();
        self.stop();
        self.start_locked()
    }

    pub fn stop(&self) {
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Блокирует до двух секунд: опрашивает порт.
    pub fn status(&self) -> Status {
        let alive = self.alive();
        let version = self.echo();
        let state = match (&version, alive) {
            (Some(_), true) => "running",
            (Some(_), false) => "external",
            (None, true) => "starting",
            (None, false) => "stopped",
        };
        Status {
            state,
            version: version.filter(|v| !v.is_empty()),
            port: self.port,
            error: self.last_error.lock().unwrap().clone(),
        }
    }

    fn start_locked(&self) -> Result<(), String> {
        if self.alive() || self.echo().is_some() {
            return Ok(());
        }
        let result = self.launch();
        *self.last_error.lock().unwrap() = result.as_ref().err().cloned();
        *self.child.lock().unwrap() = Some(result?);
        Ok(())
    }

    fn launch(&self) -> Result<Child, String> {
        if !self.exe.is_file() {
            return Err(format!("TorrServer не найден: {}", self.exe.display()));
        }
        std::fs::create_dir_all(&self.data_dir).map_err(|e| e.to_string())?;
        let mut cmd = Command::new(&self.exe);
        cmd.arg("--port")
            .arg(self.port.to_string())
            .arg("--ip")
            .arg("127.0.0.1")
            .arg("--path")
            .arg(&self.data_dir)
            .arg("--logpath")
            .arg(self.data_dir.join("torrserver.log"))
            .current_dir(&self.data_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        crate::player::hide_console(&mut cmd);
        #[cfg(target_os = "linux")]
        die_with_parent(&mut cmd);

        let child =
            spawn_on_keeper(cmd).map_err(|e| format!("Не удалось запустить TorrServer: {e}"))?;
        #[cfg(windows)]
        job::assign(&child);
        Ok(child)
    }

    fn alive(&self) -> bool {
        let mut guard = self.child.lock().unwrap();
        let Some(child) = guard.as_mut() else {
            return false;
        };
        match child.try_wait() {
            Ok(None) => true,
            Ok(Some(code)) => {
                *self.last_error.lock().unwrap() = Some(format!("TorrServer завершился ({code})"));
                *guard = None;
                false
            }
            Err(_) => false,
        }
    }

    /// GET /echo → версия TorrServer, если он отвечает на порту.
    fn echo(&self) -> Option<String> {
        let addr = SocketAddr::from(([127, 0, 0, 1], self.port));
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(700)).ok()?;
        s.set_read_timeout(Some(Duration::from_millis(1500))).ok()?;
        s.write_all(b"GET /echo HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n")
            .ok()?;
        let mut buf = Vec::new();
        let _ = s.take(64 * 1024).read_to_end(&mut buf);
        let text = String::from_utf8_lossy(&buf);
        let (head, body) = text.split_once("\r\n\r\n")?;
        match head.split_whitespace().nth(1)? {
            "200" => Some(body.trim().to_string()),
            // Сервер жив, но включена авторизация
            "401" => Some(String::new()),
            _ => None,
        }
    }
}

type SpawnRequest = (Command, Sender<std::io::Result<Child>>);

/// Запускает процесс из потока, который живёт столько же, сколько сама программа:
/// PR_SET_PDEATHSIG срабатывает при завершении именно запустившего потока, а не процесса.
fn spawn_on_keeper(cmd: Command) -> std::io::Result<Child> {
    static KEEPER: OnceLock<Mutex<Sender<SpawnRequest>>> = OnceLock::new();
    let keeper = KEEPER.get_or_init(|| {
        let (tx, rx) = channel::<SpawnRequest>();
        std::thread::spawn(move || {
            for (mut cmd, reply) in rx {
                let _ = reply.send(cmd.spawn());
            }
        });
        Mutex::new(tx)
    });
    let gone = || std::io::Error::other("поток запуска завершился");
    let (tx, rx) = channel();
    keeper.lock().unwrap().send((cmd, tx)).map_err(|_| gone())?;
    rx.recv().map_err(|_| gone())?
}

#[cfg(target_os = "linux")]
fn die_with_parent(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    let parent = std::process::id() as libc::pid_t;
    unsafe {
        cmd.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            // Lampa могла завершиться раньше, чем сигнал был настроен.
            if libc::getppid() != parent {
                return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
}

#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;
    use std::sync::OnceLock;

    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    // Хендл живёт до конца процесса; закрывает его сама ОС при выходе → TorrServer завершён
    static JOB: OnceLock<Option<isize>> = OnceLock::new();

    fn job() -> Option<isize> {
        *JOB.get_or_init(|| unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return None;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            (ok != 0).then_some(handle as isize)
        })
    }

    pub fn assign(child: &Child) {
        if let Some(handle) = job() {
            unsafe {
                AssignProcessToJobObject(handle as _, child.as_raw_handle() as _);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    fn free_port() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    }

    /// Чужой сервер на порту: отвечает одно и то же на каждый запрос.
    fn foreign_server(response: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(response.as_bytes());
            }
        });
        port
    }

    #[test]
    fn missing_binary_reports_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let server = TorrServer::new(dir.path().join("нет"), dir.path().join("data"), free_port());
        let err = server.start().unwrap_err();
        assert!(err.contains("не найден"), "{err}");
        assert_eq!(server.status().state, "stopped");
    }

    #[test]
    fn external_server_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let port = foreign_server("HTTP/1.1 200 OK\r\n\r\nMatriX.152");
        // «Программа» существует, но запускаться не должна: порт уже отвечает.
        let exe = dir.path().join("TorrServer");
        std::fs::write(&exe, "не программа").unwrap();
        let server = TorrServer::new(exe, dir.path().join("data"), port);
        server.start().unwrap();
        let status = server.status();
        assert_eq!(status.state, "external");
        assert_eq!(status.version.as_deref(), Some("MatriX.152"));
        assert_eq!(status.port, port);
        server.stop();
        assert_eq!(server.status().state, "external");
    }

    #[test]
    fn auth_protected_server_counts_as_alive() {
        let dir = tempfile::tempdir().unwrap();
        let port = foreign_server("HTTP/1.1 401 Unauthorized\r\n\r\n");
        let server = TorrServer::new(dir.path().join("нет"), dir.path().join("data"), port);
        let status = server.status();
        assert_eq!(status.state, "external");
        assert_eq!(status.version, None);
    }

    /// Настоящий TorrServer: путь в LAMPA_TORRSERVER, запуск с `--ignored`.
    #[test]
    #[ignore]
    fn real_server_runs_restarts_and_stops() {
        let dir = tempfile::tempdir().unwrap();
        let exe = PathBuf::from(std::env::var_os("LAMPA_TORRSERVER").unwrap());
        let server = TorrServer::new(exe, dir.path().join("Данные сервера"), free_port());
        let wait_running = || {
            let started = Instant::now();
            while server.status().state != "running" {
                assert!(
                    started.elapsed() < Duration::from_secs(20),
                    "{:?}",
                    server.status()
                );
                std::thread::sleep(Duration::from_millis(200));
            }
        };
        server.start().unwrap();
        wait_running();
        assert!(server.status().version.unwrap().contains("MatriX"));
        server.restart().unwrap();
        wait_running();
        server.stop();
        assert_eq!(server.status().state, "stopped");
    }
}
