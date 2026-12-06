//! CloudWatch end to end over real HTTP, in the protocols older SDKs and
//! tools send: JSON 1.0 and the query protocol. (Today's SDKs send CBOR;
//! the AWS CLI test covers that.)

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

const SIGNED: &str = "authorization: AWS4-HMAC-SHA256 Credential=test/20260101/us-east-1/monitoring/aws4_request, SignedHeaders=host, Signature=x";

async fn send(address: &str, headers: &str, body: &str) -> (u16, String, String) {
    let request = format!(
        "POST / HTTP/1.1\r\nhost: {address}\r\nconnection: close\r\n{headers}\r\n{SIGNED}\r\ncontent-length: {}\r\n\r\n{body}",
        body.len()
    );
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, head.to_lowercase(), body.to_owned())
}

async fn json10(address: &str, operation: &str, input: Value) -> (u16, Value) {
    let headers = format!(
        "content-type: application/x-amz-json-1.0\r\nx-amz-target: GraniteServiceVersion20100801.{operation}"
    );
    let (status, _, body) = send(address, &headers, &input.to_string()).await;
    (status, serde_json::from_str(&body).unwrap_or(Value::Null))
}

async fn query(address: &str, form: &str) -> (u16, String, String) {
    send(
        address,
        "content-type: application/x-www-form-urlencoded",
        &format!("Version=2010-08-01&{form}"),
    )
    .await
}

fn now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}

#[tokio::test]
async fn metrics_and_alarms_in_json() {
    let address = start().await;
    let at = now();
    let (status, _) = json10(
        &address,
        "PutMetricData",
        json!({
            "Namespace": "App",
            "MetricData": [
                {"MetricName": "Latency", "Values": [10.0, 30.0], "Counts": [1.0, 3.0], "Unit": "Milliseconds"},
                {"MetricName": "Latency", "StatisticValues": {"SampleCount": 2, "Sum": 100, "Minimum": 40, "Maximum": 60}, "Unit": "Milliseconds"},
            ],
        }),
    )
    .await;
    assert_eq!(status, 200);
    let (status, stats) = json10(
        &address,
        "GetMetricStatistics",
        json!({
            "Namespace": "App", "MetricName": "Latency", "Period": 60,
            "StartTime": at - 300.0, "EndTime": at + 60.0,
            "Statistics": ["SampleCount", "Sum", "Minimum", "Maximum", "Average"],
        }),
    )
    .await;
    assert_eq!(status, 200, "{stats}");
    let point = &stats["Datapoints"][0];
    assert_eq!(point["SampleCount"], 6.0);
    assert_eq!(point["Sum"], 200.0);
    assert_eq!(point["Minimum"], 10.0);
    assert_eq!(point["Maximum"], 60.0);

    // A math expression that names a query that isn't there.
    let (status, error) = json10(
        &address,
        "GetMetricData",
        json!({
            "StartTime": at - 300.0, "EndTime": at + 60.0,
            "MetricDataQueries": [{"Id": "x", "Expression": "nope * 2"}],
        }),
    )
    .await;
    assert_eq!(status, 400, "{error}");

    // An alarm on missing data treated as breaching fires at once.
    let (status, _) = json10(
        &address,
        "PutMetricAlarm",
        json!({
            "AlarmName": "quiet", "Namespace": "App", "MetricName": "Heartbeat",
            "Statistic": "Sum", "Period": 60, "EvaluationPeriods": 2, "Threshold": 1,
            "ComparisonOperator": "LessThanThreshold", "TreatMissingData": "breaching",
        }),
    )
    .await;
    assert_eq!(status, 200);
    let (_, alarms) = json10(&address, "DescribeAlarms", json!({"StateValue": "ALARM"})).await;
    assert_eq!(alarms["MetricAlarms"][0]["AlarmName"], "quiet");
    assert_eq!(alarms["CompositeAlarms"], json!([]));

    // Anomaly bands aren't evaluated here, so they're refused.
    let (status, _) = json10(
        &address,
        "PutMetricAlarm",
        json!({
            "AlarmName": "band", "Namespace": "App", "MetricName": "Latency", "Statistic": "Sum",
            "Period": 60, "EvaluationPeriods": 1, "ComparisonOperator": "LessThanLowerOrGreaterThanUpperThreshold",
        }),
    )
    .await;
    assert_eq!(status, 400);

    let (status, error) = json10(&address, "DescribeAnomalyDetectors", json!({})).await;
    assert_eq!(status, 400);
    assert_eq!(error["__type"], "UnknownOperationException");
}

#[tokio::test]
async fn query_protocol_reads_members_and_writes_xml() {
    let address = start().await;
    let (status, _, body) = query(
        &address,
        "Action=PutMetricData&Namespace=Shop&MetricData.member.1.MetricName=Orders\
         &MetricData.member.1.Value=2&MetricData.member.1.Unit=Count\
         &MetricData.member.1.Dimensions.member.1.Name=Region&MetricData.member.1.Dimensions.member.1.Value=eu",
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("<PutMetricDataResponse"), "{body}");

    let (status, _, body) = query(
        &address,
        "Action=ListMetrics&Namespace=Shop&Dimensions.member.1.Name=Region",
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("<member><Namespace>Shop</Namespace>"),
        "{body}"
    );
    assert!(
        body.contains("<Name>Region</Name><Value>eu</Value>"),
        "{body}"
    );

    let (status, _, body) = query(
        &address,
        "Action=PutMetricAlarm&AlarmName=orders&Namespace=Shop&MetricName=Orders\
         &Dimensions.member.1.Name=Region&Dimensions.member.1.Value=eu&Statistic=Sum&Period=60\
         &EvaluationPeriods=1&Threshold=1&ComparisonOperator=GreaterThanOrEqualToThreshold",
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let (_, _, body) = query(&address, "Action=DescribeAlarms&AlarmNames.member.1=orders").await;
    assert!(body.contains("<StateValue>ALARM</StateValue>"), "{body}");
    assert!(body.contains("<StateUpdatedTimestamp>20"), "{body}");

    let (status, _, body) = query(&address, "Action=GetDashboard&DashboardName=none").await;
    assert_eq!(status, 404);
    assert!(body.contains("<Code>ResourceNotFound</Code>"), "{body}");
    let (status, _, body) = query(&address, "Action=PutMetricData&Namespace=Shop").await;
    assert_eq!(status, 400);
    assert!(
        body.contains("<Code>InvalidParameterValue</Code>"),
        "{body}"
    );
}
