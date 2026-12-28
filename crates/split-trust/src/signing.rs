// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Ed25519 signing and strict verification (`verify_strict()`) for `.sgh` packages.
//!
//! Security notes (Handler Rework Section 6.7 / P0-08):
//! - Uses `ed25519-dalek = "3.0.0"` with `curve25519-dalek >= 5.1.0` (`5.1.1` fixes `RUSTSEC-2026-0620`).
//! - Verification ALWAYS uses `VerifyingKey::verify_strict()`, rejecting small-order public keys
//!   and non-canonical signatures.
//! - Messages use domain separation (`splitgames.sgh.sig/v1\n`) binding payload digest, signer role,
//!   and RFC 3339 timestamp.

use std::collections::BTreeSet;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use split_handler_spec::Timestamp;
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

use crate::error::TrustError;
use crate::policy::validate_sha256_hex;

pub const SIGNATURE_SCHEMA: &str = "splitgames.sig/v1";
pub const SIGNATURE_ALGORITHM: &str = "ed25519";
const SIG_DOMAIN_PREFIX: &str = "splitgames.sgh.sig/v1";

/// Trust tier reported after inspecting a `.sgh` package (Section 6.7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrustTier {
    Unsigned,
    AuthorSigned,
    HubVerified,
}

impl TrustTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unsigned => "unsigned",
            Self::AuthorSigned => "author_signed",
            Self::HubVerified => "hub_verified",
        }
    }
}

/// Role claimed by an Ed25519 signature envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignerRole {
    Author,
    Hub,
}

impl SignerRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Author => "author",
            Self::Hub => "hub",
        }
    }

    pub const fn trust_tier(self) -> TrustTier {
        match self {
            Self::Author => TrustTier::AuthorSigned,
            Self::Hub => TrustTier::HubVerified,
        }
    }
}

/// JSON envelope stored as `manifest.sig` inside a `.sgh` package.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignatureEnvelope {
    pub schema: String,
    pub algorithm: String,
    pub key_id: String,
    pub role: SignerRole,
    pub public_key_hex: String,
    pub signature_hex: String,
    pub payload_sha256: String,
    pub signed_at: Timestamp,
}

impl SignatureEnvelope {
    pub fn parse_json(bytes: &[u8]) -> Result<Self, TrustError> {
        let env: Self = serde_json::from_slice(bytes)
            .map_err(|e| TrustError::SignatureInvalid(format!("invalid manifest.sig JSON: {e}")))?;
        env.validate_format()?;
        Ok(env)
    }

    pub fn to_json_pretty(&self) -> Result<Vec<u8>, TrustError> {
        let mut out = serde_json::to_vec_pretty(self)
            .map_err(|e| TrustError::SignatureInvalid(format!("serialize manifest.sig: {e}")))?;
        out.push(b'\n');
        Ok(out)
    }

    fn validate_format(&self) -> Result<([u8; 32], [u8; 64]), TrustError> {
        if self.schema != SIGNATURE_SCHEMA {
            return Err(TrustError::SignatureInvalid(format!(
                "unsupported signature schema {:?}, expected {SIGNATURE_SCHEMA:?}",
                self.schema
            )));
        }
        if self.algorithm != SIGNATURE_ALGORITHM {
            return Err(TrustError::SignatureInvalid(format!(
                "unsupported signature algorithm {:?}, expected {SIGNATURE_ALGORITHM:?}",
                self.algorithm
            )));
        }
        validate_sha256_hex("manifest.sig.payload_sha256", &self.payload_sha256)
            .map_err(|e| TrustError::SignatureInvalid(e.to_string()))?;

        let pubkey_bytes = decode_fixed_lower_hex::<32>("public_key_hex", &self.public_key_hex)?;
        let sig_bytes = decode_fixed_lower_hex::<64>("signature_hex", &self.signature_hex)?;

        let expected_key_id = key_id_from_pubkey(&pubkey_bytes);
        if self.key_id != expected_key_id {
            return Err(TrustError::SignatureInvalid(format!(
                "key_id mismatch: envelope claims {:?}, computed {:?}",
                self.key_id, expected_key_id
            )));
        }
        Ok((pubkey_bytes, sig_bytes))
    }
}

/// Fail-closed policy controlling which `.sgh` signatures are accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustPolicy {
    pub allow_unsigned: bool,
    pub min_tier: TrustTier,
    pub trusted_author_keys: BTreeSet<[u8; 32]>,
    pub trusted_hub_keys: BTreeSet<[u8; 32]>,
    pub revoked_keys: BTreeSet<[u8; 32]>,
}

impl Default for TrustPolicy {
    fn default() -> Self {
        Self::strict()
    }
}

impl TrustPolicy {
    /// Strict default: requires a valid signature from a pinned author or hub key.
    pub fn strict() -> Self {
        Self {
            allow_unsigned: false,
            min_tier: TrustTier::AuthorSigned,
            trusted_author_keys: BTreeSet::new(),
            trusted_hub_keys: BTreeSet::new(),
            revoked_keys: BTreeSet::new(),
        }
    }

    /// Requires a valid signature from a pinned hub key (`TrustTier::HubVerified`).
    pub fn hub_only() -> Self {
        Self {
            allow_unsigned: false,
            min_tier: TrustTier::HubVerified,
            trusted_author_keys: BTreeSet::new(),
            trusted_hub_keys: BTreeSet::new(),
            revoked_keys: BTreeSet::new(),
        }
    }

    /// Allows unsigned packages, but still strictly rejects invalid, tampered, revoked,
    /// or untrusted `manifest.sig` envelopes.
    pub fn allow_unsigned() -> Self {
        Self {
            allow_unsigned: true,
            min_tier: TrustTier::Unsigned,
            trusted_author_keys: BTreeSet::new(),
            trusted_hub_keys: BTreeSet::new(),
            revoked_keys: BTreeSet::new(),
        }
    }

    pub fn with_author_key(mut self, key: [u8; 32]) -> Self {
        self.trusted_author_keys.insert(key);
        self
    }

    pub fn with_hub_key(mut self, key: [u8; 32]) -> Self {
        self.trusted_hub_keys.insert(key);
        self
    }

    pub fn with_revoked_key(mut self, key: [u8; 32]) -> Self {
        self.revoked_keys.insert(key);
        self
    }

    pub fn enforce_unsigned(&self) -> Result<TrustTier, TrustError> {
        if self.allow_unsigned && self.min_tier == TrustTier::Unsigned {
            Ok(TrustTier::Unsigned)
        } else {
            Err(TrustError::SignatureInvalid(
                "missing manifest.sig and unsigned .sgh packages are rejected by policy"
                    .to_string(),
            ))
        }
    }
}

/// Computes the deterministic 16-hex-character key identifier (`SHA-256(pubkey)[..8]`).
pub fn key_id_from_pubkey(pubkey: &[u8; 32]) -> String {
    let digest = Sha256::digest(pubkey);
    hex::encode(&digest[..8])
}

/// Builds the domain-separated message signed by Ed25519 keys.
fn canonical_signing_message(payload_sha256: &str, role: SignerRole, signed_at: &Timestamp) -> String {
    format!(
        "{SIG_DOMAIN_PREFIX}\npayload_sha256:{payload_sha256}\nrole:{}\nsigned_at:{}\n",
        role.as_str(),
        signed_at.as_str()
    )
}

/// Signs a canonical `.sgh` payload SHA-256 digest using an Ed25519 seed (`Zeroizing`).
pub fn sign_package_payload(
    secret_seed: [u8; 32],
    role: SignerRole,
    payload_sha256: &str,
    signed_at: Timestamp,
) -> Result<SignatureEnvelope, TrustError> {
    validate_sha256_hex("payload_sha256", payload_sha256)
        .map_err(|e| TrustError::SignatureInvalid(e.to_string()))?;

    let seed = Zeroizing::new(secret_seed);
    let signing_key = SigningKey::from_bytes(&seed);
    let verifying_key = signing_key.verifying_key();
    let pubkey_bytes = verifying_key.to_bytes();

    let message = canonical_signing_message(payload_sha256, role, &signed_at);
    let signature = signing_key.sign(message.as_bytes());

    Ok(SignatureEnvelope {
        schema: SIGNATURE_SCHEMA.to_string(),
        algorithm: SIGNATURE_ALGORITHM.to_string(),
        key_id: key_id_from_pubkey(&pubkey_bytes),
        role,
        public_key_hex: hex::encode(pubkey_bytes),
        signature_hex: hex::encode(signature.to_bytes()),
        payload_sha256: payload_sha256.to_string(),
        signed_at,
    })
}

/// Verifies a `manifest.sig` envelope against `expected_payload_sha256` and `policy` using
/// `VerifyingKey::verify_strict()`.
pub fn verify_envelope_with_policy(
    envelope: &SignatureEnvelope,
    expected_payload_sha256: &str,
    policy: &TrustPolicy,
) -> Result<TrustTier, TrustError> {
    validate_sha256_hex("expected_payload_sha256", expected_payload_sha256)
        .map_err(|e| TrustError::SignatureInvalid(e.to_string()))?;
    let (pubkey_bytes, sig_bytes) = envelope.validate_format()?;

    // Constant-time payload digest check before trusting metadata.
    let matches_payload = envelope
        .payload_sha256
        .as_bytes()
        .ct_eq(expected_payload_sha256.as_bytes())
        .unwrap_u8()
        == 1;
    if !matches_payload {
        return Err(TrustError::SignatureInvalid(format!(
            "payload SHA-256 mismatch: signature covers {}, package is {}",
            envelope.payload_sha256, expected_payload_sha256
        )));
    }

    if policy.revoked_keys.contains(&pubkey_bytes) {
        return Err(TrustError::SignatureInvalid(format!(
            "signing key {} is revoked",
            envelope.key_id
        )));
    }

    let verifying_key = VerifyingKey::from_bytes(&pubkey_bytes)
        .map_err(|e| TrustError::SignatureInvalid(format!("invalid Ed25519 public key: {e}")))?;
    let signature = Signature::from_bytes(&sig_bytes);

    let message = canonical_signing_message(
        &envelope.payload_sha256,
        envelope.role,
        &envelope.signed_at,
    );

    // ALWAYS use verify_strict() to reject small-order public keys / points and malleability.
    verifying_key
        .verify_strict(message.as_bytes(), &signature)
        .map_err(|e| {
            TrustError::SignatureInvalid(format!("Ed25519 verify_strict() failed: {e}"))
        })?;

    let tier = match envelope.role {
        SignerRole::Hub => {
            if !policy.trusted_hub_keys.contains(&pubkey_bytes) {
                return Err(TrustError::SignatureInvalid(format!(
                    "hub signing key {} is not pinned in trust policy",
                    envelope.key_id
                )));
            }
            TrustTier::HubVerified
        }
        SignerRole::Author => {
            if !policy.trusted_author_keys.contains(&pubkey_bytes) {
                return Err(TrustError::SignatureInvalid(format!(
                    "author signing key {} is not pinned in trust policy",
                    envelope.key_id
                )));
            }
            TrustTier::AuthorSigned
        }
    };

    if tier < policy.min_tier {
        return Err(TrustError::SignatureInvalid(format!(
            "package trust tier `{}` is below policy minimum `{}`",
            tier.as_str(),
            policy.min_tier.as_str()
        )));
    }

    Ok(tier)
}

fn decode_fixed_lower_hex<const N: usize>(field: &str, raw: &str) -> Result<[u8; N], TrustError> {
    if raw.len() != N * 2
        || !raw
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(TrustError::SignatureInvalid(format!(
            "{field} must be {} lowercase hex characters",
            N * 2
        )));
    }
    let mut out = [0u8; N];
    hex::decode_to_slice(raw, &mut out)
        .map_err(|e| TrustError::SignatureInvalid(format!("invalid hex in {field}: {e}")))?;
    Ok(out)
}
