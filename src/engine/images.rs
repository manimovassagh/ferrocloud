//! Images: whether one is here, and pulling it.

use std::collections::HashMap;

use hyper::Method;

use super::http::{self, Body};
use super::{Engine, Problem, encode};

impl Engine {
    /// Whether the image is here already.
    pub async fn has_image(&self, image: &str) -> Result<bool, Problem> {
        match self
            .call(
                Method::GET,
                &format!("/images/{}/json", encode(image)),
                Body::Empty,
            )
            .await
        {
            Ok(_) => Ok(true),
            Err(e) if e.is_not_found() => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Pulls the image, telling `progress` how far it is (0 to 100) as it
    /// goes.
    pub async fn pull(&self, image: &str, mut progress: impl FnMut(u8)) -> Result<(), Problem> {
        let (name, tag) = split(image);
        let path = format!(
            "/images/create?fromImage={}&tag={}",
            encode(name),
            encode(tag)
        );
        let response = http::send(self.address(), Method::POST, &path, Body::Empty).await?;
        // Each layer's bytes done and in all, as the lines say.
        let mut layers: HashMap<String, (u64, u64)> = HashMap::new();
        let mut failed = None;
        http::lines(response, |line| {
            if let Some(error) = line["error"].as_str() {
                failed = Some(error.to_owned());
                return;
            }
            let id = line["id"].as_str().unwrap_or_default().to_owned();
            let status = line["status"].as_str().unwrap_or_default();
            let detail = &line["progressDetail"];
            if status == "Downloading" {
                let total = detail["total"].as_u64().unwrap_or_default();
                let current = detail["current"].as_u64().unwrap_or_default();
                layers.insert(id, (current, total));
            } else if status == "Download complete"
                || status == "Already exists"
                || status == "Pull complete"
            {
                if let Some((current, total)) = layers.get_mut(&id) {
                    *current = *total;
                }
            } else {
                return;
            }
            let (done, all) = layers
                .values()
                .fold((0, 0), |(d, a), (c, t)| (d + c, a + t));
            if let Some(part) = (done * 100).checked_div(all) {
                progress(part.min(100) as u8);
            }
        })
        .await?;
        match failed {
            Some(error) => Err(Problem::Api {
                status: 500,
                message: error,
            }),
            None => {
                progress(100);
                Ok(())
            }
        }
    }
}

/// `registry/name:tag` as the name and the tag (`latest` when none).
fn split(image: &str) -> (&str, &str) {
    let slash = image.rfind('/').map_or(0, |i| i + 1);
    match image[slash..].rfind(':') {
        Some(colon) => (&image[..slash + colon], &image[slash + colon + 1..]),
        None => (image, "latest"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_names_and_tags() {
        assert_eq!(split("postgres:17-alpine"), ("postgres", "17-alpine"));
        assert_eq!(split("localhost:5000/db"), ("localhost:5000/db", "latest"));
        assert_eq!(
            split("mirror.gcr.io/library/mysql:8.4"),
            ("mirror.gcr.io/library/mysql", "8.4")
        );
    }
}
