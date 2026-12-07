//! `DescribeDBEngineVersions`: the engines and versions ferrocloud runs.

use super::{Ctx, checks, xml};
use crate::databases::Kind;
use crate::protocol::Fault;
use crate::query::element;

pub fn describe(ctx: &Ctx) -> Result<String, Fault> {
    let p = &ctx.params;
    let engine = p.get("Engine").filter(|e| !e.is_empty());
    let asked = p.get("EngineVersion").filter(|v| !v.is_empty());
    let family = p.get("DBParameterGroupFamily").filter(|f| !f.is_empty());
    let default_only = checks::flag(p.get("DefaultOnly")) == Some(true);
    let mut items = String::new();
    for kind in Kind::ALL {
        if engine.is_some_and(|e| e != kind.name()) {
            continue;
        }
        let releases = kind.releases();
        for (i, release) in releases.iter().enumerate() {
            let version = match asked {
                Some(asked) => match kind.release(Some(asked)) {
                    Some((version, found)) if found == *release => version,
                    _ => continue,
                },
                None => release.version.to_owned(),
            };
            if default_only && *release != kind.default_release() && asked.is_none() {
                continue;
            }
            let this_family = xml::family(kind, &version);
            if family.is_some_and(|f| f != this_family) {
                continue;
            }
            let targets: String = releases[i + 1..]
                .iter()
                .map(|newer| {
                    format!(
                        "<UpgradeTarget>{}{}{}{}</UpgradeTarget>",
                        element("Engine", kind.name()),
                        element("EngineVersion", newer.version),
                        element("AutoUpgrade", "false"),
                        element("IsMajorVersionUpgrade", "true")
                    )
                })
                .collect();
            items += &format!(
                "<DBEngineVersion>{}{}{}{}{}{}<ValidUpgradeTarget>{targets}</ValidUpgradeTarget>{}{}{}</DBEngineVersion>",
                element("Engine", kind.name()),
                element("EngineVersion", &version),
                element("DBParameterGroupFamily", &this_family),
                element("DBEngineDescription", kind.title()),
                element(
                    "DBEngineVersionDescription",
                    &format!("{} {version}", kind.title())
                ),
                element("Status", "available"),
                element("SupportsLogExportsToCloudwatchLogs", "false"),
                element("SupportsReadReplica", "false"),
                element("SupportsParallelQuery", "false"),
            );
        }
    }
    Ok(format!("<DBEngineVersions>{items}</DBEngineVersions>"))
}
