//! Secrets Manager and Parameter Store end to end over real HTTP, as the
//! SDKs send them (JSON 1.1): both on the same core, apart by space.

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

/// One JSON 1.1 call, signed for `service`; gives the status and body.
async fn call(address: &str, service: &str, target: &str, input: Value) -> (u16, Value) {
    let body = input.to_string();
    let request = format!(
        "POST / HTTP/1.1\r\nhost: {address}\r\nconnection: close\r\n\
         content-type: application/x-amz-json-1.1\r\nx-amz-target: {target}\r\n\
         authorization: AWS4-HMAC-SHA256 Credential=test/20260101/us-east-1/{service}/aws4_request, SignedHeaders=host, Signature=x\r\n\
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

async fn sm(address: &str, operation: &str, input: Value) -> (u16, Value) {
    call(
        address,
        "secretsmanager",
        &format!("secretsmanager.{operation}"),
        input,
    )
    .await
}

async fn ssm(address: &str, operation: &str, input: Value) -> (u16, Value) {
    call(address, "ssm", &format!("AmazonSSM.{operation}"), input).await
}

#[tokio::test]
async fn secrets_keep_their_versions_and_stages() {
    let address = start().await;
    let (status, created) = sm(
        &address,
        "CreateSecret",
        json!({"Name": "db", "SecretString": "one", "ClientRequestToken": "token-one-0000000000000000000000000"}),
    )
    .await;
    assert_eq!(status, 200);
    let arn = created["ARN"].as_str().unwrap().to_owned();
    assert!(arn.starts_with("arn:aws:secretsmanager:us-east-1:000000000000:secret:db-"));
    assert_eq!(created["VersionId"], "token-one-0000000000000000000000000");

    // By its ARN, and by its ARN without the random end.
    let (_, got) = sm(&address, "GetSecretValue", json!({"SecretId": arn})).await;
    assert_eq!(got["SecretString"], "one");
    let partial = arn.rsplit_once('-').unwrap().0;
    let (status, _) = sm(&address, "DescribeSecret", json!({"SecretId": partial})).await;
    assert_eq!(status, 200);

    sm(
        &address,
        "PutSecretValue",
        json!({"SecretId": "db", "SecretBinary": "AAEC"}),
    )
    .await;
    let (_, got) = sm(&address, "GetSecretValue", json!({"SecretId": "db"})).await;
    assert_eq!(got["SecretBinary"], "AAEC");
    let (_, described) = sm(&address, "DescribeSecret", json!({"SecretId": "db"})).await;
    let stages = described["VersionIdsToStages"].as_object().unwrap();
    assert_eq!(
        stages["token-one-0000000000000000000000000"],
        json!(["AWSPREVIOUS"])
    );

    // The same token with another value is refused.
    let (status, error) = sm(
        &address,
        "PutSecretValue",
        json!({"SecretId": "db", "SecretString": "other", "ClientRequestToken": "token-one-0000000000000000000000000"}),
    )
    .await;
    assert_eq!(
        (status, error["__type"].as_str()),
        (400, Some("ResourceExistsException"))
    );

    let (_, batch) = sm(
        &address,
        "BatchGetSecretValue",
        json!({"SecretIdList": ["db", "missing"]}),
    )
    .await;
    assert_eq!(batch["SecretValues"].as_array().unwrap().len(), 1);
    assert_eq!(batch["Errors"][0]["ErrorCode"], "ResourceNotFoundException");
}

#[tokio::test]
async fn parameters_by_path_page_by_ten() {
    let address = start().await;
    for i in 0..12 {
        let (status, _) = ssm(
            &address,
            "PutParameter",
            json!({"Name": format!("/app/p{i:02}"), "Value": format!("v{i}"), "Type": "String"}),
        )
        .await;
        assert_eq!(status, 200);
    }
    let (_, first) = ssm(&address, "GetParametersByPath", json!({"Path": "/app"})).await;
    assert_eq!(first["Parameters"].as_array().unwrap().len(), 10);
    let token = first["NextToken"].as_str().unwrap();
    let (_, second) = ssm(
        &address,
        "GetParametersByPath",
        json!({"Path": "/app", "NextToken": token}),
    )
    .await;
    assert_eq!(second["Parameters"].as_array().unwrap().len(), 2);
    assert!(second.get("NextToken").is_none());

    // A secret and a parameter of the same name don't meet.
    sm(
        &address,
        "CreateSecret",
        json!({"Name": "/app/p00", "SecretString": "s"}),
    )
    .await;
    let (_, got) = ssm(&address, "GetParameter", json!({"Name": "/app/p00"})).await;
    assert_eq!(got["Parameter"]["Value"], "v0");
    assert_eq!(
        got["Parameter"]["ARN"],
        "arn:aws:ssm:us-east-1:000000000000:parameter/app/p00"
    );

    let (status, error) = ssm(&address, "GetParameter", json!({"Name": "/nope"})).await;
    assert_eq!(
        (status, error["__type"].as_str()),
        (400, Some("ParameterNotFound"))
    );
}
