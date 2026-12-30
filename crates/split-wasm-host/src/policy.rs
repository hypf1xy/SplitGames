// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Capability policy derived from a resolved `recipe.toml` v2 plus
//! explicit host-side allowances. Guests never widen this set.

use std::collections::BTreeSet;

use split_handler_spec::{FsReadAlias, FsWriteAlias, NetworkMode, RecipeV2};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Policy {
    pub read_aliases: BTreeSet<String>,
    pub write_aliases: BTreeSet<String>,
    pub allow_patch_ast: bool,
    pub allow_patch_aob: bool,
    pub allow_net_virtual_lan: bool,
    pub allow_net_internet: bool,
    pub allow_window_ipc: bool,
    pub allow_ui_prompt: bool,
}

impl Policy {
    pub fn from_recipe(recipe: &RecipeV2) -> Policy {
        let mut p = Policy::default();
        for a in &recipe.capabilities.fs_read {
            let alias = match a {
                FsReadAlias::GameDir => "gamedir",
                FsReadAlias::Mods => "mod_overlay",
                FsReadAlias::Runtime => "tmp",
            };
            p.read_aliases.insert(alias.into());
        }
        for a in &recipe.capabilities.fs_write {
            let alias = match a {
                FsWriteAlias::Saves => Some("saves"),
                FsWriteAlias::WinData => Some("windata"),
                FsWriteAlias::Home => Some("config"),
                FsWriteAlias::Tmp => Some("tmp"),
                FsWriteAlias::Prefix => None,
            };
            if let Some(alias) = alias {
                p.write_aliases.insert(alias.into());
            }
        }
        match recipe.capabilities.network {
            NetworkMode::Lan | NetworkMode::VirtualLanOnly => p.allow_net_virtual_lan = true,
            NetworkMode::Internet => {
                p.allow_net_internet = true;
                p.allow_net_virtual_lan = true;
            }
            NetworkMode::None | NetworkMode::Loopback => {}
        }
        // Readiness polling is host-side and does not expose guest network
        // or filesystem access; allowed by default.
        p.allow_window_ipc = true;
        p
    }

    pub fn with_extra_read(mut self, aliases: &[String]) -> Self {
        for a in aliases {
            self.read_aliases.insert(a.clone());
        }
        self
    }

    pub fn with_extra_write(mut self, aliases: &[String]) -> Self {
        for a in aliases {
            self.write_aliases.insert(a.clone());
        }
        self
    }

    pub fn allow_read(&self, alias: &str) -> bool {
        self.read_aliases.contains(alias)
    }

    pub fn allow_write(&self, alias: &str) -> bool {
        self.write_aliases.contains(alias)
    }
}
