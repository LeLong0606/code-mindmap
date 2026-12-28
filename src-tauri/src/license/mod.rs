use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub const FREE_TIER_MAX_FILES: usize = 500;

/// Public Ed25519 verifying key embedded in binary (pair with offline vendor signing key).
pub const EMBEDDED_PUBLIC_KEY_BYTES: [u8; 32] = [
    0x7c, 0x91, 0x4b, 0x22, 0x10, 0x55, 0x8e, 0x33,
    0x44, 0xab, 0xc1, 0x09, 0x77, 0xde, 0x12, 0x6f,
    0x98, 0x21, 0x34, 0x5c, 0x80, 0x1f, 0x6a, 0xe4,
    0x02, 0x49, 0x7d, 0xb3, 0x19, 0xaa, 0x5e, 0xc8,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LicenseTier {
    Free,
    Pro,
    Team,
    Enterprise,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LicensePayload {
    pub customer: String,
    pub tier: LicenseTier,
    pub issued_at: u64,
    pub expires_at: Option<u64>,
    pub fallback_max_version: Option<String>,
    pub hwid_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LicenseStatus {
    pub tier: LicenseTier,
    pub valid: bool,
    pub perpetual_fallback_active: bool,
    pub customer: Option<String>,
    pub expires_at: Option<u64>,
    pub fallback_max_version: Option<String>,
    pub macro_unlocked: bool,
    pub dsm_unlocked: bool,
    pub mcp_unlocked: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LicenseError {
    MalformedToken,
    InvalidSignature,
    HwidMismatch,
    ExpiredWithoutFallback,
}

impl std::fmt::Display for LicenseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MalformedToken => write!(f, "Malformed license token"),
            Self::InvalidSignature => write!(f, "Invalid Ed25519 signature"),
            Self::HwidMismatch => write!(f, "License bound to another machine fingerprint"),
            Self::ExpiredWithoutFallback => write!(f, "Subscription expired beyond perpetual fallback version"),
        }
    }
}

fn parse_semver_tuple(v: &str) -> (u64, u64, u64) {
    let cleaned = v.trim().trim_start_matches('v');
    let mut parts = cleaned.split('.').map(|s| s.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

pub fn verify_license_token(
    token: &str,
    pubkey_bytes: &[u8; 32],
    current_hwid: Option<&str>,
    app_version: &str,
    now_unix: u64,
) -> Result<LicenseStatus, LicenseError> {
    let trimmed = token.trim();
    let (payload_b64, sig_b64) = trimmed
        .split_once('.')
        .ok_or(LicenseError::MalformedToken)?;

    let payload_bytes = URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| LicenseError::MalformedToken)?;
    let sig_bytes = URL_SAFE_NO_PAD
        .decode(sig_b64)
        .map_err(|_| LicenseError::MalformedToken)?;

    if sig_bytes.len() != 64 {
        return Err(LicenseError::InvalidSignature);
    }

    let verifying_key =
        VerifyingKey::from_bytes(pubkey_bytes).map_err(|_| LicenseError::InvalidSignature)?;
    let sig_arr: [u8; 64] = sig_bytes.try_into().map_err(|_| LicenseError::InvalidSignature)?;
    let signature = Signature::from_bytes(&sig_arr);
    verifying_key
        .verify(&payload_bytes, &signature)
        .map_err(|_| LicenseError::InvalidSignature)?;

    let payload: LicensePayload =
        serde_json::from_slice(&payload_bytes).map_err(|_| LicenseError::MalformedToken)?;

    if let Some(ref bound_hwid) = payload.hwid_hash {
        match current_hwid {
            Some(cur) if cur == bound_hwid => {}
            _ => return Err(LicenseError::HwidMismatch),
        }
    }

    let mut perpetual_fallback_active = false;
    if let Some(exp) = payload.expires_at {
        if now_unix > exp {
            match payload.fallback_max_version.as_deref() {
                Some(max_v) if parse_semver_tuple(app_version) <= parse_semver_tuple(max_v) => {
                    perpetual_fallback_active = true;
                }
                _ => return Err(LicenseError::ExpiredWithoutFallback),
            }
        }
    }

    let is_paid = !matches!(payload.tier, LicenseTier::Free);
    Ok(LicenseStatus {
        tier: payload.tier,
        valid: true,
        perpetual_fallback_active,
        customer: Some(payload.customer),
        expires_at: payload.expires_at,
        fallback_max_version: payload.fallback_max_version,
        macro_unlocked: is_paid,
        dsm_unlocked: is_paid,
        mcp_unlocked: is_paid,
        message: if perpetual_fallback_active {
            "Perpetual Fallback active".to_string()
        } else {
            "License active".to_string()
        },
    })
}

pub fn evaluate_license_gate(active: Option<&LicenseStatus>, file_count: usize) -> LicenseStatus {
    if let Some(st) = active {
        if st.valid {
            return st.clone();
        }
    }
    let within_free = file_count <= FREE_TIER_MAX_FILES;
    LicenseStatus {
        tier: LicenseTier::Free,
        valid: true,
        perpetual_fallback_active: false,
        customer: None,
        expires_at: None,
        fallback_max_version: None,
        macro_unlocked: within_free,
        dsm_unlocked: within_free,
        mcp_unlocked: false,
        message: if within_free {
            format!("Free tier ({file_count}/{FREE_TIER_MAX_FILES} files)")
        } else {
            format!("Free tier limit exceeded ({file_count} > {FREE_TIER_MAX_FILES} files) — activate Pro for Macro/DSM/MCP")
        },
    }
}

pub fn current_machine_hwid() -> String {
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "unknown-host".to_string());
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "unknown-user".to_string());
    let mut hash: u64 = 14695981039346656037;
    for b in format!("{host}:{user}").as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    format!("{hash:016x}")
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn sign_for_test(sk: &SigningKey, payload: &LicensePayload) -> String {
        let json = serde_json::to_vec(payload).unwrap();
        let sig = sk.sign(&json);
        format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(&json),
            URL_SAFE_NO_PAD.encode(sig.to_bytes())
        )
    }

    #[test]
    fn p4_r1_valid_signature_activates_pro_and_tamper_fails() {
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let vk = sk.verifying_key().to_bytes();
        let payload = LicensePayload {
            customer: "acme@dev.io".into(),
            tier: LicenseTier::Pro,
            issued_at: 1000,
            expires_at: Some(2000),
            fallback_max_version: Some("0.3.0".into()),
            hwid_hash: None,
        };
        let token = sign_for_test(&sk, &payload);
        let st = verify_license_token(&token, &vk, None, "0.2.0", 1500).expect("valid token");
        assert_eq!(st.tier, LicenseTier::Pro);
        assert!(st.macro_unlocked && st.dsm_unlocked && st.mcp_unlocked);

        // Flip 1 character in payload section -> signature failure
        let mut chars: Vec<char> = token.chars().collect();
        chars[2] = if chars[2] == 'A' { 'B' } else { 'A' };
        let tampered: String = chars.into_iter().collect();
        assert_eq!(
            verify_license_token(&tampered, &vk, None, "0.2.0", 1500).unwrap_err(),
            LicenseError::InvalidSignature
        );
    }

    #[test]
    fn p4_r2_perpetual_fallback_grants_matching_version_and_denies_newer() {
        let sk = SigningKey::from_bytes(&[9u8; 32]);
        let vk = sk.verifying_key().to_bytes();
        let payload = LicensePayload {
            customer: "legacy@studio.vn".into(),
            tier: LicenseTier::Pro,
            issued_at: 1000,
            expires_at: Some(2000),
            fallback_max_version: Some("0.3.0".into()),
            hwid_hash: None,
        };
        let token = sign_for_test(&sk, &payload);

        let st = verify_license_token(&token, &vk, None, "0.3.0", 5000).expect("fallback allowed");
        assert!(st.perpetual_fallback_active);
        assert!(st.macro_unlocked);

        assert_eq!(
            verify_license_token(&token, &vk, None, "0.4.0", 5000).unwrap_err(),
            LicenseError::ExpiredWithoutFallback
        );
    }

    #[test]
    fn p4_r3_hwid_binding_and_free_tier_500_file_gate() {
        let sk = SigningKey::from_bytes(&[3u8; 32]);
        let vk = sk.verifying_key().to_bytes();
        let payload = LicensePayload {
            customer: "locked@corp.com".into(),
            tier: LicenseTier::Team,
            issued_at: 1000,
            expires_at: None,
            fallback_max_version: None,
            hwid_hash: Some("deadbeef12345678".into()),
        };
        let token = sign_for_test(&sk, &payload);
        assert_eq!(
            verify_license_token(&token, &vk, Some("wronghwid"), "0.2.0", 1500).unwrap_err(),
            LicenseError::HwidMismatch
        );
        assert!(verify_license_token(&token, &vk, Some("deadbeef12345678"), "0.2.0", 1500).is_ok());

        let free_small = evaluate_license_gate(None, 200);
        assert!(free_small.macro_unlocked);
        assert!(!free_small.mcp_unlocked);

        let free_large = evaluate_license_gate(None, 2374);
        assert!(!free_large.macro_unlocked);
        assert!(!free_large.dsm_unlocked);
    }
}
