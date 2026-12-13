//! The network ferrocloud's containers share, reaching each other (and
//! ferrocloud, when it runs in a container too) by name; and networks of
//! their own for some (each EC2 VPC's).

use hyper::Method;
use serde_json::json;

use super::http::Body;
use super::{Engine, LABEL, Problem, encode};

impl Engine {
    /// Makes the network unless it's there.
    pub async fn ensure_network(&self, name: &str) -> Result<(), Problem> {
        match self
            .call(
                Method::GET,
                &format!("/networks/{}", encode(name)),
                Body::Empty,
            )
            .await
        {
            Ok(_) => return Ok(()),
            Err(e) if e.is_not_found() => {}
            Err(e) => return Err(e),
        }
        let body = json!({ "Name": name, "Labels": { LABEL: "1" } });
        match self
            .call(Method::POST, "/networks/create", Body::Json(body))
            .await
        {
            // Made by another request in the meantime.
            Err(e) if e.is_conflict() => Ok(()),
            other => other.map(drop),
        }
    }

    /// Makes a network of its own for some containers, with the address
    /// range `subnet` if the engine can give it that one (none of its
    /// other networks has it); without it otherwise. Gives back whether
    /// it has that range. There already, it's left as it is.
    pub async fn ensure_network_with(
        &self,
        name: &str,
        subnet: &str,
        labels: &[(String, String)],
    ) -> Result<bool, Problem> {
        let path = format!("/networks/{}", encode(name));
        let has = |network: &serde_json::Value| {
            network["IPAM"]["Config"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|c| c["Subnet"] == subnet)
        };
        match self.json(Method::GET, &path, Body::Empty).await {
            Ok(network) => return Ok(has(&network)),
            Err(e) if e.is_not_found() => {}
            Err(e) => return Err(e),
        }
        let mut all_labels = serde_json::Map::new();
        all_labels.insert(LABEL.to_owned(), json!("1"));
        for (k, v) in labels {
            all_labels.insert(k.clone(), json!(v));
        }
        let with_range = json!({
            "Name": name,
            "Labels": all_labels,
            "IPAM": { "Config": [{ "Subnet": subnet }] },
        });
        match self
            .call(Method::POST, "/networks/create", Body::Json(with_range))
            .await
        {
            Ok(_) => return Ok(true),
            Err(e) if e.is_conflict() => {
                let network = self.json(Method::GET, &path, Body::Empty).await?;
                return Ok(has(&network));
            }
            // The range is taken: one the engine chooses.
            Err(_) => {}
        }
        let plain = json!({ "Name": name, "Labels": all_labels });
        match self
            .call(Method::POST, "/networks/create", Body::Json(plain))
            .await
        {
            Err(e) if e.is_conflict() => Ok(false),
            other => other.map(|_| false),
        }
    }

    /// The networks carrying `label` (`key=value`), by name.
    pub async fn networks(&self, label: &str) -> Result<Vec<String>, Problem> {
        let filters = json!({ "label": [label] }).to_string();
        let path = format!("/networks?filters={}", encode(&filters));
        let found = self.json(Method::GET, &path, Body::Empty).await?;
        Ok(found
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| n["Name"].as_str().map(str::to_owned))
            .collect())
    }

    /// Frees the address range `subnet` for a network of its own: removes
    /// the networks carrying `label` that hold it with no container
    /// attached (left by a ferrocloud that stopped without clearing up),
    /// except `keep`. One in use is left as it is.
    pub async fn free_range(&self, label: &str, subnet: &str, keep: &str) -> Result<(), Problem> {
        for name in self.networks(label).await? {
            if name == keep {
                continue;
            }
            let path = format!("/networks/{}", encode(&name));
            let Ok(network) = self.json(Method::GET, &path, Body::Empty).await else {
                continue;
            };
            let holds = network["IPAM"]["Config"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|c| c["Subnet"] == subnet);
            let empty = network["Containers"]
                .as_object()
                .is_none_or(|c| c.is_empty());
            if holds && empty {
                self.remove_network(&name).await?;
            }
        }
        Ok(())
    }

    /// Removes a network; gone already, or still in use, is left be.
    pub async fn remove_network(&self, name: &str) -> Result<(), Problem> {
        match self
            .call(
                Method::DELETE,
                &format!("/networks/{}", encode(name)),
                Body::Empty,
            )
            .await
        {
            Err(e) if e.is_not_found() || e.is_conflict() => Ok(()),
            Err(Problem::Api { status: 403, .. }) => Ok(()),
            other => other.map(drop),
        }
    }

    /// Joins a container to the network under `aliases`; joined already is
    /// fine.
    pub async fn connect(
        &self,
        network: &str,
        container: &str,
        aliases: &[String],
    ) -> Result<(), Problem> {
        let body = json!({ "Container": container, "EndpointConfig": { "Aliases": aliases } });
        match self
            .call(
                Method::POST,
                &format!("/networks/{}/connect", encode(network)),
                Body::Json(body),
            )
            .await
        {
            Err(Problem::Api {
                status: 403 | 409, ..
            }) => Ok(()),
            other => other.map(drop),
        }
    }
}
