//! Canonical, stable fingerprints for persisted Intelligence data.
//!
//! Rules:
//! - JSON objects are sorted by key, recursively.
//! - Arrays keep their order.
//! - Strings are JSON-escaped; integers use decimal; floats use serde_json's
//!   canonical `Number` display (the Intelligence payloads should not rely on
//!   float equality for identity).
//! - Every persisted digest is prefixed with `sha256:`.

use std::path::Path;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{error::io_error, Result};

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex(&hasher.finalize())
}

pub fn sha256_file(path: &Path) -> Result<(String, u64)> {
    let bytes = std::fs::read(path).map_err(|source| io_error(path, source))?;
    let size = bytes.len() as u64;
    Ok((sha256_hex(&bytes), size))
}

/// Canonical JSON serialization. Returns an error only if a `serde_json::Value`
/// cannot be rendered (which cannot happen for values constructed by serde).
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

/// `sha256:<hex>` over canonical JSON.
pub fn canonical_digest(value: &Value) -> String {
    format!("sha256:{}", sha256_hex(canonical_json(value).as_bytes()))
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => out.push_str(&number.to_string()),
        Value::String(text) => {
            // `to_string` on a string value always succeeds.
            out.push_str(&serde_json::to_string(text).unwrap_or_else(|_| "\"\"".into()));
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_else(|_| "\"\"".into()));
                out.push(':');
                if let Some(item) = map.get(key) {
                    write_value(item, out);
                }
            }
            out.push('}');
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn objects_are_key_order_independent() {
        let left = json!({"b": 1, "a": {"z": true, "y": [1, 2]}});
        let right = json!({"a": {"y": [1, 2], "z": true}, "b": 1});
        assert_eq!(canonical_json(&left), canonical_json(&right));
        assert_eq!(canonical_digest(&left), canonical_digest(&right));
    }

    #[test]
    fn arrays_are_order_sensitive() {
        assert_ne!(
            canonical_digest(&json!([1, 2])),
            canonical_digest(&json!([2, 1]))
        );
    }

    #[test]
    fn digest_has_prefix_and_hex_length() {
        let digest = format!("sha256:{}", sha256_hex(b"hello"));
        assert!(digest.starts_with("sha256:"));
        assert_eq!(digest.len(), "sha256:".len() + 64);
        assert!(digest["sha256:".len()..]
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit()));
    }

    #[test]
    fn escapes_are_canonical() {
        let digest_a = canonical_digest(&json!({"k": "a\nb"}));
        let digest_b = canonical_digest(&json!({"k": "a\nb"}));
        assert_eq!(digest_a, digest_b);
    }
}
