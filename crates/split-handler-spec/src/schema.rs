// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use schemars::JsonSchema;
use schemars::generate::SchemaSettings;

use crate::error::SpecError;
use crate::lock::RecipeLock;
use crate::plan::PlanLock;
use crate::receipt::{CompatReportEntry, VerificationReceipt};
use crate::recipe::RecipeV2;

/// Generates a deterministic JSON Schema Draft 2020-12 document for `T`.
pub fn generate_schema_json<T: JsonSchema>() -> Result<String, SpecError> {
    let settings = SchemaSettings::draft2020_12();
    let generator = settings.into_generator();
    let schema = generator.into_root_schema_for::<T>();
    let mut rendered =
        serde_json::to_string_pretty(&schema).map_err(|e| SpecError::Serialize(e.to_string()))?;
    rendered.push('\n');
    Ok(rendered)
}

pub fn recipe_v2_schema_json() -> Result<String, SpecError> {
    generate_schema_json::<RecipeV2>()
}

pub fn recipe_lock_v1_schema_json() -> Result<String, SpecError> {
    generate_schema_json::<RecipeLock>()
}

pub fn plan_lock_v1_schema_json() -> Result<String, SpecError> {
    generate_schema_json::<PlanLock>()
}

pub fn compat_report_v1_schema_json() -> Result<String, SpecError> {
    generate_schema_json::<CompatReportEntry>()
}

pub fn receipt_v1_schema_json() -> Result<String, SpecError> {
    generate_schema_json::<VerificationReceipt>()
}
