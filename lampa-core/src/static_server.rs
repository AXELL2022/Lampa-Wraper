//! Раздаёт собранную Lampa на `127.0.0.1` для GTK-оболочки.
//!
//! WebKitGTK привязывает хранилище к адресу страницы, а своя схема (`lampa://`) не даёт ей
//! обычных прав сайта, поэтому адрес постоянный: [`PORT`] менять нельзя, иначе пропадут
//! настройки и история.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub const PORT: u16 = 38090;

const TIMEOUT: Duration = Duration::from_secs(10);
/// Больше строки запроса и заголовков браузер не присылает.
const MAX_HEAD: u64 = 64 * 1024;

pub struct StaticServer {
    port: u16,
}

impl StaticServer {
    pub fn port(&self) -> u16 {
        self.port
    }
}

/// Запускает сервер до конца процесса. Порт 0 выбирает свободный (для тестов).
pub fn start(root: PathBuf, port: u16) -> Result<StaticServer, String> {
    let root = root
        .canonicalize()
        .map_err(|err| format!("Нет папки Lampa {}: {err}", root.display()))?;
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|err| {
        if err.kind() == std::io::ErrorKind::AddrInUse {
            format!("Порт {port} занят другой программой. Закройте её и запустите Lampa снова.")
        } else {
            format!("Не удалось открыть порт {port}: {err}")
        }
    })?;
    let port = listener.local_addr().map_err(|err| err.to_string())?.port();
    let root = Arc::new(root);
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let root = root.clone();
            std::thread::spawn(move || {
                let _ = serve(stream, &root, port);
            });
        }
    });
    Ok(StaticServer { port })
}

fn serve(mut stream: TcpStream, root: &Path, port: u16) -> std::io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let mut reader = BufReader::new(stream.try_clone()?.take(MAX_HEAD));
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut host = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("host") {
                host = Some(value.trim().to_owned());
            }
        }
    }

    let mut parts = first.split_whitespace();
    let (method, target) = (
        parts.next().unwrap_or_default(),
        parts.next().unwrap_or_default(),
    );
    // Чужой сайт может направить своё имя на 127.0.0.1 (DNS rebinding): имя в Host его выдаст.
    if host.as_deref() != Some(&format!("127.0.0.1:{port}")) {
        return reply(&mut stream, "403 Forbidden", "text/plain", b"", true);
    }
    if method != "GET" && method != "HEAD" {
        return reply(
            &mut stream,
            "405 Method Not Allowed",
            "text/plain",
            b"",
            true,
        );
    }
    let Some(path) = file_path(target) else {
        return reply(&mut stream, "400 Bad Request", "text/plain", b"", true);
    };
    let file = root
        .join(path)
        .canonicalize()
        .ok()
        .filter(|file| file.starts_with(root) && file.is_file());
    match file.map(|file| (mime(&file), std::fs::read(&file))) {
        Some((mime, Ok(body))) => reply(&mut stream, "200 OK", mime, &body, method == "GET"),
        _ => reply(&mut stream, "404 Not Found", "text/plain", b"", true),
    }
}

/// Относительный путь файла из строки запроса; `None` — путь с попыткой выйти из папки.
fn file_path(target: &str) -> Option<String> {
    let path = target.split(['?', '#']).next()?.strip_prefix('/')?;
    let path = percent_decode(path)?;
    if path.is_empty() {
        return Some("index.html".into());
    }
    let bad = |part: &str| matches!(part, "" | "." | "..") || part.contains(['\\', ':', '\0']);
    (!path.split('/').any(bad)).then_some(path)
}

fn percent_decode(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let high = char::from(bytes.next()?).to_digit(16)?;
            let low = char::from(bytes.next()?).to_digit(16)?;
            out.push((high * 16 + low) as u8);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok()
}

fn mime(file: &Path) -> &'static str {
    let extension = file.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    match extension.to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "wasm" => "application/wasm",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

/// `no-cache`: после обновления программы страница не должна остаться от старой версии.
fn reply(
    stream: &mut TcpStream,
    status: &str,
    mime: &str,
    body: &[u8],
    with_body: bool,
) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nCache-Control: no-cache\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    if with_body {
        stream.write_all(body)?;
    }
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site() -> (tempfile::TempDir, StaticServer) {
        let dir = tempfile::tempdir().unwrap();
        let web = dir.path().join("web");
        std::fs::create_dir_all(web.join("img")).unwrap();
        std::fs::write(dir.path().join("secret.txt"), "секрет").unwrap();
        for (name, body) in [
            ("index.html", "<h1>Лампа</h1>"),
            ("app.js", "1"),
            ("a b.css", "2"),
            ("img/i.svg", "<svg/>"),
            ("w.wasm", "\0asm"),
            ("f.woff2", "f"),
        ] {
            std::fs::write(web.join(name), body).unwrap();
        }
        let server = start(web, 0).unwrap();
        (dir, server)
    }

    fn request(
        server: &StaticServer,
        method: &str,
        path: &str,
        host: Option<&str>,
    ) -> (u16, String, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", server.port())).unwrap();
        let host = host
            .map(str::to_owned)
            .unwrap_or_else(|| format!("127.0.0.1:{}", server.port()));
        write!(stream, "{method} {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let raw = String::from_utf8(raw).unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").unwrap();
        let status = head.split(' ').nth(1).unwrap().parse().unwrap();
        (status, head.to_lowercase(), body.to_owned())
    }

    fn get(server: &StaticServer, path: &str) -> (u16, String, String) {
        request(server, "GET", path, None)
    }

    #[test]
    fn serves_index_with_mime() {
        let (_dir, server) = site();
        for path in ["/", "/?card=1&media=tv", "/index.html"] {
            let (status, head, body) = get(&server, path);
            assert_eq!((status, body.as_str()), (200, "<h1>Лампа</h1>"), "{path}");
            assert!(head.contains("content-type: text/html; charset=utf-8"));
        }
    }

    #[test]
    fn missing_file_is_404() {
        let (_dir, server) = site();
        let (status, _, body) = get(&server, "/plugins/none.js");
        assert_eq!(status, 404);
        assert!(!body.contains("Лампа"));
        assert_eq!(get(&server, "/img").0, 404);
    }

    #[test]
    fn traversal_is_rejected() {
        let (_dir, server) = site();
        for path in [
            "/../secret.txt",
            "/%2e%2e/secret.txt",
            "/img/..%2f..%2fsecret.txt",
            "/..%5csecret.txt",
            "//etc/passwd",
            "/%00",
            "/%zz",
            "secret.txt",
        ] {
            let (status, _, body) = get(&server, path);
            assert!((400..500).contains(&status), "{path}: {status}");
            assert!(!body.contains("секрет"), "{path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlink_out_of_the_root_is_rejected() {
        let (dir, server) = site();
        std::os::unix::fs::symlink(
            dir.path().join("secret.txt"),
            dir.path().join("web/link.txt"),
        )
        .unwrap();
        assert_eq!(get(&server, "/link.txt").0, 404);
    }

    #[test]
    fn foreign_host_header_is_403() {
        let (_dir, server) = site();
        for host in ["evil.example", "evil.example:38090", "127.0.0.1", ""] {
            assert_eq!(request(&server, "GET", "/", Some(host)).0, 403, "{host}");
        }
    }

    #[test]
    fn wasm_js_css_svg_woff2_have_types() {
        let (_dir, server) = site();
        for (path, mime) in [
            ("/w.wasm", "application/wasm"),
            ("/app.js?v=1", "text/javascript; charset=utf-8"),
            ("/a%20b.css", "text/css; charset=utf-8"),
            ("/img/i.svg", "image/svg+xml"),
            ("/f.woff2", "font/woff2"),
        ] {
            let (status, head, _) = get(&server, path);
            assert_eq!(status, 200, "{path}");
            assert!(
                head.contains(&format!("content-type: {mime}\r\n")),
                "{path}: {head}"
            );
        }
    }

    #[test]
    fn head_has_no_body_and_post_is_refused() {
        let (_dir, server) = site();
        let (status, head, body) = request(&server, "HEAD", "/app.js", None);
        assert_eq!((status, body.as_str()), (200, ""));
        assert!(head.contains("content-length: 1"));
        assert_eq!(request(&server, "POST", "/app.js", None).0, 405);
    }

    #[test]
    fn busy_port_names_the_port() {
        let (dir, server) = site();
        let err = start(dir.path().join("web"), server.port()).err().unwrap();
        assert!(err.contains(&server.port().to_string()), "{err}");
    }
}
