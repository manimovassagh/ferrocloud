//! How EC2 writes its replies: a `<ActionResponse>` with the request ID
//! and the result's fields straight inside, lists as `<item>`s.
//!
//! Resources are kept as JSON in EC2's own shape (`vpcId`, `tagSet`…), so
//! one writer serves every reply. Fields whose names start with `_` are
//! ferrocloud's own and never written.

use serde_json::Value;

use crate::protocol::{Protocol, Reply, xml_escape};

pub const NAMESPACE: &str = "http://ec2.amazonaws.com/doc/2016-11-15/";

/// The reply to `action`, with `result`'s fields inside it.
pub fn reply(action: &str, result: &Value, request_id: &str) -> Reply {
    let mut body = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<{action}Response xmlns=\"{NAMESPACE}\">\
         <requestId>{request_id}</requestId>"
    );
    if let Value::Object(fields) = result {
        for (name, value) in fields {
            write_field(&mut body, name, value);
        }
    }
    body.push_str(&format!("</{action}Response>"));
    Reply::ok(Protocol::Ec2, body)
}

/// One field, as `<name>…</name>`; nothing for one that's null or ours.
fn write_field(out: &mut String, name: &str, value: &Value) {
    if name.starts_with('_') || value.is_null() {
        return;
    }
    out.push('<');
    out.push_str(name);
    out.push('>');
    write_value(out, value);
    out.push_str("</");
    out.push_str(name);
    out.push('>');
}

fn write_value(out: &mut String, value: &Value) {
    match value {
        Value::Null => {}
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => out.push_str(&xml_escape(s)),
        Value::Array(items) => {
            for item in items {
                write_field(out, "item", item);
            }
        }
        Value::Object(fields) => {
            for (name, value) in fields {
                write_field(out, name, value);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn writes_fields_lists_and_skips_ours() {
        let reply = reply(
            "DescribeVpcs",
            &json!({"vpcSet": [{"vpcId": "vpc-1", "isDefault": true, "_attributes": {"a": 1},
                                 "tagSet": [{"key": "Name", "value": "a&b"}], "gone": null}],
                    "nextToken": null}),
            "id-1",
        );
        let body = std::str::from_utf8(&reply.body).unwrap();
        assert!(body.ends_with(
            "<DescribeVpcsResponse xmlns=\"http://ec2.amazonaws.com/doc/2016-11-15/\">\
             <requestId>id-1</requestId><vpcSet><item><vpcId>vpc-1</vpcId><isDefault>true</isDefault>\
             <tagSet><item><key>Name</key><value>a&amp;b</value></item></tagSet></item></vpcSet>\
             </DescribeVpcsResponse>"
        ));
    }
}
