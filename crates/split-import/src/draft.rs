// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Draft assembly: renders, validates with `split-handler-spec`, and
//! generates `MIGRATION_NOTES.md`.

use split_handler_spec::{MixinRegistry, parse_recipe_toml, resolve_recipe_toml};

use crate::error::ImportError;
use crate::render::{RenderInput, render_toml};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    PartyDeck,
    Nucleus,
    Janus,
}

impl SourceKind {
    pub fn label(self) -> &'static str {
        match self {
            SourceKind::PartyDeck => "PartyDeck (.pd2 / handler.json v3)",
            SourceKind::Nucleus => "Nucleus (.js / .nc)",
            SourceKind::Janus => "Janus (.js)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImportedDraft {
    pub slug: String,
    pub toml: String,
    pub notes: String,
    pub warnings: Vec<String>,
    pub source_kind: SourceKind,
    pub source_path: String,
}

pub fn build_draft(
    kind: SourceKind,
    source_path: &str,
    input: RenderInput,
    warnings: Vec<String>,
    extra_notes: Vec<String>,
    hook_notes: Vec<String>,
) -> Result<ImportedDraft, ImportError> {
    let toml = render_toml(&input);
    parse_recipe_toml(&toml).map_err(|e| ImportError::Validation(e.to_string()))?;
    resolve_recipe_toml(&toml, &MixinRegistry::builtin()).map_err(|e| {
        ImportError::Validation(e.to_string())
    })?;
    let notes = render_notes(kind, source_path, &warnings, &extra_notes, &hook_notes);
    Ok(ImportedDraft {
        slug: input.slug,
        toml,
        notes,
        warnings,
        source_kind: kind,
        source_path: source_path.to_string(),
    })
}

fn render_notes(
    kind: SourceKind,
    source_path: &str,
    warnings: &[String],
    extra_notes: &[String],
    hook_notes: &[String],
) -> String {
    let mut out = String::from(
        "# Migration Notes\n\nThis draft was generated statically (no JavaScript was executed).\n\
         Review every entry below before using the draft. The source handler file was not copied.\n\n",
    );
    out.push_str(&format!("- Source kind: `{}`\n- Source path: `{}`\n", kind.label(), source_path));
    if !warnings.is_empty() {
        out.push_str("\n## Warnings\n\n");
        for w in warnings {
            out.push_str(&format!("- {w}\n"));
        }
    }
    if !extra_notes.is_empty() {
        out.push_str("\n## Unmapped / preserved fields\n\n");
        for n in extra_notes {
            out.push_str(&format!("- {n}\n"));
        }
    }
    if !hook_notes.is_empty() {
        out.push_str("\n## Hooks (not converted)\n\n");
        for h in hook_notes {
            out.push_str(&format!("- `# TODO(wasm-hook)` {h}\n"));
        }
    }
    if warnings.is_empty() && extra_notes.is_empty() && hook_notes.is_empty() {
        out.push_str("\nNo unmapped fields or hooks were detected.\n");
    }
    out
}
