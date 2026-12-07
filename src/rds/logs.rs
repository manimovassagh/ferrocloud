//! The server's log as RDS gives it: one file, `DescribeDBLogFiles`, and
//! its last lines with `DownloadDBLogFilePortion`. Read from the
//! container's output, each line after the time it was written.

use super::{Ctx, checks, instances, invalid};
use crate::databases::{Kind, Runner};
use crate::protocol::Fault;
use crate::query::element;

/// The most lines a portion gives, as RDS gives at most 1 MB.
const MOST_LINES: u32 = 10_000;

/// The one log file, named as RDS names the engine's error log.
fn file_name(engine: &str) -> &'static str {
    match Kind::of(engine) {
        Some(Kind::Postgres) | None => "error/postgresql.log",
        Some(_) => "error/mysql-error.log",
    }
}

/// The container's last `lines` lines; nothing when it's not there.
async fn read(ctx: &Ctx<'_>, id: &str, lines: u32) -> String {
    ctx.runner
        .engine
        .logs(&Runner::container(id), lines)
        .await
        .unwrap_or_default()
}

pub async fn describe(ctx: &Ctx<'_>) -> Result<String, Fault> {
    let db = instances::found(ctx, ctx.params.required("DBInstanceIdentifier")?)?;
    let name = file_name(&db.engine);
    if ctx
        .params
        .get("FilenameContains")
        .is_some_and(|f| !f.is_empty() && !name.contains(f))
    {
        return Ok("<DescribeDBLogFiles></DescribeDBLogFiles>".to_owned());
    }
    let text = read(ctx, &db.id, MOST_LINES).await;
    Ok(format!(
        "<DescribeDBLogFiles><DescribeDBLogFilesDetails>{}{}{}</DescribeDBLogFilesDetails></DescribeDBLogFiles>",
        element("LogFileName", name),
        element("LastWritten", &crate::clock::now_millis().to_string()),
        element("Size", &text.len().to_string()),
    ))
}

pub async fn download(ctx: &Ctx<'_>) -> Result<String, Fault> {
    let p = &ctx.params;
    let db = instances::found(ctx, p.required("DBInstanceIdentifier")?)?;
    let asked = p.required("LogFileName")?;
    if asked != file_name(&db.engine) {
        return Err(Fault::new(
            404,
            "DBLogFileNotFoundFault",
            format!("DBLogFile {asked} not found"),
        ));
    }
    let lines =
        checks::number("NumberOfLines", p.get("NumberOfLines"))?.unwrap_or(i64::from(MOST_LINES));
    let lines = u32::try_from(lines)
        .ok()
        .filter(|n| (1..=MOST_LINES).contains(n))
        .ok_or_else(|| invalid(format!("NumberOfLines must be 1 to {MOST_LINES}")))?;
    let text = read(ctx, &db.id, lines).await;
    Ok(format!(
        "{}{}{}",
        element("LogFileData", &text),
        element("Marker", "0"),
        element("AdditionalDataPending", "false"),
    ))
}
