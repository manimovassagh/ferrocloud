//! Which operation a request is, from its method and path, as Lambda's
//! REST API has them, with the names in the path.

use hyper::Method;

use crate::route::percent_decode;

/// (method, path with `{}` for a name, operation).
const ROUTES: &[(&str, &str, &str)] = &[
    ("GET", "2015-03-31/functions", "ListFunctions"),
    ("POST", "2015-03-31/functions", "CreateFunction"),
    ("GET", "2015-03-31/functions/{}", "GetFunction"),
    ("DELETE", "2015-03-31/functions/{}", "DeleteFunction"),
    (
        "GET",
        "2015-03-31/functions/{}/configuration",
        "GetFunctionConfiguration",
    ),
    (
        "PUT",
        "2015-03-31/functions/{}/configuration",
        "UpdateFunctionConfiguration",
    ),
    ("PUT", "2015-03-31/functions/{}/code", "UpdateFunctionCode"),
    ("POST", "2015-03-31/functions/{}/invocations", "Invoke"),
    (
        "POST",
        "2014-11-13/functions/{}/invoke-async",
        "InvokeAsync",
    ),
    ("POST", "2015-03-31/functions/{}/versions", "PublishVersion"),
    (
        "GET",
        "2015-03-31/functions/{}/versions",
        "ListVersionsByFunction",
    ),
    ("POST", "2015-03-31/functions/{}/aliases", "CreateAlias"),
    ("GET", "2015-03-31/functions/{}/aliases", "ListAliases"),
    ("GET", "2015-03-31/functions/{}/aliases/{}", "GetAlias"),
    ("PUT", "2015-03-31/functions/{}/aliases/{}", "UpdateAlias"),
    (
        "DELETE",
        "2015-03-31/functions/{}/aliases/{}",
        "DeleteAlias",
    ),
    ("POST", "2015-03-31/functions/{}/policy", "AddPermission"),
    ("GET", "2015-03-31/functions/{}/policy", "GetPolicy"),
    (
        "DELETE",
        "2015-03-31/functions/{}/policy/{}",
        "RemovePermission",
    ),
    (
        "PUT",
        "2017-10-31/functions/{}/concurrency",
        "PutFunctionConcurrency",
    ),
    (
        "GET",
        "2019-09-30/functions/{}/concurrency",
        "GetFunctionConcurrency",
    ),
    (
        "DELETE",
        "2017-10-31/functions/{}/concurrency",
        "DeleteFunctionConcurrency",
    ),
    (
        "GET",
        "2020-06-30/functions/{}/code-signing-config",
        "GetFunctionCodeSigningConfig",
    ),
    (
        "GET",
        "2021-07-20/functions/{}/runtime-management-config",
        "GetRuntimeManagementConfig",
    ),
    (
        "GET",
        "2019-09-30/functions/{}/provisioned-concurrency",
        "ListProvisionedConcurrencyConfigs",
    ),
    (
        "PUT",
        "2019-09-25/functions/{}/event-invoke-config",
        "PutFunctionEventInvokeConfig",
    ),
    (
        "POST",
        "2019-09-25/functions/{}/event-invoke-config",
        "UpdateFunctionEventInvokeConfig",
    ),
    (
        "GET",
        "2019-09-25/functions/{}/event-invoke-config",
        "GetFunctionEventInvokeConfig",
    ),
    (
        "DELETE",
        "2019-09-25/functions/{}/event-invoke-config",
        "DeleteFunctionEventInvokeConfig",
    ),
    (
        "GET",
        "2019-09-25/functions/{}/event-invoke-config/list",
        "ListFunctionEventInvokeConfigs",
    ),
    (
        "POST",
        "2021-10-31/functions/{}/url",
        "CreateFunctionUrlConfig",
    ),
    ("GET", "2021-10-31/functions/{}/url", "GetFunctionUrlConfig"),
    (
        "PUT",
        "2021-10-31/functions/{}/url",
        "UpdateFunctionUrlConfig",
    ),
    (
        "DELETE",
        "2021-10-31/functions/{}/url",
        "DeleteFunctionUrlConfig",
    ),
    (
        "GET",
        "2021-10-31/functions/{}/urls",
        "ListFunctionUrlConfigs",
    ),
    ("POST", "2017-03-31/tags/{}", "TagResource"),
    ("DELETE", "2017-03-31/tags/{}", "UntagResource"),
    ("GET", "2017-03-31/tags/{}", "ListTags"),
    ("GET", "2016-08-19/account-settings", "GetAccountSettings"),
    ("GET", "2018-10-31/layers", "ListLayers"),
    (
        "POST",
        "2018-10-31/layers/{}/versions",
        "PublishLayerVersion",
    ),
    ("GET", "2018-10-31/layers/{}/versions", "ListLayerVersions"),
    ("GET", "2018-10-31/layers/{}/versions/{}", "GetLayerVersion"),
    (
        "DELETE",
        "2018-10-31/layers/{}/versions/{}",
        "DeleteLayerVersion",
    ),
    (
        "GET",
        "2015-03-31/event-source-mappings",
        "ListEventSourceMappings",
    ),
];

/// The operation, and the names in the path, decoded.
pub fn route(
    method: &Method,
    path: &str,
    query: &[(String, String)],
) -> Option<(&'static str, Vec<String>)> {
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    for (want_method, pattern, operation) in ROUTES {
        if method.as_str() != *want_method {
            continue;
        }
        let want: Vec<&str> = pattern.split('/').collect();
        if want.len() != parts.len() {
            continue;
        }
        let mut names = Vec::new();
        let fits = want.iter().zip(&parts).all(|(w, p)| {
            if *w == "{}" {
                names.push(percent_decode(&p.replace('+', "%2B")));
                !p.is_empty()
            } else {
                w == p
            }
        });
        if fits {
            let has = |key: &str| query.iter().any(|(k, _)| k == key);
            // Two operations share these paths, told apart by the query.
            let operation = match *operation {
                "ListLayers" if has("find") => "GetLayerVersionByArn",
                "ListProvisionedConcurrencyConfigs" if !has("List") => {
                    "GetProvisionedConcurrencyConfig"
                }
                other => other,
            };
            return Some((operation, names));
        }
    }
    None
}

/// A function's name and qualifier from what a request names it by: a
/// name, `name:qualifier`, an ARN, or `account:function:name`.
pub fn function_name(text: &str) -> (String, Option<String>) {
    let rest = match text.split_once(":function:") {
        Some((_, rest)) => rest,
        None => text,
    };
    match rest.split_once(':') {
        Some((name, qualifier)) => (name.to_owned(), Some(qualifier.to_owned())),
        None => (rest.to_owned(), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_by_method_and_path() {
        let r = |m: Method, p: &str| route(&m, p, &[]);
        assert_eq!(
            r(Method::GET, "/2015-03-31/functions/"),
            Some(("ListFunctions", vec![]))
        );
        assert_eq!(
            r(Method::POST, "/2015-03-31/functions/hello/invocations"),
            Some(("Invoke", vec!["hello".to_owned()]))
        );
        assert_eq!(
            r(
                Method::GET,
                "/2017-03-31/tags/arn%3Aaws%3Alambda%3Aus-east-1%3A0%3Afunction%3Af"
            ),
            Some((
                "ListTags",
                vec!["arn:aws:lambda:us-east-1:0:function:f".to_owned()]
            ))
        );
        assert_eq!(
            r(Method::DELETE, "/2015-03-31/functions/f/aliases/live"),
            Some(("DeleteAlias", vec!["f".to_owned(), "live".to_owned()]))
        );
        assert_eq!(r(Method::PATCH, "/2015-03-31/functions/f"), None);
        assert_eq!(
            route(
                &Method::GET,
                "/2018-10-31/layers",
                &[("find".into(), "LayerVersion".into())]
            ),
            Some(("GetLayerVersionByArn", vec![]))
        );
    }

    #[test]
    fn reads_function_names() {
        assert_eq!(function_name("f"), ("f".to_owned(), None));
        assert_eq!(
            function_name("f:live"),
            ("f".to_owned(), Some("live".to_owned()))
        );
        assert_eq!(
            function_name("arn:aws:lambda:us-east-1:000000000000:function:f:3"),
            ("f".to_owned(), Some("3".to_owned()))
        );
        assert_eq!(
            function_name("000000000000:function:f"),
            ("f".to_owned(), None)
        );
    }
}
