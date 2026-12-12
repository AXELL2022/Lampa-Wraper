//! Запуск внешнего видеоплеера и опрос его интерфейса (VLC / MPC / KMPlayer по HTTP, mpv по IPC).

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::Serialize;

/// Вызывается из фонового потока, когда плеер завершился: номер и код выхода.
pub type ExitSink = Arc<dyn Fn(u32, Option<i32>) + Send + Sync>;

type Children = Arc<Mutex<HashMap<u32, Arc<Mutex<Child>>>>>;

#[derive(Debug, Serialize)]
pub struct HttpResult {
    pub status: u16,
    pub body: String,
}

/// Запущенные внешние плееры. При выходе из Lampa они остаются работать.
pub struct Players {
    next_id: AtomicU32,
    children: Children,
    on_exit: ExitSink,
}

impl Players {
    pub fn new(on_exit: ExitSink) -> Self {
        Self {
            next_id: AtomicU32::new(0),
            children: Children::default(),
            on_exit,
        }
    }

    pub fn spawn(&self, path: &str, args: &[String]) -> Result<u32, String> {
        if path.trim().is_empty() || !Path::new(path).is_file() {
            return Err(format!("not found: {path}"));
        }
        let mut cmd = Command::new(path);
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        hide_console(&mut cmd);

        let child = Arc::new(Mutex::new(cmd.spawn().map_err(|e| e.to_string())?));
        let id = self.next_id.fetch_add(1, Ordering::Relaxed) + 1;
        self.children.lock().unwrap().insert(id, child.clone());

        // Ждём завершения в отдельном потоке, не держа lock постоянно (чтобы работал kill)
        let children = self.children.clone();
        let on_exit = self.on_exit.clone();
        thread::spawn(move || {
            let code = loop {
                match child.lock().unwrap().try_wait() {
                    Ok(Some(status)) => break status.code(),
                    Ok(None) => {}
                    Err(_) => break None,
                }
                thread::sleep(Duration::from_millis(300));
            };
            children.lock().unwrap().remove(&id);
            on_exit(id, code);
        });
        Ok(id)
    }

    pub fn kill(&self, id: u32) {
        let child = self.children.lock().unwrap().get(&id).cloned();
        if let Some(child) = child {
            let _ = child.lock().unwrap().kill();
        }
    }
}

/// Консольные программы не должны мигать окном консоли.
pub(crate) fn hide_console(_cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        _cmd.creation_flags(CREATE_NO_WINDOW);
    }
}

/// GET к HTTP-интерфейсу плеера на этом компьютере (со страницы его блокирует CORS).
pub fn local_get(
    port: u16,
    path: &str,
    headers: &HashMap<String, String>,
) -> Result<HttpResult, String> {
    if !path.starts_with('/') || path.contains(['\r', '\n']) {
        return Err("bad path".into());
    }
    let mut stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
    stream.set_write_timeout(Some(Duration::from_secs(5))).ok();

    let mut req = format!("GET {path} HTTP/1.0\r\nHost: localhost:{port}\r\nConnection: close\r\n");
    for (k, v) in headers {
        if k.contains(['\r', '\n', ':']) || v.contains(['\r', '\n']) {
            continue;
        }
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    req.push_str("\r\n");
    stream
        .write_all(req.as_bytes())
        .map_err(|e| e.to_string())?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;

    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("bad response")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let mut body = raw[split + 4..].to_vec();

    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .ok_or("bad status line")?;

    if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        body = dechunk(&body);
    }
    Ok(HttpResult {
        status,
        body: String::from_utf8_lossy(&body).to_string(),
    })
}

/// Обмен с JSON IPC mpv (named pipe на Windows, unix socket на остальных):
/// отправляет `data` (строки JSON с request_id) и читает ответы, пока не придут все request_id.
pub fn ipc_exchange(path: &str, data: &str, timeout: Duration) -> Result<String, String> {
    let ids: HashSet<i64> = data.lines().filter_map(request_id).collect();
    // Чтение из pipe блокирующее и без таймаута — работаем в отдельном потоке
    let (tx, rx) = mpsc::channel();
    let (path, data) = (path.to_owned(), data.to_owned());
    thread::spawn(move || {
        let _ = tx.send(exchange(&path, &data, ids));
    });
    rx.recv_timeout(timeout)
        .map_err(|_| "mpv IPC timeout".to_string())?
}

fn request_id(line: &str) -> Option<i64> {
    serde_json::from_str::<serde_json::Value>(line.trim())
        .ok()?
        .get("request_id")?
        .as_i64()
}

fn exchange(path: &str, data: &str, mut ids: HashSet<i64>) -> Result<String, String> {
    #[cfg(windows)]
    let mut conn = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    let mut conn = {
        let s = std::os::unix::net::UnixStream::connect(path).map_err(|e| e.to_string())?;
        s.set_read_timeout(Some(Duration::from_secs(5))).ok();
        s
    };

    conn.write_all(data.as_bytes()).map_err(|e| e.to_string())?;
    conn.flush().ok();

    let mut out = String::new();
    let mut buf = [0u8; 4096];
    let mut pending: Vec<u8> = Vec::new();
    while !ids.is_empty() {
        let n = conn.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        pending.extend_from_slice(&buf[..n]);
        while let Some(pos) = pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = pending.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line);
            if let Some(id) = request_id(&line) {
                ids.remove(&id);
            }
            out.push_str(&line);
        }
    }
    Ok(out)
}

fn dechunk(mut data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(pos) = data.windows(2).position(|w| w == b"\r\n") {
        let size_str = String::from_utf8_lossy(&data[..pos]);
        let size =
            usize::from_str_radix(size_str.split(';').next().unwrap_or("").trim(), 16).unwrap_or(0);
        data = &data[pos + 2..];
        if size == 0 || size > data.len() {
            break;
        }
        out.extend_from_slice(&data[..size]);
        data = &data[(size + 2).min(data.len())..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::net::TcpListener;
    use std::sync::mpsc::{channel, Receiver};

    const UNICODE_ARG: &str = "Привет, мир и пробелы";

    fn players() -> (Players, Receiver<(u32, Option<i32>)>) {
        let (tx, rx) = channel();
        let tx = std::sync::Mutex::new(tx);
        let sink: ExitSink = Arc::new(move |id, code| {
            let _ = tx.lock().unwrap().send((id, code));
        });
        (Players::new(sink), rx)
    }

    fn helper_args(name: &str) -> Vec<String> {
        ["--ignored", "--exact", name].map(String::from).to_vec()
    }

    // Запускаются другими тестами как «плеер».
    #[test]
    #[ignore]
    fn helper_checks_argument() {
        assert!(std::env::args().any(|arg| arg == UNICODE_ARG));
    }

    #[test]
    #[ignore]
    fn helper_sleeps() {
        std::thread::sleep(Duration::from_secs(60));
    }

    #[test]
    fn missing_player_is_an_error() {
        let (players, _rx) = players();
        let err = players.spawn("C:/нет такого/плеер.exe", &[]).unwrap_err();
        assert!(err.contains("not found"), "{err}");
    }

    #[test]
    fn exit_code_and_unicode_argument_arrive() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("Мой плеер");
        std::fs::create_dir_all(&folder).unwrap();
        let exe = folder.join("плеер.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();

        let (players, rx) = players();
        let mut args = helper_args("player::tests::helper_checks_argument");
        args.push(UNICODE_ARG.into());
        let id = players.spawn(exe.to_str().unwrap(), &args).unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            (id, Some(0))
        );
    }

    #[test]
    fn kill_ends_the_process() {
        let exe = std::env::current_exe().unwrap();
        let (players, rx) = players();
        let args = helper_args("player::tests::helper_sleeps");
        let id = players.spawn(exe.to_str().unwrap(), &args).unwrap();
        assert!(rx.recv_timeout(Duration::from_millis(700)).is_err());
        players.kill(id);
        let (ended, code) = rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(ended, id);
        assert_ne!(code, Some(0));
    }

    /// Один ответ на один запрос; возвращает порт.
    fn serve_once(response: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(response.as_bytes());
        });
        port
    }

    #[test]
    fn local_get_parses_chunked_and_plain() {
        for response in [
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n0\r\n\r\n",
            "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nhello",
        ] {
            let port = serve_once(response);
            let got = local_get(port, "/requests/status.json", &HashMap::new()).unwrap();
            assert_eq!((got.status, got.body.as_str()), (200, "hello"));
        }
    }

    #[test]
    fn local_get_rejects_header_injection() {
        let err = local_get(1, "/a\r\nX: 1", &HashMap::new()).unwrap_err();
        assert_eq!(err, "bad path");
    }

    #[cfg(unix)]
    #[test]
    fn ipc_exchange_times_out() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mpv.sock");
        let _silent = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let err = ipc_exchange(
            path.to_str().unwrap(),
            "{\"request_id\":1}\n",
            Duration::from_millis(300),
        )
        .unwrap_err();
        assert_eq!(err, "mpv IPC timeout");
    }

    #[cfg(unix)]
    #[test]
    fn ipc_exchange_returns_all_replies() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mpv.sock");
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 512];
            let _ = stream.read(&mut buf);
            let _ = stream.write_all(b"{\"event\":\"x\"}\n{\"data\":5,\"request_id\":1}\n");
            std::thread::sleep(Duration::from_secs(1));
        });
        let out = ipc_exchange(
            path.to_str().unwrap(),
            "{\"request_id\":1}\n",
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(out.contains("\"data\":5"), "{out}");
    }
}
