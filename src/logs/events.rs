//! Streams, and putting, reading and searching lines.

use serde_json::{Value, json};

use super::{Ctx, fault, group_name, invalid};
use crate::journal::pattern::Pattern;
use crate::journal::records::{self, Event, Place, Search, Stream};
use crate::json_input::Input;
use crate::protocol::Fault;

fn stream_name(input: &Input) -> Result<&str, Fault> {
    input.required("logStreamName", "InvalidParameterException")
}

pub fn create_stream(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    records::create_stream(
        ctx.db,
        &ctx.region,
        &group_name(input)?,
        stream_name(input)?,
        ctx.now,
    )
    .map_err(fault)?;
    Ok(json!({}))
}

pub fn delete_stream(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    records::delete_stream(
        ctx.db,
        &ctx.region,
        &group_name(input)?,
        stream_name(input)?,
    )
    .map_err(fault)?;
    Ok(json!({}))
}

fn described(ctx: &Ctx, group: &str, stream: &Stream) -> Value {
    let mut out = json!({
        "logStreamName": stream.name,
        "creationTime": stream.created,
        "arn": ctx.stream_arn(group, &stream.name),
        "storedBytes": stream.bytes,
    });
    for (field, value) in [
        ("firstEventTimestamp", stream.first_event),
        ("lastEventTimestamp", stream.last_event),
        ("lastIngestionTime", stream.last_ingestion),
    ] {
        if let Some(value) = value {
            out[field] = json!(value);
        }
    }
    out
}

pub fn describe_streams(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let group = group_name(input)?;
    let prefix = input.text("logStreamNamePrefix").unwrap_or_default();
    let by_time = input.text("orderBy") == Some("LastEventTime");
    if by_time && !prefix.is_empty() {
        return Err(invalid(
            "Cannot order by LastEventTime with a logStreamNamePrefix.",
        ));
    }
    let mut streams = records::streams(ctx.db, &ctx.region, &group, prefix).map_err(fault)?;
    if by_time {
        streams.sort_by_key(|s| (s.last_event.unwrap_or(0), s.name.clone()));
    }
    if input.flag("descending") == Some(true) {
        streams.reverse();
    }
    let limit = input.number("limit").unwrap_or(50).clamp(1, 50) as usize;
    let skip: usize = input
        .text("nextToken")
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
    let page: Vec<Value> = streams
        .iter()
        .skip(skip)
        .take(limit)
        .map(|s| described(ctx, &group, s))
        .collect();
    let mut out = json!({ "logStreams": page });
    if skip + limit < streams.len() {
        out["nextToken"] = json!((skip + limit).to_string());
    }
    Ok(out)
}

pub fn put(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let group = group_name(input)?;
    let stream = stream_name(input)?;
    let lines: Vec<(u64, String)> = input
        .objects("logEvents")
        .iter()
        .map(|event| {
            let at = event.get("timestamp").and_then(Value::as_u64);
            let message = event.get("message").and_then(Value::as_str);
            match (at, message) {
                (Some(at), Some(message)) => Ok((at, message.to_owned())),
                _ => Err(invalid("each log event needs a timestamp and a message")),
            }
        })
        .collect::<Result<_, _>>()?;
    if lines.is_empty() || lines.len() > 10_000 {
        return Err(invalid("logEvents takes 1 to 10000 events"));
    }
    let (rejected, data) =
        records::put(ctx.db, &ctx.region, &group, stream, &lines, ctx.now).map_err(fault)?;
    ctx.metrics.borrow_mut().extend(data);
    let mut out = json!({ "nextSequenceToken": format!("{:056}", ctx.now) });
    let mut info = serde_json::Map::new();
    if let Some(i) = rejected.too_new_from {
        info.insert("tooNewLogEventStartIndex".into(), json!(i));
    }
    if let Some(i) = rejected.too_old_until {
        info.insert("tooOldLogEventEndIndex".into(), json!(i));
    }
    if let Some(i) = rejected.expired_until {
        info.insert("expiredLogEventEndIndex".into(), json!(i));
    }
    if !info.is_empty() {
        out["rejectedLogEventsInfo"] = Value::Object(info);
    }
    Ok(out)
}

fn line(event: &Event) -> Value {
    json!({
        "timestamp": event.at,
        "message": event.message,
        "ingestionTime": event.ingested,
    })
}

pub fn get(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let group = group_name(input)?;
    let stream = stream_name(input)?;
    let token = input.text("nextToken");
    let from = match token {
        Some(t) => match t.split_once('/') {
            Some(("f", id)) => Place::After(id.parse().map_err(|_| bad_token())?),
            Some(("b", id)) => Place::Before(id.parse().map_err(|_| bad_token())?),
            _ => return Err(bad_token()),
        },
        None if input.flag("startFromHead") == Some(true) => Place::Head,
        None => Place::Tail,
    };
    let limit = input.number("limit").unwrap_or(10_000).clamp(1, 10_000) as usize;
    let span = (
        input.number("startTime").map(|t| t.max(0) as u64),
        input.number("endTime").map(|t| t.max(0) as u64),
    );
    let events =
        records::read(ctx.db, &ctx.region, &group, stream, span, from, limit).map_err(fault)?;
    let (forward, backward) = match (events.first(), events.last()) {
        (Some(first), Some(last)) => (format!("f/{}", last.id), format!("b/{}", first.id)),
        // Nothing more: the same place again, so a reader polling sees
        // what comes later.
        _ => match from {
            Place::After(id) => (format!("f/{id}"), format!("b/{}", id + 1)),
            Place::Before(id) => (format!("f/{}", id - 1), format!("b/{id}")),
            Place::Head | Place::Tail => ("f/0".to_owned(), "b/0".to_owned()),
        },
    };
    Ok(json!({
        "events": events.iter().map(line).collect::<Vec<_>>(),
        "nextForwardToken": forward,
        "nextBackwardToken": backward,
    }))
}

fn bad_token() -> Fault {
    invalid("The specified nextToken is invalid.")
}

pub fn filter(ctx: &Ctx, input: &Input) -> Result<Value, Fault> {
    let group = group_name(input)?;
    let pattern =
        Pattern::parse(input.text("filterPattern").unwrap_or_default()).map_err(invalid)?;
    let names = input.texts("logStreamNames");
    let prefix = input.text("logStreamNamePrefix");
    if !names.is_empty() && prefix.is_some() {
        return Err(invalid(
            "logStreamNames and logStreamNamePrefix can't be used together",
        ));
    }
    let after = match input.text("nextToken") {
        Some(token) => {
            let (at, id) = token.split_once('/').ok_or_else(bad_token)?;
            Some((
                at.parse().map_err(|_| bad_token())?,
                id.parse().map_err(|_| bad_token())?,
            ))
        }
        None => None,
    };
    let search = Search {
        streams: (!names.is_empty()).then_some(names.as_slice()),
        stream_prefix: prefix,
        start: input.number("startTime").map(|t| t.max(0) as u64),
        end: input.number("endTime").map(|t| t.max(0) as u64),
        after,
        limit: input.number("limit").unwrap_or(10_000).clamp(1, 10_000) as usize,
    };
    let (found, more) =
        records::search(ctx.db, &ctx.region, &group, &pattern, &search).map_err(fault)?;
    let streams =
        records::streams(ctx.db, &ctx.region, &group, prefix.unwrap_or_default()).map_err(fault)?;
    let searched: Vec<Value> = streams
        .iter()
        .filter(|s| names.is_empty() || names.contains(&s.name))
        .map(|s| json!({ "logStreamName": s.name, "searchedCompletely": !more }))
        .collect();
    let mut out = json!({
        "events": found.iter().map(|e| json!({
            "logStreamName": e.stream,
            "timestamp": e.at,
            "message": e.message,
            "ingestionTime": e.ingested,
            "eventId": format!("{:056}", e.id),
        })).collect::<Vec<_>>(),
        "searchedLogStreams": searched,
    });
    if more && let Some(last) = found.last() {
        out["nextToken"] = json!(format!("{}/{}", last.at, last.id));
    }
    Ok(out)
}
