//! EC2 over real HTTP, as the SDKs send it (EC2's own query protocol):
//! the network, key pairs, images and types, and what launching asks
//! of an engine. The instances themselves, which need one, are tested
//! with the real CLI in `aws-cli.sh`, and Terraform by hand.

use ferrocloud::ec2::Ec2;
use ferrocloud::engine::{Address, Engine};
use ferrocloud::server::{App, serve};
use ferrocloud::service::Registry;
use ferrocloud::store::Store;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A server whose EC2 has no engine to reach.
async fn start() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let nowhere = Engine::at(Address::Tcp("127.0.0.1:9".to_owned()));
    let registry = Registry::default().with(Ec2::new(nowhere, String::new()));
    let app = App::new(registry, Store::open(None).unwrap()).unwrap();
    tokio::spawn(serve(listener, app, std::future::pending()));
    address
}

/// One call; gives the status and body.
async fn ec2(address: &str, form: &str) -> (u16, String) {
    let body = format!("{form}&Version=2016-11-15");
    let request = format!(
        "POST / HTTP/1.1\r\nhost: {address}\r\nconnection: close\r\n\
         content-type: application/x-www-form-urlencoded; charset=utf-8\r\n\
         authorization: AWS4-HMAC-SHA256 Credential=test/20260101/us-east-1/ec2/aws4_request, SignedHeaders=host, Signature=x\r\n\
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

/// The text of the first `<tag>` in `body`.
fn first(body: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let start = body
        .find(&open)
        .unwrap_or_else(|| panic!("no {tag} in {body}"))
        + open.len();
    let end = body[start..].find('<').unwrap();
    body[start..start + end].to_owned()
}

#[tokio::test]
async fn answers_in_ec2s_own_shape() {
    let address = start().await;
    let (status, body) = ec2(&address, "Action=DescribeVpcs").await;
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("<DescribeVpcsResponse xmlns=\"http://ec2.amazonaws.com/doc/2016-11-15/\">"),
        "{body}"
    );
    assert!(body.contains("<requestId>"), "{body}");
    assert!(
        body.contains("<cidrBlock>172.31.0.0/16</cidrBlock>"),
        "{body}"
    );
    assert!(body.contains("<isDefault>true</isDefault>"), "{body}");
    let (status, body) = ec2(
        &address,
        "Action=DescribeVpcs&VpcId.1=vpc-0000000000000000a",
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body.contains("<Response><Errors><Error><Code>InvalidVpcID.NotFound</Code>"),
        "{body}"
    );
}

#[tokio::test]
async fn checks_the_network_as_aws_does() {
    let address = start().await;
    let (_, body) = ec2(&address, "Action=CreateVpc&CidrBlock=10.0.0.0/16").await;
    let vpc = first(&body, "vpcId");
    let (_, body) = ec2(
        &address,
        &format!("Action=CreateSubnet&VpcId={vpc}&CidrBlock=10.0.1.0/24"),
    )
    .await;
    let subnet = first(&body, "subnetId");
    assert_eq!(first(&body, "availableIpAddressCount"), "251");
    for (form, code) in [
        (
            format!("Action=CreateSubnet&VpcId={vpc}&CidrBlock=10.0.1.0/25"),
            "InvalidSubnet.Conflict",
        ),
        (
            format!("Action=CreateSubnet&VpcId={vpc}&CidrBlock=10.1.0.0/24"),
            "InvalidSubnet.Range",
        ),
        (
            "Action=CreateVpc&CidrBlock=10.0.0.0/8".to_owned(),
            "InvalidVpc.Range",
        ),
        (
            format!("Action=DeleteVpc&VpcId={vpc}"),
            "DependencyViolation",
        ),
    ] {
        let (status, body) = ec2(&address, &form).await;
        assert_eq!(status, 400, "{form}: {body}");
        assert!(
            body.contains(&format!("<Code>{code}</Code>")),
            "{form}: {body}"
        );
    }
    // Every VPC comes with its main route table and default group.
    let (_, body) = ec2(
        &address,
        &format!("Action=DescribeRouteTables&Filter.1.Name=vpc-id&Filter.1.Value.1={vpc}&Filter.2.Name=association.main&Filter.2.Value.1=true"),
    )
    .await;
    assert!(body.contains("<gatewayId>local</gatewayId>"), "{body}");
    let (_, body) = ec2(
        &address,
        &format!("Action=DescribeSecurityGroups&Filter.1.Name=vpc-id&Filter.1.Value.1={vpc}"),
    )
    .await;
    assert!(body.contains("<groupName>default</groupName>"), "{body}");
    let (status, _) = ec2(&address, &format!("Action=DeleteSubnet&SubnetId={subnet}")).await;
    assert_eq!(status, 200);
    let (status, body) = ec2(&address, &format!("Action=DeleteVpc&VpcId={vpc}")).await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn knows_images_types_and_keys() {
    let address = start().await;
    let (_, body) = ec2(&address, "Action=DescribeImages&Owner.1=amazon").await;
    assert!(body.contains("al2023-ami-"), "{body}");
    let (_, body) = ec2(
        &address,
        "Action=DescribeInstanceTypes&InstanceType.1=t3.micro",
    )
    .await;
    assert!(body.contains("<defaultVCpus>2</defaultVCpus>"), "{body}");
    assert!(body.contains("<sizeInMiB>1024</sizeInMiB>"), "{body}");
    // An OpenSSH public key: its type, then 32 bytes, each with its length.
    let mut blob = Vec::new();
    for part in [&b"ssh-ed25519"[..], &[7; 32]] {
        blob.extend((part.len() as u32).to_be_bytes());
        blob.extend(part);
    }
    let key = format!("ssh-ed25519 {} me@here", ferrocloud::base64::encode(&blob));
    let encoded = ferrocloud::base64::encode(key.as_bytes());
    let form = format!(
        "Action=ImportKeyPair&KeyName=me&PublicKeyMaterial={}",
        encoded
            .replace('+', "%2B")
            .replace('=', "%3D")
            .replace('/', "%2F")
    );
    let (status, body) = ec2(&address, &form).await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("<keyFingerprint>"), "{body}");
    let (status, body) = ec2(&address, &form).await;
    assert_eq!(status, 400);
    assert!(body.contains("InvalidKeyPair.Duplicate"), "{body}");
    let (_, body) = ec2(&address, "Action=DescribeKeyPairs&KeyName.1=me").await;
    assert!(body.contains("<keyType>ed25519</keyType>"), "{body}");
}

#[tokio::test]
async fn says_how_to_give_it_an_engine() {
    let address = start().await;
    let (_, body) = ec2(&address, "Action=DescribeImages&Owner.1=amazon").await;
    let image = first(&body, "imageId");
    let (status, body) = ec2(
        &address,
        &format!("Action=RunInstances&ImageId={image}&InstanceType=t3.micro&MinCount=1&MaxCount=1"),
    )
    .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body.contains("<Code>ContainerEngineUnavailable</Code>"),
        "{body}"
    );
    assert!(body.contains("/var/run/docker.sock"), "{body}");
    // Nothing was kept.
    let (_, body) = ec2(&address, "Action=DescribeInstances").await;
    assert!(!body.contains("<instanceId>"), "{body}");
}
