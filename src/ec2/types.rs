//! Instance types: the common families, each with the vCPUs and memory an
//! instance of it really gets (its container's limits).

use serde_json::{Value, json};

use super::filters::matches;
use super::{Ctx, page, zones};
use crate::protocol::Fault;

/// One instance type.
pub struct Type {
    pub name: &'static str,
    pub vcpus: u32,
    pub memory_mb: u64,
    pub architecture: &'static str,
}

const fn t(name: &'static str, vcpus: u32, memory_mb: u64, architecture: &'static str) -> Type {
    Type {
        name,
        vcpus,
        memory_mb,
        architecture,
    }
}

const X86: &str = "x86_64";
const ARM: &str = "arm64";

pub const TYPES: &[Type] = &[
    t("t2.nano", 1, 512, X86),
    t("t2.micro", 1, 1024, X86),
    t("t2.small", 1, 2048, X86),
    t("t2.medium", 2, 4096, X86),
    t("t2.large", 2, 8192, X86),
    t("t3.nano", 2, 512, X86),
    t("t3.micro", 2, 1024, X86),
    t("t3.small", 2, 2048, X86),
    t("t3.medium", 2, 4096, X86),
    t("t3.large", 2, 8192, X86),
    t("t3.xlarge", 4, 16384, X86),
    t("t3a.nano", 2, 512, X86),
    t("t3a.micro", 2, 1024, X86),
    t("t3a.small", 2, 2048, X86),
    t("t3a.medium", 2, 4096, X86),
    t("t3a.large", 2, 8192, X86),
    t("t4g.nano", 2, 512, ARM),
    t("t4g.micro", 2, 1024, ARM),
    t("t4g.small", 2, 2048, ARM),
    t("t4g.medium", 2, 4096, ARM),
    t("t4g.large", 2, 8192, ARM),
    t("m1.small", 1, 1740, X86),
    t("m5.large", 2, 8192, X86),
    t("m5.xlarge", 4, 16384, X86),
    t("m5.2xlarge", 8, 32768, X86),
    t("m6i.large", 2, 8192, X86),
    t("m6i.xlarge", 4, 16384, X86),
    t("m6g.large", 2, 8192, ARM),
    t("m7i.large", 2, 8192, X86),
    t("m7g.large", 2, 8192, ARM),
    t("c5.large", 2, 4096, X86),
    t("c5.xlarge", 4, 8192, X86),
    t("c6i.large", 2, 4096, X86),
    t("c7g.large", 2, 4096, ARM),
    t("r5.large", 2, 16384, X86),
    t("r6i.large", 2, 16384, X86),
];

pub fn by_name(name: &str) -> Option<&'static Type> {
    TYPES.iter().find(|t| t.name == name)
}

/// Whether instances of it earn CPU credits (the `t` families).
pub fn burstable(name: &str) -> bool {
    name.starts_with('t')
}

/// How it spends CPU credits by default: `t2` standard, the later ones
/// unlimited.
pub fn credits(name: &str) -> &'static str {
    if name.starts_with("t2.") {
        "standard"
    } else {
        "unlimited"
    }
}

fn show(t: &Type) -> Value {
    let threads = if t.architecture == ARM || t.vcpus == 1 {
        1
    } else {
        2
    };
    json!({
        "instanceType": t.name,
        "currentGeneration": !t.name.starts_with("m1.") && !t.name.starts_with("t2."),
        "freeTierEligible": matches!(t.name, "t2.micro" | "t3.micro"),
        "supportedUsageClasses": ["on-demand", "spot"],
        "supportedRootDeviceTypes": ["ebs"],
        "supportedVirtualizationTypes": ["hvm"],
        "bareMetal": false,
        "hypervisor": "nitro",
        "processorInfo": {"supportedArchitectures": [t.architecture], "sustainedClockSpeedInGhz": 3.1},
        "vCpuInfo": {
            "defaultVCpus": t.vcpus,
            "defaultCores": t.vcpus.div_ceil(threads),
            "defaultThreadsPerCore": threads,
        },
        "memoryInfo": {"sizeInMiB": t.memory_mb},
        "instanceStorageSupported": false,
        "ebsInfo": {"ebsOptimizedSupport": "default", "encryptionSupport": "supported", "nvmeSupport": "required"},
        "networkInfo": {
            "networkPerformance": "Up to 5 Gigabit",
            "maximumNetworkInterfaces": 3,
            "ipv4AddressesPerInterface": 6,
            "ipv6AddressesPerInterface": 6,
            "ipv6Supported": true,
            "enaSupport": "required",
        },
        "placementGroupInfo": {"supportedStrategies": ["partition", "spread"]},
        "hibernationSupported": false,
        "burstablePerformanceSupported": burstable(t.name),
        "dedicatedHostsSupported": false,
        "autoRecoverySupported": true,
        "supportedBootModes": ["legacy-bios", "uefi"],
    })
}

pub fn describe(ctx: &Ctx) -> Result<Value, Fault> {
    let names = ctx.fields.values("InstanceType");
    if let Some(missing) = names.iter().find(|n| by_name(n).is_none()) {
        return Err(Fault::bad_request(
            "InvalidInstanceType",
            format!("The following supplied instance types do not exist: [{missing}]"),
        ));
    }
    let filters = ctx.fields.filters();
    let aliases = [
        (
            "processor-info.supported-architecture",
            "processorInfo.supportedArchitectures",
        ),
        ("vcpu-info.default-vcpus", "vCpuInfo.defaultVCpus"),
        ("memory-info.size-in-mib", "memoryInfo.sizeInMiB"),
    ];
    let found: Vec<Value> = TYPES
        .iter()
        .filter(|t| names.is_empty() || names.iter().any(|n| n == t.name))
        .map(show)
        .filter(|t| matches(t, &filters, &aliases))
        .collect();
    let (page, next) = page(ctx, found)?;
    Ok(json!({ "instanceTypeSet": page, "nextToken": next }))
}

/// Which types each zone (or region) offers: all of them, everywhere.
pub fn describe_offerings(ctx: &Ctx) -> Result<Value, Fault> {
    let kind = ctx.fields.get("LocationType").unwrap_or("region");
    let locations: Vec<String> = match kind {
        "availability-zone" => zones::zones(&ctx.region)
            .into_iter()
            .map(|(n, _)| n)
            .collect(),
        "availability-zone-id" => zones::zones(&ctx.region)
            .into_iter()
            .map(|(_, id)| id)
            .collect(),
        _ => vec![ctx.region.clone()],
    };
    let filters = ctx.fields.filters();
    let offerings: Vec<Value> = locations
        .iter()
        .flat_map(|location| {
            TYPES.iter().map(move |t| {
                json!({"instanceType": t.name, "locationType": kind, "location": location})
            })
        })
        .filter(|o| matches(o, &filters, &[]))
        .collect();
    let (page, next) = page(ctx, offerings)?;
    Ok(json!({ "instanceTypeOfferingSet": page, "nextToken": next }))
}
