// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use schemars::Schema;
use schemars::SchemaGenerator;
use schemars::json_schema;
use serde::de;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// RFC 3339 timestamp validated via `time::OffsetDateTime` (no `chrono` dependency).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Timestamp(String);

impl Timestamp {
    pub fn parse(input: &str) -> Result<Self, time::error::Parse> {
        let _ = OffsetDateTime::parse(input, &Rfc3339)?;
        Ok(Self(input.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn to_offset_datetime(&self) -> OffsetDateTime {
        OffsetDateTime::parse(&self.0, &Rfc3339).expect("Timestamp is validated on construction")
    }

    pub fn now_utc() -> Result<Self, String> {
        let formatted = OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .map_err(|e| format!("failed to format UTC timestamp: {e}"))?;
        Ok(Self(formatted))
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Timestamp {
    type Err = time::error::Parse;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw)
            .map_err(|e| de::Error::custom(format!("invalid RFC 3339 timestamp `{raw}`: {e}")))
    }
}

impl JsonSchema for Timestamp {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("Rfc3339Timestamp")
    }

    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "format": "date-time",
            "description": "RFC 3339 timestamp"
        })
    }
}

/// Capability tier matrix defined in Section 6.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CapabilityTier {
    /// Pure declarative config + restricted network (`none`/`loopback`/`lan`).
    Tier0,
    /// Tier 0 + signed, fuel/memory-limited Wasm hook in `split-wasm-host`.
    Tier1,
    /// Tier 1 + SHA-256 locked external emulator/mod layer (`recipe.lock`).
    Tier2,
    /// Tier 2 + NetNS (`10.200.0.0/24`) or explicitly approved `internet`.
    Tier3,
    /// Unsandboxed legacy helper exception; never eligible for Hub Verified badge.
    Legacy,
}

impl CapabilityTier {
    pub const fn max_of(a: Self, b: Self) -> Self {
        if (a as u8) >= (b as u8) { a } else { b }
    }
}

impl fmt::Display for CapabilityTier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Tier0 => "tier0",
            Self::Tier1 => "tier1",
            Self::Tier2 => "tier2",
            Self::Tier3 => "tier3",
            Self::Legacy => "legacy",
        };
        f.write_str(label)
    }
}

/// Allowed read-only filesystem aliases for `capabilities.fs_read`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub enum FsReadAlias {
    #[serde(rename = "$GAMEDIR")]
    GameDir,
    #[serde(rename = "$MODS")]
    Mods,
    #[serde(rename = "$RUNTIME")]
    Runtime,
}

/// Allowed writable filesystem aliases for `capabilities.fs_write` (`$GAMEDIR` is excluded).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub enum FsWriteAlias {
    #[serde(rename = "$SAVES")]
    Saves,
    #[serde(rename = "$WINDATA")]
    WinData,
    #[serde(rename = "$HOME")]
    Home,
    #[serde(rename = "$PREFIX")]
    Prefix,
    #[serde(rename = "$TMP")]
    Tmp,
}

/// Network access ceiling for a recipe.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum NetworkMode {
    #[default]
    None,
    Loopback,
    Lan,
    VirtualLanOnly,
    Internet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Tcp,
    Udp,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PortRule {
    pub proto: Protocol,
    pub port: u16,
    #[serde(default = "default_true")]
    pub allow_bind: bool,
    #[serde(default = "default_true")]
    pub allow_connect: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum GameMode {
    #[default]
    MultiInstance,
    SingleCopyMod,
    HybridRemote,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum StoreKind {
    Steam,
    Epic,
    Gog,
    Itch,
    Local,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RunnerKind {
    #[default]
    Umu,
    NativeLinux,
    Emulator,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum NtsyncMode {
    #[default]
    Auto,
    Require,
    Off,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum VfsStrategy {
    #[default]
    Auto,
    KernelOverlayfs,
    Reflink,
    FuseOverlayfs,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SingleInstanceLock {
    #[default]
    None,
    SeparatePrefix,
    Bypass,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamp_validates_rfc3339() {
        let ok = Timestamp::parse("2026-12-26T16:00:00Z").unwrap();
        assert_eq!(ok.as_str(), "2026-12-26T16:00:00Z");
        assert!(Timestamp::parse("2026-12-26 16:00:00").is_err());
        assert!(Timestamp::parse("not-a-date").is_err());
    }

    #[test]
    fn tier_ordering_is_monotonic() {
        assert!(CapabilityTier::Tier0 < CapabilityTier::Tier1);
        assert!(CapabilityTier::Tier1 < CapabilityTier::Tier2);
        assert!(CapabilityTier::Tier2 < CapabilityTier::Tier3);
        assert!(CapabilityTier::Tier3 < CapabilityTier::Legacy);
        assert_eq!(
            CapabilityTier::max_of(CapabilityTier::Tier1, CapabilityTier::Tier3),
            CapabilityTier::Tier3
        );
    }
}
