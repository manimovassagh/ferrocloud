//! CBOR, as Smithy's RPC v2 protocol uses it, to and from JSON values:
//! the services work on JSON whichever protocol a request came in.
//!
//! Times are tag 1 (seconds since 1970) in CBOR and plain seconds in
//! JSON; byte strings are base64 text in JSON.

use serde_json::{Map, Number, Value};

use crate::base64;

/// Reads a CBOR body into a JSON value. An empty body is an empty
/// object, as an operation with no input sends.
pub fn decode(bytes: &[u8]) -> Result<Value, String> {
    if bytes.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    let mut reader = Reader { bytes, at: 0 };
    let value = reader.value()?;
    if reader.at != bytes.len() {
        return Err("trailing bytes after the CBOR value".into());
    }
    Ok(value)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

/// What `head` read: a major type and its argument, or an indefinite
/// length.
enum Head {
    Sized(u8, u64),
    Indefinite(u8),
    Float(f64),
    Break,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        let end = self
            .at
            .checked_add(n)
            .filter(|&e| e <= self.bytes.len())
            .ok_or("CBOR body ends too soon")?;
        let slice = &self.bytes[self.at..end];
        self.at = end;
        Ok(slice)
    }

    fn uint(&mut self, size: usize) -> Result<u64, String> {
        Ok(self
            .take(size)?
            .iter()
            .fold(0u64, |n, b| (n << 8) | u64::from(*b)))
    }

    fn head(&mut self) -> Result<Head, String> {
        let first = self.take(1)?[0];
        let (major, info) = (first >> 5, first & 0x1f);
        if major == 7 {
            return Ok(match info {
                25 => Head::Float(half(self.uint(2)? as u16)),
                26 => Head::Float(f64::from(f32::from_bits(self.uint(4)? as u32))),
                27 => Head::Float(f64::from_bits(self.uint(8)?)),
                31 => Head::Break,
                simple => Head::Sized(7, u64::from(simple)),
            });
        }
        let argument = match info {
            0..=23 => u64::from(info),
            24 => self.uint(1)?,
            25 => self.uint(2)?,
            26 => self.uint(4)?,
            27 => self.uint(8)?,
            31 => return Ok(Head::Indefinite(major)),
            _ => return Err(format!("bad CBOR length {info}")),
        };
        Ok(Head::Sized(major, argument))
    }

    fn value(&mut self) -> Result<Value, String> {
        match self.head()? {
            Head::Float(f) => Ok(Number::from_f64(f).map_or(Value::Null, Value::Number)),
            Head::Break => Err("unexpected CBOR break".into()),
            Head::Sized(major, n) => self.sized(major, n),
            Head::Indefinite(major) => self.indefinite(major),
        }
    }

    fn sized(&mut self, major: u8, n: u64) -> Result<Value, String> {
        Ok(match major {
            0 => Value::from(n),
            1 => Value::from(-1 - n as i64),
            2 => Value::String(base64::encode(self.take(n as usize)?)),
            3 => Value::String(
                String::from_utf8(self.take(n as usize)?.to_vec()).map_err(|e| e.to_string())?,
            ),
            4 => Value::Array((0..n).map(|_| self.value()).collect::<Result<_, _>>()?),
            5 => {
                let mut map = Map::new();
                for _ in 0..n {
                    let key = self.key()?;
                    map.insert(key, self.value()?);
                }
                Value::Object(map)
            }
            // Tags: the timestamp's (1) and any other are their content.
            6 => self.value()?,
            _ => match n {
                20 => Value::Bool(false),
                21 => Value::Bool(true),
                _ => Value::Null,
            },
        })
    }

    fn key(&mut self) -> Result<String, String> {
        match self.value()? {
            Value::String(s) => Ok(s),
            other => Ok(other.to_string()),
        }
    }

    fn indefinite(&mut self, major: u8) -> Result<Value, String> {
        let at_break = |r: &mut Self| -> bool { r.bytes.get(r.at) == Some(&0xff) };
        match major {
            2 | 3 => {
                let mut bytes = Vec::new();
                while !at_break(self) {
                    match self.head()? {
                        Head::Sized(m, n) if m == major => {
                            bytes.extend_from_slice(self.take(n as usize)?)
                        }
                        _ => return Err("bad chunk in an indefinite CBOR string".into()),
                    }
                }
                self.at += 1;
                Ok(if major == 2 {
                    Value::String(base64::encode(&bytes))
                } else {
                    Value::String(String::from_utf8(bytes).map_err(|e| e.to_string())?)
                })
            }
            4 => {
                let mut list = Vec::new();
                while !at_break(self) {
                    list.push(self.value()?);
                }
                self.at += 1;
                Ok(Value::Array(list))
            }
            5 => {
                let mut map = Map::new();
                while !at_break(self) {
                    let key = self.key()?;
                    map.insert(key, self.value()?);
                }
                self.at += 1;
                Ok(Value::Object(map))
            }
            _ => Err(format!("CBOR major type {major} can't be indefinite")),
        }
    }
}

/// A half-precision float.
fn half(bits: u16) -> f64 {
    let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((bits >> 10) & 0x1f);
    let fraction = f64::from(bits & 0x3ff);
    sign * match exponent {
        0 => fraction * 2f64.powi(-24),
        31 if fraction == 0.0 => f64::INFINITY,
        31 => f64::NAN,
        e => (1.0 + fraction / 1024.0) * 2f64.powi(e - 15),
    }
}

/// Writes a JSON value as CBOR. Fields named in `timestamps` (and the
/// numbers in lists under them) are written as times: tag 1.
pub fn encode(value: &Value, timestamps: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    write(&mut out, value, timestamps, false);
    out
}

fn head(out: &mut Vec<u8>, major: u8, n: u64) {
    let major = major << 5;
    match n {
        0..=23 => out.push(major | n as u8),
        24..=0xff => out.extend([major | 24, n as u8]),
        0x100..=0xffff => {
            out.push(major | 25);
            out.extend((n as u16).to_be_bytes());
        }
        0x1_0000..=0xffff_ffff => {
            out.push(major | 26);
            out.extend((n as u32).to_be_bytes());
        }
        _ => {
            out.push(major | 27);
            out.extend(n.to_be_bytes());
        }
    }
}

fn write(out: &mut Vec<u8>, value: &Value, timestamps: &[&str], time: bool) {
    match value {
        Value::Null => out.push(0xf6),
        Value::Bool(b) => out.push(if *b { 0xf5 } else { 0xf4 }),
        Value::Number(n) if time => {
            out.push(0xc1);
            out.push(0xfb);
            out.extend(n.as_f64().unwrap_or(0.0).to_bits().to_be_bytes());
        }
        Value::Number(n) => match (n.as_u64(), n.as_i64()) {
            (Some(u), _) => head(out, 0, u),
            (None, Some(i)) => head(out, 1, (-1 - i) as u64),
            _ => {
                out.push(0xfb);
                out.extend(n.as_f64().unwrap_or(0.0).to_bits().to_be_bytes());
            }
        },
        Value::String(s) => {
            head(out, 3, s.len() as u64);
            out.extend(s.as_bytes());
        }
        Value::Array(list) => {
            head(out, 4, list.len() as u64);
            for item in list {
                write(out, item, timestamps, time);
            }
        }
        Value::Object(map) => {
            head(out, 5, map.len() as u64);
            for (key, item) in map {
                head(out, 3, key.len() as u64);
                out.extend(key.as_bytes());
                write(out, item, timestamps, timestamps.contains(&key.as_str()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn round_trips_through_json() {
        let value = json!({
            "Namespace": "App",
            "Count": 3,
            "Below": -2,
            "Ratio": 0.5,
            "On": true,
            "Gone": null,
            "List": [1, "two", {"three": 3}],
            "Big": 70000,
        });
        assert_eq!(decode(&encode(&value, &[])).unwrap(), value);
    }

    #[test]
    fn writes_times_as_tag_one_and_reads_them_back() {
        let value = json!({"Timestamp": 1700000000, "Timestamps": [1.5, 2.5]});
        let bytes = encode(&value, &["Timestamp", "Timestamps"]);
        assert!(bytes.windows(2).any(|w| w == [0xc1, 0xfb]));
        assert_eq!(
            decode(&bytes).unwrap(),
            json!({"Timestamp": 1700000000.0, "Timestamps": [1.5, 2.5]})
        );
    }

    #[test]
    fn reads_what_other_encoders_write() {
        // {"a": [1, 2]} with an indefinite list, a half float 1.5, and
        // an indefinite text "hi" in two chunks.
        assert_eq!(
            decode(&[0xa1, 0x61, b'a', 0x9f, 0x01, 0x02, 0xff]).unwrap(),
            json!({"a": [1, 2]})
        );
        assert_eq!(decode(&[0xf9, 0x3e, 0x00]).unwrap(), json!(1.5));
        assert_eq!(
            decode(&[0x7f, 0x61, b'h', 0x61, b'i', 0xff]).unwrap(),
            json!("hi")
        );
        assert_eq!(decode(&[]).unwrap(), json!({}));
        assert!(decode(&[0x82, 0x01]).is_err());
    }
}
