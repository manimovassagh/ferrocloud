//! `Filter.N` matched against resources kept in EC2's shape, the way EC2
//! does: filters must all match, any of a filter's values may, and values
//! may hold `*` and `?`.
//!
//! A filter's name finds its field: `vpc-id` is `vpcId`, a part names a
//! list too (`attachment.vpc-id` is `attachmentSet[].vpcId`), and `tag:Name`,
//! `tag-key` and `tag-value` read `tagSet`. Where EC2's name differs from
//! the field's, the operation passes an alias.

use serde_json::Value;

use super::input::Filter;

/// Whether `resource` passes every filter. `aliases` maps a filter's name
/// to the field it reads, where the names differ.
pub fn matches(resource: &Value, filters: &[Filter], aliases: &[(&str, &str)]) -> bool {
    filters.iter().all(|filter| {
        let found = found(resource, &filter.name, aliases);
        filter
            .values
            .iter()
            .any(|wanted| found.iter().any(|value| glob(wanted, value)))
    })
}

/// The values a filter's name reads in a resource.
fn found(resource: &Value, name: &str, aliases: &[(&str, &str)]) -> Vec<String> {
    let tags = || resource["tagSet"].as_array().cloned().unwrap_or_default();
    if let Some(key) = name.strip_prefix("tag:") {
        return tags()
            .iter()
            .filter(|tag| tag["key"] == key)
            .filter_map(|tag| tag["value"].as_str().map(str::to_owned))
            .collect();
    }
    match name {
        "tag-key" => return strings(tags().iter().map(|t| &t["key"])),
        "tag-value" => return strings(tags().iter().map(|t| &t["value"])),
        _ => {}
    }
    let path = aliases
        .iter()
        .find(|(alias, _)| *alias == name)
        .map(|(_, path)| (*path).to_owned())
        .unwrap_or_else(|| name.to_owned());
    let mut values = vec![resource];
    for part in path.split('.') {
        let key = camel(part);
        values = values
            .into_iter()
            .filter_map(|v| v.get(&key).or_else(|| v.get(format!("{key}Set"))))
            .flat_map(|v| match v {
                Value::Array(items) => items.iter().collect(),
                other => vec![other],
            })
            .collect();
    }
    strings(values.into_iter())
}

fn strings<'a>(values: impl Iterator<Item = &'a Value>) -> Vec<String> {
    values
        .filter_map(|v| match v {
            Value::String(s) => Some(s.clone()),
            Value::Bool(b) => Some(b.to_string()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .collect()
}

/// `vpc-id` as `vpcId`; a name with no dashes stays as it is.
fn camel(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper = false;
    for c in name.chars() {
        if c == '-' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// Whether `text` matches `pattern`, where `*` is any run of characters
/// and `?` any one.
pub fn glob(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut pi, mut ti) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ti));
            pi += 1;
        } else if let Some((sp, st)) = star {
            pi = sp + 1;
            ti = st + 1;
            star = Some((sp, st + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn filter(name: &str, values: &[&str]) -> Filter {
        Filter {
            name: name.into(),
            values: values.iter().map(|v| (*v).to_owned()).collect(),
        }
    }

    #[test]
    fn matches_fields_lists_and_tags() {
        let igw = json!({
            "internetGatewayId": "igw-1",
            "attachmentSet": [{"vpcId": "vpc-1", "state": "available"}],
            "tagSet": [{"key": "Name", "value": "main-gw"}],
            "isDefault": true,
        });
        let yes = |filters: &[Filter]| matches(&igw, filters, &[("default", "isDefault")]);
        assert!(yes(&[filter("attachment.vpc-id", &["vpc-2", "vpc-1"])]));
        assert!(!yes(&[filter("attachment.vpc-id", &["vpc-2"])]));
        assert!(yes(&[filter("tag:Name", &["main-*"])]));
        assert!(yes(&[
            filter("tag-key", &["Name"]),
            filter("internet-gateway-id", &["igw-1"])
        ]));
        assert!(!yes(&[
            filter("tag:Name", &["main-gw"]),
            filter("tag-value", &["other"])
        ]));
        assert!(yes(&[filter("default", &["true"])]));
        assert!(yes(&[filter("isDefault", &["true"])]));
        assert!(!yes(&[filter("no-such-field", &["x"])]));
    }

    #[test]
    fn globs() {
        assert!(glob(
            "al2023-ami-*-x86_64",
            "al2023-ami-2023.6-kernel-6.1-x86_64"
        ));
        assert!(glob("a?c", "abc"));
        assert!(glob("*", ""));
        assert!(!glob("a*b", "acd"));
        assert!(glob("a*b*c", "aXbYbZc"));
    }
}
