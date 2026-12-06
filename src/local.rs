//! Running ferrocloud on this computer, from a terminal: where `start`
//! keeps its data, asking a running ferrocloud things over HTTP, and
//! opening the console in the browser. A container needs none of this.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

/// Where `ferrocloud start` keeps data unless told otherwise: the
/// system's usual place for an app's data.
///
/// - macOS: `~/Library/Application Support/ferrocloud`
/// - Windows: `%APPDATA%\ferrocloud`
/// - Linux and others: `$XDG_DATA_HOME/ferrocloud`, or
///   `~/.local/share/ferrocloud`
pub fn data_dir() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    let base = if cfg!(target_os = "macos") {
        var("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
    } else if cfg!(windows) {
        var("APPDATA").map(PathBuf::from)
    } else {
        var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| var("HOME").map(|home| PathBuf::from(home).join(".local/share")))
    };
    base.map(|base| base.join("ferrocloud"))
}

/// A reply from a ferrocloud on this computer.
pub struct Reply {
    pub status: u16,
    pub body: String,
}

/// Sends one request to the ferrocloud on this computer's `port`, or
/// `None` when nothing answers there.
pub fn ask(port: u16, method: &str, path: &str) -> Option<Reply> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let request = format!(
        "{method} {path} HTTP/1.1\r\nhost: localhost\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut answer = String::new();
    let _ = stream.read_to_string(&mut answer);
    let (head, body) = answer.split_once("\r\n\r\n")?;
    let status = head.split(' ').nth(1)?.parse().ok()?;
    Some(Reply {
        status,
        body: body.to_string(),
    })
}

/// The version of the ferrocloud running on `port`, or `None` when none
/// is.
pub fn running_version(port: u16) -> Option<String> {
    let reply = ask(port, "GET", "/_ferrocloud/health")?;
    if reply.status != 200 {
        return None;
    }
    let health: serde_json::Value = serde_json::from_str(&reply.body).ok()?;
    if health["status"] != "running" {
        return None;
    }
    Some(health["version"].as_str().unwrap_or("?").to_string())
}

/// The address people and tools use for the ferrocloud on `port`.
pub fn endpoint(port: u16) -> String {
    format!("http://localhost:{port}")
}

/// The console's address for the ferrocloud on `port`.
pub fn console_url(port: u16) -> String {
    format!("{}/_ferrocloud/console/", endpoint(port))
}

/// Whether there's a browser to open here: not on a Linux without a
/// desktop (a server, a container, an SSH session), and not when
/// `FERROCLOUD_NO_BROWSER` is set.
pub fn can_open_browser() -> bool {
    if std::env::var_os("FERROCLOUD_NO_BROWSER").is_some() {
        return false;
    }
    if cfg!(any(target_os = "macos", windows)) {
        return true;
    }
    std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// Opens `url` in the default browser, without waiting for it.
pub fn open_browser(url: &str) -> Result<(), String> {
    let mut command = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        // `start`'s first quoted argument is the window's title.
        let mut command = Command::new("cmd");
        command.args(["/C", "start", ""]);
        command
    } else {
        Command::new("xdg-open")
    };
    command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(drop)
        .map_err(|e| format!("can't open the browser: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_console_is_under_the_endpoint() {
        assert_eq!(endpoint(4566), "http://localhost:4566");
        assert_eq!(
            console_url(4566),
            "http://localhost:4566/_ferrocloud/console/"
        );
    }

    #[test]
    fn nothing_answers_on_a_closed_port() {
        // Bound and dropped: free, and nothing listens there.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        assert!(running_version(port).is_none());
    }
}
