//! EC2's request fields: lists numbered from 1 with no `member`
//! (`VpcId.1`, `Filter.1.Value.2`, `IpPermissions.1.IpRanges.1.CidrIp`),
//! filters, and the tags to put on what's created.

use crate::protocol::Fault;
use crate::route::parse_pairs;
use crate::service::Call;

/// A request's fields, or the fields of one item in a list.
#[derive(Debug, Clone, Default)]
pub struct Fields(Vec<(String, String)>);

/// One `Filter.N`: its name and the values any of which may match.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub name: String,
    pub values: Vec<String>,
}

impl Fields {
    pub fn of(call: &Call) -> Self {
        let mut fields = Self::parse(&String::from_utf8_lossy(&call.body));
        fields.0.extend(call.query.iter().cloned());
        fields
    }

    pub fn parse(form: &str) -> Self {
        Self(parse_pairs(form))
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// A field the operation can't do without.
    pub fn required(&self, name: &str) -> Result<&str, Fault> {
        self.get(name).filter(|v| !v.is_empty()).ok_or_else(|| {
            Fault::bad_request(
                "MissingParameter",
                format!("The request must contain the parameter {name}"),
            )
        })
    }

    /// A true or false field: `true` only when sent as `true`.
    pub fn flag(&self, name: &str) -> Option<bool> {
        self.get(name).map(|v| v.eq_ignore_ascii_case("true"))
    }

    /// A whole number, checked.
    pub fn number(&self, name: &str) -> Result<Option<i64>, Fault> {
        self.get(name)
            .map(|v| {
                v.parse().map_err(|_| {
                    Fault::bad_request(
                        "InvalidParameterValue",
                        format!("Value ({v}) for parameter {name} is invalid"),
                    )
                })
            })
            .transpose()
    }

    /// The items of the list `prefix`: `prefix.1.…`, `prefix.2.…`, in
    /// order, each with the fields after its number.
    pub fn list(&self, prefix: &str) -> Vec<Fields> {
        let start = format!("{prefix}.");
        let mut items: Vec<(u32, Fields)> = Vec::new();
        for (key, value) in &self.0 {
            let Some(rest) = key.strip_prefix(&start) else {
                continue;
            };
            let (index, field) = rest.split_once('.').unwrap_or((rest, ""));
            let Ok(index) = index.parse::<u32>() else {
                continue;
            };
            let pair = (field.to_owned(), value.clone());
            match items.iter_mut().find(|(i, _)| *i == index) {
                Some((_, fields)) => fields.0.push(pair),
                None => items.push((index, Fields(vec![pair]))),
            }
        }
        items.sort_by_key(|(i, _)| *i);
        items.into_iter().map(|(_, fields)| fields).collect()
    }

    /// The fields under `prefix.`, for a structure that isn't a list:
    /// `SecurityGroupRule.IpProtocol` is `sub("SecurityGroupRule")`'s
    /// `IpProtocol`.
    pub fn sub(&self, prefix: &str) -> Fields {
        let start = format!("{prefix}.");
        Fields(
            self.0
                .iter()
                .filter_map(|(k, v)| Some((k.strip_prefix(&start)?.to_owned(), v.clone())))
                .collect(),
        )
    }

    /// A list of plain values: `VpcId.1`, `VpcId.2`…
    pub fn values(&self, prefix: &str) -> Vec<String> {
        self.list(prefix)
            .into_iter()
            .filter_map(|item| item.get("").map(str::to_owned))
            .collect()
    }

    /// The `Filter.N.Name` and `Filter.N.Value.M` sent.
    pub fn filters(&self) -> Vec<Filter> {
        self.list("Filter")
            .into_iter()
            .filter_map(|item| {
                Some(Filter {
                    name: item.get("Name")?.to_owned(),
                    values: item.values("Value"),
                })
            })
            .collect()
    }

    /// `Tag.N.Key` and `Tag.N.Value`, as `CreateTags` sends them.
    pub fn tags(&self, prefix: &str) -> Vec<(String, String)> {
        self.list(prefix)
            .into_iter()
            .filter_map(|item| {
                Some((
                    item.get("Key")?.to_owned(),
                    item.get("Value").unwrap_or_default().to_owned(),
                ))
            })
            .collect()
    }

    /// The tags to put on a new resource of `kind` (`vpc`, `subnet`…),
    /// from `TagSpecification.N`.
    pub fn tags_for(&self, kind: &str) -> Vec<(String, String)> {
        self.list("TagSpecification")
            .into_iter()
            .filter(|spec| spec.get("ResourceType") == Some(kind))
            .flat_map(|spec| spec.tags("Tag"))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_numbered_lists() {
        let f = Fields::parse(
            "Action=DescribeVpcs&VpcId.2=vpc-b&VpcId.1=vpc-a\
             &Filter.1.Name=tag%3AName&Filter.1.Value.1=web&Filter.1.Value.2=api\
             &Filter.2.Name=state&Filter.2.Value.1=available\
             &IpPermissions.1.IpProtocol=tcp&IpPermissions.1.IpRanges.1.CidrIp=0.0.0.0%2F0\
             &TagSpecification.1.ResourceType=vpc&TagSpecification.1.Tag.1.Key=Name\
             &TagSpecification.1.Tag.1.Value=main&MaxResults=5&DryRun=false",
        );
        assert_eq!(f.values("VpcId"), ["vpc-a", "vpc-b"]);
        assert_eq!(
            f.filters(),
            [
                Filter {
                    name: "tag:Name".into(),
                    values: vec!["web".into(), "api".into()]
                },
                Filter {
                    name: "state".into(),
                    values: vec!["available".into()]
                }
            ]
        );
        let permission = &f.list("IpPermissions")[0];
        assert_eq!(permission.get("IpProtocol"), Some("tcp"));
        assert_eq!(
            permission.list("IpRanges")[0].get("CidrIp"),
            Some("0.0.0.0/0")
        );
        assert_eq!(f.tags_for("vpc"), [("Name".into(), "main".into())]);
        assert!(f.tags_for("subnet").is_empty());
        assert_eq!(f.number("MaxResults").unwrap(), Some(5));
        assert_eq!(f.flag("DryRun"), Some(false));
        assert_eq!(f.required("Nope").unwrap_err().code, "MissingParameter");
    }
}
