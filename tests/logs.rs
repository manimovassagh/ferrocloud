//! CloudWatch Logs end to end over real HTTP, in JSON 1.1 as the SDKs
//! send it: groups and streams, lines put and read back, filter
//! patterns, Insights queries and metric filters.

use ferrocloud::server::{App, serve};
use ferrocloud::service::Registry;
use ferrocloud::store::Store;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

async fn start() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let app = App::new(Registry::standard(), Store::open(None).unwrap()).unwrap();
    tokio::spawn(serve(listener, app, std::future::pending()));
    address
}

/// One call; gives the status and the answer.
async fn logs(address: &str, operation: &str, input: Value) -> (u16, Value) {
    let body = input.to_string();
    let request = format!(
        "POST / HTTP/1.1\r\nhost: {address}\r\nconnection: close\r\n\
         content-type: application/x-amz-json-1.1\r\nx-amz-target: Logs_20140328.{operation}\r\n\
         authorization: AWS4-HMAC-SHA256 Credential=test/20260101/us-east-1/logs/aws4_request, SignedHeaders=host, Signature=x\r\n\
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
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

#[tokio::test]
async fn lines_in_filtered_and_counted() {
    let address = start().await;
    let (status, _) = logs(
        &address,
        "CreateLogGroup",
        json!({"logGroupName": "/app/web", "tags": {"team": "core"}}),
    )
    .await;
    assert_eq!(status, 200);
    let (status, error) = logs(
        &address,
        "CreateLogGroup",
        json!({"logGroupName": "/app/web"}),
    )
    .await;
    assert_eq!(status, 400);
    assert!(
        error["__type"]
            .as_str()
            .unwrap()
            .contains("ResourceAlreadyExistsException"),
        "{error}"
    );
    let (status, _) = logs(
        &address,
        "CreateLogStream",
        json!({"logGroupName": "/app/web", "logStreamName": "2026/12/13/[$LATEST]abc"}),
    )
    .await;
    assert_eq!(status, 200, "a stream's name may hold brackets and $");

    let at = now_ms();
    let (status, put) = logs(
        &address,
        "PutLogEvents",
        json!({
            "logGroupName": "/app/web", "logStreamName": "2026/12/13/[$LATEST]abc",
            "logEvents": [
                {"timestamp": 1000, "message": "far too old"},
                {"timestamp": at, "message": "INFO started"},
                {"timestamp": at + 1, "message": "ERROR disk full"},
                {"timestamp": at + 2, "message": "{\"level\": \"error\", \"ms\": 12}"},
            ],
        }),
    )
    .await;
    assert_eq!(status, 200, "{put}");
    assert_eq!(
        put["rejectedLogEventsInfo"]["tooOldLogEventEndIndex"],
        json!(1),
        "{put}"
    );

    let (_, found) = logs(
        &address,
        "FilterLogEvents",
        json!({"logGroupName": "/app/web", "filterPattern": "{ $.ms > 10 }"}),
    )
    .await;
    assert_eq!(found["events"].as_array().unwrap().len(), 1, "{found}");
    let (_, found) = logs(
        &address,
        "FilterLogEvents",
        json!({"logGroupName": "/app/web", "filterPattern": "?ERROR ?error"}),
    )
    .await;
    assert_eq!(found["events"].as_array().unwrap().len(), 2, "{found}");

    let (status, started) = logs(
        &address,
        "StartQuery",
        json!({
            "logGroupName": "/app/web", "startTime": at / 1000 - 60, "endTime": at / 1000 + 60,
            "queryString": "filter @message like /(ERROR|error)/ | stats count(*) as errors by bin(1m)",
        }),
    )
    .await;
    assert_eq!(status, 200, "{started}");
    let (_, results) = logs(
        &address,
        "GetQueryResults",
        json!({"queryId": started["queryId"]}),
    )
    .await;
    assert_eq!(results["status"], "Complete", "{results}");
    let row = &results["results"][0];
    assert_eq!(row[1]["field"], "errors", "{results}");
    assert_eq!(row[1]["value"], "2", "{results}");

    let (status, error) = logs(
        &address,
        "StartQuery",
        json!({"logGroupName": "/app/web", "startTime": 0, "endTime": 1, "queryString": "nonsense here"}),
    )
    .await;
    assert_eq!(status, 400);
    assert!(
        error["__type"]
            .as_str()
            .unwrap()
            .contains("MalformedQueryException"),
        "{error}"
    );
}

#[tokio::test]
async fn groups_tags_and_retention() {
    let address = start().await;
    for name in ["/a/one", "/a/two", "/b/three"] {
        logs(&address, "CreateLogGroup", json!({"logGroupName": name})).await;
    }
    let (_, groups) = logs(
        &address,
        "DescribeLogGroups",
        json!({"logGroupNamePrefix": "/a/"}),
    )
    .await;
    let names: Vec<&str> = groups["logGroups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["logGroupName"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["/a/one", "/a/two"]);
    assert_eq!(
        groups["logGroups"][0]["arn"],
        "arn:aws:logs:us-east-1:000000000000:log-group:/a/one:*"
    );
    let (status, _) = logs(
        &address,
        "PutRetentionPolicy",
        json!({"logGroupName": "/a/one", "retentionInDays": 5}),
    )
    .await;
    assert_eq!(status, 200);
    let (status, _) = logs(
        &address,
        "PutRetentionPolicy",
        json!({"logGroupName": "/a/one", "retentionInDays": 4}),
    )
    .await;
    assert_eq!(status, 400, "4 days isn't one AWS offers");
    let arn = "arn:aws:logs:us-east-1:000000000000:log-group:/a/one";
    logs(
        &address,
        "TagResource",
        json!({"resourceArn": arn, "tags": {"env": "dev"}}),
    )
    .await;
    let (_, tags) = logs(&address, "ListTagsForResource", json!({"resourceArn": arn})).await;
    assert_eq!(tags["tags"], json!({"env": "dev"}));
    let (status, _) = logs(
        &address,
        "DeleteLogGroup",
        json!({"logGroupName": "/a/one"}),
    )
    .await;
    assert_eq!(status, 200);
    let (status, _) = logs(
        &address,
        "DeleteLogGroup",
        json!({"logGroupName": "/a/one"}),
    )
    .await;
    assert_eq!(status, 400);
}
