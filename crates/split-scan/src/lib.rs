pub mod manifest;
pub mod scanner;
pub mod traits;

pub use manifest::{
    BackendSpec, BinaryArch, CURRENT_SCHEMA_VER, DetectedProfile, DetectedSignal, EngineKind,
    GameManifest, InputProfile, SaveRule, SaveScope,
};
pub use scanner::{DefaultScanner, DefaultValidator};
pub use traits::{DirectoryScanner, ManifestImporter, ManifestValidator, ScanError};
