//! The runtime API, as the official images' runtimes call it
//! (`/2018-06-01/runtime/...`): each environment has its own, on a port of
//! its own, so whatever asks on that port is that environment's runtime.
//!
//! - `GET invocation/next` waits for the next request and hands it over;
//! - `POST invocation/<id>/response` and `.../error` answer it;
//! - `POST init/error` says the code couldn't start.

use std::convert::Infallible;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, oneshot};

/// One request for the code.
pub struct Job {
    pub id: String,
    pub payload: Bytes,
    /// When it must be answered by, in ms since 1970.
    pub deadline: u64,
    /// More `Lambda-Runtime-…` headers to hand over with it.
    pub headers: Vec<(String, String)>,
    /// Told when the runtime takes it, with the time (ms).
    pub taken: oneshot::Sender<u64>,
    pub answer: oneshot::Sender<Answer>,
}

/// What the runtime answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Response(Bytes),
    /// The code failed: the error's type (from its header), and the body
    /// (`errorMessage`, `errorType`, `stackTrace`).
    Error {
        kind: Option<String>,
        body: Bytes,
    },
}

/// The runtime API of one environment.
pub struct Api {
    pub port: u16,
    pub jobs: mpsc::Sender<Job>,
    /// Why the code couldn't start, when it said so.
    pub init_error: Arc<Mutex<Option<Answer>>>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for Api {
    fn drop(&mut self) {
        self.server.abort();
    }
}

/// The biggest answer a function may give, as Lambda allows.
const MAX_ANSWER: usize = 6 * 1024 * 1024 + 1024;

struct Shared {
    jobs: tokio::sync::Mutex<mpsc::Receiver<Job>>,
    /// The job the runtime has, by its ID, waiting for an answer.
    current: Mutex<Option<(String, oneshot::Sender<Answer>)>>,
    init_error: Arc<Mutex<Option<Answer>>>,
}

impl Api {
    /// Listens on a port of its own, on every address, so a container can
    /// reach it.
    pub async fn start() -> Result<Self, String> {
        let listener = TcpListener::bind(("0.0.0.0", 0))
            .await
            .map_err(|e| format!("can't listen for a runtime: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let (jobs, inbox) = mpsc::channel(1);
        let init_error = Arc::new(Mutex::new(None));
        let shared = Arc::new(Shared {
            jobs: tokio::sync::Mutex::new(inbox),
            current: Mutex::new(None),
            init_error: init_error.clone(),
        });
        let server = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                    continue;
                };
                let shared = shared.clone();
                tokio::spawn(async move {
                    let service = service_fn(move |request| {
                        let shared = shared.clone();
                        async move { Ok::<_, Infallible>(handle(&shared, request).await) }
                    });
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Ok(Self {
            port,
            jobs,
            init_error,
            server,
        })
    }
}

fn reply(status: StatusCode, body: &str) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(body.to_owned())));
    *response.status_mut() = status;
    response.headers_mut().insert(
        "content-type",
        "application/json".parse().expect("a header"),
    );
    response
}

async fn handle(shared: &Shared, request: Request<Incoming>) -> Response<Full<Bytes>> {
    let path = request.uri().path().to_owned();
    let Some(rest) = path.strip_prefix("/2018-06-01/runtime/") else {
        return reply(
            StatusCode::NOT_FOUND,
            r#"{"errorMessage":"ferrocloud's runtime API has no extensions or telemetry API","errorType":"NotFound"}"#,
        );
    };
    let method = request.method().clone();
    let kind = request
        .headers()
        .get("lambda-runtime-function-error-type")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    match (method, rest.split('/').collect::<Vec<_>>().as_slice()) {
        (Method::GET, ["invocation", "next"]) => {
            let job = shared.jobs.lock().await.recv().await;
            let Some(job) = job else {
                return reply(StatusCode::GONE, r#"{"errorMessage":"shutting down"}"#);
            };
            let mut response = Response::new(Full::new(job.payload.clone()));
            let headers = response.headers_mut();
            let mut set = |name: &str, value: &str| {
                if let (Ok(name), Ok(value)) = (
                    hyper::header::HeaderName::from_bytes(name.as_bytes()),
                    hyper::header::HeaderValue::from_str(value),
                ) {
                    headers.insert(name, value);
                }
            };
            set("content-type", "application/json");
            set("lambda-runtime-aws-request-id", &job.id);
            set("lambda-runtime-deadline-ms", &job.deadline.to_string());
            for (name, value) in &job.headers {
                set(name, value);
            }
            let _ = job.taken.send(crate::clock::now_millis());
            *shared.current.lock().expect("not poisoned") = Some((job.id, job.answer));
            response
        }
        (Method::POST, ["invocation", id, outcome @ ("response" | "error")]) => {
            let body = read(request).await;
            let current = {
                let mut current = shared.current.lock().expect("not poisoned");
                match current.take() {
                    Some((current_id, answer)) if current_id == *id => Some(answer),
                    other => {
                        *current = other;
                        None
                    }
                }
            };
            let Some(answer) = current else {
                return reply(
                    StatusCode::BAD_REQUEST,
                    r#"{"errorMessage":"no such request is waiting for an answer","errorType":"InvalidRequestID"}"#,
                );
            };
            let Some(body) = body else {
                let _ = answer.send(Answer::Error {
                    kind: Some("Function.ResponseSizeTooLarge".into()),
                    body: Bytes::from_static(
                        br#"{"errorMessage":"Response payload size exceeded maximum allowed payload size (6291556 bytes).","errorType":"Function.ResponseSizeTooLarge"}"#,
                    ),
                });
                return reply(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    r#"{"errorType":"RequestEntityTooLarge"}"#,
                );
            };
            let _ = answer.send(if *outcome == "response" {
                Answer::Response(body)
            } else {
                Answer::Error { kind, body }
            });
            reply(StatusCode::ACCEPTED, r#"{"status":"OK"}"#)
        }
        (Method::POST, ["init", "error"]) => {
            let body = read(request).await.unwrap_or_default();
            *shared.init_error.lock().expect("not poisoned") = Some(Answer::Error { kind, body });
            reply(StatusCode::ACCEPTED, r#"{"status":"OK"}"#)
        }
        _ => reply(
            StatusCode::NOT_FOUND,
            r#"{"errorMessage":"no such runtime API","errorType":"NotFound"}"#,
        ),
    }
}

/// The body, or None when it's too large.
async fn read(request: Request<Incoming>) -> Option<Bytes> {
    Limited::new(request.into_body(), MAX_ANSWER)
        .collect()
        .await
        .ok()
        .map(|body| body.to_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn call(port: u16, method: &str, path: &str, body: &str) -> (u16, String, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .unwrap();
        let request = format!(
            "{method} {path} HTTP/1.1\r\nhost: x\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut text = String::new();
        stream.read_to_string(&mut text).await.unwrap();
        let status = text[9..12].parse().unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        (status, head.to_lowercase(), body.to_owned())
    }

    #[tokio::test]
    async fn hands_over_a_request_and_takes_its_answer() {
        let api = Api::start().await.unwrap();
        let (taken, taken_rx) = oneshot::channel();
        let (answer, answer_rx) = oneshot::channel();
        api.jobs
            .send(Job {
                id: "r-1".into(),
                payload: Bytes::from_static(b"{\"a\":1}"),
                deadline: 99,
                headers: vec![("lambda-runtime-invoked-function-arn".into(), "arn:x".into())],
                taken,
                answer,
            })
            .await
            .unwrap();
        let (status, head, body) =
            call(api.port, "GET", "/2018-06-01/runtime/invocation/next", "").await;
        assert_eq!(status, 200);
        assert!(head.contains("lambda-runtime-aws-request-id: r-1"));
        assert!(head.contains("lambda-runtime-deadline-ms: 99"));
        assert!(head.contains("lambda-runtime-invoked-function-arn: arn:x"));
        assert_eq!(body, "{\"a\":1}");
        assert!(taken_rx.await.is_ok());

        let (status, _, _) = call(
            api.port,
            "POST",
            "/2018-06-01/runtime/invocation/other/response",
            "x",
        )
        .await;
        assert_eq!(status, 400);
        let (status, _, _) = call(
            api.port,
            "POST",
            "/2018-06-01/runtime/invocation/r-1/response",
            "\"ok\"",
        )
        .await;
        assert_eq!(status, 202);
        assert_eq!(
            answer_rx.await.unwrap(),
            Answer::Response(Bytes::from_static(b"\"ok\""))
        );

        let (status, _, _) = call(
            api.port,
            "POST",
            "/2018-06-01/runtime/init/error",
            "{\"errorType\":\"x\"}",
        )
        .await;
        assert_eq!(status, 202);
        assert!(api.init_error.lock().unwrap().is_some());
    }
}
