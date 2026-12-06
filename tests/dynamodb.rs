//! DynamoDB end to end over real HTTP, as the SDKs send it (JSON 1.0).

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

/// One DynamoDB call; gives the status and body.
async fn ddb(address: &str, operation: &str, input: Value) -> (u16, Value) {
    let body = input.to_string();
    let request = format!(
        "POST / HTTP/1.1\r\nhost: {address}\r\nconnection: close\r\n\
         content-type: application/x-amz-json-1.0\r\nx-amz-target: DynamoDB_20120810.{operation}\r\n\
         authorization: AWS4-HMAC-SHA256 Credential=test/20260101/us-east-1/dynamodb/aws4_request, SignedHeaders=host, Signature=x\r\n\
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

async fn table(address: &str) {
    let (status, created) = ddb(
        address,
        "CreateTable",
        json!({
            "TableName": "events",
            "AttributeDefinitions": [
                {"AttributeName": "user", "AttributeType": "S"},
                {"AttributeName": "at", "AttributeType": "N"},
                {"AttributeName": "kind", "AttributeType": "S"},
            ],
            "KeySchema": [
                {"AttributeName": "user", "KeyType": "HASH"},
                {"AttributeName": "at", "KeyType": "RANGE"},
            ],
            "GlobalSecondaryIndexes": [{
                "IndexName": "by-kind",
                "KeySchema": [{"AttributeName": "kind", "KeyType": "HASH"}, {"AttributeName": "at", "KeyType": "RANGE"}],
                "Projection": {"ProjectionType": "INCLUDE", "NonKeyAttributes": ["note"]},
            }],
            "BillingMode": "PAY_PER_REQUEST",
        }),
    )
    .await;
    assert_eq!(status, 200, "{created}");
    assert_eq!(created["TableDescription"]["TableStatus"], "CREATING");
    for at in 1..=12 {
        let kind = if at % 3 == 0 { "login" } else { "view" };
        let (status, _) = ddb(
            address,
            "PutItem",
            json!({"TableName": "events", "Item": {
                "user": {"S": "ada"}, "at": {"N": at.to_string()}, "kind": {"S": kind},
                "note": {"S": format!("n{at}")}, "secret": {"S": "kept out of the index"},
            }}),
        )
        .await;
        assert_eq!(status, 200);
    }
}

#[tokio::test]
async fn queries_page_in_sort_key_order() {
    let address = start().await;
    table(&address).await;
    let mut seen = Vec::new();
    let mut start: Option<Value> = None;
    loop {
        let mut input = json!({
            "TableName": "events",
            "KeyConditionExpression": "#u = :u AND #a > :after",
            "ExpressionAttributeNames": {"#u": "user", "#a": "at"},
            "ExpressionAttributeValues": {":u": {"S": "ada"}, ":after": {"N": "2"}},
            "ScanIndexForward": false,
            "Limit": 4,
        });
        if let Some(start) = &start {
            input["ExclusiveStartKey"] = start.clone();
        }
        let (status, page) = ddb(&address, "Query", input).await;
        assert_eq!(status, 200, "{page}");
        for item in page["Items"].as_array().unwrap() {
            seen.push(item["at"]["N"].as_str().unwrap().parse::<u32>().unwrap());
        }
        match page.get("LastEvaluatedKey") {
            Some(key) => start = Some(key.clone()),
            None => break,
        }
    }
    assert_eq!(seen, (3..=12).rev().collect::<Vec<_>>());

    // The index keeps its keys and `note`, not the rest.
    let (_, logins) = ddb(
        &address,
        "Query",
        json!({
            "TableName": "events", "IndexName": "by-kind",
            "KeyConditionExpression": "kind = :k",
            "ExpressionAttributeValues": {":k": {"S": "login"}},
        }),
    )
    .await;
    assert_eq!(logins["Count"], 4);
    let first = &logins["Items"][0];
    assert_eq!(first["note"]["S"], "n3");
    assert!(first.get("secret").is_none(), "{first}");
}

#[tokio::test]
async fn conditions_guard_writes_and_transactions_are_all_or_nothing() {
    let address = start().await;
    table(&address).await;
    let key = json!({"user": {"S": "ada"}, "at": {"N": "1"}});
    let (status, failed) = ddb(
        &address,
        "UpdateItem",
        json!({
            "TableName": "events", "Key": key,
            "UpdateExpression": "SET note = :n",
            "ConditionExpression": "kind = :login",
            "ExpressionAttributeValues": {":n": {"S": "changed"}, ":login": {"S": "login"}},
            "ReturnValuesOnConditionCheckFailure": "ALL_OLD",
        }),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(failed["__type"], "ConditionalCheckFailedException");
    assert_eq!(failed["Item"]["note"]["S"], "n1");

    let (status, cancelled) = ddb(
        &address,
        "TransactWriteItems",
        json!({"TransactItems": [
            {"Update": {"TableName": "events", "Key": key, "UpdateExpression": "REMOVE note"}},
            {"Put": {"TableName": "events", "Item": {"user": {"S": "ada"}, "at": {"N": "2"}}, "ConditionExpression": "attribute_not_exists(#u)", "ExpressionAttributeNames": {"#u": "user"}}},
        ]}),
    )
    .await;
    assert_eq!(status, 400);
    assert_eq!(cancelled["__type"], "TransactionCanceledException");
    assert_eq!(
        cancelled["CancellationReasons"][1]["Code"],
        "ConditionalCheckFailed"
    );
    let (_, item) = ddb(
        &address,
        "GetItem",
        json!({"TableName": "events", "Key": key}),
    )
    .await;
    assert_eq!(
        item["Item"]["note"]["S"], "n1",
        "the first write didn't happen either"
    );

    let (status, done) = ddb(
        &address,
        "BatchWriteItem",
        json!({"RequestItems": {"events": [
            {"DeleteRequest": {"Key": key}},
            {"PutRequest": {"Item": {"user": {"S": "bob"}, "at": {"N": "1"}, "tags": {"SS": ["x", "y"]}}}},
        ]}}),
    )
    .await;
    assert_eq!(status, 200, "{done}");
    let (_, items) = ddb(
        &address,
        "BatchGetItem",
        json!({"RequestItems": {"events": {"Keys": [key, {"user": {"S": "bob"}, "at": {"N": "1"}}]}}}),
    )
    .await;
    let found = items["Responses"]["events"].as_array().unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["tags"]["SS"], json!(["x", "y"]));
}

#[tokio::test]
async fn expired_items_are_gone() {
    let address = start().await;
    table(&address).await;
    let (status, _) = ddb(
        &address,
        "UpdateTimeToLive",
        json!({"TableName": "events", "TimeToLiveSpecification": {"Enabled": true, "AttributeName": "expires"}}),
    )
    .await;
    assert_eq!(status, 200);
    let key = json!({"user": {"S": "eve"}, "at": {"N": "1"}});
    let mut item = key.clone();
    item["expires"] = json!({"N": "1000"});
    ddb(
        &address,
        "PutItem",
        json!({"TableName": "events", "Item": item}),
    )
    .await;
    let (_, got) = ddb(
        &address,
        "GetItem",
        json!({"TableName": "events", "Key": key}),
    )
    .await;
    assert!(got.get("Item").is_none(), "{got}");
    let (_, described) = ddb(&address, "DescribeTable", json!({"TableName": "events"})).await;
    assert_eq!(described["Table"]["ItemCount"], 12);
}
