//! The browser bridge: the Ultimate Notch extension (Chrome, Edge, Brave)
//! hands downloads and the media it sees on pages to the download manager,
//! with the page's cookies and referrer, as IDM's extension does.
//!
//! Safe by construction: it listens on this PC only (127.0.0.1); every
//! request must carry the `X-Ultimate-Notch` header, which a web page cannot
//! send to another site without a preflight this server refuses; and a
//! request that names a web page as its origin is turned away. Only the
//! extension gets through.
//!
//! The extension's files ship inside the app and are written to the app's
//! folder at start, ready for Chrome's "Load unpacked".

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;

/// Fixed, so the extension knows where to knock.
pub const PORT: u16 = 47123;
const MAX_BODY: usize = 64 * 1024;

/// The extension, embedded: (file name, contents).
const EXTENSION: [(&str, &str); 4] = [
    ("manifest.json", include_str!("../../browser-extension/manifest.json")),
    ("background.js", include_str!("../../browser-extension/background.js")),
    ("content.js", include_str!("../../browser-extension/content.js")),
    ("README.txt", include_str!("../../browser-extension/README.txt")),
];

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddRequest {
    pub url: String,
    #[serde(default)]
    pub filename: Option<String>,
    #[serde(default)]
    pub referrer: Option<String>,
    #[serde(default)]
    pub cookies: Option<String>,
    #[serde(default)]
    pub user_agent: Option<String>,
    /// The page itself: its video or audio, by yt-dlp.
    #[serde(default)]
    pub page: bool,
}

/// The headers a download carries, from what the extension sent.
pub fn headers_of(req: &AddRequest) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let clean = |v: &str| v.replace(['\r', '\n'], " ");
    if let Some(c) = req.cookies.as_deref().filter(|c| !c.is_empty())
        && let Some(host) = tauri::Url::parse(&req.url).ok().and_then(|u| u.host_str().map(str::to_ascii_lowercase))
    {
        out.push(("Cookie".into(), clean(c)));
        // Where the cookies belong: the engine sends them nowhere else.
        out.push(("Cookie-Host".into(), host));
    }
    if let Some(r) = req.referrer.as_deref().filter(|r| r.starts_with("http")) {
        out.push(("Referer".into(), clean(r)));
    }
    if let Some(ua) = req.user_agent.as_deref().filter(|u| !u.is_empty()) {
        out.push(("User-Agent".into(), clean(ua)));
    }
    out
}

/// Whether a request may use the bridge: our header, and no web page origin.
pub fn allowed(has_header: bool, origin: Option<&str>, host: Option<&str>) -> bool {
    // Addressed to this PC by name: a rebound domain name is refused.
    let local = host.is_some_and(|h| h == format!("127.0.0.1:{PORT}") || h == format!("localhost:{PORT}"));
    has_header && local && origin.is_none_or(|o| o.starts_with("chrome-extension://") || o.starts_with("moz-extension://"))
}

/// Connections served at once; more are dropped (the extension retries).
static OPEN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
const MAX_OPEN: usize = 8;
const MAX_HEADERS: usize = 48;
const MAX_LINE: u64 = 8192;

fn reply(stream: &mut TcpStream, status: &str, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

fn handle(mut stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut line = String::new();
    (&mut reader).take(MAX_LINE).read_line(&mut line)?;
    let mut words = line.split_whitespace();
    let (method, target) = (words.next().unwrap_or("").to_owned(), words.next().unwrap_or("").to_owned());
    let (mut ours, mut origin, mut host, mut length) = (false, None, None, 0usize);
    for count in 0.. {
        if count > MAX_HEADERS || std::time::Instant::now() > deadline {
            reply(&mut stream, "431 Request Header Fields Too Large", "{}");
            return Ok(());
        }
        let mut h = String::new();
        (&mut reader).take(MAX_LINE).read_line(&mut h)?;
        if h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            match k.trim().to_ascii_lowercase().as_str() {
                "x-ultimate-notch" => ours = true,
                "origin" => origin = Some(v.trim().to_owned()),
                "host" => host = Some(v.trim().to_ascii_lowercase()),
                "content-length" => length = v.trim().parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    if !allowed(ours, origin.as_deref(), host.as_deref()) {
        reply(&mut stream, "403 Forbidden", "{}");
        return Ok(());
    }
    match (method.as_str(), target.as_str()) {
        ("GET", "/ping") => reply(&mut stream, "200 OK", &format!("{{\"ok\":true,\"page\":true,\"version\":\"{}\"}}", env!("CARGO_PKG_VERSION"))),
        ("POST", "/add") if length <= MAX_BODY => {
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body)?;
            match serde_json::from_slice::<AddRequest>(&body) {
                Ok(req) if req.page && (req.url.starts_with("http://") || req.url.starts_with("https://")) => {
                    match crate::downloads::add_page(req.url) {
                        Ok(_) => reply(&mut stream, "200 OK", "{\"ok\":true}"),
                        Err(_) => reply(&mut stream, "400 Bad Request", "{}"),
                    }
                }
                Ok(req) if req.url.starts_with("http://") || req.url.starts_with("https://") => {
                    let headers = headers_of(&req);
                    let (url, name) = (req.url, req.filename);
                    // Probing the link can take a moment: answered at once.
                    std::thread::spawn(move || {
                        if let Err(e) = crate::downloads::add(url, None, name, headers) {
                            log::warn!("bridge: could not add a download: {e}");
                        }
                    });
                    reply(&mut stream, "200 OK", "{\"ok\":true}");
                }
                _ => reply(&mut stream, "400 Bad Request", "{}"),
            }
        }
        _ => reply(&mut stream, "404 Not Found", "{}"),
    }
    Ok(())
}

/// The folder the extension is written to (for "Load unpacked").
pub fn extension_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Ultimate Notch").join("browser-extension"))
}

fn write_extension() {
    let Some(dir) = extension_dir() else { return };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    for (name, text) in EXTENSION {
        let _ = std::fs::write(dir.join(name), text);
    }
}

pub fn start() {
    write_extension();
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)) {
        Ok(l) => l,
        Err(e) => {
            log::warn!("browser bridge: port {PORT} is taken: {e}");
            return;
        }
    };
    let _ = std::thread::Builder::new().name("quiera-bridge".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            if OPEN.load(std::sync::atomic::Ordering::Relaxed) >= MAX_OPEN {
                continue;
            }
            OPEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            std::thread::spawn(move || {
                let _ = handle(stream);
                OPEN.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
            });
        }
    });
}

/// Shows the extension's folder in Explorer, for "Load unpacked".
#[tauri::command]
pub fn bridge_open_extension() -> Result<String, String> {
    write_extension();
    let dir = extension_dir().ok_or("no app folder")?;
    let _ = std::process::Command::new("explorer").arg(&dir).spawn();
    Ok(dir.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_extension_gets_through() {
        let host = Some("127.0.0.1:47123");
        assert!(allowed(true, Some("chrome-extension://abcdef"), host));
        assert!(allowed(true, None, host));
        assert!(!allowed(false, None, host), "no header: refused");
        assert!(!allowed(true, Some("https://evil.example"), host), "a web page: refused");
        assert!(!allowed(true, Some("null"), host), "a sandboxed page: refused");
        assert!(!allowed(true, None, Some("evil.example:47123")), "a rebound name: refused");
    }

    #[test]
    fn headers_are_cleaned() {
        let req = AddRequest {
            url: "https://x".into(),
            filename: None,
            referrer: Some("https://site/page".into()),
            cookies: Some("a=1;\r\nInjected: yes".into()),
            user_agent: None,
            page: false,
        };
        let h = headers_of(&req);
        assert_eq!(h[0], ("Cookie".into(), "a=1;  Injected: yes".into()));
        assert_eq!(h[1], ("Cookie-Host".into(), "x".into()));
        assert_eq!(h[2].0, "Referer");
    }
}
