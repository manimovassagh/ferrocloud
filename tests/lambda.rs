//! Lambda over real HTTP, with no container engine to reach: what it
//! keeps (layers, and functions' settings) and what it says when it
//! can't run anything. Functions that run are tested with the AWS CLI
//! (`tests/aws-cli.sh`), which has an engine.

use ferrocloud::engine::{Address, Engine};
use ferrocloud::lambda::Lambda;
use ferrocloud::server::{App, serve};
use ferrocloud::service::Registry;
use ferrocloud::store::Store;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A server whose Lambda has no engine to reach.
async fn start() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let nowhere = Engine::at(Address::Tcp("127.0.0.1:9".to_owned()));
    let registry = Registry::default().with(Lambda::new(nowhere));
    let app = App::new(registry, Store::open(None).unwrap()).unwrap();
    tokio::spawn(serve(listener, app, std::future::pending()));
    address
}

/// One call; gives the status, the head and the answer.
async fn lambda(
    address: &str,
    method: &str,
    path: &str,
    input: Option<Value>,
) -> (u16, String, Value) {
    let body = input.map(|v| v.to_string()).unwrap_or_default();
    let request = format!(
        "{method} {path} HTTP/1.1\r\nhost: {address}\r\nconnection: close\r\n\
         content-type: application/json\r\n\
         authorization: AWS4-HMAC-SHA256 Credential=test/20260101/us-east-1/lambda/aws4_request, SignedHeaders=host, Signature=x\r\n\
         content-length: {}\r\n\r\n{body}",
        body.len()
    );
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (
        status,
        head.to_lowercase(),
        serde_json::from_str(body).unwrap_or(Value::Null),
    )
}

/// A zip archive holding one file, stored as it is.
fn zip(name: &str, data: &[u8]) -> Vec<u8> {
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in data {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
    let crc = crc32(data);
    let size = data.len() as u32;
    let mut out = Vec::new();
    let header = |out: &mut Vec<u8>, central: bool| {
        out.extend_from_slice(if central {
            &[0x50, 0x4b, 1, 2]
        } else {
            &[0x50, 0x4b, 3, 4]
        });
        if central {
            out.extend_from_slice(&20u16.to_le_bytes());
        }
        for v in [20u16, 0, 0, 0, 0] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for v in [crc, size, size] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        if central {
            for v in [0u16, 0, 0] {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
        }
        out.extend_from_slice(name.as_bytes());
    };
    header(&mut out, false);
    out.extend_from_slice(data);
    let central_at = out.len() as u32;
    header(&mut out, true);
    let central_size = out.len() as u32 - central_at;
    out.extend_from_slice(&[0x50, 0x4b, 5, 6, 0, 0, 0, 0, 1, 0, 1, 0]);
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn base64(bytes: &[u8]) -> String {
    ferrocloud::base64::encode(bytes)
}

#[tokio::test]
async fn says_how_to_give_it_an_engine() {
    let address = start().await;
    let code = base64(&zip("app.py", b"def handler(e, c):\n    return e\n"));
    let (status, _, error) = lambda(
        &address,
        "POST",
        "/2015-03-31/functions",
        Some(json!({
            "FunctionName": "f", "Runtime": "python3.12", "Handler": "app.handler",
            "Role": "arn:aws:iam::000000000000:role/r", "Code": {"ZipFile": code},
        })),
    )
    .await;
    assert_eq!(status, 503, "{error}");
    assert!(
        error["message"]
            .as_str()
            .unwrap_or_default()
            .contains("docker.sock")
            || error.to_string().contains("docker.sock"),
        "{error}"
    );
    // Nothing was kept.
    let (status, _, list) = lambda(&address, "GET", "/2015-03-31/functions", None).await;
    assert_eq!(status, 200);
    assert_eq!(list["Functions"], json!([]));
    let (status, head, _) = lambda(&address, "GET", "/2015-03-31/functions/f", None).await;
    assert_eq!(status, 404);
    assert!(
        head.contains("x-amzn-errortype: resourcenotfoundexception"),
        "{head}"
    );
}

#[tokio::test]
async fn keeps_layers_by_version() {
    let address = start().await;
    let content = base64(&zip("python/shared.py", b"X = 1\n"));
    for expected in [1, 2] {
        let (status, _, layer) = lambda(
            &address,
            "POST",
            "/2018-10-31/layers/shared/versions",
            Some(json!({"Content": {"ZipFile": content}, "CompatibleRuntimes": ["python3.12"]})),
        )
        .await;
        assert_eq!(status, 201, "{layer}");
        assert_eq!(layer["Version"], expected);
        assert_eq!(
            layer["LayerVersionArn"],
            format!("arn:aws:lambda:us-east-1:000000000000:layer:shared:{expected}")
        );
    }
    let (_, _, layers) = lambda(&address, "GET", "/2018-10-31/layers", None).await;
    assert_eq!(
        layers["Layers"][0]["LatestMatchingVersion"]["Version"], 2,
        "{layers}"
    );
    let (_, _, versions) =
        lambda(&address, "GET", "/2018-10-31/layers/shared/versions", None).await;
    assert_eq!(versions["LayerVersions"].as_array().unwrap().len(), 2);
    let (status, _, _) = lambda(
        &address,
        "DELETE",
        "/2018-10-31/layers/shared/versions/1",
        None,
    )
    .await;
    assert_eq!(status, 204);
    let (status, _, _) = lambda(
        &address,
        "GET",
        "/2018-10-31/layers/shared/versions/1",
        None,
    )
    .await;
    assert_eq!(status, 404);
    let (status, _, _) = lambda(
        &address,
        "POST",
        "/2018-10-31/layers/shared/versions",
        Some(json!({"Content": {"ZipFile": base64(b"not a zip")}})),
    )
    .await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn the_account_and_unknown_paths() {
    let address = start().await;
    let (status, _, account) = lambda(&address, "GET", "/2016-08-19/account-settings", None).await;
    assert_eq!(status, 200);
    assert_eq!(account["AccountUsage"]["FunctionCount"], 0);
    let (status, _, _) = lambda(&address, "GET", "/2015-03-31/nothing-here", None).await;
    assert_eq!(status, 404);
}
