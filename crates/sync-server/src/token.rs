//! virgo-auth 账号令牌的验签，与 `deploy/virgo-auth/internal/token` 的 Go
//! 实现逐字段对齐：`base64url-nopad(payload JSON) + "." + base64url-nopad(
//! Ed25519 签名)`，签名原文是 payload 的原始字节。私钥只在 auth 服务，
//! 这里只持公钥（`TOKEN_KEY_FILE` 末 32 字节即公钥，见 chart README）。

use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use ed25519_dalek::{Signature, Verifier as _, VerifyingKey};
use serde::Deserialize;

#[derive(Debug)]
pub enum TokenError {
    Malformed(&'static str),
    BadSignature,
    Expired,
}

impl std::fmt::Display for TokenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(reason) => write!(f, "令牌格式错误：{reason}"),
            Self::BadSignature => write!(f, "令牌签名无效"),
            Self::Expired => write!(f, "令牌已过期"),
        }
    }
}

/// 令牌载荷。字段名与 Go 的 `Claims` JSON tag 对齐（sub/exp 是鉴权必需，
/// 其余字段验签时不需要）。
#[derive(Debug, Deserialize)]
pub struct Claims {
    #[serde(default)]
    sub: String,
    /// Go 侧 JSON tag 是 `exp`。
    #[serde(rename = "exp", default)]
    expires_at: i64,
}

impl Claims {
    pub fn sub(&self) -> &str {
        &self.sub
    }
}

pub struct TokenVerifier {
    key: VerifyingKey,
}

impl TokenVerifier {
    /// 公钥来自 env：Ed25519 公钥的 32 字节，base64（标准或 URL 安全均可）。
    pub fn from_base64(encoded: &str) -> Result<Self, String> {
        let bytes = decode_flexible(encoded)?;
        if bytes.len() != 32 {
            return Err(format!("公钥长度应为 32 字节，收到 {}", bytes.len()));
        }
        let key = VerifyingKey::from_bytes(bytes[..32].try_into().expect("32 bytes"))
            .map_err(|error| format!("公钥无法解析：{error}"))?;
        Ok(Self { key })
    }

    /// 验签 + 有效期检查，返回载荷。
    pub fn verify(&self, raw: &str) -> Result<Claims, TokenError> {
        let (payload, sig) = split_token(raw)?;
        let signature = Signature::from_bytes(
            &sig[..]
                .try_into()
                .map_err(|_| TokenError::Malformed("签名长度不是 64 字节"))?,
        );
        self.key
            .verify(&payload, &signature)
            .map_err(|_| TokenError::BadSignature)?;
        let claims: Claims =
            serde_json::from_slice(&payload).map_err(|_| TokenError::Malformed("载荷不是 JSON"))?;
        if claims.sub.is_empty() {
            return Err(TokenError::Malformed("缺少账号标识 sub"));
        }
        if chrono_now_secs() > claims.expires_at {
            return Err(TokenError::Expired);
        }
        Ok(claims)
    }
}

/// Go 侧签名覆盖 payload 原始字节，这里 URL 无填充解码两端。
fn split_token(raw: &str) -> Result<(Vec<u8>, Vec<u8>), TokenError> {
    let (payload_part, sig_part) = raw
        .split_once('.')
        .ok_or(TokenError::Malformed("缺少 . 分隔"))?;
    let payload = URL_SAFE_NO_PAD
        .decode(payload_part)
        .map_err(|_| TokenError::Malformed("payload 不是 base64url"))?;
    let sig = URL_SAFE_NO_PAD
        .decode(sig_part)
        .map_err(|_| TokenError::Malformed("签名不是 base64url"))?;
    Ok((payload, sig))
}

/// base64 解码容忍标准/URL 字母表与填充的有无（部署手抄公钥时容错）。
fn decode_flexible(encoded: &str) -> Result<Vec<u8>, String> {
    let trimmed = encoded.trim();
    for engine in [
        &STANDARD,
        &base64::engine::general_purpose::STANDARD_NO_PAD,
        &URL_SAFE_NO_PAD,
        &base64::engine::general_purpose::URL_SAFE,
    ] {
        if let Ok(bytes) = engine.decode(trimmed) {
            return Ok(bytes);
        }
    }
    Err("公钥不是合法的 base64".into())
}

fn chrono_now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::Signer as _;

    /// 与 Go `Issue` 相同的构造：URL 无填充编码 payload 与签名。
    fn issue(key: &ed25519_dalek::SigningKey, sub: &str, exp: i64) -> String {
        let payload = serde_json::json!({
            "sub": sub,
            "dk": "abcd1234abcd1234",
            "plan": "pro",
            "exp": exp,
            "iat": exp - 43200,
            "hosts": "",
        });
        let payload_bytes = serde_json::to_vec(&payload).expect("json");
        let sig = key.sign(&payload_bytes);
        URL_SAFE_NO_PAD.encode(payload_bytes) + "." + &URL_SAFE_NO_PAD.encode(sig.to_bytes())
    }

    #[test]
    fn verify_accepts_valid_token_and_exposes_sub() {
        let signing = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
        let verifier =
            TokenVerifier::from_base64(&URL_SAFE_NO_PAD.encode(signing.verifying_key().to_bytes()))
                .expect("pubkey");
        let token = issue(&signing, "user-1", chrono_now_secs() + 3600);
        let claims = verifier.verify(&token).expect("valid token");
        assert_eq!(claims.sub(), "user-1");
    }

    #[test]
    fn verify_rejects_tampered_expired_and_foreign_signatures() {
        let signing = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]);
        let verifier =
            TokenVerifier::from_base64(&URL_SAFE_NO_PAD.encode(signing.verifying_key().to_bytes()))
                .expect("pubkey");
        // 过期。
        let expired = issue(&signing, "user-1", chrono_now_secs() - 10);
        assert!(matches!(
            verifier.verify(&expired),
            Err(TokenError::Expired)
        ));
        // 篡改 sub（签名对不上）。
        let token = issue(&signing, "user-1", chrono_now_secs() + 3600);
        let (_payload, sig) = token.split_once('.').expect("shape");
        let tampered = format!(
            "{}.{sig}",
            URL_SAFE_NO_PAD.encode(
                serde_json::to_vec(&serde_json::json!({
                    "sub": "attacker", "exp": chrono_now_secs() + 3600
                }))
                .expect("json")
            )
        );
        assert!(matches!(
            verifier.verify(&tampered),
            Err(TokenError::BadSignature)
        ));
        // 别的密钥签发。
        let foreign = ed25519_dalek::SigningKey::from_bytes(&[9u8; 32]);
        assert!(matches!(
            verifier.verify(&issue(&foreign, "user-1", chrono_now_secs() + 3600)),
            Err(TokenError::BadSignature)
        ));
        // 形状坏。
        assert!(matches!(
            verifier.verify("not-a-token"),
            Err(TokenError::Malformed(_))
        ));
    }
}
