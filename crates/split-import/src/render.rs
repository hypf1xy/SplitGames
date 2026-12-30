// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Renders a validated `splitgames.recipe/v2` draft with `toml_edit`
//! (same pattern as `split-core::handler_migrate`).

use std::collections::BTreeMap;

use split_handler_spec::{
    FsWriteAlias, NetworkMode, OptionSpec, ResizePolicy, RunnerKind, StoreKind,
};

pub struct RenderInput {
    pub slug: String,
    pub name: String,
    pub authors: Vec<String>,
    pub min_players: u8,
    pub max_players: u8,
    pub steam_appid: Option<u32>,
    pub store: Option<StoreKind>,
    pub exe_names: Vec<String>,
    pub extends: Vec<String>,
    pub fs_write: Vec<FsWriteAlias>,
    pub network: NetworkMode,
    pub exe: String,
    pub runner: RunnerKind,
    pub umu_gameid: Option<String>,
    pub umu_store: Option<String>,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub on_resize: ResizePolicy,
    pub stagger_ms: Option<u64>,
    pub options: Vec<OptionSpec>,
}

pub fn render_toml(input: &RenderInput) -> String {
    let mut doc = toml_edit::DocumentMut::new();
    doc.insert("schema", toml_edit::value("splitgames.recipe/v2"));
    if !input.extends.is_empty() {
        let mut arr = toml_edit::Array::new();
        for ext in &input.extends {
            arr.push(ext.as_str());
        }
        doc.insert("extends", toml_edit::Item::Value(toml_edit::Value::Array(arr)));
    }

    let mut meta = toml_edit::Table::new();
    meta.insert("slug", toml_edit::value(input.slug.as_str()));
    meta.insert("name", toml_edit::value(input.name.as_str()));
    meta.insert("version", toml_edit::value("2.0.0"));
    meta.insert("min_players", toml_edit::value(i64::from(input.min_players)));
    meta.insert("max_players", toml_edit::value(i64::from(input.max_players)));
    if !input.authors.is_empty() {
        let mut arr = toml_edit::Array::new();
        for a in &input.authors {
            arr.push(a.as_str());
        }
        meta.insert("authors", toml_edit::Item::Value(toml_edit::Value::Array(arr)));
    }
    doc.insert("meta", toml_edit::Item::Table(meta));

    let mut match_tbl = toml_edit::Table::new();
    if let Some(appid) = input.steam_appid {
        match_tbl.insert("steam_appid", toml_edit::value(i64::from(appid)));
    }
    if let Some(store) = input.store {
        let st = match store {
            StoreKind::Steam => "steam",
            StoreKind::Gog => "gog",
            StoreKind::Epic => "epic",
            StoreKind::Itch => "itch",
            StoreKind::Local => "local",
        };
        match_tbl.insert("store", toml_edit::value(st));
    }
    let mut exe_arr = toml_edit::Array::new();
    for ex in &input.exe_names {
        exe_arr.push(ex.as_str());
    }
    match_tbl.insert("exe_names", toml_edit::Item::Value(toml_edit::Value::Array(exe_arr)));
    doc.insert("match", toml_edit::Item::Table(match_tbl));

    let mut caps = toml_edit::Table::new();
    let mut fr = toml_edit::Array::new();
    fr.push("$GAMEDIR");
    caps.insert("fs_read", toml_edit::Item::Value(toml_edit::Value::Array(fr)));
    let mut fw = toml_edit::Array::new();
    for w in &input.fs_write {
        fw.push(match w {
            FsWriteAlias::Saves => "$SAVES",
            FsWriteAlias::WinData => "$WINDATA",
            FsWriteAlias::Home => "$HOME",
            FsWriteAlias::Prefix => "$PREFIX",
            FsWriteAlias::Tmp => "$TMP",
        });
    }
    caps.insert("fs_write", toml_edit::Item::Value(toml_edit::Value::Array(fw)));
    let net_str = match input.network {
        NetworkMode::None => "none",
        NetworkMode::Loopback => "loopback",
        NetworkMode::Lan => "lan",
        NetworkMode::VirtualLanOnly => "virtual_lan_only",
        NetworkMode::Internet => "internet",
    };
    caps.insert("network", toml_edit::value(net_str));
    doc.insert("capabilities", toml_edit::Item::Table(caps));

    let mut launch = toml_edit::Table::new();
    launch.insert("exe", toml_edit::value(input.exe.as_str()));
    let runner_str = match input.runner {
        RunnerKind::Umu => "umu",
        RunnerKind::NativeLinux => "native-linux",
        RunnerKind::Emulator => "emulator",
    };
    launch.insert("runner", toml_edit::value(runner_str));
    if let Some(gid) = &input.umu_gameid {
        launch.insert("umu_gameid", toml_edit::value(gid.as_str()));
    }
    if let Some(st) = &input.umu_store {
        launch.insert("umu_store", toml_edit::value(st.as_str()));
    }
    if !input.args.is_empty() {
        let mut a_arr = toml_edit::Array::new();
        for a in &input.args {
            a_arr.push(a.as_str());
        }
        launch.insert("args", toml_edit::Item::Value(toml_edit::Value::Array(a_arr)));
    }
    if !input.env.is_empty() {
        let mut env_tbl = toml_edit::InlineTable::new();
        for (k, v) in &input.env {
            env_tbl.insert(k.as_str(), toml_edit::Value::from(v.as_str()));
        }
        launch.insert("env", toml_edit::Item::Value(toml_edit::Value::InlineTable(env_tbl)));
    }
    let mut all_of = toml_edit::Array::new();
    all_of.push("gamescope_ready_fd");
    let mut wm = toml_edit::InlineTable::new();
    wm.insert("timeout_ms", toml_edit::Value::from(30_000_i64));
    let mut wm_wrap = toml_edit::InlineTable::new();
    wm_wrap.insert("window_mapped", toml_edit::Value::InlineTable(wm));
    all_of.push(toml_edit::Value::InlineTable(wm_wrap));
    let mut ready = toml_edit::InlineTable::new();
    ready.insert("all_of", toml_edit::Value::Array(all_of));
    launch.insert("ready_when", toml_edit::Item::Value(toml_edit::Value::InlineTable(ready)));
    doc.insert("launch", toml_edit::Item::Table(launch));

    if input.stagger_ms.is_some() || input.on_resize != ResizePolicy::None {
        let mut lifecycle = toml_edit::Table::new();
        if let Some(ms) = input.stagger_ms {
            lifecycle.insert("boot_policy", toml_edit::value("stagger_ms"));
            lifecycle.insert("stagger_ms", toml_edit::value(ms as i64));
        }
        let on_resize = match input.on_resize {
            ResizePolicy::None => "none",
            ResizePolicy::RestartSeat => "restart_seat",
            ResizePolicy::NotifyBridge => "notify_bridge",
            ResizePolicy::WasmHook => "wasm_hook",
        };
        lifecycle.insert("on_resize", toml_edit::value(on_resize));
        doc.insert("lifecycle", toml_edit::Item::Table(lifecycle));
    }

    if !input.options.is_empty() {
        let mut aot = toml_edit::ArrayOfTables::new();
        for opt in &input.options {
            let mut tbl = toml_edit::Table::new();
            tbl.insert("id", toml_edit::value(opt.id.as_str()));
            let typ = match opt.option_type {
                split_handler_spec::OptionType::Bool => "bool",
                split_handler_spec::OptionType::Enum => "enum",
                split_handler_spec::OptionType::Int => "int",
                split_handler_spec::OptionType::String => "string",
            };
            tbl.insert("type", toml_edit::value(typ));
            if let Some(s) = opt.default.as_str() {
                tbl.insert("default", toml_edit::value(s));
            } else if let Some(b) = opt.default.as_bool() {
                tbl.insert("default", toml_edit::value(b));
            } else if let Some(n) = opt.default.as_i64() {
                tbl.insert("default", toml_edit::value(n));
            }
            tbl.insert("label", toml_edit::value(opt.label.as_str()));
            if !opt.choices.is_empty() {
                let mut ch = toml_edit::Array::new();
                for c in &opt.choices {
                    ch.push(c.as_str());
                }
                tbl.insert("choices", toml_edit::Item::Value(toml_edit::Value::Array(ch)));
            }
            aot.push(tbl);
        }
        doc.insert("options", toml_edit::Item::ArrayOfTables(aot));
    }

    format!(
        "# SPDX-FileCopyrightText: 2026 SplitGames Contributors\n# SPDX-License-Identifier: GPL-3.0-or-later\n{}",
        doc
    )
}
