//! The network ferrocloud's containers share, reaching each other (and
//! ferrocloud, when it runs in a container too) by name.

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
