pub mod fixes;
pub mod manifest;
pub mod pe_version;
pub mod scanner;
pub mod traits;

pub use fixes::{
    CheckResult, EvaluatedFix, FIX_SCHEMA_VER, FixCheck, FixMatchRule, FixRecipe, FixRecipeImporter,
    FixVariant, GameProbe, MatchTier, build_probe, enrich_from_umu_csv, evaluate_checks,
    evaluate_recipe, load_catalog, match_catalog, normalize_title, resolve_ci_path, valid_fix_id,
};
pub use manifest::{
    BackendSpec, BinaryArch, CURRENT_SCHEMA_VER, DetectedProfile, DetectedSignal, EngineKind,
    GameManifest, InputProfile, SaveRule, SaveScope,
};
pub use pe_version::{PeVersionInfo, extract_pe_version_info};
pub use scanner::{DefaultScanner, DefaultValidator};
pub use traits::{DirectoryScanner, ManifestImporter, ManifestValidator, ScanError};
