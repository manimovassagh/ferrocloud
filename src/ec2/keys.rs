//! Key pairs: public keys imported under a name, which an instance's
//! default user may log in with (put in its `authorized_keys`).
//!
//! `CreateKeyPair`, which makes the private key too, isn't here yet: make
//! one with `ssh-keygen` and import its public half.

use serde_json::{Value, json};

use super::{Ctx, KEY_PAIR, done, filters, invalid, page, records};
use crate::protocol::Fault;

/// The public key's type and its key blob, from `ssh-ed25519 AAAA… name`.
fn read_public_key(text: &str) -> Option<(&'static str, Vec<u8>)> {
    let mut parts = text.split_whitespace();
    let kind = match parts.next()? {
        "ssh-rsa" => "rsa",
        "ssh-ed25519" => "ed25519",
        _ => return None,
    };
    let blob = crate::base64::decode(parts.next()?)?;
    Some((kind, blob))
}

/// `aa:bb:…`: the MD5 of the key, as OpenSSH writes it.
fn fingerprint(blob: &[u8]) -> String {
    crate::md5::md5_hex(blob)
        .as_bytes()
        .chunks(2)
        .map(|pair| String::from_utf8_lossy(pair).into_owned())
        .collect::<Vec<_>>()
        .join(":")
}

/// A key pair by its name.
pub fn named(ctx: &Ctx, name: &str) -> Result<Option<Value>, Fault> {
    Ok(ctx
        .all(&KEY_PAIR)?
        .into_iter()
        .find(|k| k["keyName"] == name))
}

pub fn import(ctx: &Ctx) -> Result<Value, Fault> {
    let name = ctx.fields.required("KeyName")?;
    let material = ctx.fields.required("PublicKeyMaterial")?;
    // Sent base64-encoded; some tools send the key's text as it is.
    let text = crate::base64::decode(material)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .filter(|t| t.trim_start().starts_with("ssh-"))
        .unwrap_or_else(|| material.to_owned());
    let (kind, blob) = read_public_key(&text).ok_or_else(|| {
        Fault::bad_request(
            "InvalidKey.Format",
            "Key is not in valid OpenSSH public key format",
        )
    })?;
    if named(ctx, name)?.is_some() {
        return Err(Fault::bad_request(
            "InvalidKeyPair.Duplicate",
            format!("The keypair '{name}' already exists."),
        ));
    }
    if name.len() > 255 {
        return Err(invalid("Key names may be at most 255 characters"));
    }
    let id = records::new_id("key");
    let tags = ctx.new_tags(&KEY_PAIR);
    let key = json!({
        "keyPairId": id,
        "keyFingerprint": fingerprint(&blob),
        "keyName": name,
        "keyType": kind,
        "tagSet": tags,
        "createTime": crate::clock::iso8601_millis(crate::clock::now_millis()),
        "_publicKey": text.trim(),
    });
    ctx.add(&KEY_PAIR, &id, &key)?;
    Ok(json!({
        "keyFingerprint": key["keyFingerprint"],
        "keyName": name,
        "keyPairId": id,
        "tagSet": tags,
    }))
}

pub fn describe(ctx: &Ctx) -> Result<Value, Fault> {
    let names = ctx.fields.values("KeyName");
    let ids = ctx.fields.values("KeyPairId");
    let all = ctx.all(&KEY_PAIR)?;
    if let Some(missing) = names
        .iter()
        .find(|n| !all.iter().any(|k| k["keyName"] == **n))
    {
        return Err(Fault::bad_request(
            "InvalidKeyPair.NotFound",
            format!("The key pair '{missing}' does not exist"),
        ));
    }
    if let Some(missing) = ids
        .iter()
        .find(|i| !all.iter().any(|k| k["keyPairId"] == **i))
    {
        return Err(Fault::bad_request(
            "InvalidKeyPair.NotFound",
            format!("The key pair ID '{missing}' does not exist"),
        ));
    }
    let with_key = ctx.fields.flag("IncludePublicKey") == Some(true);
    let filters = ctx.fields.filters();
    let found: Vec<Value> = all
        .into_iter()
        .filter(|k| names.is_empty() || names.iter().any(|n| k["keyName"] == *n))
        .filter(|k| ids.is_empty() || ids.iter().any(|i| k["keyPairId"] == *i))
        .map(|mut k| {
            if with_key {
                k["publicKey"] = k["_publicKey"].clone();
            }
            k
        })
        .filter(|k| filters::matches(k, &filters, &[("fingerprint", "keyFingerprint")]))
        .collect();
    let (page, next) = page(ctx, found)?;
    Ok(json!({ "keySet": page, "nextToken": next }))
}

/// Deletes a key pair; one that isn't there is no error, as in AWS.
pub fn delete(ctx: &Ctx) -> Result<Value, Fault> {
    let found = match (ctx.fields.get("KeyPairId"), ctx.fields.get("KeyName")) {
        (Some(id), _) => ctx
            .all(&KEY_PAIR)?
            .into_iter()
            .find(|k| k["keyPairId"] == id),
        (None, Some(name)) => named(ctx, name)?,
        (None, None) => {
            return Err(Fault::bad_request(
                "MissingParameter",
                "The request must contain the parameter KeyName or KeyPairId",
            ));
        }
    };
    let Some(key) = found else {
        return Ok(done());
    };
    let id = key["keyPairId"].as_str().unwrap_or_default().to_owned();
    ctx.remove(&id)?;
    Ok(json!({"return": true, "keyPairId": id}))
}

pub fn create(_ctx: &Ctx) -> Result<Value, Fault> {
    Err(Fault::bad_request(
        "InvalidAction",
        "ferrocloud doesn't make key pairs yet: make one with ssh-keygen and import its \
         public key (aws ec2 import-key-pair --key-name … --public-key-material fileb://key.pub)",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_public_keys() {
        let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGJ3a2V5 me@laptop";
        let (kind, blob) = read_public_key(key).unwrap();
        assert_eq!(kind, "ed25519");
        assert!(!blob.is_empty());
        assert_eq!(fingerprint(&blob).len(), 47);
        assert!(read_public_key("ssh-dss AAAA").is_none());
        assert!(read_public_key("nonsense").is_none());
    }
}
