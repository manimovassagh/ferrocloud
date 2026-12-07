//! RDS over real HTTP, as the SDKs send it (the query protocol): what
//! needs no container engine. The servers themselves, which do, are
//! tested with the real CLI and psql in `aws-cli.sh`, and the engine in
//! `engine.rs`.

use ferrocloud::engine::{Address, Engine};
use ferrocloud::rds::Rds;
use ferrocloud::server::{App, serve};
use ferrocloud::service::Registry;
use ferrocloud::store::Store;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A server whose RDS has no engine to reach.
async fn start() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let nowhere = Engine::at(Address::Tcp("127.0.0.1:9".to_owned()));
    let registry =
        Registry::default().with(Rds::new(nowhere, String::new(), "localhost".to_owned()));
    let app = App::new(registry, Store::open(None).unwrap()).unwrap();
    tokio::spawn(serve(listener, app, std::future::pending()));
    address
}

/// One query-protocol call; gives the status and body.
async fn rds(address: &str, form: &str) -> (u16, String) {
    let body = format!("{form}&Version=2014-10-31");
    let request = format!(
        "POST / HTTP/1.1\r\nhost: {address}\r\nconnection: close\r\n\
         content-type: application/x-www-form-urlencoded; charset=utf-8\r\n\
         authorization: AWS4-HMAC-SHA256 Credential=test/20260101/us-east-1/rds/aws4_request, SignedHeaders=host, Signature=x\r\n\
         content-length: {}\r\n\r\n{body}",
        body.len()
    );
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    (
        head.split(' ').nth(1).unwrap().parse().unwrap(),
        body.to_owned(),
    )
}

#[tokio::test]
async fn says_how_to_give_it_an_engine() {
    let address = start().await;
    let (status, body) = rds(
        &address,
        "Action=CreateDBInstance&DBInstanceIdentifier=app&Engine=postgres&DBInstanceClass=db.t4g.micro\
         &MasterUsername=app&MasterUserPassword=s3cret-pass",
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body.contains("<Code>ContainerEngineUnavailable</Code>"),
        "{body}"
    );
    assert!(body.contains("/var/run/docker.sock"), "{body}");
    // Nothing was kept.
    let (_, body) = rds(&address, "Action=DescribeDBInstances").await;
    assert!(body.contains("<DBInstances></DBInstances>"), "{body}");
}

#[tokio::test]
async fn checks_what_it_is_asked_for() {
    let address = start().await;
    let create = |extra: &str| {
        format!(
            "Action=CreateDBInstance&DBInstanceClass=db.t4g.micro&MasterUsername=app&MasterUserPassword=s3cret-pass{extra}"
        )
    };
    for (form, code) in [
        (create("&DBInstanceIdentifier=1db&Engine=postgres"), "InvalidParameterValue"),
        (create("&DBInstanceIdentifier=db&Engine=oracle-ee"), "InvalidParameterValue"),
        (create("&DBInstanceIdentifier=db&Engine=mysql&EngineVersion=5.7"), "InvalidParameterCombination"),
        (create("&DBInstanceIdentifier=db&Engine=postgres&DBSubnetGroupName=nope"), "DBSubnetGroupNotFoundFault"),
        (
            "Action=CreateDBInstance&DBInstanceIdentifier=db&Engine=mysql&DBInstanceClass=x&MasterUsername=root&MasterUserPassword=s3cret-pass".to_owned(),
            "InvalidParameterValue",
        ),
        (
            "Action=CreateDBInstance&DBInstanceIdentifier=db&Engine=mysql&DBInstanceClass=x&MasterUsername=app&MasterUserPassword=has@sign1".to_owned(),
            "InvalidParameterValue",
        ),
    ] {
        let (status, body) = rds(&address, &form).await;
        let want = if code.ends_with("NotFoundFault") { 404 } else { 400 };
        assert_eq!(status, want, "{form}: {body}");
        assert!(body.contains(&format!("<Code>{code}</Code>")), "{form}: {body}");
    }
    let (status, body) = rds(
        &address,
        "Action=DescribeDBInstances&DBInstanceIdentifier=nope",
    )
    .await;
    assert_eq!(status, 404);
    assert!(body.contains("<Code>DBInstanceNotFound</Code>"), "{body}");
    let (status, body) = rds(
        &address,
        "Action=DeleteDBSnapshot&DBSnapshotIdentifier=nope",
    )
    .await;
    assert_eq!(status, 404);
    assert!(body.contains("<Code>DBSnapshotNotFound</Code>"), "{body}");
    let (status, body) = rds(
        &address,
        "Action=DescribeDBLogFiles&DBInstanceIdentifier=nope",
    )
    .await;
    assert_eq!(status, 404);
    assert!(body.contains("<Code>DBInstanceNotFound</Code>"), "{body}");
    let (_, body) = rds(&address, "Action=StartDBCluster&DBClusterIdentifier=x").await;
    assert!(body.contains("<Code>InvalidAction</Code>"), "{body}");
}

#[tokio::test]
async fn keeps_groups_with_their_tags() {
    let address = start().await;
    let (status, body) = rds(
        &address,
        "Action=CreateDBSubnetGroup&DBSubnetGroupName=Private&DBSubnetGroupDescription=mine\
         &SubnetIds.SubnetIdentifier.1=subnet-a&SubnetIds.SubnetIdentifier.2=subnet-b&Tags.Tag.1.Key=env&Tags.Tag.1.Value=dev",
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("<DBSubnetGroupName>private</DBSubnetGroupName>"),
        "{body}"
    );
    assert!(
        body.contains("<SubnetIdentifier>subnet-b</SubnetIdentifier>"),
        "{body}"
    );
    let (status, _) = rds(
        &address,
        "Action=CreateDBSubnetGroup&DBSubnetGroupName=private&DBSubnetGroupDescription=x&SubnetIds.SubnetIdentifier.1=s",
    )
    .await;
    assert_eq!(status, 400);
    let arn = "arn:aws:rds:us-east-1:000000000000:subgrp:private";
    let (_, body) = rds(
        &address,
        &format!("Action=ListTagsForResource&ResourceName={arn}"),
    )
    .await;
    assert!(body.contains("<Key>env</Key><Value>dev</Value>"), "{body}");
    rds(
        &address,
        &format!("Action=RemoveTagsFromResource&ResourceName={arn}&TagKeys.member.1=env"),
    )
    .await;
    let (_, body) = rds(
        &address,
        &format!("Action=ListTagsForResource&ResourceName={arn}"),
    )
    .await;
    assert!(body.contains("<TagList></TagList>"), "{body}");
    let (status, _) = rds(
        &address,
        "Action=DeleteDBSubnetGroup&DBSubnetGroupName=private",
    )
    .await;
    assert_eq!(status, 200);
    let (status, _) = rds(
        &address,
        "Action=DescribeDBSubnetGroups&DBSubnetGroupName=private",
    )
    .await;
    assert_eq!(status, 404);

    let (status, body) = rds(
        &address,
        "Action=CreateDBParameterGroup&DBParameterGroupName=tuned&DBParameterGroupFamily=postgres17&Description=mine",
    )
    .await;
    assert_eq!(status, 200, "{body}");
    rds(
        &address,
        "Action=ModifyDBParameterGroup&DBParameterGroupName=tuned&Parameters.Parameter.1.ParameterName=work_mem\
         &Parameters.Parameter.1.ParameterValue=8192&Parameters.Parameter.1.ApplyMethod=immediate",
    )
    .await;
    let (_, body) = rds(
        &address,
        "Action=DescribeDBParameters&DBParameterGroupName=tuned&Source=user",
    )
    .await;
    assert!(
        body.contains(
            "<ParameterName>work_mem</ParameterName><ParameterValue>8192</ParameterValue>"
        ),
        "{body}"
    );
    let (_, body) = rds(
        &address,
        "Action=DescribeDBParameterGroups&DBParameterGroupName=default.mysql8.4",
    )
    .await;
    assert!(
        body.contains("<DBParameterGroupFamily>mysql8.4</DBParameterGroupFamily>"),
        "{body}"
    );
    let (status, _) = rds(
        &address,
        "Action=DeleteDBParameterGroup&DBParameterGroupName=default.mysql8.4",
    )
    .await;
    assert_eq!(status, 400);
    let (status, body) = rds(
        &address,
        "Action=CreateDBParameterGroup&DBParameterGroupName=x&DBParameterGroupFamily=oracle-ee-19&Description=x",
    )
    .await;
    assert_eq!(status, 400, "{body}");
}

#[tokio::test]
async fn names_the_engines_and_versions() {
    let address = start().await;
    let (_, body) = rds(
        &address,
        "Action=DescribeDBEngineVersions&Engine=postgres&DefaultOnly=true",
    )
    .await;
    assert_eq!(body.matches("<DBEngineVersion>").count(), 1, "{body}");
    assert!(
        body.contains("<DBParameterGroupFamily>postgres17</DBParameterGroupFamily>"),
        "{body}"
    );
    let (_, body) = rds(
        &address,
        "Action=DescribeDBEngineVersions&Engine=mysql&EngineVersion=8.0.35",
    )
    .await;
    assert!(
        body.contains("<EngineVersion>8.0.35</EngineVersion>"),
        "{body}"
    );
    let (_, body) = rds(&address, "Action=DescribeDBEngineVersions").await;
    assert!(body.matches("<DBEngineVersion>").count() >= 10, "{body}");
}
