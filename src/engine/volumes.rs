//! Named volumes: where a container's data outlives it.

use hyper::Method;
use serde_json::json;

use super::http::Body;
use super::{Engine, LABEL, Problem, encode};

impl Engine {
    /// Makes a volume, labelled; one that's there already is fine.
    pub async fn create_volume(
        &self,
        name: &str,
        labels: &[(String, String)],
    ) -> Result<(), Problem> {
        let mut map = serde_json::Map::new();
        map.insert(LABEL.to_owned(), json!("1"));
        for (k, v) in labels {
            map.insert(k.clone(), json!(v));
        }
        self.call(
            Method::POST,
            "/volumes/create",
            Body::Json(json!({ "Name": name, "Labels": map })),
        )
        .await
        .map(drop)
    }

    /// Removes a volume; gone already is fine.
    pub async fn remove_volume(&self, name: &str) -> Result<(), Problem> {
        match self
            .call(
                Method::DELETE,
                &format!("/volumes/{}?force=true", encode(name)),
                Body::Empty,
            )
            .await
        {
            Err(e) if e.is_not_found() => Ok(()),
            other => other.map(drop),
        }
    }

    /// The names of the volumes carrying `label` (`key` or `key=value`).
    pub async fn volumes(&self, label: &str) -> Result<Vec<String>, Problem> {
        let filters = json!({ "label": [label] }).to_string();
        let found = self
            .json(
                Method::GET,
                &format!("/volumes?filters={}", encode(&filters)),
                Body::Empty,
            )
            .await?;
        Ok(found["Volumes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v["Name"].as_str().map(str::to_owned))
            .collect())
    }
}
