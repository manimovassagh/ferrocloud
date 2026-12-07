//! Talking HTTP to the engine: over a Unix socket, a Windows named pipe or
//! TCP, one connection per request, as the Docker Engine API allows.

use std::fmt;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{Method, Request};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};

/// Where the engine listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Address {
    /// A Unix socket: `/var/run/docker.sock`.
    #[cfg(unix)]
    Unix(std::path::PathBuf),
    /// A Windows named pipe: `\\.\pipe\docker_engine`.
    #[cfg(windows)]
    Pipe(String),
    /// `host:port`, without TLS.
    Tcp(String),
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(unix)]
            Address::Unix(path) => write!(f, "unix://{}", path.display()),
            #[cfg(windows)]
            Address::Pipe(name) => write!(f, "npipe://{}", name.replace('\\', "/")),
            Address::Tcp(host) => write!(f, "tcp://{host}"),
        }
    }
}

/// What went wrong talking to the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// No engine answered at the address.
    Unreachable(String),
    /// The engine answered with an error.
    Api { status: u16, message: String },
}

impl Problem {
    /// The engine said there's no such thing.
    pub fn is_not_found(&self) -> bool {
        matches!(self, Problem::Api { status: 404, .. })
    }

    /// The engine said it's already there (or already in that state).
    pub fn is_conflict(&self) -> bool {
        matches!(
            self,
            Problem::Api {
                status: 304 | 409,
                ..
            }
        )
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Unreachable(why) => write!(f, "can't reach the container engine: {why}"),
            Problem::Api { message, .. } => f.write_str(message),
        }
    }
}

/// What a request carries.
pub enum Body {
    Empty,
    Json(serde_json::Value),
    /// A tar archive, for files put into a container.
    Tar(Vec<u8>),
}

trait Io: AsyncRead + AsyncWrite + Unpin + Send + 'static {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send + 'static> Io for T {}

async fn connect(address: &Address) -> Result<Box<dyn Io>, Problem> {
    let unreachable = |e: std::io::Error| Problem::Unreachable(format!("{address}: {e}"));
    let io: Box<dyn Io> = match address {
        #[cfg(unix)]
        Address::Unix(path) => Box::new(
            tokio::net::UnixStream::connect(path)
                .await
                .map_err(unreachable)?,
        ),
        #[cfg(windows)]
        Address::Pipe(name) => Box::new(
            tokio::net::windows::named_pipe::ClientOptions::new()
                .open(name)
                .map_err(unreachable)?,
        ),
        Address::Tcp(host) => Box::new(
            tokio::net::TcpStream::connect(host)
                .await
                .map_err(unreachable)?,
        ),
    };
    Ok(io)
}

/// Sends one request; gives back the response as it comes, for the
/// caller to read whole or piece by piece.
pub async fn send(
    address: &Address,
    method: Method,
    path: &str,
    body: Body,
) -> Result<hyper::Response<hyper::body::Incoming>, Problem> {
    let io = tokio::time::timeout(Duration::from_secs(5), connect(address))
        .await
        .map_err(|_| Problem::Unreachable(format!("{address}: no answer in 5 seconds")))??;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(io))
        .await
        .map_err(|e| Problem::Unreachable(format!("{address}: {e}")))?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let (kind, bytes) = match body {
        Body::Empty => (None, Bytes::new()),
        Body::Json(value) => (Some("application/json"), Bytes::from(value.to_string())),
        Body::Tar(bytes) => (Some("application/x-tar"), Bytes::from(bytes)),
    };
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "docker");
    if let Some(kind) = kind {
        request = request.header("content-type", kind);
    }
    let request = request
        .body(Full::new(bytes))
        .map_err(|e| Problem::Unreachable(e.to_string()))?;
    let response = sender
        .send_request(request)
        .await
        .map_err(|e| Problem::Unreachable(format!("{address}: {e}")))?;
    if response.status().is_client_error()
        || response.status().is_server_error()
        || response.status() == 304
    {
        let status = response.status().as_u16();
        let text = read(response).await.unwrap_or_default();
        let message = serde_json::from_slice::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| v.get("message").and_then(|m| m.as_str()).map(str::to_owned))
            .unwrap_or_else(|| String::from_utf8_lossy(&text).trim().to_owned());
        return Err(Problem::Api { status, message });
    }
    Ok(response)
}

/// A response's whole body.
pub async fn read(response: hyper::Response<hyper::body::Incoming>) -> Result<Bytes, Problem> {
    response
        .into_body()
        .collect()
        .await
        .map(|body| body.to_bytes())
        .map_err(|e| Problem::Unreachable(e.to_string()))
}

/// A response's body as JSON; null when it's empty.
pub async fn json(
    response: hyper::Response<hyper::body::Incoming>,
) -> Result<serde_json::Value, Problem> {
    let bytes = read(response).await?;
    if bytes.is_empty() {
        return Ok(serde_json::Value::Null);
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| Problem::Unreachable(format!("the engine's answer isn't JSON: {e}")))
}

/// Calls `each` with every line of a body that comes as JSON lines (an
/// image's pull), as they come.
pub async fn lines(
    response: hyper::Response<hyper::body::Incoming>,
    mut each: impl FnMut(serde_json::Value),
) -> Result<(), Problem> {
    let mut body = response.into_body();
    let mut pending = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|e| Problem::Unreachable(e.to_string()))?;
        let Some(data) = frame.data_ref() else {
            continue;
        };
        pending.extend_from_slice(data);
        while let Some(end) = pending.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            if let Ok(value) = serde_json::from_slice(&line) {
                each(value);
            }
        }
    }
    if let Ok(value) = serde_json::from_slice(&pending) {
        each(value);
    }
    Ok(())
}

/// The output of a container without a terminal, which comes in frames
/// of 8-byte headers (stream, 0, 0, 0, length) and the bytes: what it
/// wrote to its standard output, and to its standard error.
pub fn split(bytes: &[u8]) -> (String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut rest = bytes;
    while rest.len() >= 8 && rest[0] <= 2 && rest[1..4] == [0, 0, 0] {
        let length = u32::from_be_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
        let end = (8 + length).min(rest.len());
        if rest[0] == 2 {
            err.extend_from_slice(&rest[8..end]);
        } else {
            out.extend_from_slice(&rest[8..end]);
        }
        rest = &rest[end..];
    }
    out.extend_from_slice(rest);
    (
        String::from_utf8_lossy(&out).into_owned(),
        String::from_utf8_lossy(&err).into_owned(),
    )
}

/// The same output as one text, in the order it came.
pub fn demux(bytes: &[u8]) -> String {
    let mut out = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while rest.len() >= 8 && rest[0] <= 2 && rest[1..4] == [0, 0, 0] {
        let length = u32::from_be_bytes([rest[4], rest[5], rest[6], rest[7]]) as usize;
        let end = (8 + length).min(rest.len());
        out.extend_from_slice(&rest[8..end]);
        rest = &rest[end..];
    }
    // Not framed (a container with a terminal): as it is.
    out.extend_from_slice(rest);
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_framed_output() {
        let mut framed = vec![1, 0, 0, 0, 0, 0, 0, 3];
        framed.extend_from_slice(b"ok\n");
        framed.extend_from_slice(&[2, 0, 0, 0, 0, 0, 0, 4]);
        framed.extend_from_slice(b"bad\n");
        assert_eq!(demux(&framed), "ok\nbad\n");
        assert_eq!(demux(b"plain text"), "plain text");
        assert_eq!(split(&framed), ("ok\n".to_owned(), "bad\n".to_owned()));
    }

    #[test]
    fn says_what_kind_of_problem() {
        let gone = Problem::Api {
            status: 404,
            message: "No such container: x".into(),
        };
        assert!(gone.is_not_found());
        assert_eq!(gone.to_string(), "No such container: x");
        assert!(
            Problem::Api {
                status: 304,
                message: String::new()
            }
            .is_conflict()
        );
        assert!(!Problem::Unreachable("x".into()).is_not_found());
    }
}
