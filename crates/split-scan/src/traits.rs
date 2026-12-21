use crate::manifest::{DetectedProfile, GameManifest};
use std::path::Path;

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("G/Ç hatası: {0}")]
    Io(#[from] std::io::Error),
    #[error("Şema sürümü desteklenmiyor: {0}")]
    UnsupportedSchema(u32),
    #[error("Tarif ayrıştırılamadı: {0}")]
    Parse(String),
    #[error("Oyun çalıştırılabilir dosyası bulunamadı")]
    ExecutableNotFound,
}

/// Statically inspects a game directory and produces a draft `GameManifest`.
pub trait DirectoryScanner {
    fn scan(&self, game_root: &Path, max_depth: usize) -> Result<DetectedProfile, ScanError>;
}

/// Converts external or legacy declarative recipes into canonical `GameManifest`.
pub trait ManifestImporter {
    fn can_import(&self, raw: &str) -> bool;
    fn import(&self, raw: &str) -> Result<GameManifest, ScanError>;
}

/// Checks manifest consistency with local rules and returns non-fatal warnings.
pub trait ManifestValidator {
    fn validate(&self, manifest: &GameManifest) -> Result<Vec<String>, ScanError>;
}
