//! Accepts connections and turns each request into a call on a service,
//! then records how it went.

use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Instant;

use bytes::Bytes;
use http_body_util::{BodyExt, Limited};
use hyper::body::{Frame, Incoming};
use hyper::service::service_fn;
use hyper::{Request, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

use crate::admin;
use crate::capture::{self, Detail};
use crate::clock;
use crate::events::{Event, Events};
use crate::protocol::{Fault, FileBody, Protocol, Reply, request_id};
use crate::route::{parse_pairs, route_at};
use crate::service::{Call, Registry};
use crate::store::Store;

/// The most a request's body may be while bodies are read whole. Services
/// that take large uploads (S3) read theirs as a stream instead.
const MAX_BODY: usize = 64 * 1024 * 1024;

/// Everything a request needs: the services, the data, the record.
pub struct App {
    pub registry: Registry,
    pub store: Arc<Store>,
    pub events: Events,
    /// When this emulator started, in milliseconds since 1970.
    pub started: u64,
}

impl App {
    pub fn new(registry: Registry, store: Store) -> Result<Arc<Self>, String> {
        registry.init(&store)?;
        Ok(Arc::new(Self {
            registry,
            store: Arc::new(store),
            events: Events::default(),
            started: clock::now_millis(),
        }))
    }
}

pub type Response = hyper::Response<Body>;

/// A response body: all there, arriving in pieces with no end known (the
/// request feed), or read from a file whose length is known.
pub enum Body {
    Full(Option<Bytes>),
    Stream(mpsc::Receiver<Bytes>),
    Sized {
        pieces: mpsc::Receiver<Bytes>,
        /// Bytes still to come.
        left: u64,
    },
}

/// How much of a file is read and sent at a time.
const FILE_CHUNK: u64 = 256 * 1024;

impl Body {
    pub fn full(bytes: Bytes) -> Self {
        Body::Full(Some(bytes))
    }

    pub fn stream(pieces: mpsc::Receiver<Bytes>) -> Self {
        Body::Stream(pieces)
    }

    /// Part of a file, read as it's sent. A file that turns out shorter
    /// ends the connection, as its length was promised.
    pub fn file(file: FileBody) -> Self {
        let (tx, pieces) = mpsc::channel(4);
        let left = file.length;
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncSeekExt};
            let Ok(mut source) = tokio::fs::File::open(&file.path).await else {
                return;
            };
            if source
                .seek(std::io::SeekFrom::Start(file.start))
                .await
                .is_err()
            {
                return;
            }
            let mut left = file.length;
            while left > 0 {
                let mut piece = vec![0u8; left.min(FILE_CHUNK) as usize];
                match source.read(&mut piece).await {
                    Ok(0) | Err(_) => return,
                    Ok(n) => {
                        piece.truncate(n);
                        left -= n as u64;
                        if tx.send(Bytes::from(piece)).await.is_err() {
                            return;
                        }
                    }
                }
            }
        });
        Body::Sized { pieces, left }
    }
}

impl hyper::body::Body for Body {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.get_mut() {
            Body::Full(bytes) => Poll::Ready(bytes.take().map(|b| Ok(Frame::data(b)))),
            Body::Stream(pieces) => pieces.poll_recv(cx).map(|p| p.map(|b| Ok(Frame::data(b)))),
            Body::Sized { pieces, left } => pieces.poll_recv(cx).map(|piece| {
                piece.map(|bytes| {
                    *left = left.saturating_sub(bytes.len() as u64);
                    Ok(Frame::data(bytes))
                })
            }),
        }
    }

    // A body that's all there is sent with its length, not in chunks.
    fn is_end_stream(&self) -> bool {
        matches!(self, Body::Full(None) | Body::Sized { left: 0, .. })
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        match self {
            Body::Full(bytes) => {
                hyper::body::SizeHint::with_exact(bytes.as_ref().map_or(0, |b| b.len() as u64))
            }
            Body::Stream(_) => hyper::body::SizeHint::default(),
            Body::Sized { left, .. } => hyper::body::SizeHint::with_exact(*left),
        }
    }
}

/// The port this program serves on, for what it tells containers to
/// call (a Lambda function's `AWS_ENDPOINT_URL`).
static PORT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(crate::DEFAULT_PORT);

/// The port requests come to.
pub fn port() -> u16 {
    PORT.load(std::sync::atomic::Ordering::Relaxed)
}

/// Serves requests on `listener` until `stop` completes.
pub async fn serve(listener: TcpListener, app: Arc<App>, stop: impl Future<Output = ()>) {
    if let Ok(address) = listener.local_addr() {
        PORT.store(address.port(), std::sync::atomic::Ordering::Relaxed);
    }
    let mut stop = std::pin::pin!(stop);
    let ticker = tokio::spawn(tick(app.clone()));
    // Each service's own work, for as long as this serves.
    let workers: Vec<_> = app
        .registry
        .services()
        .iter()
        .filter_map(|s| s.run(app.store.clone()))
        .map(tokio::spawn)
        .collect();
    loop {
        let accepted = tokio::select! {
            accepted = listener.accept() => accepted,
            () = &mut stop => {
                ticker.abort();
                workers.iter().for_each(tokio::task::JoinHandle::abort);
                return;
            }
        };
        let Ok((stream, _)) = accepted else {
            // Out of file descriptors, most likely: not straight round
            // again, which would spin a core.
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            continue;
        };
        let app = app.clone();
        tokio::spawn(async move {
            let service = service_fn(move |request| {
                let app = app.clone();
                async move { Ok::<_, Infallible>(handle(&app, request).await) }
            });
            // A client that goes away mid-request is its own business.
            let _ = hyper::server::conn::http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .await;
        });
    }
}

/// How often the services' own work runs.
const TICK: std::time::Duration = std::time::Duration::from_secs(10);

/// The services' work on their own: every tick their `tick`, every
/// minute their gauges, every hour old metrics dropped.
async fn tick(app: Arc<App>) {
    let mut interval = tokio::time::interval(TICK);
    let mut ticks: u64 = 0;
    loop {
        interval.tick().await;
        let app = app.clone();
        let count = ticks;
        let _ = tokio::task::spawn_blocking(move || {
            let now_ms = clock::now_millis();
            let now = now_ms / 1000;
            if count.is_multiple_of(6) {
                let gauges: Vec<_> = app
                    .registry
                    .services()
                    .iter()
                    .flat_map(|s| s.gauges(&app.store, now))
                    .collect();
                let _ = crate::metrics::records::record(&app.store, &gauges);
            }
            if count.is_multiple_of(360) {
                let _ = crate::metrics::records::forget(&app.store, now);
            }
            for service in app.registry.services() {
                service.tick(&app.store, now_ms);
            }
        })
        .await;
        ticks += 1;
    }
}

/// What every request adds to the `ferrocloud` metrics: one request,
/// whether it failed, and how long it took; per service, and per
/// service and operation.
fn request_metrics(event: &Event) -> Vec<crate::metrics::Datum> {
    use crate::metrics::Datum;
    if event.service.is_empty() {
        return Vec::new();
    }
    let at = event.time / 1000;
    let failed = if event.status >= 400 { 1.0 } else { 0.0 };
    let mut out = Vec::new();
    let by_service = [("Service", event.service.as_str())];
    let by_operation = [
        ("Service", event.service.as_str()),
        ("Operation", event.operation.as_str()),
    ];
    // By resource too (a table, a queue), for its Monitoring tab.
    let by_resource = [
        ("Service", event.service.as_str()),
        ("Resource", event.resource.as_str()),
    ];
    let by_resource_operation = [
        ("Service", event.service.as_str()),
        ("Resource", event.resource.as_str()),
        ("Operation", event.operation.as_str()),
    ];
    let mut dimension_sets: Vec<&[(&str, &str)]> = vec![&by_service];
    if !event.operation.is_empty() {
        dimension_sets.push(&by_operation);
    }
    if !event.resource.is_empty() {
        dimension_sets.push(&by_resource);
        if !event.operation.is_empty() {
            dimension_sets.push(&by_resource_operation);
        }
    }
    for dimensions in dimension_sets {
        out.push(Datum::value(
            "ferrocloud",
            "Requests",
            dimensions,
            "Count",
            at,
            1.0,
        ));
        out.push(Datum::value(
            "ferrocloud",
            "Errors",
            dimensions,
            "Count",
            at,
            failed,
        ));
        out.push(Datum::value(
            "ferrocloud",
            "Latency",
            dimensions,
            "Milliseconds",
            at,
            event.duration_ms as f64,
        ));
    }
    out
}

async fn handle(app: &Arc<App>, request: Request<Incoming>) -> Response {
    let started = Instant::now();
    let time = clock::now_millis();
    let (head, body) = request.into_parts();
    let path = head.uri.path().to_owned();
    if path.starts_with(admin::PREFIX) {
        return admin::handle(app, &head.method, &path, head.uri.query());
    }

    let query = parse_pairs(head.uri.query().unwrap_or_default());
    let id = request_id();
    // An upload goes to its service as it arrives, so which service is
    // worked out before the body is read.
    let early = route_at(&head.headers, &path, &query, b"");
    let streaming = app
        .registry
        .find(&early)
        .filter(|service| service.streams(&head.method, &head.headers))
        .cloned();
    let (body, upload) = match streaming {
        Some(_) => (Bytes::new(), Some(body)),
        None => match Limited::new(body, MAX_BODY).collect().await {
            Ok(body) => (body.to_bytes(), None),
            Err(_) => {
                let fault = Fault::new(
                    413,
                    "RequestEntityTooLarge",
                    "the request body is too large",
                );
                return respond(fault.render(Protocol::RestXml, &id), &id);
            }
        },
    };
    let route = match upload {
        Some(_) => early,
        None => route_at(&head.headers, &path, &query, &body),
    };
    let header = |name: &str| head.headers.get(name).and_then(|v| v.to_str().ok());
    let user_agent = header("user-agent").unwrap_or_default().to_owned();

    // For the request log, before the service takes them.
    let mut detail = Detail {
        request_headers: capture::headers(&head.headers),
        request_body: match upload {
            Some(_) => capture::streamed(
                header("x-amz-decoded-content-length")
                    .or(header("content-length"))
                    .and_then(|length| length.parse().ok())
                    .unwrap_or(0),
            ),
            None => capture::body(&body),
        },
        ..Detail::default()
    };
    let resource = capture::resource(route.protocol, &query, &body);

    let service = streaming.or_else(|| app.registry.find(&route).cloned());
    let outcome = match &service {
        Some(service) => {
            let call = Call {
                method: head.method.clone(),
                path: path.clone(),
                query,
                headers: head.headers,
                body,
                route: route.clone(),
                request_id: id.clone(),
            };
            match upload {
                Some(upload) => service.handle_stream(call, upload, &app.store).await,
                None => service.handle(call, &app.store).await,
            }
        }
        None => Err(unsupported(&route)),
    };
    let (reply, error, message) = match outcome {
        Ok(reply) => (reply, String::new(), String::new()),
        Err(fault) => (fault.render(route.protocol, &id), fault.code, fault.message),
    };
    detail.response_headers.clone_from(&reply.headers);
    detail.response_body = match &reply.file {
        Some(file) => capture::streamed(file.length),
        None => capture::body(&reply.body),
    };
    let event = Event {
        id: 0,
        time,
        // A service that isn't here yet is still named, as it was asked for.
        service: service
            .map(|s| s.name().to_owned())
            .or(route.signing_name)
            .unwrap_or_default(),
        operation: route
            .operation
            .or(reply.operation.map(str::to_owned))
            .unwrap_or_default(),
        resource,
        method: head.method.to_string(),
        path,
        status: reply.status,
        error,
        message,
        duration_ms: started.elapsed().as_millis() as u64,
        region: route.region,
        user_agent,
        request_id: id.clone(),
    };
    let metrics = request_metrics(&event);
    app.events.record(event, detail);
    // Written off the request's path, so the reply doesn't wait.
    let for_metrics = app.clone();
    tokio::task::spawn_blocking(move || {
        let _ = crate::metrics::records::record(&for_metrics.store, &metrics);
    });
    respond(reply, &id)
}

/// The error for a request no service here takes, worded for whoever
/// reads the tool's output.
fn unsupported(route: &crate::route::Route) -> Fault {
    let what = match (&route.signing_name, &route.target_prefix) {
        (Some(name), _) => format!("the service '{name}'"),
        (None, Some(prefix)) => format!("the service behind '{prefix}'"),
        (None, None) => "this request".to_owned(),
    };
    let message =
        format!("ferrocloud doesn't support {what} yet. What it does: /_ferrocloud/services");
    match route.protocol {
        Protocol::Json10 | Protocol::Json11 | Protocol::Cbor => {
            Fault::bad_request("UnknownOperationException", message)
        }
        Protocol::Query | Protocol::Ec2 => Fault::bad_request("InvalidAction", message),
        Protocol::RestXml | Protocol::RestJson => Fault::new(501, "NotImplemented", message),
    }
}

fn respond(reply: Reply, request_id: &str) -> Response {
    let mut response = hyper::Response::builder()
        .status(StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR))
        .header("server", "ferrocloud")
        .header("x-amzn-requestid", request_id)
        .header("x-amz-request-id", request_id);
    for (name, value) in &reply.headers {
        response = response.header(name, value);
    }
    let body = match reply.file {
        Some(file) => Body::file(file),
        None => Body::full(reply.body),
    };
    response.body(body).unwrap_or_else(|_| {
        // A header a service set wasn't valid HTTP.
        let mut broken = hyper::Response::new(Body::full(Bytes::new()));
        *broken.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
        broken
    })
}
