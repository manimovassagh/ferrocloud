//! A function's code: zip archives kept by their digest, taken from the
//! request or from S3; the runtime images they run in; and the files an
//! environment gets (the code in `/var/task`, layers in `/opt`).

use std::path::PathBuf;

use serde_json::{Map, Value};

use super::invalid;
use crate::functions::pool::Files;
use crate::functions::{sha256, zip};
use crate::protocol::Fault;
use crate::store::Store;

/// Where code with this digest (hex) is kept.
pub fn path(store: &Store, hex: &str) -> PathBuf {
    store.files().join("lambda").join(format!("{hex}.zip"))
}

/// Code, kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    /// The digest in hex, which names its file.
    pub hex: String,
    /// The digest in base64, as `CodeSha256` has it.
    pub sha256: String,
    pub size: u64,
}

/// Keeps a zip archive, once it's checked it is one.
pub fn keep(store: &Store, bytes: &[u8]) -> Result<Kept, Fault> {
    if bytes.len() > 70 * 1024 * 1024 {
        return Err(Fault::new(
            413,
            "RequestEntityTooLargeException",
            "Request must be smaller than 70167211 bytes for the CreateFunction operation",
        ));
    }
    zip::read(bytes).map_err(|e| invalid(format!("Could not unzip uploaded file. {e}")))?;
    let digest = sha256::digest(bytes);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    let file = path(store, &hex);
    if !file.exists() {
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Fault::internal(e.to_string()))?;
        }
        std::fs::write(&file, bytes).map_err(|e| Fault::internal(e.to_string()))?;
    }
    Ok(Kept {
        hex,
        sha256: crate::base64::encode(&digest),
        size: bytes.len() as u64,
    })
}

/// The zip a request gives: `ZipFile` (base64 in JSON), or `S3Bucket`
/// and `S3Key` of an object here.
pub fn zip_from(store: &Store, code: &Map<String, Value>) -> Result<Option<Vec<u8>>, Fault> {
    if let Some(text) = code.get("ZipFile").and_then(Value::as_str) {
        return crate::base64::decode(text)
            .map(Some)
            .ok_or_else(|| invalid("ZipFile isn't base64"));
    }
    let (Some(bucket), Some(key)) = (
        code.get("S3Bucket").and_then(Value::as_str),
        code.get("S3Key").and_then(Value::as_str),
    ) else {
        return Ok(None);
    };
    let version = code.get("S3ObjectVersion").and_then(Value::as_str);
    let object = crate::objects::records::get(store, bucket, key, version).map_err(|_| {
        invalid(format!(
            "Error occurred while GetObject. S3 Error Code: NoSuchKey. S3 Error Message: The specified key does not exist. ({bucket}/{key})"
        ))
    })?;
    std::fs::read(crate::objects::files::path(store, &object.file))
        .map(Some)
        .map_err(|e| Fault::internal(e.to_string()))
}

/// The official image a runtime runs in. `FERROCLOUD_LAMBDA_REGISTRY` is
/// what goes before `python:3.12`: `public.ecr.aws/lambda/` unless set,
/// e.g. `docker.io/amazon/aws-lambda-` for the same images on Docker Hub.
pub fn image(runtime: &str) -> Option<String> {
    let mut prefix = std::env::var("FERROCLOUD_LAMBDA_REGISTRY")
        .ok()
        .map(|r| r.trim().to_owned())
        .filter(|r| !r.is_empty())
        .unwrap_or_else(|| "public.ecr.aws/lambda/".to_owned());
    if !prefix.ends_with(['/', '-']) {
        prefix.push('/');
    }
    let tag = if let Some(version) = runtime.strip_prefix("python") {
        format!("python:{version}")
    } else if let Some(version) = runtime.strip_prefix("nodejs") {
        format!("nodejs:{}", version.trim_end_matches(".x"))
    } else if let Some(version) = runtime.strip_prefix("java") {
        format!("java:{}", version.trim_end_matches(".al2"))
    } else if let Some(version) = runtime.strip_prefix("dotnet") {
        format!("dotnet:{version}")
    } else if let Some(version) = runtime.strip_prefix("ruby") {
        format!("ruby:{version}")
    } else {
        match runtime.strip_prefix("provided")? {
            "" => "provided:alami".to_owned(),
            ".al2" => "provided:al2".to_owned(),
            ".al2023" => "provided:al2023".to_owned(),
            _ => return None,
        }
    };
    Some(format!("{prefix}{tag}"))
}

/// The runtimes AWS lists, which ferrocloud runs.
pub const RUNTIMES: &[&str] = &[
    "dotnet8",
    "java11",
    "java17",
    "java21",
    "java8.al2",
    "nodejs18.x",
    "nodejs20.x",
    "nodejs22.x",
    "provided",
    "provided.al2",
    "provided.al2023",
    "python3.9",
    "python3.10",
    "python3.11",
    "python3.12",
    "python3.13",
    "ruby3.2",
    "ruby3.3",
    "ruby3.4",
];

/// The files an environment gets: the code (by its digest) in
/// `/var/task`, and each layer's in `/opt`, in order.
/// `root` is the store's folder for files.
pub fn files(
    root: &std::path::Path,
    code: Option<&str>,
    layers: &[String],
) -> Result<Files, String> {
    let read = |hex: &str| -> Result<Vec<zip::File>, String> {
        let file = root.join("lambda").join(format!("{hex}.zip"));
        let bytes = std::fs::read(file).map_err(|e| format!("the code is gone: {e}"))?;
        zip::read(&bytes)
    };
    let mut out = Vec::new();
    if let Some(hex) = code {
        out.push(("/var/task".to_owned(), read(hex)?));
    }
    if !layers.is_empty() {
        let mut opt: Vec<zip::File> = Vec::new();
        for hex in layers {
            for file in read(hex)? {
                // A later layer's file replaces an earlier one's.
                opt.retain(|f| f.name != file.name);
                opt.push(file);
            }
        }
        out.push(("/opt".to_owned(), opt));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtimes_have_images() {
        for runtime in RUNTIMES {
            assert!(image(runtime).is_some(), "{runtime}");
        }
        assert_eq!(
            image("python3.12").unwrap(),
            "public.ecr.aws/lambda/python:3.12"
        );
        assert_eq!(
            image("nodejs20.x").unwrap(),
            "public.ecr.aws/lambda/nodejs:20"
        );
        assert_eq!(
            image("provided.al2023").unwrap(),
            "public.ecr.aws/lambda/provided:al2023"
        );
        assert_eq!(image("cobol"), None);
    }

    #[test]
    fn keeps_code_by_its_digest() {
        let store = Store::open(None).unwrap();
        let zip = crate::functions::zip::tests::stored(&[("a.py", b"x = 1\n", 0o644)]);
        let kept = keep(&store, &zip).unwrap();
        assert_eq!(kept.size, zip.len() as u64);
        assert_eq!(kept.hex.len(), 64);
        assert!(path(&store, &kept.hex).exists());
        let files = files(
            store.files(),
            Some(&kept.hex),
            std::slice::from_ref(&kept.hex),
        )
        .unwrap();
        assert_eq!(files[0].0, "/var/task");
        assert_eq!(files[1].0, "/opt");
        assert!(keep(&store, b"not a zip").is_err());
    }
}
