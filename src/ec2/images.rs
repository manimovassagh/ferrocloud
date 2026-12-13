//! The images instances start from (AMIs): a fixed set, each a Linux
//! image the engine pulls, under the names and owners AWS gives the real
//! ones, so the usual `data "aws_ami"` filters and the public SSM
//! parameters for the latest AMIs find them.

use serde_json::{Value, json};

use super::filters::matches;
use super::{Ctx, page};
use crate::protocol::Fault;

/// One image.
pub struct Image {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub owner: &'static str,
    pub alias: Option<&'static str>,
    /// `x86_64` or `arm64`.
    pub architecture: &'static str,
    /// The image the engine runs: `ubuntu:24.04`.
    pub image: &'static str,
    /// The user made at first boot, which the key pair is for.
    pub user: &'static str,
    pub root_device: &'static str,
    pub created: &'static str,
}

const AMAZON: &str = "137112412989";
const CANONICAL: &str = "099720109477";
const DEBIAN: &str = "136693071363";

pub const IMAGES: &[Image] = &[
    Image {
        id: "ami-0a2c1f3e5d7b90001",
        name: "al2023-ami-2023.6.20241212.0-kernel-6.1-x86_64",
        description: "Amazon Linux 2023 AMI 2023.6.20241212.0 x86_64 HVM kernel-6.1",
        owner: AMAZON,
        alias: Some("amazon"),
        architecture: "x86_64",
        image: "amazonlinux:2023",
        user: "ec2-user",
        root_device: "/dev/xvda",
        created: "2024-12-12T08:00:00.000Z",
    },
    Image {
        id: "ami-0a2c1f3e5d7b90002",
        name: "al2023-ami-2023.6.20241212.0-kernel-6.1-arm64",
        description: "Amazon Linux 2023 AMI 2023.6.20241212.0 arm64 HVM kernel-6.1",
        owner: AMAZON,
        alias: Some("amazon"),
        architecture: "arm64",
        image: "amazonlinux:2023",
        user: "ec2-user",
        root_device: "/dev/xvda",
        created: "2024-12-12T08:00:00.000Z",
    },
    Image {
        id: "ami-0b3d2e4f6a8c90003",
        name: "ubuntu/images/hvm-ssd-gp3/ubuntu-noble-24.04-amd64-server-20241206",
        description: "Canonical, Ubuntu, 24.04, amd64 noble image",
        owner: CANONICAL,
        alias: None,
        architecture: "x86_64",
        image: "ubuntu:24.04",
        user: "ubuntu",
        root_device: "/dev/sda1",
        created: "2024-12-06T10:00:00.000Z",
    },
    Image {
        id: "ami-0b3d2e4f6a8c90004",
        name: "ubuntu/images/hvm-ssd-gp3/ubuntu-noble-24.04-arm64-server-20241206",
        description: "Canonical, Ubuntu, 24.04, arm64 noble image",
        owner: CANONICAL,
        alias: None,
        architecture: "arm64",
        image: "ubuntu:24.04",
        user: "ubuntu",
        root_device: "/dev/sda1",
        created: "2024-12-06T10:00:00.000Z",
    },
    Image {
        id: "ami-0c4e3f5a7b9d10005",
        name: "ubuntu/images/hvm-ssd/ubuntu-jammy-22.04-amd64-server-20241206",
        description: "Canonical, Ubuntu, 22.04 LTS, amd64 jammy image",
        owner: CANONICAL,
        alias: None,
        architecture: "x86_64",
        image: "ubuntu:22.04",
        user: "ubuntu",
        root_device: "/dev/sda1",
        created: "2024-12-06T10:00:00.000Z",
    },
    Image {
        id: "ami-0c4e3f5a7b9d10006",
        name: "ubuntu/images/hvm-ssd/ubuntu-jammy-22.04-arm64-server-20241206",
        description: "Canonical, Ubuntu, 22.04 LTS, arm64 jammy image",
        owner: CANONICAL,
        alias: None,
        architecture: "arm64",
        image: "ubuntu:22.04",
        user: "ubuntu",
        root_device: "/dev/sda1",
        created: "2024-12-06T10:00:00.000Z",
    },
    Image {
        id: "ami-0d5f4a6b8c0e20007",
        name: "debian-12-amd64-20241201-1949",
        description: "Debian 12 (20241201-1949)",
        owner: DEBIAN,
        alias: None,
        architecture: "x86_64",
        image: "debian:12",
        user: "admin",
        root_device: "/dev/xvda",
        created: "2024-12-01T19:49:00.000Z",
    },
    Image {
        id: "ami-0d5f4a6b8c0e20008",
        name: "debian-12-arm64-20241201-1949",
        description: "Debian 12 (20241201-1949)",
        owner: DEBIAN,
        alias: None,
        architecture: "arm64",
        image: "debian:12",
        user: "admin",
        root_device: "/dev/xvda",
        created: "2024-12-01T19:49:00.000Z",
    },
];

pub fn by_id(id: &str) -> Option<&'static Image> {
    IMAGES.iter().find(|i| i.id == id)
}

/// The root volume's size every image starts with, in GiB.
pub const ROOT_SIZE: u64 = 8;

/// The snapshot an image's root volume is made from.
pub fn snapshot_id(image: &Image) -> String {
    format!("snap-{}", &image.id[4..])
}

/// An image as `DescribeImages` shows it.
pub fn show(image: &Image) -> Value {
    json!({
        "imageId": image.id,
        "imageLocation": format!("{}/{}", image.alias.unwrap_or(image.owner), image.name),
        "imageState": "available",
        "imageOwnerId": image.owner,
        "creationDate": image.created,
        "isPublic": true,
        "architecture": image.architecture,
        "imageType": "machine",
        "platformDetails": "Linux/UNIX",
        "usageOperation": "RunInstances",
        "imageOwnerAlias": image.alias,
        "name": image.name,
        "description": image.description,
        "rootDeviceType": "ebs",
        "rootDeviceName": image.root_device,
        "blockDeviceMapping": [{
            "deviceName": image.root_device,
            "ebs": {
                "deleteOnTermination": true,
                "snapshotId": snapshot_id(image),
                "volumeSize": ROOT_SIZE,
                "volumeType": "gp3",
                "encrypted": false,
            },
        }],
        "virtualizationType": "hvm",
        "hypervisor": "xen",
        "enaSupport": true,
        "sriovNetSupport": "simple",
        "bootMode": "uefi-preferred",
        "imdsSupport": "v2.0",
        "tagSet": [],
    })
}

pub fn describe(ctx: &Ctx) -> Result<Value, Fault> {
    let ids = ctx.fields.values("ImageId");
    if let Some(missing) = ids.iter().find(|id| by_id(id).is_none()) {
        return Err(Fault::bad_request(
            "InvalidAMIID.NotFound",
            format!("The image id '[{missing}]' does not exist"),
        ));
    }
    let owners = ctx.fields.values("Owner");
    let filters = ctx.fields.filters();
    let aliases = [
        ("owner-alias", "imageOwnerAlias"),
        ("owner-id", "imageOwnerId"),
        ("state", "imageState"),
        (
            "block-device-mapping.volume-type",
            "blockDeviceMapping.ebs.volumeType",
        ),
        (
            "block-device-mapping.volume-size",
            "blockDeviceMapping.ebs.volumeSize",
        ),
        (
            "block-device-mapping.snapshot-id",
            "blockDeviceMapping.ebs.snapshotId",
        ),
        (
            "block-device-mapping.device-name",
            "blockDeviceMapping.deviceName",
        ),
        ("is-public", "isPublic"),
    ];
    let found: Vec<Value> = IMAGES
        .iter()
        .filter(|i| ids.is_empty() || ids.iter().any(|id| id == i.id))
        .filter(|i| {
            owners.is_empty()
                || owners
                    .iter()
                    .any(|o| o == i.owner || Some(o.as_str()) == i.alias)
        })
        .map(show)
        .filter(|i| matches(i, &filters, &aliases))
        .collect();
    let (page, next) = page(ctx, found)?;
    Ok(json!({ "imagesSet": page, "nextToken": next }))
}

/// The AMI a public SSM parameter names, as AWS publishes them:
/// `/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-x86_64`.
pub fn public_parameter(name: &str) -> Option<&'static str> {
    let arch = |amd: &str| {
        if amd.contains("arm64") {
            "arm64"
        } else {
            "x86_64"
        }
    };
    let pick = |prefix: &str, architecture: &str| {
        IMAGES
            .iter()
            .find(|i| i.name.starts_with(prefix) && i.architecture == architecture)
            .map(|i| i.id)
    };
    if let Some(rest) = name.strip_prefix("/aws/service/ami-amazon-linux-latest/") {
        return rest
            .starts_with("al2023-ami-")
            .then(|| pick("al2023-ami-", arch(rest)))
            .flatten();
    }
    if let Some(rest) = name.strip_prefix("/aws/service/canonical/ubuntu/server/") {
        let release = rest.split('/').next()?;
        let codename = match release {
            "24.04" | "noble" => "ubuntu-noble",
            "22.04" | "jammy" => "ubuntu-jammy",
            _ => return None,
        };
        let image = IMAGES
            .iter()
            .find(|i| i.name.contains(codename) && i.architecture == arch(rest))?;
        return rest.ends_with("/ami-id").then_some(image.id);
    }
    if let Some(rest) = name.strip_prefix("/aws/service/debian/release/") {
        let (release, kind) = rest.split_once("/latest/")?;
        return (release == "12" || release == "bookworm")
            .then(|| {
                pick(
                    "debian-12-",
                    if kind == "arm64" { "arm64" } else { "x86_64" },
                )
            })
            .flatten();
    }
    None
}

/// Every public parameter there is, for `GetParametersByPath`.
pub const PUBLIC_PARAMETERS: &[&str] = &[
    "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-x86_64",
    "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-arm64",
    "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-6.1-x86_64",
    "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-6.1-arm64",
    "/aws/service/canonical/ubuntu/server/24.04/stable/current/amd64/hvm/ebs-gp3/ami-id",
    "/aws/service/canonical/ubuntu/server/24.04/stable/current/arm64/hvm/ebs-gp3/ami-id",
    "/aws/service/canonical/ubuntu/server/22.04/stable/current/amd64/hvm/ebs-gp2/ami-id",
    "/aws/service/canonical/ubuntu/server/22.04/stable/current/arm64/hvm/ebs-gp2/ami-id",
    "/aws/service/debian/release/12/latest/amd64",
    "/aws/service/debian/release/12/latest/arm64",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_images_by_their_public_parameters() {
        for name in PUBLIC_PARAMETERS {
            assert!(public_parameter(name).is_some(), "{name}");
        }
        assert_eq!(
            public_parameter(
                "/aws/service/ami-amazon-linux-latest/al2023-ami-kernel-default-arm64"
            ),
            Some("ami-0a2c1f3e5d7b90002")
        );
        assert_eq!(
            public_parameter(
                "/aws/service/canonical/ubuntu/server/24.04/stable/current/amd64/hvm/ebs-gp3/ami-id"
            ),
            Some("ami-0b3d2e4f6a8c90003")
        );
        assert_eq!(public_parameter("/aws/service/other"), None);
        // IDs are unique, and the shapes are AWS's.
        for image in IMAGES {
            assert_eq!(IMAGES.iter().filter(|i| i.id == image.id).count(), 1);
            assert_eq!(image.id.len(), 21);
            assert!(snapshot_id(image).starts_with("snap-"));
        }
    }
}
