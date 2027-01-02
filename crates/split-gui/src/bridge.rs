#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;

        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;

        include!("cpp/helper.h");
        fn sg_copy_to_clipboard(text: &QString);
        fn sg_open_local_path(path: &QString) -> bool;
        fn sg_set_app_icon();
        fn sg_set_app_version(version: &QString);
        fn sg_format_key_sequence(key: i32, modifiers: i32) -> QString;
    }

    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(i32, win_width, cxx_name = "winWidth")]
        #[qproperty(i32, win_height, cxx_name = "winHeight")]
        #[qproperty(QString, ui_theme, cxx_name = "uiTheme")]
        #[qproperty(QString, ui_lang, cxx_name = "uiLang")]
        #[qproperty(QString, window_mode, cxx_name = "windowMode")]
        #[qproperty(i32, normal_width, cxx_name = "normalWidth")]
        #[qproperty(i32, normal_height, cxx_name = "normalHeight")]
        #[qproperty(QString, wallpaper_url, cxx_name = "wallpaperUrl")]
        #[qproperty(QString, wallpaper_mode, cxx_name = "wallpaperMode")]
        #[qproperty(QString, sc_launch, cxx_name = "scLaunch")]
        #[qproperty(QString, sc_stop, cxx_name = "scStop")]
        #[qproperty(QString, sc_swap, cxx_name = "scSwap")]
        #[qproperty(QString, sc_refresh, cxx_name = "scRefresh")]
        #[qproperty(QString, sc_fullscreen, cxx_name = "scFullscreen")]
        #[qproperty(QString, gp_confirm, cxx_name = "gpConfirm")]
        #[qproperty(QString, gp_back, cxx_name = "gpBack")]
        #[qproperty(QString, gp_layout, cxx_name = "gpLayout")]
        #[qproperty(QString, gp_swap, cxx_name = "gpSwap")]
        #[qproperty(QString, gp_prev_page, cxx_name = "gpPrevPage")]
        #[qproperty(QString, gp_next_page, cxx_name = "gpNextPage")]
        #[qproperty(QString, gp_players_dec, cxx_name = "gpPlayersDec")]
        #[qproperty(QString, gp_players_inc, cxx_name = "gpPlayersInc")]
        #[qproperty(QString, gp_options, cxx_name = "gpOptions")]
        #[qproperty(QString, gp_fullscreen, cxx_name = "gpFullscreen")]
        #[qproperty(QString, ui_cfg_json, cxx_name = "uiCfgJson")]
        #[qproperty(bool, hide_on_launch, cxx_name = "hideOnLaunch")]
        #[qproperty(bool, minimize_on_close, cxx_name = "minimizeOnClose")]
        #[qproperty(bool, log_open_default, cxx_name = "logOpenDefault")]
        #[qproperty(bool, pad_nav, cxx_name = "padNav")]
        #[qproperty(bool, default_use_gamescope, cxx_name = "defaultUseGamescope")]
        #[qproperty(bool, warn_unsaved_nav, cxx_name = "warnUnsavedNav")]
        #[qproperty(i32, prune_backups_keep, cxx_name = "pruneBackupsKeep")]
        #[qproperty(bool, tray_available, cxx_name = "trayAvailable")]
        #[qproperty(bool, smoke_mode, cxx_name = "smokeMode")]
        #[qproperty(i32, active_tasks, cxx_name = "activeTasks")]
        #[qproperty(QString, home_url, cxx_name = "homeUrl")]
        #[qproperty(QString, goldberg_url, cxx_name = "goldbergUrl")]
        #[qproperty(QString, runners_url, cxx_name = "runnersUrl")]
        #[qproperty(QString, steam_dir_url, cxx_name = "steamDirUrl")]
        #[qproperty(QString, status_message, cxx_name = "statusMessage")]
        #[qproperty(QString, net_state, cxx_name = "netState")]
        #[qproperty(QString, relay_state, cxx_name = "relayState")]
        #[qproperty(i32, pad_count, cxx_name = "padCount")]
        #[qproperty(QString, ram_text, cxx_name = "ramText")]
        #[qproperty(i32, ram_level, cxx_name = "ramLevel")]
        #[qproperty(QString, relay_stats, cxx_name = "relayStats")]
        #[qproperty(QString, gui_log_text, cxx_name = "guiLogText")]
        #[qproperty(QString, log_file_text, cxx_name = "logFileText")]
        #[qproperty(QString, log_sources_json, cxx_name = "logSourcesJson")]
        #[qproperty(i32, game_count, cxx_name = "gameCount")]
        #[qproperty(QString, selected_slug, cxx_name = "selectedSlug")]
        #[qproperty(QString, monitors_json, cxx_name = "monitorsJson")]
        #[qproperty(QString, sys_json, cxx_name = "sysJson")]
        #[qproperty(bool, has_gs_evdev, cxx_name = "hasGsEvdev")]
        #[qproperty(QString, preview_slots_json, cxx_name = "previewSlotsJson")]
        #[qproperty(QString, preview_mon_label, cxx_name = "previewMonLabel")]
        #[qproperty(QString, pad_map_text, cxx_name = "padMapText")]
        #[qproperty(bool, selected_running, cxx_name = "selectedRunning")]
        #[qproperty(QString, selected_state_text, cxx_name = "selectedStateText")]
        #[qproperty(bool, any_session_running, cxx_name = "anySessionRunning")]
        #[qproperty(QString, pad_test_text, cxx_name = "padTestText")]
        #[qproperty(i32, pad_test_level, cxx_name = "padTestLevel")]
        #[qproperty(bool, assign_mode, cxx_name = "assignMode")]
        #[qproperty(i32, selected_pad_row, cxx_name = "selectedPadRow")]
        #[qproperty(QString, runners_json, cxx_name = "runnersJson")]
        #[qproperty(QString, lutris_json, cxx_name = "lutrisJson")]
        #[qproperty(QString, disk_usage_json, cxx_name = "diskUsageJson")]
        #[qproperty(QString, handlers_json, cxx_name = "handlersJson")]
        #[qproperty(QString, audio_sinks_json, cxx_name = "audioSinksJson")]
        #[qproperty(QString, kbm_devices_json, cxx_name = "kbmDevicesJson")]
        #[qproperty(QString, recipe_index_url, cxx_name = "recipeIndexUrl")]
        type SplitApp = super::SplitAppRust;

        #[qsignal]
        #[cxx_name = "trayToggleRequested"]
        fn tray_toggle_requested(self: Pin<&mut SplitApp>);
        #[qsignal]
        #[cxx_name = "ipcShowRequested"]
        fn ipc_show_requested(self: Pin<&mut SplitApp>);
        #[qsignal]
        #[cxx_name = "forceQuitRequested"]
        fn force_quit_requested(self: Pin<&mut SplitApp>);
        #[qsignal]
        #[cxx_name = "cliTaskFinished"]
        fn cli_task_finished(self: Pin<&mut SplitApp>, kind: QString, code: i32);
        #[qsignal]
        #[cxx_name = "padNavAction"]
        fn pad_nav_action(self: Pin<&mut SplitApp>, action: QString);
        #[qsignal]
        #[cxx_name = "gameSaved"]
        fn game_saved(self: Pin<&mut SplitApp>, slug: QString);
        #[qsignal]
        #[cxx_name = "gamesModelUpdated"]
        fn games_model_updated(self: Pin<&mut SplitApp>);
        #[qsignal]
        #[cxx_name = "padsModelUpdated"]
        fn pads_model_updated(self: Pin<&mut SplitApp>);
        #[qsignal]
        #[cxx_name = "profilesModelUpdated"]
        fn profiles_model_updated(self: Pin<&mut SplitApp>);
        #[qsignal]
        #[cxx_name = "recipeOptionsModelUpdated"]
        fn recipe_options_model_updated(self: Pin<&mut SplitApp>, slug: QString);
        #[qsignal]
        #[cxx_name = "trustCardModelUpdated"]
        fn trust_card_model_updated(self: Pin<&mut SplitApp>, slug: QString);
        #[qsignal]
        #[cxx_name = "nativePicked"]
        fn native_picked(self: Pin<&mut SplitApp>, token: QString, path: QString);
        #[qsignal]
        #[cxx_name = "nativePickerFallback"]
        fn native_picker_fallback(self: Pin<&mut SplitApp>, token: QString);

        #[qinvokable]
        #[cxx_name = "refreshAll"]
        fn refresh_all(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "pollStatus"]
        fn poll_status(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "refreshRelayStats"]
        fn refresh_relay_stats(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "selectGame"]
        fn select_game(self: Pin<&mut SplitApp>, slug: &QString);
        #[qinvokable]
        #[cxx_name = "updatePreview"]
        fn update_preview(
            self: Pin<&mut SplitApp>,
            players: i32,
            vertical_2p: bool,
            force_split: bool,
        );
        #[qinvokable]
        #[cxx_name = "swapPreviewPads"]
        fn swap_preview_pads(
            self: Pin<&mut SplitApp>,
            a: i32,
            b: i32,
            players: i32,
            vertical_2p: bool,
            force_split: bool,
        );
        #[qinvokable]
        #[cxx_name = "resetLaunchPads"]
        fn reset_launch_pads(
            self: Pin<&mut SplitApp>,
            players: i32,
            vertical_2p: bool,
            force_split: bool,
        );
        #[qinvokable]
        #[cxx_name = "launchSelected"]
        fn launch_selected(
            self: Pin<&mut SplitApp>,
            players: i32,
            vertical_2p: bool,
            force_split: bool,
            use_gamescope: bool,
            netns_cur: bool,
            dbus_ovr: &QString,
            wl_ovr: &QString,
            dev_ovr: &QString,
            wm_ovr: &QString,
            mon_ovr: i32,
        );
        #[qinvokable]
        #[cxx_name = "swapLiveScreens"]
        fn swap_live_screens(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "stopSelected"]
        fn stop_selected(self: Pin<&mut SplitApp>, debug_env: bool);
        #[qinvokable]
        #[cxx_name = "stopAll"]
        fn stop_all(self: Pin<&mut SplitApp>, debug_env: bool);
        #[qinvokable]
        #[cxx_name = "runToolAction"]
        fn run_tool_action(self: Pin<&mut SplitApp>, label: &QString, args: &QStringList);
        #[qinvokable]
        #[cxx_name = "movePad"]
        fn move_pad(self: Pin<&mut SplitApp>, row: i32, delta: i32);
        #[qinvokable]
        #[cxx_name = "swapPadOrder"]
        fn swap_pad_order(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "resetPadOrder"]
        fn reset_pad_order(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "toggleAssignMode"]
        fn toggle_assign_mode(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "setProfileSteamId"]
        fn set_profile_steam_id(self: Pin<&mut SplitApp>, name: &QString, sid: &QString)
        -> QString;
        #[qinvokable]
        #[cxx_name = "setSidebarToggles"]
        fn set_sidebar_toggles(
            self: Pin<&mut SplitApp>,
            hide_on_launch: bool,
            minimize_on_close: bool,
            pad_nav: bool,
        );
        #[qinvokable]
        #[cxx_name = "syncGamepad"]
        fn sync_gamepad(
            self: Pin<&mut SplitApp>,
            test_on: bool,
            nav_wanted: bool,
            page_index: i32,
            window_active: bool,
            window_visible: bool,
        );
        #[qinvokable]
        #[cxx_name = "tailLog"]
        fn tail_log(self: Pin<&mut SplitApp>, path: &QString);
        #[qinvokable]
        #[cxx_name = "clearGuiLog"]
        fn clear_gui_log(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "copyText"]
        fn copy_text(self: Pin<&mut SplitApp>, text: &QString, toast: &QString);
        #[qinvokable]
        #[cxx_name = "openFolder"]
        fn open_folder(self: Pin<&mut SplitApp>, kind: &QString);
        #[qinvokable]
        #[cxx_name = "openPath"]
        fn open_path(self: Pin<&mut SplitApp>, path: &QString);
        #[qinvokable]
        #[cxx_name = "saveState"]
        fn save_state(self: Pin<&mut SplitApp>, width: i32, height: i32, log_open: bool);
        #[qinvokable]
        #[cxx_name = "prepareQuit"]
        fn prepare_quit(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "changeUiLang"]
        fn change_ui_lang(self: Pin<&mut SplitApp>, lang: &QString);
        #[qinvokable]
        #[cxx_name = "formatKeySequence"]
        fn format_key_sequence(self: &SplitApp, key: i32, modifiers: i32) -> QString;
        #[qinvokable]
        #[cxx_name = "setKeyBinding"]
        fn set_key_binding(self: Pin<&mut SplitApp>, action: &QString, seq: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "resetKeyBindings"]
        fn reset_key_bindings(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "setPadBinding"]
        fn set_pad_binding(self: Pin<&mut SplitApp>, action: &QString, button: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "resetPadBindings"]
        fn reset_pad_bindings(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "setWallpaper"]
        fn set_wallpaper(self: Pin<&mut SplitApp>, src_path: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "clearWallpaper"]
        fn clear_wallpaper(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "resetWallpaperDefault"]
        fn reset_wallpaper_default(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "saveWindowState"]
        fn save_window_state(
            self: Pin<&mut SplitApp>,
            normal_w: i32,
            normal_h: i32,
            mode: &QString,
            log_open: bool,
        );
        #[qinvokable]
        #[cxx_name = "showTrayNotify"]
        fn show_tray_notify(self: Pin<&mut SplitApp>, msg: &QString);

        #[qinvokable]
        #[cxx_name = "urlToPath"]
        fn url_to_path(self: &SplitApp, url: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "pathToUrl"]
        fn path_to_url(self: &SplitApp, path: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "isValidSlug"]
        fn is_valid_slug(self: &SplitApp, slug: &QString) -> bool;
        #[qinvokable]
        #[cxx_name = "exeRelativeToRoot"]
        fn exe_relative_to_root(self: &SplitApp, exe_url: &QString, root_path: &QString)
        -> QString;
        #[qinvokable]
        #[cxx_name = "loadGameJson"]
        fn load_game_json(self: &SplitApp, slug: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "saveGameJson"]
        fn save_game_json_inv(
            self: Pin<&mut SplitApp>,
            slug: &QString,
            json_str: &QString,
        ) -> QString;
        #[qinvokable]
        #[cxx_name = "refreshEditorAux"]
        fn refresh_editor_aux(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "loadEmuCfgJson"]
        fn load_emu_cfg_json(self: &SplitApp, slug: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "applyEmuCfg"]
        fn apply_emu_cfg(self: &SplitApp, slug: &QString, payload_json: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "refreshManagerData"]
        fn refresh_manager_data(self: Pin<&mut SplitApp>);
        #[qinvokable]
        #[cxx_name = "listPluginsJson"]
        fn list_plugins_json(self: &SplitApp, slug: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "createHandlerTemplate"]
        fn create_handler_template(self: Pin<&mut SplitApp>, slug: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "deleteHandler"]
        fn delete_handler(self: Pin<&mut SplitApp>, path: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "factoryUiCfgJson"]
        fn factory_ui_cfg_json(self: &SplitApp) -> QString;
        #[qinvokable]
        #[cxx_name = "saveGlobalSettings"]
        fn save_global_settings(self: Pin<&mut SplitApp>, json_str: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "applyEmergencyShortcut"]
        fn apply_emergency_shortcut(self: &SplitApp, shortcut: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "scanGameDir"]
        fn scan_game_dir(self: &SplitApp, path_or_url: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "fixesCatalogJson"]
        fn fixes_catalog_json(self: &SplitApp, slug: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "applyFixJson"]
        fn apply_fix_json(
            self: Pin<&mut SplitApp>,
            slug: &QString,
            fix_id: &QString,
            variant_id: &QString,
            confirm_low_conf: bool,
        ) -> QString;
        #[qinvokable]
        #[cxx_name = "importFixFile"]
        fn import_fix_file(self: Pin<&mut SplitApp>, path_or_url: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "loadRecipeOptions"]
        fn load_recipe_options(self: Pin<&mut SplitApp>, slug: &QString);
        #[qinvokable]
        #[cxx_name = "loadTrustCard"]
        fn load_trust_card(self: Pin<&mut SplitApp>, slug: &QString);
        #[qinvokable]
        #[cxx_name = "approveTrustUpdate"]
        fn approve_trust_update(self: Pin<&mut SplitApp>, slug: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "inspectSghTrust"]
        fn inspect_sgh_trust(self: Pin<&mut SplitApp>, path: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "setRecipeOption"]
        fn set_recipe_option(
            self: Pin<&mut SplitApp>,
            slug: &QString,
            opt_id: &QString,
            value: &QString,
        ) -> QString;
        #[qinvokable]
        #[cxx_name = "stepRecipeOption"]
        fn step_recipe_option(
            self: Pin<&mut SplitApp>,
            slug: &QString,
            opt_id: &QString,
            dir: i32,
        ) -> QString;
        #[qinvokable]
        #[cxx_name = "resetRecipeOptions"]
        fn reset_recipe_options_cmd(self: Pin<&mut SplitApp>, slug: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "loadPerformanceJson"]
        fn load_performance_json(self: &SplitApp, slug: &QString) -> QString;
        #[qinvokable]
        #[cxx_name = "savePerformanceJson"]
        fn save_performance_json(
            self: Pin<&mut SplitApp>,
            slug: &QString,
            json_str: &QString,
        ) -> QString;
        #[qinvokable]
        #[cxx_name = "pickNative"]
        fn pick_native(
            self: Pin<&mut SplitApp>,
            token: &QString,
            mode: &QString,
            title: &QString,
            start_path: &QString,
            filter: &QString,
        );
    }

    impl cxx_qt::Initialize for SplitApp {}
    impl cxx_qt::Threading for SplitApp {}
}

use crate::gamepad::{GamepadHandle, spawn_monitor};
use crate::ipc::{IpcGuard, socket_path, spawn_server};
use crate::runner::spawn_cli;
use crate::prefs::{GuiPrefs, KeyBindings, PadBindings, normalize_lang, normalize_window_mode};
use crate::tray::{SplitTray, spawn_tray};
use core::pin::Pin;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};
use ksni::blocking::Handle as TrayHandle;
use serde_json::{Map, Value, json};
use split_core::atomic::save_game_json;
use split_core::config::{GameConfig, UiConfig, load_all_games_with_warnings};
use split_core::layout::{MonitorRect, compute_layout};
use split_core::paths::SplitPaths;
use split_core::status::{
    LaunchArgs, SessionInfo, SystemSnapshot, build_launch_cmd, clean_env, collect_system_snapshot,
    file_url_to_local_path, find_artwork, fmt_size, get_game_disk_usage, get_log_files,
    get_monitors, get_pads, get_profiles_info, get_relay_stats, list_audio_sinks, list_handlers,
    list_kbm_devices, list_lutris_games, list_overlay_plugins, list_proton_runners,
    path_to_file_url, read_log_tail, set_profile_steamid, update_desktop_shortcut,
};
use split_core::validate::{valid_evdev_path, valid_hex_color, valid_slug, validate_profiles};
use split_trust::{SghPackOptions, TrustPolicy};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub struct SplitAppRust {
    win_width: i32,
    win_height: i32,
    ui_theme: QString,
    ui_lang: QString,
    window_mode: QString,
    normal_width: i32,
    normal_height: i32,
    wallpaper_url: QString,
    wallpaper_mode: QString,
    sc_launch: QString,
    sc_stop: QString,
    sc_swap: QString,
    sc_refresh: QString,
    sc_fullscreen: QString,
    gp_confirm: QString,
    gp_back: QString,
    gp_layout: QString,
    gp_swap: QString,
    gp_prev_page: QString,
    gp_next_page: QString,
    gp_players_dec: QString,
    gp_players_inc: QString,
    gp_options: QString,
    gp_fullscreen: QString,
    gui_prefs: GuiPrefs,
    tray_is_tr: Arc<AtomicBool>,
    mgr_busy: bool,
    ui_cfg_json: QString,
    hide_on_launch: bool,
    minimize_on_close: bool,
    log_open_default: bool,
    pad_nav: bool,
    default_use_gamescope: bool,
    warn_unsaved_nav: bool,
    prune_backups_keep: i32,
    tray_available: bool,
    smoke_mode: bool,
    active_tasks: i32,
    home_url: QString,
    goldberg_url: QString,
    runners_url: QString,
    steam_dir_url: QString,
    status_message: QString,
    net_state: QString,
    relay_state: QString,
    pad_count: i32,
    ram_text: QString,
    ram_level: i32,
    relay_stats: QString,
    gui_log_text: QString,
    log_file_text: QString,
    log_sources_json: QString,
    game_count: i32,
    selected_slug: QString,
    monitors_json: QString,
    sys_json: QString,
    has_gs_evdev: bool,
    preview_slots_json: QString,
    preview_mon_label: QString,
    pad_map_text: QString,
    selected_running: bool,
    selected_state_text: QString,
    any_session_running: bool,
    pad_test_text: QString,
    pad_test_level: i32,
    assign_mode: bool,
    selected_pad_row: i32,
    runners_json: QString,
    lutris_json: QString,
    disk_usage_json: QString,
    handlers_json: QString,
    audio_sinks_json: QString,
    kbm_devices_json: QString,
    recipe_index_url: QString,
    paths: Option<SplitPaths>,
    ui_cfg: UiConfig,
    ui_had_load_err: bool,
    games: Vec<(String, GameConfig)>,
    monitors: Vec<MonitorRect>,
    pads: Vec<Value>,
    sessions: BTreeMap<String, SessionInfo>,
    pad_order: Vec<i32>,
    input_fp: Vec<String>,
    gui_log: Vec<String>,
    last_log_sig: Option<(String, u64, u128)>,
    status_busy: bool,
    relay_busy: bool,
    launch_guard_until: Option<Instant>,
    last_gp_ui: (bool, bool, i32, bool, bool),
    last_gp_sent: Option<(bool, bool, bool, Vec<String>, PadBindings)>,
    assign_picked: Vec<usize>,
    active_counter: Arc<AtomicI32>,
    quitting: Arc<AtomicBool>,
    tray_handle: Option<TrayHandle<SplitTray>>,
    ipc_guard: Option<IpcGuard>,
    gp_handle: Option<GamepadHandle>,
}

impl Default for SplitAppRust {
    fn default() -> Self {
        let def_kb = KeyBindings::default();
        let def_pb = PadBindings::default();
        Self {
            win_width: 1280,
            win_height: 820,
            ui_theme: QString::from("obsidian"),
            ui_lang: QString::from("en"),
            window_mode: QString::from("normal"),
            normal_width: 1240,
            normal_height: 780,
            wallpaper_url: QString::default(),
            wallpaper_mode: QString::from("builtin"),
            sc_launch: QString::from(def_kb.launch.as_str()),
            sc_stop: QString::from(def_kb.stop.as_str()),
            sc_swap: QString::from(def_kb.swap.as_str()),
            sc_refresh: QString::from(def_kb.refresh.as_str()),
            sc_fullscreen: QString::from(def_kb.fullscreen.as_str()),
            gp_confirm: QString::from(def_pb.confirm.as_str()),
            gp_back: QString::from(def_pb.back.as_str()),
            gp_layout: QString::from(def_pb.layout.as_str()),
            gp_swap: QString::from(def_pb.swap.as_str()),
            gp_prev_page: QString::from(def_pb.prev_page.as_str()),
            gp_next_page: QString::from(def_pb.next_page.as_str()),
            gp_players_dec: QString::from(def_pb.players_dec.as_str()),
            gp_players_inc: QString::from(def_pb.players_inc.as_str()),
            gp_options: QString::from(def_pb.options.as_str()),
            gp_fullscreen: QString::from(def_pb.fullscreen.as_str()),
            gui_prefs: GuiPrefs::default(),
            tray_is_tr: Arc::new(AtomicBool::new(false)),
            mgr_busy: false,
            ui_cfg_json: QString::from("{}"),
            hide_on_launch: true,
            minimize_on_close: true,
            log_open_default: false,
            pad_nav: false,
            default_use_gamescope: true,
            warn_unsaved_nav: true,
            prune_backups_keep: 2,
            tray_available: false,
            smoke_mode: false,
            active_tasks: 0,
            home_url: QString::from("file:///"),
            goldberg_url: QString::from("file:///"),
            runners_url: QString::from("file:///"),
            steam_dir_url: QString::from("file:///"),
            status_message: QString::from("Ready."),
            net_state: QString::from("unknown"),
            relay_state: QString::from("unknown"),
            pad_count: 0,
            ram_text: QString::from("RAM"),
            ram_level: 0,
            relay_stats: QString::from("..."),
            gui_log_text: QString::default(),
            log_file_text: QString::default(),
            log_sources_json: QString::from("[]"),
            game_count: 0,
            selected_slug: QString::default(),
            monitors_json: QString::from("[]"),
            sys_json: QString::from("{}"),
            has_gs_evdev: false,
            preview_slots_json: QString::from("[]"),
            preview_mon_label: QString::from("1920x1080"),
            pad_map_text: QString::from("-"),
            selected_running: false,
            selected_state_text: QString::from("READY"),
            any_session_running: false,
            pad_test_text: QString::from(
                "Test off. Enable and press a button to identify controllers.",
            ),
            pad_test_level: 0,
            assign_mode: false,
            selected_pad_row: -1,
            runners_json: QString::from("[]"),
            lutris_json: QString::from("[]"),
            disk_usage_json: QString::from("{}"),
            handlers_json: QString::from("[]"),
            audio_sinks_json: QString::from("[]"),
            kbm_devices_json: QString::from("[]"),
            recipe_index_url: QString::default(),
            paths: None,
            ui_cfg: UiConfig::default(),
            ui_had_load_err: false,
            games: Vec::new(),
            monitors: vec![MonitorRect::default()],
            pads: Vec::new(),
            sessions: BTreeMap::new(),
            pad_order: Vec::new(),
            input_fp: Vec::new(),
            gui_log: Vec::new(),
            last_log_sig: None,
            status_busy: false,
            relay_busy: false,
            launch_guard_until: None,
            last_gp_ui: (false, false, 0, true, true),
            last_gp_sent: None,
            assign_picked: Vec::new(),
            active_counter: Arc::new(AtomicI32::new(0)),
            quitting: Arc::new(AtomicBool::new(false)),
            tray_handle: None,
            ipc_guard: None,
            gp_handle: None,
        }
    }
}

impl cxx_qt::Initialize for qobject::SplitApp {
    fn initialize(mut self: Pin<&mut Self>) {
        let smoke = env::args().any(|a| a == "--smoke");
        self.as_mut().set_smoke_mode(smoke);
        let paths = match SplitPaths::from_env() {
            Ok(p) => p,
            Err(e) => {
                self.as_mut()
                    .set_status_message(QString::from(e.to_string().as_str()));
                return;
            }
        };
        let (ui_cfg, warn) = if paths.ui_json().exists() {
            UiConfig::load(&paths)
        } else {
            (modern_2026_ui_cfg(), None)
        };
        let had_err = warn.is_some();
        let (mut gui_prefs, had_wp_mode) = GuiPrefs::load_with_meta(
            &paths.gui_config_dir(),
            ui_cfg.width as i32,
            ui_cfg.height as i32,
        );
        let existing_wp = find_wallpaper_url(&paths.gui_config_dir());
        // Preserve already-picked custom wallpaper if migrating from older gui-prefs.json
        if !had_wp_mode && !existing_wp.is_empty() {
            gui_prefs.wallpaper_mode = "custom".to_string();
        } else if gui_prefs.wallpaper_mode == "custom" && existing_wp.is_empty() {
            gui_prefs.wallpaper_mode = "builtin".to_string();
        }
        let is_tr = gui_prefs.ui_lang == "tr";
        self.as_mut().set_ui_lang(QString::from(gui_prefs.ui_lang.as_str()));
        self.as_mut().set_window_mode(QString::from(gui_prefs.window_mode.as_str()));
        self.as_mut().set_normal_width(gui_prefs.normal_width);
        self.as_mut().set_normal_height(gui_prefs.normal_height);
        self.as_mut().set_wallpaper_url(QString::from(existing_wp.as_str()));
        self.as_mut().set_wallpaper_mode(QString::from(gui_prefs.wallpaper_mode.as_str()));
        self.as_mut().apply_binding_props(&gui_prefs.key_bindings, &gui_prefs.pad_bindings);
        self.rust().tray_is_tr.store(is_tr, Ordering::Relaxed);
        let dir_url = |p: &Path| {
            let t = if p.is_dir() { p } else { paths.home.as_path() };
            QString::from(path_to_file_url(&t.to_string_lossy()).as_str())
        };
        self.as_mut().set_home_url(dir_url(&paths.home));
        self.as_mut()
            .set_goldberg_url(dir_url(&paths.resolve_goldberg_root()));
        self.as_mut()
            .set_runners_url(dir_url(&paths.lutris_dir().join("runners/wine")));
        self.as_mut()
            .set_steam_dir_url(dir_url(&paths.data_home.join("Steam")));

        let ui_js = serde_json::to_string(&ui_cfg).unwrap_or_else(|_| "{}".to_string());
        self.as_mut().set_ui_cfg_json(QString::from(ui_js.as_str()));
        self.as_mut().set_win_width(ui_cfg.width as i32);
        self.as_mut().set_win_height(ui_cfg.height as i32);
        self.as_mut()
            .set_ui_theme(QString::from(ui_cfg.ui_theme.as_str()));
        self.as_mut().set_hide_on_launch(ui_cfg.hide_on_launch);
        self.as_mut()
            .set_minimize_on_close(ui_cfg.minimize_on_close);
        self.as_mut().set_log_open_default(ui_cfg.log_open);
        self.as_mut().set_pad_nav(ui_cfg.pad_nav);
        self.as_mut()
            .set_default_use_gamescope(ui_cfg.default_use_gamescope);
        self.as_mut().set_warn_unsaved_nav(ui_cfg.warn_unsaved_nav);
        self.as_mut()
            .set_prune_backups_keep(ui_cfg.prune_backups_keep as i32);
        self.as_mut()
            .set_recipe_index_url(QString::from(ui_cfg.recipe_index_url.as_str()));
        {
            let mut r = self.as_mut().rust_mut();
            r.paths = Some(paths.clone());
            r.ui_cfg = ui_cfg;
            r.ui_had_load_err = had_err;
            r.gui_prefs = gui_prefs;
        }
        self.as_mut().refresh_all();
        self.as_mut().refresh_editor_aux();
        self.as_mut().refresh_relay_stats();
        if let Some(w) = warn {
            self.as_mut()
                .set_status_message(QString::from(format!("WARN: {w}").as_str()));
        }
        if !smoke {
            let th = spawn_tray(self.qt_thread(), Arc::clone(&self.rust().tray_is_tr));
            let tray_ok = th.is_some();
            let ig = spawn_server(socket_path(&paths), self.qt_thread());
            let gp = spawn_monitor(self.qt_thread());
            self.as_mut().set_tray_available(tray_ok);
            let mut r = self.as_mut().rust_mut();
            r.tray_handle = th;
            r.ipc_guard = ig;
            r.gp_handle = gp;
        }
    }
}

impl qobject::SplitApp {
    pub fn refresh_all(mut self: Pin<&mut Self>) {
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        if let Some(gp) = &self.rust().gp_handle {
            gp.reset_retry();
        }
        let monitors = get_monitors();
        let (games, load_warns) = load_all_games_with_warnings(&paths);
        for w in &load_warns {
            eprintln!("[split-gui] WARN: {w}");
        }
        let pads = get_pads(&paths);
        let profiles = get_profiles_info(&paths);
        let runners = list_proton_runners(&paths);
        let cur_slug = self.selected_slug().to_string();
        let chosen = if games.iter().any(|(s, _)| s == &cur_slug) {
            cur_slug.clone()
        } else {
            games.first().map(|(s, _)| s.clone()).unwrap_or_default()
        };
        let mon_json = json!(
            monitors
                .iter()
                .map(|m| json!({"x": m.x, "y": m.y, "w": m.w, "h": m.h}))
                .collect::<Vec<_>>()
        )
        .to_string();
        let runners_json = serde_json::to_string(&runners).unwrap_or_else(|_| "[]".to_string());
        let (gcount, pcount) = (games.len() as i32, pads.len() as i32);
        let keep_order = self.rust().pad_order.clone();
        crate::models::publish_pads_from_values(&pads);
        if let Ok(pv) = serde_json::to_value(&profiles) {
            crate::models::publish_profiles_from_value(&pv);
        }
        {
            let mut r = self.as_mut().rust_mut();
            r.monitors = monitors;
            r.games = games;
            r.pads = pads;
        }
        self.as_mut().set_game_count(gcount);
        self.as_mut().set_pad_count(pcount);
        self.as_mut()
            .set_monitors_json(QString::from(mon_json.as_str()));
        self.as_mut().pads_model_updated();
        self.as_mut().profiles_model_updated();
        self.as_mut()
            .set_runners_json(QString::from(runners_json.as_str()));
        self.as_mut().rebuild_games_json();
        if !chosen.is_empty() {
            let same_selected = chosen == cur_slug;
            self.as_mut().select_game(&QString::from(chosen.as_str()));
            if same_selected && !keep_order.is_empty() {
                self.as_mut().rust_mut().pad_order = keep_order;
            }
            let (p, v, f) = self.current_game_defaults();
            self.as_mut().update_preview(p, v, f);
        } else {
            self.as_mut().rust_mut().pad_order.clear();
            self.as_mut().set_selected_slug(QString::default());
            self.as_mut().set_preview_slots_json(QString::from("[]"));
            self.as_mut().set_pad_map_text(QString::from("-"));
            self.as_mut().update_selected_state();
            self.as_mut().refresh_log_sources();
        }
        self.as_mut().poll_status();
        self.as_mut().refresh_manager_data();
        self.as_mut()
            .set_status_message(QString::from("Status refreshed."));
    }

    pub fn poll_status(mut self: Pin<&mut Self>) {
        if self.rust().quitting.load(Ordering::Acquire) || self.rust().status_busy {
            return;
        }
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        let prev_fp = self.rust().input_fp.clone();
        self.as_mut().rust_mut().status_busy = true;
        let qt = self.qt_thread();
        thread::spawn(move || {
            let snap = collect_system_snapshot(&paths, &prev_fp);
            let _ = qt.queue(move |mut q| {
                q.as_mut().apply_status_snap(snap);
            });
        });
    }

    fn apply_status_snap(mut self: Pin<&mut Self>, snap: SystemSnapshot) {
        if self.rust().quitting.load(Ordering::Acquire) {
            return;
        }
        let pads_updated = snap.pads.is_some();
        {
            let mut r = self.as_mut().rust_mut();
            r.status_busy = false;
            r.input_fp = snap.fp;
            r.sessions = snap.sessions;
            if let Some(p) = snap.pads {
                r.pads = p;
            }
        }
        if pads_updated {
            let pcount = self.rust().pads.len() as i32;
            crate::models::publish_pads_from_values(&self.rust().pads);
            self.as_mut().set_pad_count(pcount);
            self.as_mut().pads_model_updated();
            let (p, v, f) = self.current_game_defaults();
            self.as_mut().update_preview(p, v, f);
        }
        let s_net = snap
            .svcs
            .get("split-net.service")
            .cloned()
            .unwrap_or_else(|| "unknown".into());
        let s_rel = snap
            .svcs
            .get("split-lan-relay.service")
            .cloned()
            .unwrap_or_else(|| "unknown".into());
        let ram_txt = format!(
            "RAM: {:.1}/{:.0} GB",
            snap.mem_avail_gib, snap.mem_total_gib
        );
        let ram_lvl = if snap.mem_avail_gib >= 6.0 {
            1
        } else if snap.mem_avail_gib >= 3.5 {
            2
        } else {
            3
        };
        let mounts: u32 = self.rust().sessions.values().map(|s| s.mounts).sum();
        let mons = self
            .rust()
            .monitors
            .iter()
            .map(|m| format!("{}x{}", m.w, m.h))
            .collect::<Vec<_>>()
            .join(" + ");
        let sys = json!({
            "net": s_net, "relay": s_rel, "snooping": snap.comp.br_snooping,
            "ram_detail": format!("{:.1} / {:.1} GiB", snap.mem_avail_gib, snap.mem_total_gib),
            "ram_avail": snap.mem_avail_gib, "gb": snap.comp.goldberg_nucleus,
            "lin": snap.comp.releaselinux, "umu": snap.comp.umu_run, "gs": snap.comp.gamescope,
            "fuse": snap.comp.fuse_overlayfs, "bwrap": snap.comp.bwrap, "pactl": snap.comp.pactl,
            "uinput": snap.comp.uinput, "pasta": snap.comp.pasta, "gs_evdev": snap.comp.gs_evdev,
            "userns_ok": snap.comp.userns_ok, "sunshine": snap.comp.sunshine, "mounts": mounts, "mons": mons,
        });
        let any_run = self
            .rust()
            .sessions
            .values()
            .any(|s| s.pids > 0 || s.mounts > 0);
        self.as_mut().set_net_state(QString::from(s_net.as_str()));
        self.as_mut().set_relay_state(QString::from(s_rel.as_str()));
        self.as_mut().set_ram_text(QString::from(ram_txt.as_str()));
        self.as_mut().set_ram_level(ram_lvl);
        self.as_mut().set_has_gs_evdev(snap.comp.gs_evdev);
        self.as_mut()
            .set_sys_json(QString::from(sys.to_string().as_str()));
        self.as_mut().set_any_session_running(any_run);
        self.as_mut().rebuild_games_json();
        self.as_mut().update_selected_state();
        self.as_mut().apply_gamepad_config();
    }

    pub fn refresh_relay_stats(mut self: Pin<&mut Self>) {
        if self.rust().quitting.load(Ordering::Acquire) || self.rust().relay_busy {
            return;
        }
        self.as_mut().rust_mut().relay_busy = true;
        let qt = self.qt_thread();
        thread::spawn(move || {
            let stats = get_relay_stats();
            let _ = qt.queue(move |mut q| {
                q.as_mut().rust_mut().relay_busy = false;
                q.as_mut().set_relay_stats(QString::from(stats.as_str()));
            });
        });
    }

    fn rebuild_games_json(mut self: Pin<&mut Self>) {
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        let rows: Vec<crate::models::GameRow> = self
            .rust()
            .games
            .iter()
            .map(|(slug, cfg)| {
                let lslug = cfg.lutris_slug.as_deref().unwrap_or("");
                let appid = cfg.steam_appid.flatten();
                let (art_path, art_kind) = find_artwork(&paths, slug, lslug, appid);
                let sess = self.rust().sessions.get(slug);
                let (pids, mounts) = sess.map_or((0, 0), |s| (s.pids, s.mounts));
                crate::models::GameRow {
                    slug: slug.clone(),
                    name: cfg.display_name(slug).to_string(),
                    native: cfg.native.unwrap_or(false),
                    arch: cfg.arch.clone().unwrap_or_else(|| "x64".into()),
                    proton: cfg.proton.clone().unwrap_or_else(|| "Proton".into()),
                    exe: cfg.exe.clone().unwrap_or_default(),
                    steam_appid: appid,
                    netns: cfg.netns.unwrap_or(false),
                    goldberg_mode: cfg.goldberg_mode.clone().unwrap_or_else(|| "none".into()),
                    eos_mode: cfg.eos_mode.clone().unwrap_or_else(|| "none".into()),
                    players: i32::from(cfg.players.unwrap_or(2).clamp(1, 4)),
                    vertical_2p: cfg.vertical_2p.unwrap_or(true),
                    single_monitor_split: cfg.single_monitor_split.unwrap_or(false),
                    art_url: path_to_file_url(&art_path),
                    art_kind: if art_kind.is_empty() {
                        "cover".into()
                    } else {
                        art_kind
                    },
                    running: pids > 0 || mounts > 0,
                    pids: pids as i32,
                }
            })
            .collect();
        crate::models::publish_games(rows);
        self.as_mut().games_model_updated();
    }

    fn current_game_defaults(&self) -> (i32, bool, bool) {
        let sg = self.selected_slug().to_string();
        self.rust()
            .games
            .iter()
            .find(|(s, _)| s == &sg)
            .map_or((2, true, false), |(_, c)| {
                (
                    i32::from(c.players.unwrap_or(2).clamp(1, 4)),
                    c.vertical_2p.unwrap_or(true),
                    c.single_monitor_split.unwrap_or(false),
                )
            })
    }

    pub fn select_game(mut self: Pin<&mut Self>, slug: &QString) {
        let sg = slug.to_string();
        let Some(cfg) = self
            .rust()
            .games
            .iter()
            .find(|(s, _)| s == &sg)
            .map(|(_, c)| c.clone())
        else {
            return;
        };
        let order = resolve_pad_order(Some(&cfg), self.rust().pads.len());
        self.as_mut().rust_mut().pad_order = order;
        self.as_mut().set_selected_slug(slug.clone());
        self.as_mut().update_preview(
            i32::from(cfg.players.unwrap_or(2).clamp(1, 4)),
            cfg.vertical_2p.unwrap_or(true),
            cfg.single_monitor_split.unwrap_or(false),
        );
        self.as_mut().update_selected_state();
        self.as_mut().refresh_log_sources();
        self.as_mut().load_recipe_options(slug);
        self.as_mut().load_trust_card(slug);
    }

    fn update_selected_state(mut self: Pin<&mut Self>) {
        let sg = self.selected_slug().to_string();
        let (run, txt) = match self.rust().sessions.get(&sg) {
            Some(i) if i.pids > 0 || i.mounts > 0 => (
                true,
                format!("RUNNING · {} proc(s), {} mount(s)", i.pids, i.mounts),
            ),
            _ => (false, "READY".into()),
        };
        self.as_mut().set_selected_running(run);
        self.as_mut()
            .set_selected_state_text(QString::from(txt.as_str()));
    }

    fn refresh_log_sources(mut self: Pin<&mut Self>) {
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        let mut sources = vec![json!({"label": "GUI Process Output", "path": "__gui__"})];
        for s in get_log_files(&paths, &self.selected_slug().to_string()) {
            sources.push(json!({"label": s.label, "path": s.path}));
        }
        self.as_mut()
            .set_log_sources_json(QString::from(Value::Array(sources).to_string().as_str()));
    }

    pub fn update_preview(
        mut self: Pin<&mut Self>,
        players: i32,
        vertical_2p: bool,
        force_split: bool,
    ) {
        let pl = players.clamp(1, 4) as u8;
        let sg = self.selected_slug().to_string();
        let cfg = self
            .rust()
            .games
            .iter()
            .find(|(s, _)| s == &sg)
            .map(|(_, c)| c.clone());
        let slots = compute_layout(
            &self.rust().monitors,
            pl,
            vertical_2p,
            force_split,
            cfg.as_ref(),
        );
        let def_profs = vec![
            "Player1".into(),
            "Player2".into(),
            "Player3".into(),
            "Player4".into(),
        ];
        let profs = cfg
            .as_ref()
            .and_then(|c| c.profiles.as_ref())
            .filter(|v| !v.is_empty())
            .unwrap_or(&def_profs);
        let mut lines = Vec::new();
        let mut sj = Vec::new();
        for (i, s) in slots.iter().enumerate() {
            let pn = profs
                .get(i)
                .cloned()
                .unwrap_or_else(|| format!("Player{}", i + 1));
            let pi = self.rust().pad_order.get(i).copied().unwrap_or(i as i32);
            let (ps, pline) = if pi >= 0 && (pi as usize) < self.rust().pads.len() {
                let pd = &self.rust().pads[pi as usize];
                let cl = pd
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("kol")
                    .replace("wireless controller", "")
                    .replace("controller", "")
                    .trim()
                    .to_string();
                let short = if cl.is_empty() {
                    format!("Kol {pi}")
                } else {
                    cl
                };
                let ev = pd.get("event").and_then(Value::as_str).unwrap_or("");
                (short.clone(), format!("{ev} · {short}"))
            } else {
                ("no pad".into(), "unassigned".into())
            };
            lines.push(format!("P{} ({pn}): {pline}", i + 1));
            sj.push(json!({"slot": s.slot, "x": s.x, "y": s.y, "w": s.w, "h": s.h, "iw": s.iw, "ih": s.ih, "stretch": s.stretch, "profile": pn, "pad_short": ps}));
        }
        let ml = self
            .rust()
            .monitors
            .iter()
            .map(|m| format!("{}x{}", m.w, m.h))
            .collect::<Vec<_>>()
            .join(" + ");
        self.as_mut()
            .set_preview_slots_json(QString::from(Value::Array(sj).to_string().as_str()));
        self.as_mut()
            .set_preview_mon_label(QString::from(ml.as_str()));
        self.as_mut()
            .set_pad_map_text(QString::from(lines.join("\n").as_str()));
    }

    pub fn swap_preview_pads(
        mut self: Pin<&mut Self>,
        a: i32,
        b: i32,
        players: i32,
        vertical_2p: bool,
        force_split: bool,
    ) {
        if a < 0 || b < 0 {
            return;
        }
        let need = (players.max(1) as usize)
            .max(a as usize + 1)
            .max(b as usize + 1);
        {
            let mut r = self.as_mut().rust_mut();
            while r.pad_order.len() < need {
                r.pad_order.push(-1);
            }
            r.pad_order.swap(a as usize, b as usize);
        }
        self.as_mut()
            .update_preview(players, vertical_2p, force_split);
        let msg = format!("Launch controller order swapped: P{} <-> P{}", a + 1, b + 1);
        self.as_mut()
            .set_status_message(QString::from(msg.as_str()));
    }

    pub fn reset_launch_pads(
        mut self: Pin<&mut Self>,
        players: i32,
        vertical_2p: bool,
        force_split: bool,
    ) {
        let count = self.rust().pads.len().max(4) as i32;
        self.as_mut().rust_mut().pad_order = (0..count).collect();
        self.as_mut()
            .update_preview(players, vertical_2p, force_split);
    }

    pub fn launch_selected(
        mut self: Pin<&mut Self>,
        players: i32,
        vertical_2p: bool,
        force_split: bool,
        use_gamescope: bool,
        netns_cur: bool,
        dbus_ovr: &QString,
        wl_ovr: &QString,
        dev_ovr: &QString,
        wm_ovr: &QString,
        mon_ovr: i32,
    ) {
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        let sg = self.selected_slug().to_string();
        let Some(cfg) = self
            .rust()
            .games
            .iter()
            .find(|(s, _)| s == &sg)
            .map(|(_, c)| c.clone())
        else {
            return;
        };
        if crate::models::trust_needs_approval(&sg) {
            let msg = format!(
                "Launch blocked for {sg}: approve the pending permission changes first."
            );
            self.as_mut().set_status_message(QString::from(msg.as_str()));
            return;
        }
        let pl = players.clamp(1, 4) as u8;
        let netns_ovr = (netns_cur != cfg.netns.unwrap_or(false)).then_some(netns_cur);
        let def_pads: Vec<i32> = (0..pl as i32).collect();
        let cur_pads: Vec<i32> = (0..pl as usize)
            .map(|i| self.rust().pad_order.get(i).copied().unwrap_or(i as i32))
            .collect();
        let pads_override = (cur_pads != def_pads
            || cfg.pads.as_ref().is_some_and(|p| !p.0.is_empty()))
        .then_some(cur_pads);
        let no_split = !force_split
            && cfg.single_monitor_split.unwrap_or(false)
            && self.rust().monitors.len() >= 2;
        let tri = |s: &QString| match s.to_string().as_str() {
            "On" => Some(true),
            "Off" => Some(false),
            _ => None,
        };
        let cmd = build_launch_cmd(
            &paths,
            &LaunchArgs {
                slug: sg.clone(),
                players: pl,
                vertical_2p,
                force_split,
                no_split,
                use_gamescope,
                netns_ovr,
                iso_dbus_ovr: tri(dbus_ovr),
                exp_wl_ovr: tri(wl_ovr),
                iso_dev_ovr: tri(dev_ovr),
                wm_ovr: wm_ovr.to_string(),
                mon_ovr: (mon_ovr >= 0).then_some(mon_ovr),
                pads_override,
            },
        );
        self.as_mut().rust_mut().launch_guard_until = Some(Instant::now() + Duration::from_secs(5));
        self.as_mut().apply_gamepad_config();
        let p_line = format!("> {}", cmd.join(" "));
        self.as_mut()
            .append_gui_log_line(&QString::from(p_line.as_str()));
        spawn_cli(
            self.qt_thread(),
            Arc::clone(&self.rust().active_counter),
            format!("Launch: {sg}"),
            cmd,
            Vec::new(),
            "launch".into(),
        );
    }

    pub fn swap_live_screens(self: Pin<&mut Self>) {
        let Some(_paths) = self.rust().paths.clone() else {
            return;
        };
        let cmd = vec![
            split_core::sysutil::resolve_tool("split-tile")
                .to_string_lossy()
                .into_owned(),
            "swap".into(),
        ];
        spawn_cli(
            self.qt_thread(),
            Arc::clone(&self.rust().active_counter),
            "Swap screens".into(),
            cmd,
            Vec::new(),
            "tool".into(),
        );
    }

    pub fn stop_selected(self: Pin<&mut Self>, debug_env: bool) {
        let Some(_paths) = self.rust().paths.clone() else {
            return;
        };
        let sg = self.selected_slug().to_string();
        if sg.is_empty() {
            return;
        }
        let cmd = vec![
            split_core::sysutil::resolve_tool("split-stop")
                .to_string_lossy()
                .into_owned(),
            sg.clone(),
        ];
        let extra = if debug_env {
            vec![("SPLIT_DEBUG".into(), "1".into())]
        } else {
            Vec::new()
        };
        spawn_cli(
            self.qt_thread(),
            Arc::clone(&self.rust().active_counter),
            format!("Stop: {sg}"),
            cmd,
            extra,
            "stop".into(),
        );
    }

    pub fn stop_all(self: Pin<&mut Self>, debug_env: bool) {
        let Some(_paths) = self.rust().paths.clone() else {
            return;
        };
        let cmd = vec![
            split_core::sysutil::resolve_tool("split-stop")
                .to_string_lossy()
                .into_owned(),
        ];
        let extra = if debug_env {
            vec![("SPLIT_DEBUG".into(), "1".into())]
        } else {
            Vec::new()
        };
        spawn_cli(
            self.qt_thread(),
            Arc::clone(&self.rust().active_counter),
            "Stop all".into(),
            cmd,
            extra,
            "stop".into(),
        );
    }

    pub fn run_tool_action(self: Pin<&mut Self>, label: &QString, args: &QStringList) {
        let Some(_paths) = self.rust().paths.clone() else {
            return;
        };
        let parts: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let Some(first) = parts.first() else { return };
        let mut cmd = vec![split_core::sysutil::resolve_tool(first).to_string_lossy().into_owned()];
        cmd.extend(parts.into_iter().skip(1));
        spawn_cli(
            self.qt_thread(),
            Arc::clone(&self.rust().active_counter),
            label.to_string(),
            cmd,
            Vec::new(),
            "tool".into(),
        );
    }

    pub fn move_pad(self: Pin<&mut Self>, row: i32, delta: i32) {
        let len = self.rust().pads.len() as i32;
        let dst = row + delta;
        if len < 2 || row < 0 || !(0..len).contains(&dst) {
            return;
        }
        let Some(_paths) = self.rust().paths.clone() else {
            return;
        };
        let mut order: Vec<i32> = (0..len).collect();
        order.swap(row as usize, dst as usize);
        let cmd = vec![
            split_core::sysutil::resolve_tool("split-wrap")
                .to_string_lossy()
                .into_owned(),
            "--set-order".into(),
            order
                .iter()
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(","),
        ];
        spawn_cli(
            self.qt_thread(),
            Arc::clone(&self.rust().active_counter),
            "Controller order".into(),
            cmd,
            Vec::new(),
            "pads".into(),
        );
    }

    pub fn swap_pad_order(self: Pin<&mut Self>) {
        if self.rust().pads.len() < 2 {
            return;
        }
        let Some(_paths) = self.rust().paths.clone() else {
            return;
        };
        let cmd = vec![
            split_core::sysutil::resolve_tool("split-wrap")
                .to_string_lossy()
                .into_owned(),
            "--swap-order".into(),
        ];
        spawn_cli(
            self.qt_thread(),
            Arc::clone(&self.rust().active_counter),
            "Swap controllers".into(),
            cmd,
            Vec::new(),
            "pads".into(),
        );
    }

    pub fn reset_pad_order(self: Pin<&mut Self>) {
        let Some(_paths) = self.rust().paths.clone() else {
            return;
        };
        let cmd = vec![
            split_core::sysutil::resolve_tool("split-wrap")
                .to_string_lossy()
                .into_owned(),
            "--reset-order".into(),
        ];
        spawn_cli(
            self.qt_thread(),
            Arc::clone(&self.rust().active_counter),
            "Reset controller order".into(),
            cmd,
            Vec::new(),
            "pads".into(),
        );
    }

    pub fn toggle_assign_mode(mut self: Pin<&mut Self>) {
        if self.rust().pads.len() < 2 {
            self.as_mut().set_pad_test_text(QString::from(
                "Connect at least 2 controllers to assign order.",
            ));
            self.as_mut().set_pad_test_level(2);
            return;
        }
        let next = !*self.assign_mode();
        self.as_mut().rust_mut().assign_picked.clear();
        self.as_mut().set_assign_mode(next);
        self.as_mut().set_pad_test_text(QString::from(if next {
            "Press a button on Player 1 controller..."
        } else {
            "Assignment cancelled."
        }));
        self.as_mut().set_pad_test_level(if next { 2 } else { 0 });
    }

    pub fn set_profile_steam_id(
        mut self: Pin<&mut Self>,
        name: &QString,
        sid: &QString,
    ) -> QString {
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from("Paths not initialized.");
        };
        match set_profile_steamid(&paths, &name.to_string(), &sid.to_string()) {
            Ok(_) => {
                if let Ok(pv) = serde_json::to_value(get_profiles_info(&paths)) {
                    crate::models::publish_profiles_from_value(&pv);
                }
                self.as_mut().profiles_model_updated();
                let m = format!("SteamID64 updated for {}.", name);
                self.as_mut().set_status_message(QString::from(m.as_str()));
                QString::default()
            }
            Err(e) => QString::from(e.as_str()),
        }
    }

    pub fn set_sidebar_toggles(
        mut self: Pin<&mut Self>,
        hide_on_launch: bool,
        minimize_on_close: bool,
        pad_nav: bool,
    ) {
        self.as_mut().set_hide_on_launch(hide_on_launch);
        self.as_mut().set_minimize_on_close(minimize_on_close);
        self.as_mut().set_pad_nav(pad_nav);
        let js = {
            let mut r = self.as_mut().rust_mut();
            r.ui_cfg.hide_on_launch = hide_on_launch;
            r.ui_cfg.minimize_on_close = minimize_on_close;
            r.ui_cfg.pad_nav = pad_nav;
            serde_json::to_string(&r.ui_cfg).unwrap_or_else(|_| "{}".into())
        };
        self.as_mut().set_ui_cfg_json(QString::from(js.as_str()));
    }

    fn apply_gamepad_config(mut self: Pin<&mut Self>) {
        if *self.smoke_mode() {
            return;
        }
        let (test_on, nav_wanted, page_index, window_active, window_visible) = self.rust().last_gp_ui;
        let guard = self
            .rust()
            .launch_guard_until
            .is_some_and(|t| Instant::now() < t);
        let (eff_test, eff_nav, paused) = compute_gamepad_effective_state(
            test_on,
            *self.assign_mode(),
            nav_wanted,
            page_index,
            window_active,
            window_visible,
            *self.any_session_running(),
            guard,
        );
        let paths: Vec<String> = self
            .rust()
            .pads
            .iter()
            .filter_map(|p| p.get("event").and_then(Value::as_str).map(str::to_string))
            .collect();
        let bindings = self.rust().gui_prefs.pad_bindings.clone();
        let next_sent = (eff_test, eff_nav, paused, paths.clone(), bindings.clone());
        if self.rust().last_gp_sent.as_ref() != Some(&next_sent) {
            if let Some(gp) = &self.rust().gp_handle {
                gp.configure(eff_test, eff_nav, paused, paths, bindings);
            }
            self.as_mut().rust_mut().last_gp_sent = Some(next_sent);
        }
        if !eff_test && !test_on && !*self.assign_mode() {
            self.as_mut().set_pad_test_text(QString::from(
                "Test off. Enable and press a button to identify controllers.",
            ));
            self.as_mut().set_pad_test_level(0);
        }
    }

    pub fn sync_gamepad(
        mut self: Pin<&mut Self>,
        test_on: bool,
        nav_wanted: bool,
        page_index: i32,
        window_active: bool,
        window_visible: bool,
    ) {
        self.as_mut().rust_mut().last_gp_ui =
            (test_on, nav_wanted, page_index, window_active, window_visible);
        self.as_mut().apply_gamepad_config();
    }

    pub(crate) fn on_pad_event(
        mut self: Pin<&mut Self>,
        ev_path: &QString,
        _kind: &QString,
        label: &QString,
    ) {
        let (ep, lbl) = (ev_path.to_string(), label.to_string());
        let found = self
            .rust()
            .pads
            .iter()
            .position(|p| p.get("event").and_then(Value::as_str) == Some(ep.as_str()));
        if *self.assign_mode()
            && let Some(idx) = found
        {
            let total = self.rust().pads.len();
            let done = {
                let mut r = self.as_mut().rust_mut();
                if !r.assign_picked.contains(&idx) {
                    r.assign_picked.push(idx);
                }
                if r.assign_picked.len() >= total {
                    let s = r
                        .assign_picked
                        .iter()
                        .map(usize::to_string)
                        .collect::<Vec<_>>()
                        .join(",");
                    r.assign_picked.clear();
                    Some(s)
                } else {
                    None
                }
            };
            if let Some(os) = done {
                self.as_mut().set_assign_mode(false);
                if let Some(_paths) = self.rust().paths.clone() {
                    let cmd = vec![
                        split_core::sysutil::resolve_tool("split-wrap")
                            .to_string_lossy()
                            .into_owned(),
                        "--set-order".into(),
                        os,
                    ];
                    spawn_cli(
                        self.qt_thread(),
                        Arc::clone(&self.rust().active_counter),
                        "Controller order".into(),
                        cmd,
                        Vec::new(),
                        "pads".into(),
                    );
                }
            } else {
                let n = self.rust().assign_picked.len();
                let m = format!("P{n} assigned. Press a button on Player {}...", n + 1);
                self.as_mut().set_pad_test_text(QString::from(m.as_str()));
                self.as_mut().set_pad_test_level(2);
            }
            return;
        }
        if let Some(idx) = found {
            self.as_mut().set_selected_pad_row(idx as i32);
            let nm = self.rust().pads[idx]
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("");
            let m = format!("P{} · {ep} · {lbl} ({nm})", idx + 1);
            self.as_mut().set_pad_test_text(QString::from(m.as_str()));
        } else {
            let m = format!("{ep} · {lbl}");
            self.as_mut().set_pad_test_text(QString::from(m.as_str()));
        }
        self.as_mut().set_pad_test_level(1);
    }

    pub(crate) fn on_gp_status(mut self: Pin<&mut Self>, msg: &QString) {
        let s = format!("[Pad] {}", msg);
        self.as_mut().set_status_message(QString::from(s.as_str()));
    }

    pub(crate) fn append_gui_log_line(mut self: Pin<&mut Self>, line: &QString) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() % 86_400)
            .unwrap_or(0);
        let entry = format!(
            "{:02}:{:02}:{:02}  {}",
            now / 3600,
            (now % 3600) / 60,
            now % 60,
            line
        );
        let joined = {
            let mut r = self.as_mut().rust_mut();
            r.gui_log.push(entry);
            if r.gui_log.len() > 1500 {
                let d = r.gui_log.len() - 1000;
                r.gui_log.drain(0..d);
            }
            r.gui_log.join("\n")
        };
        self.as_mut()
            .set_gui_log_text(QString::from(joined.as_str()));
    }

    pub fn tail_log(mut self: Pin<&mut Self>, path: &QString) {
        let p = path.to_string();
        if p.is_empty() || p == "__gui__" {
            return;
        }
        let fp = Path::new(&p);
        let Ok(meta) = fs::metadata(fp) else { return };
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos());
        let sig = (p.clone(), meta.len(), mtime);
        if self.rust().last_log_sig.as_ref() == Some(&sig) {
            return;
        }
        self.as_mut().rust_mut().last_log_sig = Some(sig);
        self.as_mut()
            .set_log_file_text(QString::from(read_log_tail(fp, 131_072).as_str()));
    }

    pub fn clear_gui_log(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().gui_log.clear();
        self.as_mut().set_gui_log_text(QString::default());
        self.as_mut().rust_mut().last_log_sig = None;
        self.as_mut().set_log_file_text(QString::default());
    }

    pub fn copy_text(mut self: Pin<&mut Self>, text: &QString, toast: &QString) {
        qobject::sg_copy_to_clipboard(text);
        if !toast.is_empty() {
            self.as_mut().set_status_message(toast.clone());
        }
    }

    pub fn open_folder(self: Pin<&mut Self>, kind: &QString) {
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        let sg = self.selected_slug().to_string();
        let Some(target) = resolve_open_folder_target(
            &paths,
            &kind.to_string(),
            &sg,
            &self.rust().games,
        ) else {
            self.set_status_message(QString::from("No valid game selected."));
            return;
        };
        if target.exists() {
            let _ = qobject::sg_open_local_path(&QString::from(target.to_string_lossy().as_ref()));
        } else {
            let m = format!("Not found: {}", target.display());
            self.set_status_message(QString::from(m.as_str()));
        }
    }

    pub fn open_path(self: Pin<&mut Self>, path: &QString) {
        let p = path.to_string();
        let Some(paths) = self.rust().paths.clone() else {
            self.set_status_message(QString::from("Paths unavailable."));
            return;
        };
        let Ok(canon) = fs::canonicalize(&p) else {
            self.set_status_message(QString::from(format!("Not found: {p}").as_str()));
            return;
        };
        if !is_openable_path(&paths, &self.rust().games, &canon) {
            self.set_status_message(QString::from("Refusing to open path outside allowed roots."));
            return;
        }
        let _ = qobject::sg_open_local_path(&QString::from(canon.to_string_lossy().as_ref()));
    }

    pub fn save_state(mut self: Pin<&mut Self>, width: i32, height: i32, log_open: bool) {
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        let (cfg, had_err) = {
            let mut r = self.as_mut().rust_mut();
            r.ui_cfg.width = i64::from(width).clamp(1020, 7680);
            r.ui_cfg.height = i64::from(height).clamp(660, 4320);
            r.ui_cfg.hide_on_launch = r.hide_on_launch;
            r.ui_cfg.minimize_on_close = r.minimize_on_close;
            r.ui_cfg.log_open = log_open;
            r.ui_cfg.pad_nav = r.pad_nav;
            (r.ui_cfg.clone(), r.ui_had_load_err)
        };
        if cfg.save(&paths, had_err).is_ok() {
            self.as_mut().rust_mut().ui_had_load_err = false;
        }
    }

    pub fn set_wallpaper(mut self: Pin<&mut Self>, src_path: &QString) -> QString {
        use std::io::{Read, Write};
        use std::os::unix::fs::OpenOptionsExt;

        const MAX_WALLPAPER_BYTES: u64 = 25 * 1024 * 1024;
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from("Paths unavailable.");
        };
        let raw = file_url_to_local_path(&src_path.to_string());
        let src = Path::new(raw.trim());
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
            return QString::from("Supported formats: PNG, JPG, JPEG, WebP.");
        }

        let src_file = match fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_NOFOLLOW)
            .open(src)
        {
            Ok(f) => f,
            Err(e) => return QString::from(format!("Cannot open image: {e}").as_str()),
        };
        let Ok(meta) = src_file.metadata() else {
            return QString::from("Cannot inspect selected file.");
        };
        if !meta.is_file() {
            return QString::from("Selected path must be a regular image file.");
        }
        if meta.len() > MAX_WALLPAPER_BYTES {
            return QString::from("Image must be 25 MB or smaller.");
        }

        let mut buf = Vec::with_capacity(meta.len().min(MAX_WALLPAPER_BYTES) as usize);
        if let Err(e) = src_file.take(MAX_WALLPAPER_BYTES + 1).read_to_end(&mut buf) {
            return QString::from(format!("Failed to read image: {e}").as_str());
        }
        if buf.len() as u64 > MAX_WALLPAPER_BYTES {
            return QString::from("Image must be 25 MB or smaller.");
        }
        if !is_valid_image_magic(&buf) {
            return QString::from("File content is not a valid PNG, JPEG, or WebP image.");
        }

        let dir = paths.gui_config_dir();
        if let Err(e) = fs::create_dir_all(&dir) {
            return QString::from(e.to_string().as_str());
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dst = dir.join(format!("wallpaper-{nanos}.{ext}"));
        let tmp = dir.join(format!(".wallpaper-{nanos}.tmp"));

        let write_res = (|| -> std::io::Result<()> {
            let mut out = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&tmp)?;
            out.write_all(&buf)?;
            out.sync_all()?;
            drop(out);
            fs::rename(&tmp, &dst)?;
            Ok(())
        })();
        if let Err(e) = write_res {
            let _ = fs::remove_file(&tmp);
            return QString::from(e.to_string().as_str());
        }

        remove_old_wallpapers(&dir, Some(&dst));
        self.as_mut()
            .set_wallpaper_url(QString::from(path_to_file_url(&dst.to_string_lossy()).as_str()));
        self.as_mut().set_wallpaper_mode(QString::from("custom"));
        let prefs = {
            let mut r = self.as_mut().rust_mut();
            r.gui_prefs.wallpaper_mode = "custom".to_string();
            r.gui_prefs.clone()
        };
        let _ = prefs.save(&dir);
        QString::default()
    }

    pub fn reset_wallpaper_default(mut self: Pin<&mut Self>) {
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        let dir = paths.gui_config_dir();
        remove_old_wallpapers(&dir, None);
        self.as_mut().set_wallpaper_url(QString::default());
        self.as_mut().set_wallpaper_mode(QString::from("builtin"));
        let prefs = {
            let mut r = self.as_mut().rust_mut();
            r.gui_prefs.wallpaper_mode = "builtin".to_string();
            r.gui_prefs.clone()
        };
        let _ = prefs.save(&dir);
    }

    pub fn clear_wallpaper(mut self: Pin<&mut Self>) {
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        let dir = paths.gui_config_dir();
        remove_old_wallpapers(&dir, None);
        self.as_mut().set_wallpaper_url(QString::default());
        self.as_mut().set_wallpaper_mode(QString::from("none"));
        let prefs = {
            let mut r = self.as_mut().rust_mut();
            r.gui_prefs.wallpaper_mode = "none".to_string();
            r.gui_prefs.clone()
        };
        let _ = prefs.save(&dir);
    }

    pub fn change_ui_lang(mut self: Pin<&mut Self>, lang: &QString) {
        let norm = normalize_lang(&lang.to_string());
        self.rust().tray_is_tr.store(norm == "tr", Ordering::Relaxed);
        self.as_mut().set_ui_lang(QString::from(norm.as_str()));
        let target = {
            let mut r = self.as_mut().rust_mut();
            r.gui_prefs.ui_lang = norm;
            r.paths.as_ref().map(|p| (p.gui_config_dir(), r.gui_prefs.clone()))
        };
        if let Some((dir, prefs)) = target {
            let _ = prefs.save(&dir);
        }
    }

    fn apply_binding_props(mut self: Pin<&mut Self>, kb: &KeyBindings, pb: &PadBindings) {
        self.as_mut().set_sc_launch(QString::from(kb.launch.as_str()));
        self.as_mut().set_sc_stop(QString::from(kb.stop.as_str()));
        self.as_mut().set_sc_swap(QString::from(kb.swap.as_str()));
        self.as_mut().set_sc_refresh(QString::from(kb.refresh.as_str()));
        self.as_mut().set_sc_fullscreen(QString::from(kb.fullscreen.as_str()));
        self.as_mut().set_gp_confirm(QString::from(pb.confirm.as_str()));
        self.as_mut().set_gp_back(QString::from(pb.back.as_str()));
        self.as_mut().set_gp_layout(QString::from(pb.layout.as_str()));
        self.as_mut().set_gp_swap(QString::from(pb.swap.as_str()));
        self.as_mut().set_gp_prev_page(QString::from(pb.prev_page.as_str()));
        self.as_mut().set_gp_next_page(QString::from(pb.next_page.as_str()));
        self.as_mut().set_gp_players_dec(QString::from(pb.players_dec.as_str()));
        self.as_mut().set_gp_players_inc(QString::from(pb.players_inc.as_str()));
        self.as_mut().set_gp_options(QString::from(pb.options.as_str()));
        self.as_mut().set_gp_fullscreen(QString::from(pb.fullscreen.as_str()));
    }

    pub fn format_key_sequence(&self, key: i32, modifiers: i32) -> QString {
        qobject::sg_format_key_sequence(key, modifiers)
    }

    pub fn set_key_binding(mut self: Pin<&mut Self>, action: &QString, seq: &QString) -> QString {
        let act = action.to_string();
        let raw_seq = seq.to_string();
        let mut kb = self.rust().gui_prefs.key_bindings.clone();
        if let Err(e) = kb.set_action(&act, &raw_seq) {
            return QString::from(e.as_str());
        }
        let pb = self.rust().gui_prefs.pad_bindings.clone();
        let target = {
            let mut r = self.as_mut().rust_mut();
            r.gui_prefs.key_bindings = kb.clone();
            r.paths.as_ref().map(|p| (p.gui_config_dir(), r.gui_prefs.clone()))
        };
        if let Some((dir, prefs)) = target
            && let Err(e) = prefs.save(&dir)
        {
            return QString::from(e.to_string().as_str());
        }
        self.as_mut().apply_binding_props(&kb, &pb);
        QString::default()
    }

    pub fn reset_key_bindings(mut self: Pin<&mut Self>) {
        let kb = KeyBindings::default();
        let pb = self.rust().gui_prefs.pad_bindings.clone();
        let target = {
            let mut r = self.as_mut().rust_mut();
            r.gui_prefs.key_bindings = kb.clone();
            r.paths.as_ref().map(|p| (p.gui_config_dir(), r.gui_prefs.clone()))
        };
        if let Some((dir, prefs)) = target {
            let _ = prefs.save(&dir);
        }
        self.as_mut().apply_binding_props(&kb, &pb);
    }

    pub fn set_pad_binding(mut self: Pin<&mut Self>, action: &QString, button: &QString) -> QString {
        let act = action.to_string();
        let raw_btn = button.to_string();
        let mut pb = self.rust().gui_prefs.pad_bindings.clone();
        if let Err(e) = pb.set_action(&act, &raw_btn) {
            return QString::from(e.as_str());
        }
        let kb = self.rust().gui_prefs.key_bindings.clone();
        let target = {
            let mut r = self.as_mut().rust_mut();
            r.gui_prefs.pad_bindings = pb.clone();
            r.paths.as_ref().map(|p| (p.gui_config_dir(), r.gui_prefs.clone()))
        };
        if let Some((dir, prefs)) = target
            && let Err(e) = prefs.save(&dir)
        {
            return QString::from(e.to_string().as_str());
        }
        self.as_mut().apply_binding_props(&kb, &pb);
        self.as_mut().apply_gamepad_config();
        QString::default()
    }

    pub fn reset_pad_bindings(mut self: Pin<&mut Self>) {
        let kb = self.rust().gui_prefs.key_bindings.clone();
        let pb = PadBindings::default();
        let target = {
            let mut r = self.as_mut().rust_mut();
            r.gui_prefs.pad_bindings = pb.clone();
            r.paths.as_ref().map(|p| (p.gui_config_dir(), r.gui_prefs.clone()))
        };
        if let Some((dir, prefs)) = target {
            let _ = prefs.save(&dir);
        }
        self.as_mut().apply_binding_props(&kb, &pb);
        self.as_mut().apply_gamepad_config();
    }

    pub fn save_window_state(
        mut self: Pin<&mut Self>,
        normal_w: i32,
        normal_h: i32,
        mode: &QString,
        log_open: bool,
    ) {
        let norm_mode = normalize_window_mode(&mode.to_string());
        let nw = normal_w.clamp(760, 7680);
        let nh = normal_h.clamp(520, 4320);
        self.as_mut().save_state(nw.max(1020), nh.max(660), log_open);
        let target = {
            let mut r = self.as_mut().rust_mut();
            r.gui_prefs.normal_width = nw;
            r.gui_prefs.normal_height = nh;
            r.gui_prefs.window_mode = norm_mode.clone();
            r.paths.as_ref().map(|p| (p.gui_config_dir(), r.gui_prefs.clone()))
        };
        self.as_mut().set_normal_width(nw);
        self.as_mut().set_normal_height(nh);
        self.as_mut().set_window_mode(QString::from(norm_mode.as_str()));
        if let Some((dir, prefs)) = target {
            let _ = prefs.save(&dir);
        }
    }

    pub fn prepare_quit(mut self: Pin<&mut Self>) {
        self.rust().quitting.store(true, Ordering::Release);
        let mut r = self.as_mut().rust_mut();
        r.gp_handle.take();
        r.ipc_guard.take();
        if let Some(th) = r.tray_handle.take() {
            th.shutdown();
        }
    }

    pub fn show_tray_notify(self: Pin<&mut Self>, msg: &QString) {
        self.set_status_message(msg.clone());
    }

    pub fn url_to_path(&self, url: &QString) -> QString {
        QString::from(file_url_to_local_path(&url.to_string()).as_str())
    }
    pub fn path_to_url(&self, path: &QString) -> QString {
        QString::from(path_to_file_url(&path.to_string()).as_str())
    }
    pub fn is_valid_slug(&self, slug: &QString) -> bool {
        valid_slug(&slug.to_string())
    }

    pub fn exe_relative_to_root(&self, exe_url: &QString, root_path: &QString) -> QString {
        let exe_s = file_url_to_local_path(&exe_url.to_string());
        let root_s = root_path.to_string();
        if exe_s.is_empty() {
            return QString::from("{\"err\":\"Empty executable path.\"}");
        }
        let (exe_p, root_p) = (Path::new(&exe_s), Path::new(root_s.trim()));
        if !root_s.trim().is_empty() && root_p.is_dir() {
            if let Ok(rel) = exe_p.strip_prefix(root_p) {
                return QString::from(
                    json!({"exe": rel.to_string_lossy(), "root": root_s.trim()})
                        .to_string()
                        .as_str(),
                );
            }
            if let (Ok(ce), Ok(cr)) = (fs::canonicalize(exe_p), fs::canonicalize(root_p))
                && let Ok(rel) = ce.strip_prefix(&cr)
            {
                return QString::from(
                    json!({"exe": rel.to_string_lossy(), "root": root_s.trim()})
                        .to_string()
                        .as_str(),
                );
            }
            return QString::from("{\"err\":\"Executable must be inside Game Root.\"}");
        }
        let parent = exe_p
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let name = exe_p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        QString::from(json!({"exe": name, "root": parent}).to_string().as_str())
    }

    pub fn load_game_json(&self, slug: &QString) -> QString {
        let sg = slug.to_string();
        let Some(paths) = &self.rust().paths else {
            return QString::from("{}");
        };
        if !valid_slug(&sg) {
            return QString::from("{}");
        }
        let Ok(raw) = fs::read_to_string(paths.game_json(&sg)) else {
            return QString::from("{}");
        };
        match serde_json::from_str::<Value>(&raw) {
            Ok(v) if v.is_object() => {
                QString::from(serde_json::to_string_pretty(&v).unwrap_or(raw).as_str())
            }
            _ => QString::from("{}"),
        }
    }

    pub fn save_game_json_inv(
        mut self: Pin<&mut Self>,
        slug: &QString,
        json_str: &QString,
    ) -> QString {
        let sg = slug.to_string();
        if !valid_slug(&sg) {
            return QString::from(json!({"err":"Invalid slug."}).to_string().as_str());
        }
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from(json!({"err":"Paths unavailable."}).to_string().as_str());
        };
        let Value::Object(mut map) =
            serde_json::from_str::<Value>(&json_str.to_string()).unwrap_or(Value::Null)
        else {
            return QString::from(
                json!({"err":"Root JSON must be an object (or invalid JSON)."})
                    .to_string()
                    .as_str(),
            );
        };
        if let Some(bc) = map.get("border_color").and_then(Value::as_str)
            && !bc.is_empty()
            && !valid_hex_color(bc)
        {
            return QString::from(
                json!({"err":"border_color must be #RRGGBB."})
                    .to_string()
                    .as_str(),
            );
        }
        if let Some(pv) = map.get("profiles") {
            let Some(arr) = pv.as_array() else {
                return QString::from(
                    json!({"err":"'profiles' must be a list."})
                        .to_string()
                        .as_str(),
                );
            };
            let list: Vec<String> = arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect();
            match validate_profiles(&list) {
                Ok(c) => {
                    map.insert(
                        "profiles".into(),
                        Value::Array(c.into_iter().map(Value::String).collect()),
                    );
                }
                Err(e) => return QString::from(json!({"err": e.to_string()}).to_string().as_str()),
            }
        }
        for key in ["player_kbd_events", "player_mouse_events"] {
            if let Some(Value::Array(rows)) = map.get(key) {
                for row in rows {
                    if let Some(evs) = row.as_array() {
                        for s in evs.iter().filter_map(Value::as_str) {
                            if !valid_evdev_path(s) {
                                return QString::from(json!({"err": format!("{key}: expected /dev/input/eventN, got {s}")}).to_string().as_str());
                            }
                        }
                    }
                }
            }
        }
        for key in ["kbd_events", "mouse_events"] {
            if let Some(Value::Array(evs)) = map.get(key) {
                for s in evs.iter().filter_map(Value::as_str) {
                    if !valid_evdev_path(s) {
                        return QString::from(
                            json!({"err": format!("{key}: expected /dev/input/eventN, got {s}")})
                                .to_string()
                                .as_str(),
                        );
                    }
                }
            }
        }
        let old: Map<String, Value> = fs::read_to_string(paths.game_json(&sg))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        fn sf<'a>(m: &'a Map<String, Value>, k: &str, fb: &'a str) -> &'a str {
            m.get(k).and_then(Value::as_str).unwrap_or(fb)
        }
        let need_add = (sf(&map, "goldberg_mode", "none") != "none"
            && (sf(&map, "goldberg_mode", "none") != sf(&old, "goldberg_mode", "none")
                || sf(&map, "goldberg_variant", "experimental")
                    != sf(&old, "goldberg_variant", "experimental")))
            || (sf(&map, "eos_mode", "none") == "dll" && sf(&old, "eos_mode", "none") != "dll")
            || (sf(&map, "galaxy_mode", "none") == "dll"
                && sf(&old, "galaxy_mode", "none") != "dll");
        if let Err(e) = save_game_json(&paths, &sg, &Value::Object(map)) {
            return QString::from(json!({"err": e.to_string()}).to_string().as_str());
        }
        self.as_mut().rust_mut().pad_order.clear();
        self.as_mut().refresh_all();
        let msg = format!("{sg} settings saved (backup created).");
        self.as_mut()
            .set_status_message(QString::from(msg.as_str()));
        self.as_mut().game_saved(slug.clone());
        QString::from(
            json!({"ok": true, "need_add": need_add})
                .to_string()
                .as_str(),
        )
    }

    pub fn refresh_editor_aux(mut self: Pin<&mut Self>) {
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        let sinks =
            serde_json::to_string(&list_audio_sinks(&paths)).unwrap_or_else(|_| "[]".into());
        let kbm = serde_json::to_string(&list_kbm_devices()).unwrap_or_else(|_| "[]".into());
        let runners =
            serde_json::to_string(&list_proton_runners(&paths)).unwrap_or_else(|_| "[]".into());
        self.as_mut()
            .set_audio_sinks_json(QString::from(sinks.as_str()));
        self.as_mut()
            .set_kbm_devices_json(QString::from(kbm.as_str()));
        self.as_mut()
            .set_runners_json(QString::from(runners.as_str()));
    }

    pub fn load_emu_cfg_json(&self, slug: &QString) -> QString {
        let sg = slug.to_string();
        let Some(_paths) = &self.rust().paths else {
            return QString::from("{}");
        };
        let ec = split_core::sysutil::resolve_tool("split-emu-cfg");
        if sg.is_empty() || !split_core::validate::valid_slug(&sg) || !ec.is_file() {
            return QString::from("{}");
        }
        let Ok(r) = Command::new(ec)
            .args(["--show", &sg])
            .env_clear()
            .envs(clean_env())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
        else {
            return QString::from("{}");
        };
        if !r.status.success() {
            return QString::from("{}");
        }
        let txt = String::from_utf8_lossy(&r.stdout);
        if serde_json::from_str::<Value>(&txt).is_ok() {
            QString::from(txt.as_ref())
        } else {
            QString::from("{}")
        }
    }

    pub fn apply_emu_cfg(&self, slug: &QString, payload_json: &QString) -> QString {
        let sg = slug.to_string();
        if !valid_slug(&sg) {
            return QString::from("Invalid game slug.");
        }
        let Some(_paths) = &self.rust().paths else {
            return QString::from("Paths unavailable.");
        };
        let ec = split_core::sysutil::resolve_tool("split-emu-cfg");
        if !ec.is_file() {
            return QString::from("split-emu-cfg not found.");
        }
        let Ok(v) = serde_json::from_str::<Value>(&payload_json.to_string()) else {
            return QString::from("Invalid payload.");
        };
        let cmds = match build_apply_emu_cfg_cmds(&sg, &v) {
            Ok(c) => c,
            Err(e) => return QString::from(e.as_str()),
        };
        for args in cmds {
            match Command::new(&ec)
                .args(&args)
                .env_clear()
                .envs(clean_env())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output()
            {
                Ok(r) if !r.status.success() => {
                    let err = String::from_utf8_lossy(&r.stderr);
                    let out = String::from_utf8_lossy(&r.stdout);
                    return QString::from(if !err.trim().is_empty() {
                        err.trim()
                    } else {
                        out.trim()
                    });
                }
                Err(e) => return QString::from(e.to_string().as_str()),
                _ => {}
            }
        }
        QString::default()
    }

    pub fn refresh_manager_data(mut self: Pin<&mut Self>) {
        if self.rust().quitting.load(Ordering::Acquire) || self.rust().mgr_busy {
            return;
        }
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        let slugs: Vec<String> = self.rust().games.iter().map(|(s, _)| s.clone()).collect();
        self.as_mut().rust_mut().mgr_busy = true;
        let qt = self.qt_thread();
        thread::spawn(move || {
            let lutris =
                serde_json::to_string(&list_lutris_games(&paths)).unwrap_or_else(|_| "[]".into());
            let handlers: Vec<Value> = list_handlers(&paths)
                .into_iter()
                .map(|h| json!({"name": h.name, "kind": h.kind, "size_fmt": fmt_size(h.size), "path": h.path}))
                .collect();
            let handlers_js = Value::Array(handlers).to_string();
            let mut usage = Map::new();
            for sg in slugs {
                let (ab, sb) = get_game_disk_usage(&paths, &sg);
                usage.insert(sg, json!({"app": fmt_size(ab), "saves": fmt_size(sb)}));
            }
            let usage_js = Value::Object(usage).to_string();
            let _ = qt.queue(move |mut q| {
                q.as_mut().rust_mut().mgr_busy = false;
                if q.rust().quitting.load(Ordering::Acquire) {
                    return;
                }
                q.as_mut().set_lutris_json(QString::from(lutris.as_str()));
                q.as_mut().set_handlers_json(QString::from(handlers_js.as_str()));
                q.as_mut().set_disk_usage_json(QString::from(usage_js.as_str()));
            });
        });
    }

    pub fn list_plugins_json(&self, slug: &QString) -> QString {
        let Some(paths) = &self.rust().paths else {
            return QString::from("[]");
        };
        QString::from(
            Value::Array(list_overlay_plugins(paths, &slug.to_string()))
                .to_string()
                .as_str(),
        )
    }

    pub fn create_handler_template(mut self: Pin<&mut Self>, slug: &QString) -> QString {
        let sg = slug.to_string();
        if !valid_slug(&sg) {
            return QString::from("Invalid slug.");
        }
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from("Paths unavailable.");
        };
        let dir = paths.handlers_dir();
        if let Err(e) = fs::create_dir_all(&dir) {
            return QString::from(e.to_string().as_str());
        }
        let op = dir.join(format!("{sg}.json"));
        if fs::symlink_metadata(&op).is_err() {
            let tpl = json!({"copy_files": [], "patches": [{"type": "ini", "file": "config.ini", "section": "Display", "key": "Width", "value": "{iw}"}], "delete_on_close": []});
            let mut body = serde_json::to_string_pretty(&tpl).unwrap_or_default();
            body.push('\n');
            if let Err(e) = split_core::atomic::atomic_write_bytes(&op, body.as_bytes(), 0o600) {
                return QString::from(e.to_string().as_str());
            }
        }
        self.as_mut().refresh_manager_data();
        let _ = qobject::sg_open_local_path(&QString::from(op.to_string_lossy().as_ref()));
        QString::default()
    }

    pub fn delete_handler(mut self: Pin<&mut Self>, path: &QString) -> QString {
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from("Paths unavailable.");
        };
        let path_s = path.to_string();
        let p = Path::new(&path_s);
        let Ok(meta) = fs::symlink_metadata(p) else {
            return QString::from("File not found.");
        };
        if meta.file_type().is_symlink() {
            return QString::from("Refusing to delete symlink.");
        }
        let (Ok(br), Ok(rp)) = (fs::canonicalize(paths.handlers_dir()), fs::canonicalize(p)) else {
            return QString::from("Invalid path.");
        };
        if !rp.starts_with(&br) || rp == br {
            return QString::from("Path outside handlers directory.");
        }
        if rp.is_dir() {
            return QString::from("Refusing to delete directory.");
        }
        let Some(fname) = rp.file_name() else {
            return QString::from("Invalid path.");
        };
        if rp.parent() != Some(&br) {
            return QString::from("Path outside handlers directory.");
        }
        // Anchor deletion to a dirfd opened with O_NOFOLLOW on handlers_dir.
        use std::os::unix::fs::OpenOptionsExt;
        let dir_file = match fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_DIRECTORY | nix::libc::O_CLOEXEC)
            .open(&br)
        {
            Ok(f) => f,
            Err(e) => return QString::from(e.to_string().as_str()),
        };
        let dir_fd = std::os::fd::AsRawFd::as_raw_fd(&dir_file);
        let cstr = match std::ffi::CString::new(fname.as_encoded_bytes()) {
            Ok(c) => c,
            Err(_) => return QString::from("Invalid file name."),
        };
        // SAFETY: dir_fd is a live dirfd; cstr is valid.
        let rc = unsafe { nix::libc::unlinkat(dir_fd, cstr.as_ptr(), 0) };
        if rc != 0 {
            return QString::from(std::io::Error::last_os_error().to_string().as_str());
        }
        self.as_mut().refresh_manager_data();
        QString::default()
    }

    pub fn factory_ui_cfg_json(&self) -> QString {
        QString::from(
            serde_json::to_string(&modern_2026_ui_cfg())
                .unwrap_or_else(|_| "{}".into())
                .as_str(),
        )
    }

    pub fn save_global_settings(mut self: Pin<&mut Self>, json_str: &QString) -> QString {
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from("Paths unavailable.");
        };
        let Value::Object(map) =
            serde_json::from_str::<Value>(&json_str.to_string()).unwrap_or(Value::Null)
        else {
            return QString::from("Settings root must be an object.");
        };
        let mut merged = serde_json::to_value(&self.rust().ui_cfg)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        for (k, v) in map {
            merged.insert(k, v);
        }
        let cfg = UiConfig::from_json_map(merged);
        if let Err(e) = validate_profiles(&cfg.default_profiles) {
            return QString::from(e.to_string().as_str());
        }
        if !cfg.default_border_color.is_empty() && !valid_hex_color(&cfg.default_border_color) {
            return QString::from("Border color must be #RRGGBB.");
        }
        if !cfg.recipe_index_url.is_empty()
            && !cfg.recipe_index_url.to_lowercase().starts_with("https://")
        {
            return QString::from("Recipe index URL must start with https://");
        }
        if let Err(e) = cfg.save(&paths, self.rust().ui_had_load_err) {
            return QString::from(e.to_string().as_str());
        }
        let ui_js = serde_json::to_string(&cfg).unwrap_or_else(|_| "{}".into());
        self.as_mut().set_ui_cfg_json(QString::from(ui_js.as_str()));
        self.as_mut().set_win_width(cfg.width as i32);
        self.as_mut().set_win_height(cfg.height as i32);
        self.as_mut()
            .set_ui_theme(QString::from(cfg.ui_theme.as_str()));
        self.as_mut().set_hide_on_launch(cfg.hide_on_launch);
        self.as_mut().set_minimize_on_close(cfg.minimize_on_close);
        self.as_mut().set_log_open_default(cfg.log_open);
        self.as_mut().set_pad_nav(cfg.pad_nav);
        self.as_mut()
            .set_default_use_gamescope(cfg.default_use_gamescope);
        self.as_mut().set_warn_unsaved_nav(cfg.warn_unsaved_nav);
        self.as_mut()
            .set_prune_backups_keep(cfg.prune_backups_keep as i32);
        self.as_mut()
            .set_recipe_index_url(QString::from(cfg.recipe_index_url.as_str()));
        {
            let mut r = self.as_mut().rust_mut();
            r.ui_cfg = cfg;
            r.ui_had_load_err = false;
        }
        self.as_mut().apply_gamepad_config();
        self.as_mut().set_status_message(QString::from(
            "Global settings saved (~/.config/split-gui/ui.json).",
        ));
        QString::default()
    }

    pub fn apply_emergency_shortcut(&self, shortcut: &QString) -> QString {
        let Some(paths) = &self.rust().paths else {
            return QString::from("Paths unavailable.");
        };
        match update_desktop_shortcut(
            &paths.data_home.join("applications/split-stop.desktop"),
            &shortcut.to_string(),
        ) {
            Ok(()) => {
                let _ = std::process::Command::new("kbuildsycoca6")
                    .arg("--noincremental")
                    .env_clear()
                    .envs(split_core::status::clean_env())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
                QString::default()
            }
            Err(e) => QString::from(e.as_str()),
        }
    }

    pub fn pick_native(
        self: Pin<&mut Self>,
        token: &QString,
        mode: &QString,
        title: &QString,
        start_path: &QString,
        filter: &QString,
    ) {
        let local_start = file_url_to_local_path(&start_path.to_string());
        crate::picker::spawn_picker(
            self.qt_thread(),
            token.to_string(),
            mode.to_string(),
            title.to_string(),
            local_start,
            filter.to_string(),
        );
    }

    pub fn scan_game_dir(&self, path_or_url: &QString) -> QString {
        let raw = self.url_to_path(path_or_url).to_string();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return QString::from(
                json!({ "ok": false, "error": "Game directory path is empty." })
                    .to_string()
                    .as_str(),
            );
        }
        let dir = Path::new(trimmed);
        if !dir.is_dir() {
            return QString::from(
                json!({ "ok": false, "error": format!("Directory not found: {trimmed}") })
                    .to_string()
                    .as_str(),
            );
        }
        use split_scan::{DefaultScanner, DefaultValidator, DirectoryScanner, ManifestValidator};
        match DefaultScanner.scan(dir, 5) {
            Ok(detected) => {
                let validation_warnings = DefaultValidator
                    .validate(&detected.draft)
                    .unwrap_or_else(|e| vec![e.to_string()]);
                QString::from(
                    json!({
                        "ok": true,
                        "profile": detected,
                        "validation_warnings": validation_warnings,
                    })
                    .to_string()
                    .as_str(),
                )
            }
            Err(e) => QString::from(
                json!({ "ok": false, "error": e.to_string() })
                    .to_string()
                    .as_str(),
            ),
        }
    }

    pub fn fixes_catalog_json(&self, slug: &QString) -> QString {
        let Some(paths) = &self.rust().paths else {
            return QString::from(json!({"ok": false, "error": "Paths unavailable."}).to_string().as_str());
        };
        let recipes_dir = paths.split_root().join("recipes");
        let catalog = split_scan::load_catalog(Some(&recipes_dir));
        let sg = slug.to_string().trim().to_owned();
        if sg.is_empty() || !valid_slug(&sg) {
            let dummy = split_scan::GameProbe::default();
            let items: Vec<_> = catalog
                .iter()
                .map(|(src, rec)| split_scan::evaluate_recipe(rec, src, &dummy))
                .collect();
            return QString::from(
                json!({
                    "ok": true,
                    "slug": "",
                    "game_name": "",
                    "matches": items,
                    "catalog_count": catalog.len(),
                    "user_recipes_dir": recipes_dir.to_string_lossy(),
                })
                .to_string()
                .as_str(),
            );
        }
        let Some((_, cfg)) = self.rust().games.iter().find(|(s, _)| s == &sg) else {
            return QString::from(
                json!({"ok": false, "error": format!("Game not found: {sg}")})
                    .to_string()
                    .as_str(),
            );
        };
        let probe = build_game_probe(paths, &sg, cfg);
        let matches = split_scan::match_catalog(&catalog, &probe);
        QString::from(
            json!({
                "ok": true,
                "slug": sg,
                "game_name": cfg.display_name(&sg),
                "matches": matches,
                "catalog_count": catalog.len(),
                "user_recipes_dir": recipes_dir.to_string_lossy(),
            })
            .to_string()
            .as_str(),
        )
    }

    pub fn apply_fix_json(
        mut self: Pin<&mut Self>,
        slug: &QString,
        fix_id: &QString,
        variant_id: &QString,
        confirm_low_conf: bool,
    ) -> QString {
        let sg = slug.to_string().trim().to_owned();
        let fid = fix_id.to_string().trim().to_owned();
        let vid = variant_id.to_string().trim().to_owned();
        if !valid_slug(&sg) || !split_scan::valid_fix_id(&fid) {
            return QString::from(json!({"err": "Invalid game slug or fix id."}).to_string().as_str());
        }
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from(json!({"err": "Paths unavailable."}).to_string().as_str());
        };
        let recipes_dir = paths.split_root().join("recipes");
        let catalog = split_scan::load_catalog(Some(&recipes_dir));
        let Some((src, recipe)) = catalog.iter().find(|(_, r)| r.id == fid) else {
            return QString::from(json!({"err": format!("Fix not found: {fid}")}).to_string().as_str());
        };
        let Some((_, cfg)) = self.rust().games.iter().find(|(s, _)| s == &sg).cloned() else {
            return QString::from(json!({"err": format!("Game not found: {sg}")}).to_string().as_str());
        };
        let probe = build_game_probe(&paths, &sg, &cfg);
        let eval = split_scan::evaluate_recipe(recipe, src, &probe);
        if eval.needs_confirmation && !confirm_low_conf {
            return QString::from(
                json!({"err": "confirmation_required", "message": "Low-confidence alias match requires confirmation."})
                    .to_string()
                    .as_str(),
            );
        }
        let Ok(raw_cfg) = fs::read_to_string(paths.game_json(&sg)) else {
            return QString::from(json!({"err": "Failed to read game config."}).to_string().as_str());
        };
        let Ok(Value::Object(mut map)) = serde_json::from_slice::<Value>(raw_cfg.as_bytes()) else {
            return QString::from(json!({"err": "Invalid game JSON."}).to_string().as_str());
        };
        let old = map.clone();
        let chosen_var = if !vid.is_empty() {
            let Some(v) = recipe.variants.iter().find(|x| x.id == vid) else {
                return QString::from(json!({"err": format!("Variant not found: {vid}")}).to_string().as_str());
            };
            Some(v)
        } else {
            None
        };

        const ALLOWED_SETTINGS: &[&str] = &[
            "native",
            "netns",
            "wow64",
            "lowres_600p",
            "vertical_2p",
            "single_monitor_split",
            "force_16_9",
            "stretch_wide",
            "sony_xinput",
            "goldberg_mode",
            "goldberg_variant",
            "eos_mode",
            "galaxy_mode",
            "no_overlay",
            "ignore_handler",
            "isolate_tmp",
            "isolate_dbus",
            "expose_wayland",
            "isolate_dev",
            "grab_cursor",
            "fps_limit",
            "mangohud_af",
            "vkbasalt",
            "scaler",
            "steam_runtime",
            "layout_mode",
            "divider_px",
            "hide_panels",
            "black_backdrop",
            "cpu_affinity",
        ];

        for (k, v) in &recipe.settings {
            if ALLOWED_SETTINGS.contains(&k.as_str()) {
                map.insert(k.clone(), v.clone());
            }
        }
        if let Some(cv) = chosen_var {
            for (k, v) in &cv.settings {
                if ALLOWED_SETTINGS.contains(&k.as_str()) {
                    map.insert(k.clone(), v.clone());
                }
            }
        }

        let gr_str = map
            .get("gameroot")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let raw_args = chosen_var
            .and_then(|cv| cv.args.as_deref())
            .or(recipe.args.as_deref());
        if let Some(tpl) = raw_args {
            let expanded = tpl.replace("{gameroot}", &gr_str);
            if expanded.contains('\0') {
                return QString::from(json!({"err": "Invalid NUL byte in args."}).to_string().as_str());
            }
            map.insert("args".into(), Value::String(expanded));
        }

        let mut env_obj = map
            .get("env")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let check_env_key = |k: &str| -> bool {
            const BLOCKED_PREFIXES: &[&str] = &[
                "LD_",
                "PYTHON",
                "BASH_",
                "PERL",
                "RUBY",
                "NODE_OPTIONS",
                "JAVA_TOOL_OPTIONS",
                "SPLIT_",
                "QT_",
                "GTK_",
                "VK_",
                "PROTON",
                "WINE",
                "__EGL_",
            ];
            const BLOCKED_KEYS: &[&str] = &[
                "PATH",
                "ENV",
                "IFS",
                "HOME",
                "TMPDIR",
                "XDG_CONFIG_HOME",
                "XDG_DATA_HOME",
                "XDG_RUNTIME_DIR",
                "SHELL",
                "DISPLAY",
                "WAYLAND_DISPLAY",
                "XAUTHORITY",
                "DBUS_SESSION_BUS_ADDRESS",
                "MANGOHUD_CONFIGFILE",
                "APPIMAGE_EXTRACT_AND_RUN",
                "OPENSSL_CONF",
                "DOTNET_STARTUP_HOOKS",
                "GLIBC_TUNABLES",
                "GCONV_PATH",
                "ZDOTDIR",
            ];
            !k.is_empty()
                && !k.starts_with(|c: char| c.is_ascii_digit())
                && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !BLOCKED_KEYS.contains(&k)
                && !BLOCKED_PREFIXES.iter().any(|p| k.starts_with(p))
        };
        for (ek, ev) in &recipe.env {
            let k = ek.trim();
            if k.is_empty() || k.contains('\0') || ev.contains('\0') {
                continue;
            }
            if !check_env_key(k) {
                return QString::from(json!({"err": format!("Disallowed env key in recipe: {k}")}).to_string().as_str());
            }
            env_obj.insert(k.to_owned(), Value::String(ev.clone()));
        }
        if let Some(cv) = chosen_var {
            for (ek, ev) in &cv.env {
                let k = ek.trim();
                if k.is_empty() || k.contains('\0') || ev.contains('\0') {
                    continue;
                }
                if !check_env_key(k) {
                    return QString::from(json!({"err": format!("Disallowed env key in recipe variant: {k}")}).to_string().as_str());
                }
                env_obj.insert(k.to_owned(), Value::String(ev.clone()));
            }
        }
        map.insert("env".into(), Value::Object(env_obj));

        let copy_files = chosen_var
            .filter(|cv| !cv.copy_files.is_empty())
            .map(|cv| &cv.copy_files)
            .unwrap_or(&recipe.copy_files);
        let patches = chosen_var
            .filter(|cv| !cv.patches.is_empty())
            .map(|cv| &cv.patches)
            .unwrap_or(&recipe.patches);
        let delete_on_close = chosen_var
            .filter(|cv| !cv.delete_on_close.is_empty())
            .map(|cv| &cv.delete_on_close)
            .unwrap_or(&recipe.delete_on_close);
        let mut preserved_user_handler = false;
        let mut handler_file = String::new();
        if !copy_files.is_empty() || !patches.is_empty() || !delete_on_close.is_empty() {
            let handler = json!({
                "copy_files": copy_files,
                "patches": patches,
                "delete_on_close": delete_on_close,
            });
            match write_recipe_handler_layer(&paths.handlers_dir(), &sg, &handler) {
                Ok((name, preserved)) => {
                    handler_file = name;
                    preserved_user_handler = preserved;
                }
                Err(e) => return QString::from(json!({"err": e}).to_string().as_str()),
            }
        }

        fn sf<'a>(m: &'a Map<String, Value>, k: &str, fb: &'a str) -> &'a str {
            m.get(k).and_then(Value::as_str).unwrap_or(fb)
        }
        let need_add = (sf(&map, "goldberg_mode", "none") != "none"
            && (sf(&map, "goldberg_mode", "none") != sf(&old, "goldberg_mode", "none")
                || sf(&map, "goldberg_variant", "experimental")
                    != sf(&old, "goldberg_variant", "experimental")))
            || (sf(&map, "eos_mode", "none") == "dll" && sf(&old, "eos_mode", "none") != "dll")
            || (sf(&map, "galaxy_mode", "none") == "dll"
                && sf(&old, "galaxy_mode", "none") != "dll");

        if let Err(e) = save_game_json(&paths, &sg, &Value::Object(map)) {
            return QString::from(json!({"err": e.to_string()}).to_string().as_str());
        }
        self.as_mut().refresh_all();
        let label = chosen_var.map_or(recipe.name.as_str(), |v| v.label.as_str());
        let msg = if preserved_user_handler {
            format!("Applied fix '{label}' to {sg} ({handler_file}; existing {sg}.json preserved).")
        } else {
            format!("Applied fix '{label}' to {sg} (backup created).")
        };
        self.as_mut().set_status_message(QString::from(msg.as_str()));
        self.as_mut().game_saved(slug.clone());
        QString::from(
            json!({
                "ok": true,
                "need_add": need_add,
                "handler_file": handler_file,
                "preserved_user_handler": preserved_user_handler,
                "notes": chosen_var.filter(|v| !v.notes.is_empty()).map_or(recipe.notes.as_str(), |v| v.notes.as_str()),
            })
            .to_string()
            .as_str(),
        )
    }

    pub fn import_fix_file(mut self: Pin<&mut Self>, path_or_url: &QString) -> QString {
        use std::io::Read;
        use std::os::unix::fs::OpenOptionsExt;

        const MAX_FIX_BYTES: u64 = 1024 * 1024;
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from("Paths unavailable.");
        };
        let raw_p = file_url_to_local_path(&path_or_url.to_string());
        let src = Path::new(raw_p.trim());
        let f = match fs::OpenOptions::new()
            .read(true)
            .custom_flags(nix::libc::O_NOFOLLOW)
            .open(src)
        {
            Ok(f) => f,
            Err(e) => return QString::from(format!("Cannot open file: {e}").as_str()),
        };
        let Ok(meta) = f.metadata() else {
            return QString::from("Cannot inspect file.");
        };
        if !meta.is_file() || meta.len() > MAX_FIX_BYTES {
            return QString::from("Fix file must be a regular JSON file <= 1 MiB.");
        }
        let mut buf = Vec::new();
        if let Err(e) = f.take(MAX_FIX_BYTES + 1).read_to_end(&mut buf) {
            return QString::from(format!("Read failed: {e}").as_str());
        }
        if buf.len() as u64 > MAX_FIX_BYTES {
            return QString::from("Fix file exceeds 1 MiB limit.");
        }
        let rec: split_scan::FixRecipe = match serde_json::from_slice(&buf) {
            Ok(r) => r,
            Err(e) => return QString::from(format!("Invalid fix JSON: {e}").as_str()),
        };
        if rec.schema_ver != split_scan::FIX_SCHEMA_VER {
            return QString::from(format!("Unsupported schema_ver: {}", rec.schema_ver).as_str());
        }
        if !split_scan::valid_fix_id(&rec.id) {
            return QString::from(format!("Invalid fix id: {}", rec.id).as_str());
        }
        let mut out = match serde_json::to_vec_pretty(&rec) {
            Ok(b) => b,
            Err(e) => return QString::from(e.to_string().as_str()),
        };
        out.push(b'\n');
        let dst = paths.split_root().join("recipes").join(format!("{}.json", rec.id));
        if let Err(e) = split_core::atomic::atomic_write_bytes(&dst, &out, 0o600) {
            return QString::from(e.to_string().as_str());
        }
        let msg = format!("Imported fix recipe: {}", rec.id);
        self.as_mut().set_status_message(QString::from(msg.as_str()));
        QString::default()
    }

    pub fn load_recipe_options(mut self: Pin<&mut Self>, slug: &QString) {
        let sg = slug.to_string();
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        match build_recipe_options_bundle(&paths, &sg) {
            Ok(bundle) => {
                crate::models::publish_recipe_options(bundle);
            }
            Err(e) => {
                crate::models::clear_recipe_options(&sg);
                let msg = format!("Recipe options error ({sg}): {e}");
                self.as_mut()
                    .set_status_message(QString::from(msg.as_str()));
            }
        }
        self.as_mut().recipe_options_model_updated(slug.clone());
    }

    pub fn load_trust_card(mut self: Pin<&mut Self>, slug: &QString) {
        let sg = slug.to_string();
        let Some(paths) = self.rust().paths.clone() else {
            return;
        };
        match build_trust_card_bundle(&paths, &sg) {
            Ok(bundle) => {
                crate::models::publish_trust_card(bundle);
            }
            Err(e) => {
                crate::models::clear_trust_card(&sg);
                let msg = format!("Trust card error ({sg}): {e}");
                self.as_mut().set_status_message(QString::from(msg.as_str()));
            }
        }
        self.as_mut().trust_card_model_updated(slug.clone());
    }

    pub fn approve_trust_update(mut self: Pin<&mut Self>, slug: &QString) -> QString {
        let sg = slug.to_string();
        let Some(paths) = self.rust().paths.clone() else {
            let msg = "Paths unavailable.";
            self.as_mut().set_status_message(QString::from(msg));
            return QString::from(msg);
        };
        if !valid_slug(&sg) {
            let msg = "Invalid game slug.";
            self.as_mut().set_status_message(QString::from(msg));
            return QString::from(msg);
        }
        let resolved = match split_core::handler_plan::load_recipe_v2_for_slug(&paths, &sg) {
            Ok(Some((_src, resolved))) => resolved,
            Ok(None) => {
                let msg = format!("No recipe.toml v2 found for '{sg}'.");
                self.as_mut().set_status_message(QString::from(msg.as_str()));
                return QString::from(msg.as_str());
            }
            Err(e) => {
                let msg = e.to_string();
                self.as_mut().set_status_message(QString::from(msg.as_str()));
                return QString::from(msg.as_str());
            }
        };
        if let Err(e) = split_core::trust_card::approve_trust_baseline(&paths, &sg, &resolved) {
            let msg = e.to_string();
            self.as_mut().set_status_message(QString::from(msg.as_str()));
            return QString::from(msg.as_str());
        }
        match build_trust_card_bundle(&paths, &sg) {
            Ok(bundle) => crate::models::publish_trust_card(bundle),
            Err(e) => {
                crate::models::clear_trust_card(&sg);
                let msg = format!("Trust card error ({sg}): {e}");
                self.as_mut().set_status_message(QString::from(msg.as_str()));
            }
        }
        let msg = format!("Approved trust baseline for {sg}");
        self.as_mut().set_status_message(QString::from(msg.as_str()));
        self.as_mut().trust_card_model_updated(slug.clone());
        QString::default()
    }

    pub fn inspect_sgh_trust(self: Pin<&mut Self>, path: &QString) -> QString {
        let raw_p = file_url_to_local_path(&path.to_string());
        let p = Path::new(raw_p.trim());
        if !p.is_file() {
            return QString::from(
                json!({"ok": false, "error": "Not a regular file."}).to_string().as_str(),
            );
        }
        let options = SghPackOptions::default();
        let policy = TrustPolicy::allow_unsigned();
        match split_trust::inspect_sgh_file(p, options, &policy) {
            Ok(contents) => {
                let rep = &contents.report;
                QString::from(
                    json!({
                        "ok": true,
                        "tier": rep.trust_tier.as_str(),
                        "sha256": rep.payload_sha256,
                        "slug": rep.recipe_slug,
                        "signer": rep.signer_key_id,
                        "files": rep.file_count,
                        "bytes": rep.total_bytes,
                    })
                    .to_string()
                    .as_str(),
                )
            }
            Err(e) => QString::from(
                json!({"ok": false, "error": e.to_string()}).to_string().as_str(),
            ),
        }
    }

    pub fn set_recipe_option(
        mut self: Pin<&mut Self>,
        slug: &QString,
        opt_id: &QString,
        value: &QString,
    ) -> QString {
        let sg = slug.to_string();
        let id = opt_id.to_string();
        let val = value.to_string();
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from("Paths unavailable.");
        };
        match set_recipe_option_for_slug(&paths, &sg, &id, &val) {
            Ok((normalized, bundle)) => {
                crate::models::publish_recipe_options(bundle);
                let msg = format!("Saved {sg} option {id} = {normalized}");
                self.as_mut()
                    .set_status_message(QString::from(msg.as_str()));
                self.as_mut().recipe_options_model_updated(slug.clone());
                QString::default()
            }
            Err(e) => QString::from(e.as_str()),
        }
    }

    pub fn step_recipe_option(
        mut self: Pin<&mut Self>,
        slug: &QString,
        opt_id: &QString,
        dir: i32,
    ) -> QString {
        let sg = slug.to_string();
        let id = opt_id.to_string();
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from("Paths unavailable.");
        };
        match step_recipe_option_for_slug(&paths, &sg, &id, i64::from(dir)) {
            Ok(Some((normalized, bundle))) => {
                crate::models::publish_recipe_options(bundle);
                let msg = format!("Saved {sg} option {id} = {normalized}");
                self.as_mut()
                    .set_status_message(QString::from(msg.as_str()));
                self.as_mut().recipe_options_model_updated(slug.clone());
                QString::default()
            }
            Ok(None) => QString::default(),
            Err(e) => QString::from(e.as_str()),
        }
    }

    pub fn reset_recipe_options_cmd(mut self: Pin<&mut Self>, slug: &QString) -> QString {
        let sg = slug.to_string();
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from("Paths unavailable.");
        };
        match reset_recipe_options_for_slug(&paths, &sg) {
            Ok(bundle) => {
                crate::models::publish_recipe_options(bundle);
                let msg = format!("Reset {sg} recipe options to defaults.");
                self.as_mut()
                    .set_status_message(QString::from(msg.as_str()));
                self.as_mut().recipe_options_model_updated(slug.clone());
                QString::default()
            }
            Err(e) => QString::from(e.as_str()),
        }
    }

    pub fn load_performance_json(&self, slug: &QString) -> QString {
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from(
                json!({"ok": false, "error": "Paths unavailable."}).to_string().as_str(),
            );
        };
        match performance_json_for_slug(&paths, &slug.to_string()) {
            Ok(json_str) => QString::from(json_str.as_str()),
            Err(e) => QString::from(json!({"ok": false, "error": e}).to_string().as_str()),
        }
    }

    pub fn save_performance_json(mut self: Pin<&mut Self>, slug: &QString, json_str: &QString) -> QString {
        let sg = slug.to_string();
        let Some(paths) = self.rust().paths.clone() else {
            return QString::from("Paths unavailable.");
        };
        match save_performance_for_slug(&paths, &sg, &json_str.to_string()) {
            Ok(()) => {
                let msg = format!("Saved {sg} performance settings.");
                self.as_mut().set_status_message(QString::from(msg.as_str()));
                QString::default()
            }
            Err(e) => QString::from(e.as_str()),
        }
    }

    pub fn on_cli_done_refresh(mut self: Pin<&mut Self>, kind: &str, code: i32) {
        match kind {
            "launch" => {
                if code != 0 {
                    self.as_mut().rust_mut().launch_guard_until = None;
                    self.as_mut().apply_gamepad_config();
                }
                self.as_mut().poll_status();
                self.as_mut().refresh_log_sources();
            }
            "stop" => self.as_mut().poll_status(),
            "pads" => {
                if let Some(paths) = self.rust().paths.clone() {
                    let pads = get_pads(&paths);
                    crate::models::publish_pads_from_values(&pads);
                    let pcount = pads.len() as i32;
                    let sg = self.selected_slug().to_string();
                    let sel_cfg = self
                        .rust()
                        .games
                        .iter()
                        .find(|(s, _)| s == &sg)
                        .map(|(_, c)| c);
                    let order = resolve_pad_order(sel_cfg, pads.len());
                    {
                        let mut r = self.as_mut().rust_mut();
                        r.pads = pads;
                        r.pad_order = order;
                    }
                    self.as_mut().set_pad_count(pcount);
                    self.as_mut().pads_model_updated();
                    let (p, v, f) = self.current_game_defaults();
                    self.as_mut().update_preview(p, v, f);
                }
            }
            "tool" if code == 0 => self.as_mut().refresh_all(),
            _ => {}
        }
    }
}

/// Modern December 2026 defaults (CachyOS / KDE Plasma 6.8 Wayland / Proton 11 / gamescope).
/// Keeps split-core intact while giving fresh installs and "Defaults" modern values.
fn modern_2026_ui_cfg() -> UiConfig {
    let mut map = serde_json::to_value(UiConfig::default())
        .ok()
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let mut set_str = |k: &str, v: &str| {
        map.insert(k.to_string(), Value::String(v.to_string()));
    };
    set_str("ui_theme", "obsidian");
    set_str("default_scaler", "fit");
    set_str("default_vkbasalt", "auto");
    set_str("default_layout_mode", "auto");
    set_str("default_border_color", "#111214");
    set_str("default_cpu_affinity", "auto");
    set_str("default_wm_backend", "auto");
    set_str("default_wow64", "auto");
    set_str("default_hidraw", "auto");
    set_str("default_goldberg_mode", "auto");
    set_str("default_goldberg_variant_win", "experimental");
    set_str("default_goldberg_variant_linux", "regular");
    set_str("default_eos_mode", "auto");
    set_str("default_galaxy_mode", "auto");
    set_str("default_netns_mode", "auto");
    set_str("default_net_backend", "auto");
    set_str("default_no_overlay_mode", "auto");
    set_str("default_steam_runtime", "auto");

    for (k, v) in [
        ("hide_on_launch", true),
        ("minimize_on_close", true),
        ("log_open", false),
        ("pad_nav", true),
        ("default_use_gamescope", true),
        ("warn_unsaved_nav", true),
        ("default_vertical_2p", true),
        ("default_single_monitor_split", false),
        ("default_force_16_9", false),
        ("default_stretch_wide", false),
        ("default_lowres_600p", false),
        ("default_grab_cursor", false),
        ("default_auto_register", true),
        ("default_hide_panels", true),
        ("default_exit_chord", true),
        ("default_black_backdrop", true),
        ("default_sony_xinput", true),
        ("default_isolate_tmp", false),
        ("default_isolate_dbus", false),
        ("default_expose_wayland", false),
        ("default_isolate_dev", false),
    ] {
        map.insert(k.to_string(), Value::Bool(v));
    }

    for (k, v) in [
        ("prune_backups_keep", 3_i64),
        ("default_players", 2_i64),
        ("default_render_w", 1280_i64),
        ("default_render_h", 720_i64),
        ("default_fps_limit", 60_i64),
        ("default_mangohud_af", 16_i64),
        ("default_divider_px", 0_i64),
    ] {
        map.insert(k.to_string(), json!(v));
    }
    map.insert("default_pause_between_starts".to_string(), json!(1.0));
    map.insert("default_env".to_string(), json!({ "PROTON_USE_NTSYNC": "1" }));

    UiConfig::from_json_map(map)
}

fn is_valid_image_magic(buf: &[u8]) -> bool {
    let is_png = buf.len() >= 8 && &buf[..8] == b"\x89PNG\r\n\x1a\n";
    let is_jpeg = buf.len() >= 3 && &buf[..3] == b"\xff\xd8\xff";
    let is_webp = buf.len() >= 12 && &buf[..4] == b"RIFF" && &buf[8..12] == b"WEBP";
    is_png || is_jpeg || is_webp
}

fn is_wallpaper_name(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    (low.starts_with("wallpaper.") || low.starts_with("wallpaper-"))
        && [".png", ".jpg", ".jpeg", ".webp"]
            .iter()
            .any(|ext| low.ends_with(ext))
}

fn find_wallpaper_url(dir: &Path) -> String {
    let Ok(entries) = fs::read_dir(dir) else {
        return String::new();
    };
    let mut found: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !is_wallpaper_name(&name) {
                return None;
            }
            let p = e.path();
            let meta = fs::symlink_metadata(&p).ok()?;
            if meta.file_type().is_file() {
                Some((meta.modified().ok(), p))
            } else {
                None
            }
        })
        .collect();
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    found
        .first()
        .map(|(_, p)| path_to_file_url(&p.to_string_lossy()))
        .unwrap_or_default()
}

fn remove_old_wallpapers(dir: &Path, keep: Option<&Path>) {
    use std::os::unix::fs::OpenOptionsExt;
    let Ok(dir_file) = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_DIRECTORY | nix::libc::O_CLOEXEC)
        .open(dir)
    else {
        return;
    };
    let dir_fd = std::os::fd::AsRawFd::as_raw_fd(&dir_file);
    // Enumerate via the opened dirfd (getdents64) instead of re-opening
    // the path with fs::read_dir (TOCTOU window if dir was swapped).
    let mut names: Vec<String> = Vec::new();
    let mut buf = vec![0u8; 8192];
    loop {
        // SAFETY: dir_fd is a live fd; buf is a valid writable buffer.
        let n = unsafe {
            nix::libc::syscall(
                nix::libc::SYS_getdents64,
                dir_fd,
                buf.as_mut_ptr().cast::<nix::libc::c_void>(),
                buf.len(),
            )
        };
        if n <= 0 {
            break;
        }
        let mut off = 0usize;
        while off + 19 <= n as usize {
            let reclen = u16::from_le_bytes([buf[off + 16], buf[off + 17]]) as usize;
            if reclen == 0 {
                break;
            }
            let name_start = off + 19;
            let name_end = (off + reclen).min(n as usize);
            let name_bytes = &buf[name_start..name_end];
            let end = name_bytes.iter().position(|&b| b == 0).unwrap_or(name_bytes.len());
            let name = String::from_utf8_lossy(&name_bytes[..end]).into_owned();
            if name != "." && name != ".." {
                names.push(name);
            }
            off += reclen;
        }
    }
    for name in names {
        if !is_wallpaper_name(&name) || dir.join(&name) == keep.map(|p| p.to_path_buf()).unwrap_or_default() {
            continue;
        }
        // SAFETY: dir_fd is live; name is a valid entry name.
        let Some(cstr) = std::ffi::CString::new(name.as_bytes()).ok() else {
            continue;
        };
        let fd = unsafe {
            nix::libc::openat(
                dir_fd,
                cstr.as_ptr(),
                nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC | nix::libc::O_NONBLOCK,
            )
        };
        if fd < 0 {
            continue;
        }
        let mut st = unsafe { std::mem::zeroed::<nix::libc::stat>() };
        let is_file = unsafe { nix::libc::fstat(fd, &mut st) } == 0
            && (st.st_mode & nix::libc::S_IFMT) == nix::libc::S_IFREG;
        unsafe { nix::libc::close(fd) };
        if is_file {
            // SAFETY: dir_fd is a live dirfd; cstr is valid.
            let _ = unsafe { nix::libc::unlinkat(dir_fd, cstr.as_ptr(), 0) };
        }
    }
}

fn is_openable_path(paths: &SplitPaths, games: &[(String, GameConfig)], canon: &Path) -> bool {
    // Allowlist-root only: an extension alone must never open arbitrary
    // files outside split_root / a known game root.
    if let Ok(root) = fs::canonicalize(paths.split_root()) && canon.starts_with(&root) {
        return true;
    }
    for (_, cfg) in games {
        if let Some(gr) = &cfg.gameroot
            && let Ok(root) = fs::canonicalize(gr)
            && canon.starts_with(&root)
        {
            return true;
        }
    }
    false
}

pub fn set_app_icon() {
    qobject::sg_set_app_icon();
}

pub fn set_app_version(version: &str) {
    qobject::sg_set_app_version(&cxx_qt_lib::QString::from(version));
}


fn read_small_hook_text(path: &Path) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > 256 * 1024 {
        return None;
    }
    fs::read_to_string(path).ok()
}

fn build_game_probe(paths: &SplitPaths, slug: &str, cfg: &GameConfig) -> split_scan::GameProbe {
    let gdir = paths.games_dir().join(slug);
    let mut overlay_dirs = Vec::new();
    for rel in ["overlay", "overlay_p1", "overlay_p2", "overlay_p3", "overlay_p4"] {
        let cand = gdir.join(rel);
        if cand.is_dir() {
            overlay_dirs.push(cand);
        }
    }
    let mut hook_parts = Vec::new();
    if let Some(env_map) = &cfg.env
        && let Ok(es) = serde_json::to_string(env_map)
    {
        hook_parts.push(es);
    }
    let hdir = paths.handlers_dir();
    let hjson = hdir.join(format!("{slug}.json"));
    if let Some(txt) = read_small_hook_text(&hjson) {
        if let Ok(val) = serde_json::from_str::<Value>(&txt) {
            for key in ["pre_hooks", "post_hooks"] {
                if let Some(arr) = val.get(key).and_then(Value::as_array) {
                    for cmd in arr {
                        if let Some(items) = cmd.as_array() {
                            for tok in items.iter().filter_map(Value::as_str) {
                                let low = tok.to_ascii_lowercase();
                                if (low.ends_with(".py") || low.ends_with(".sh"))
                                    && !tok.contains("..")
                                {
                                    let hp = if Path::new(tok).is_absolute() {
                                        PathBuf::from(tok)
                                    } else {
                                        hdir.join(tok)
                                    };
                                    if let Some(ht) = read_small_hook_text(&hp) {
                                        hook_parts.push(ht);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        hook_parts.push(txt);
    }
    let root = cfg
        .gameroot
        .as_deref()
        .map(std::path::PathBuf::from)
        .unwrap_or_default();
    split_scan::build_probe(
        &root,
        overlay_dirs,
        cfg.display_name(slug).to_owned(),
        cfg.exe.clone(),
        cfg.steam_appid.flatten(),
        cfg.args.clone().unwrap_or_default(),
        cfg.netns.unwrap_or(false),
        hook_parts.join("\n"),
        Some(&paths.home),
    )
}

fn compute_gamepad_effective_state(
    test_on: bool,
    assign_mode: bool,
    nav_wanted: bool,
    page_index: i32,
    window_active: bool,
    window_visible: bool,
    any_session_running: bool,
    in_launch_guard: bool,
) -> (bool, bool, bool) {
    let eff_test = (test_on || assign_mode) && window_visible && page_index == 3;
    let eff_nav = nav_wanted && window_visible && window_active;
    let paused = any_session_running || in_launch_guard || eff_test;
    (eff_test, eff_nav, paused)
}

fn resolve_pad_order(cfg: Option<&GameConfig>, pad_count: usize) -> Vec<i32> {
    let def: Vec<i32> = (0..pad_count.max(4) as i32).collect();
    cfg.and_then(|c| c.pads.as_ref())
        .filter(|l| !l.0.is_empty())
        .and_then(|l| l.0.iter().map(|s| s.parse::<i32>().ok()).collect())
        .unwrap_or(def)
}

fn resolve_open_folder_target(
    paths: &SplitPaths,
    kind: &str,
    sg: &str,
    games: &[(String, GameConfig)],
) -> Option<PathBuf> {
    match kind {
        "base" => Some(paths.split_root()),
        "run" => Some(paths.run_dir()),
        "handlers" => {
            let d = paths.handlers_dir();
            let _ = fs::create_dir_all(&d);
            Some(d)
        }
        "recipes" => {
            let d = paths.split_root().join("recipes");
            let _ = fs::create_dir_all(&d);
            Some(d)
        }
        "ui_json" => {
            let _ = fs::create_dir_all(paths.gui_config_dir());
            let f = paths.ui_json();
            Some(if f.exists() { f } else { paths.gui_config_dir() })
        }
        "saves" => {
            if !valid_slug(sg) {
                return None;
            }
            let prof = games
                .iter()
                .find(|(s, _)| s == sg)
                .and_then(|(_, c)| c.profiles.as_ref())
                .and_then(|p| p.first())
                .map(String::as_str)
                .unwrap_or("Player1");
            let gs = paths.profiles_dir().join(prof).join("gamesaves").join(sg);
            Some(if gs.is_dir() {
                gs
            } else {
                paths.profiles_dir().join(prof)
            })
        }
        "overlay" => {
            if !valid_slug(sg) {
                return None;
            }
            let ov = paths.games_dir().join(sg);
            Some(if ov.is_dir() { ov } else { paths.games_dir() })
        }
        "game_json" => valid_slug(sg).then(|| paths.game_json(sg)),
        _ => None,
    }
}

fn build_apply_emu_cfg_cmds(sg: &str, v: &Value) -> Result<Vec<Vec<String>>, String> {
    if !valid_slug(sg) {
        return Err("Invalid game slug.".into());
    }
    let s_or = |k: &str, fb: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(fb)
            .to_string()
    };
    let b_str = |k: &str| {
        if v.get(k).and_then(Value::as_bool).unwrap_or(false) {
            "true"
        } else {
            "false"
        }
    };
    let mut cmds: Vec<Vec<String>> = Vec::new();
    if v.get("eos_mode").and_then(Value::as_str) == Some("dll") {
        cmds.push(vec![
            "--set-eos".into(),
            sg.to_string(),
            "--unlock-dlcs".into(),
            b_str("eos_dlcs").into(),
            "--voice".into(),
            b_str("eos_voice").into(),
            "--language".into(),
            s_or("eos_lang", "en"),
            "--appid".into(),
            s_or("eos_appid", sg),
        ]);
        if let Some(slots) = v.get("slots").and_then(Value::as_array) {
            for (i, slot) in slots.iter().enumerate() {
                let epic = slot
                    .get("epic")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                let puid = slot
                    .get("puid")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if !epic.is_empty() || !puid.is_empty() {
                    let mut c = vec!["--set-eos-slot".into(), sg.to_string(), (i + 1).to_string()];
                    if !epic.is_empty() {
                        c.extend(["--epic-id".into(), epic.into()]);
                    }
                    if !puid.is_empty() {
                        c.extend(["--puid".into(), puid.into()]);
                    }
                    cmds.push(c);
                }
            }
        }
    }
    if v.get("galaxy_mode").and_then(Value::as_str) == Some("dll") {
        cmds.push(vec![
            "--set-galaxy".into(),
            sg.to_string(),
            "--language".into(),
            s_or("gal_lang", "english"),
            "--product-id".into(),
            s_or("gal_pid", "0"),
            "--overlay".into(),
            b_str("gal_ovl").into(),
        ]);
        if let Some(slots) = v.get("slots").and_then(Value::as_array) {
            for (i, slot) in slots.iter().enumerate() {
                let gid = slot.get("gid").and_then(Value::as_str).unwrap_or("").trim();
                if !gid.is_empty() {
                    cmds.push(vec![
                        "--set-galaxy-slot".into(),
                        sg.to_string(),
                        (i + 1).to_string(),
                        "--galaxy-id".into(),
                        gid.into(),
                    ]);
                }
            }
        }
    }
    if v.get("gb_mode").and_then(Value::as_str).unwrap_or("none") != "none" {
        let port = v
            .get("gb_port")
            .and_then(Value::as_i64)
            .unwrap_or(47584)
            .clamp(1024, 65535);
        cmds.push(vec![
            "--set-goldberg".into(),
            sg.to_string(),
            "--unlock-all".into(),
            if v.get("gb_unlock").and_then(Value::as_bool).unwrap_or(false) {
                "1"
            } else {
                "0"
            }
            .into(),
            "--offline".into(),
            if v.get("gb_offline")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                "1"
            } else {
                "0"
            }
            .into(),
            "--listen-port".into(),
            port.to_string(),
            "--language".into(),
            s_or("gb_lang", "english"),
        ]);
    }
    if cmds.is_empty() {
        return Err(
            "No emulator mode is enabled (enable Goldberg, EOS, or Galaxy before applying).".into(),
        );
    }
    Ok(cmds)
}

fn atomic_backup_regular_file(
    src: &Path,
    dir: &Path,
    stem: &str,
) -> std::io::Result<Option<PathBuf>> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    const MAX_HANDLER_BYTES: u64 = 1024 * 1024;
    let f = match fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW)
        .open(src)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let meta = f.metadata()?;
    if !meta.is_file() || meta.len() > MAX_HANDLER_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "handler file is not a regular <=1 MiB file",
        ));
    }
    let mut buf = Vec::new();
    f.take(MAX_HANDLER_BYTES + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_HANDLER_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "handler file exceeds 1 MiB limit",
        ));
    }
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    for seq in 0u32..100 {
        let bak = if seq == 0 {
            dir.join(format!("{stem}.bak.{ms}"))
        } else {
            dir.join(format!("{stem}.bak.{ms}.{seq}"))
        };
        if !bak.exists() {
            split_core::atomic::atomic_write_bytes(&bak, &buf, 0o600)
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            return Ok(Some(bak));
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not allocate unique backup filename",
    ))
}

/// Writes recipe-derived handler rules to `<slug>.fix.json` without overwriting
/// the user-managed `<slug>.json` (preserving manual edits and hooks).
fn write_recipe_handler_layer(
    handlers_dir: &Path,
    sg: &str,
    handler: &Value,
) -> Result<(String, bool), String> {
    if !valid_slug(sg) {
        return Err("Invalid game slug.".into());
    }
    fs::create_dir_all(handlers_dir).map_err(|e| e.to_string())?;
    let user_path = handlers_dir.join(format!("{sg}.json"));
    let preserved = fs::symlink_metadata(&user_path).is_ok();
    let fix_name = format!("{sg}.fix.json");
    let fix_path = handlers_dir.join(&fix_name);
    atomic_backup_regular_file(&fix_path, handlers_dir, &fix_name)
        .map_err(|e| e.to_string())?;
    let mut hbytes = serde_json::to_vec_pretty(handler).unwrap_or_default();
    hbytes.push(b'\n');
    split_core::atomic::atomic_write_bytes(&fix_path, &hbytes, 0o600)
        .map_err(|e| e.to_string())?;
    Ok((fix_name, preserved))
}

fn clamp_i64_to_spin_bound(v: i64) -> i32 {
    v.clamp(i64::from(i32::MIN / 2), i64::from(i32::MAX / 2)) as i32
}

fn collect_effective_recipe_options(
    paths: &SplitPaths,
    slug: &str,
    recipe: &split_handler_spec::RecipeV2,
) -> BTreeMap<String, String> {
    let saved = split_core::handler_plan::load_saved_recipe_options(paths, slug);
    split_handler_spec::resolve_recipe_options(recipe, &saved).unwrap_or_else(|_| {
        recipe
            .options
            .iter()
            .map(|o| {
                let v = saved
                    .get(&o.id)
                    .and_then(|raw| split_handler_spec::validate_option_value(o, raw).ok())
                    .unwrap_or_else(|| split_handler_spec::option_default_string(o));
                (o.id.clone(), v)
            })
            .collect()
    })
}

fn bundle_from_resolved(
    slug: &str,
    has_user_recipe: bool,
    resolved: &split_handler_spec::ResolvedRecipe,
    values: &BTreeMap<String, String>,
) -> crate::models::RecipeOptionsBundle {
    let rows = resolved
        .recipe
        .options
        .iter()
        .map(|opt| {
            let default_value = split_handler_spec::option_default_string(opt);
            let value = values
                .get(&opt.id)
                .cloned()
                .unwrap_or_else(|| default_value.clone());
            let opt_type = match opt.option_type {
                split_handler_spec::OptionType::Bool => "bool",
                split_handler_spec::OptionType::Enum => "enum",
                split_handler_spec::OptionType::Int => "int",
                split_handler_spec::OptionType::String => "string",
            }
            .to_string();
            crate::models::RecipeOptionRow {
                id: opt.id.clone(),
                opt_type,
                label: opt.label.clone(),
                value,
                default_value,
                choices: opt.choices.clone(),
                has_min: opt.min.is_some(),
                min_val: opt.min.map_or(-100_000_000, clamp_i64_to_spin_bound),
                has_max: opt.max.is_some(),
                max_val: opt.max.map_or(100_000_000, clamp_i64_to_spin_bound),
                pattern: opt.pattern.clone().unwrap_or_default(),
            }
        })
        .collect();

    crate::models::RecipeOptionsBundle {
        slug: slug.to_string(),
        recipe_name: resolved.recipe.meta.name.clone(),
        recipe_version: resolved.recipe.meta.version.to_string(),
        tier: resolved.computed_tier.to_string(),
        source_kind: if has_user_recipe {
            "user".to_string()
        } else {
            "builtin".to_string()
        },
        rows,
    }
}

fn build_recipe_options_bundle(
    paths: &SplitPaths,
    slug: &str,
) -> Result<crate::models::RecipeOptionsBundle, String> {
    if !valid_slug(slug) {
        return Ok(crate::models::RecipeOptionsBundle {
            slug: slug.to_string(),
            ..Default::default()
        });
    }
    let Some((src_path, resolved)) =
        split_core::handler_plan::load_recipe_v2_for_slug(paths, slug)
            .map_err(|e| e.to_string())?
    else {
        return Ok(crate::models::RecipeOptionsBundle {
            slug: slug.to_string(),
            ..Default::default()
        });
    };
    let values = collect_effective_recipe_options(paths, slug, &resolved.recipe);
    Ok(bundle_from_resolved(
        slug,
        src_path.is_some(),
        &resolved,
        &values,
    ))
}

/// Renders the QR module matrix (with quiet zone) as JSON for the QML canvas.
fn qr_matrix_json_for(uri: &str) -> String {
    match split_core::qr::QrCode::encode_text(uri) {
        Ok(qr) => {
            let quiet = split_core::qr::QUIET_ZONE;
            let bm = qr.bitmap_with_quiet_zone(quiet);
            let mut rows = Vec::with_capacity(bm.size);
            for r in 0..bm.size {
                let mut line = String::with_capacity(bm.size);
                for c in 0..bm.size {
                    line.push(if bm.is_dark(r, c) { '1' } else { '0' });
                }
                rows.push(line);
            }
            json!({"size": bm.size, "quiet": quiet, "rows": rows}).to_string()
        }
        Err(_) => String::new(),
    }
}

/// Maps a [`split_core::trust_card::TrustCardView`] onto the GUI bundle (permissions, diff rows, QR).
fn trust_bundle_from_view(
    slug: &str,
    view: &split_core::trust_card::TrustCardView,
) -> crate::models::TrustCardBundle {
    // Plain recipe.toml (or built-in) recipes are unsigned; .sgh inspection reports its own tier.
    let trust = "unsigned".to_string();
    let qr_uri = match view.source_sha256.as_deref() {
        Some(sha) => split_core::qr::verification_uri(
            slug,
            &view.version,
            &view.tier.to_string(),
            &trust,
            sha,
        )
        .unwrap_or_default(),
        None => String::new(),
    };
    let qr_matrix_json = if qr_uri.is_empty() {
        String::new()
    } else {
        qr_matrix_json_for(&qr_uri)
    };

    let mut added_ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut removed_ids: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut diff_rows = Vec::new();
    let (tier_before, tier_after, tier_raised) = match &view.diff {
        Some(d) => {
            for p in &d.added {
                added_ids.insert(p.id.as_str());
                diff_rows.push(crate::models::PermissionRow {
                    id: p.id.clone(),
                    kind: p.kind.clone(),
                    target: p.target().to_string(),
                    added: true,
                    removed: false,
                });
            }
            for p in &d.removed {
                removed_ids.insert(p.id.as_str());
                diff_rows.push(crate::models::PermissionRow {
                    id: p.id.clone(),
                    kind: p.kind.clone(),
                    target: p.target().to_string(),
                    added: false,
                    removed: true,
                });
            }
            (
                d.tier_before.to_string(),
                d.tier_after.to_string(),
                d.tier_raised,
            )
        }
        None => (String::new(), String::new(), false),
    };

    let permissions = view
        .permissions
        .iter()
        .map(|p| crate::models::PermissionRow {
            id: p.id.clone(),
            kind: p.kind.clone(),
            target: p.target().to_string(),
            added: added_ids.contains(p.id.as_str()),
            removed: removed_ids.contains(p.id.as_str()),
        })
        .collect();

    crate::models::TrustCardBundle {
        slug: slug.to_string(),
        name: view.name.clone(),
        version: view.version.clone(),
        tier: view.tier.to_string(),
        trust,
        sha256: view.source_sha256.clone().unwrap_or_default(),
        qr_uri,
        qr_matrix_json,
        has_baseline: view.baseline.is_some(),
        baseline_version: view
            .baseline
            .as_ref()
            .map_or_else(String::new, |b| b.version.clone()),
        needs_approval: view.needs_approval,
        tier_raised,
        tier_before,
        tier_after,
        permissions,
        diff_rows,
    }
}

fn build_trust_card_bundle(
    paths: &SplitPaths,
    slug: &str,
) -> Result<crate::models::TrustCardBundle, String> {
    if !valid_slug(slug) {
        return Ok(crate::models::TrustCardBundle {
            slug: slug.to_string(),
            ..Default::default()
        });
    }
    let Some((src_path, resolved)) =
        split_core::handler_plan::load_recipe_v2_for_slug(paths, slug)
            .map_err(|e| e.to_string())?
    else {
        return Ok(crate::models::TrustCardBundle {
            slug: slug.to_string(),
            ..Default::default()
        });
    };
    let view = split_core::trust_card::build_trust_card(
        paths,
        slug,
        src_path.as_deref(),
        &resolved,
    )
    .map_err(|e| e.to_string())?;
    Ok(trust_bundle_from_view(slug, &view))
}

fn set_recipe_option_for_slug(
    paths: &SplitPaths,
    slug: &str,
    opt_id: &str,
    raw_value: &str,
) -> Result<(String, crate::models::RecipeOptionsBundle), String> {
    if !valid_slug(slug) {
        return Err("Invalid game slug.".to_string());
    }
    let Some((src_path, resolved)) =
        split_core::handler_plan::load_recipe_v2_for_slug(paths, slug)
            .map_err(|e| e.to_string())?
    else {
        return Err(format!("No recipe.toml v2 found for '{slug}'."));
    };
    let Some(spec) = resolved.recipe.options.iter().find(|o| o.id == opt_id) else {
        return Err(format!("Unknown recipe option '{opt_id}'."));
    };
    let normalized = split_handler_spec::validate_option_value(spec, raw_value)
        .map_err(|e| e.to_string())?;
    let mut next = collect_effective_recipe_options(paths, slug, &resolved.recipe);
    next.insert(spec.id.clone(), normalized.clone());
    let saved = split_core::handler_plan::save_recipe_options(paths, slug, &resolved.recipe, &next)
        .map_err(|e| e.to_string())?;
    Ok((
        normalized,
        bundle_from_resolved(slug, src_path.is_some(), &resolved, &saved),
    ))
}

fn step_recipe_option_for_slug(
    paths: &SplitPaths,
    slug: &str,
    opt_id: &str,
    dir: i64,
) -> Result<Option<(String, crate::models::RecipeOptionsBundle)>, String> {
    if !valid_slug(slug) {
        return Err("Invalid game slug.".to_string());
    }
    let Some((src_path, resolved)) =
        split_core::handler_plan::load_recipe_v2_for_slug(paths, slug)
            .map_err(|e| e.to_string())?
    else {
        return Err(format!("No recipe.toml v2 found for '{slug}'."));
    };
    let Some(spec) = resolved.recipe.options.iter().find(|o| o.id == opt_id) else {
        return Err(format!("Unknown recipe option '{opt_id}'."));
    };
    let mut next = collect_effective_recipe_options(paths, slug, &resolved.recipe);
    let cur = next
        .get(&spec.id)
        .cloned()
        .unwrap_or_else(|| split_handler_spec::option_default_string(spec));
    let next_val = match spec.option_type {
        split_handler_spec::OptionType::Bool => {
            if cur == "true" {
                "false".to_string()
            } else {
                "true".to_string()
            }
        }
        split_handler_spec::OptionType::Enum => {
            if spec.choices.is_empty() {
                return Ok(None);
            }
            let pos = spec.choices.iter().position(|c| c == &cur).unwrap_or(0);
            let len = spec.choices.len();
            let idx = if dir < 0 {
                (pos + len - 1) % len
            } else {
                (pos + 1) % len
            };
            spec.choices[idx].clone()
        }
        split_handler_spec::OptionType::Int => {
            let cur_n = cur.parse::<i64>().unwrap_or(0);
            let delta = if dir == 0 { 1 } else { dir };
            let mut val = cur_n.saturating_add(delta);
            if let Some(lo) = spec.min {
                val = val.max(lo);
            }
            if let Some(hi) = spec.max {
                val = val.min(hi);
            }
            val.to_string()
        }
        split_handler_spec::OptionType::String => return Ok(None),
    };
    let normalized = split_handler_spec::validate_option_value(spec, &next_val)
        .map_err(|e| e.to_string())?;
    next.insert(spec.id.clone(), normalized.clone());
    let saved = split_core::handler_plan::save_recipe_options(paths, slug, &resolved.recipe, &next)
        .map_err(|e| e.to_string())?;
    Ok(Some((
        normalized,
        bundle_from_resolved(slug, src_path.is_some(), &resolved, &saved),
    )))
}

fn reset_recipe_options_for_slug(
    paths: &SplitPaths,
    slug: &str,
) -> Result<crate::models::RecipeOptionsBundle, String> {
    if !valid_slug(slug) {
        return Err("Invalid game slug.".to_string());
    }
    let Some((src_path, resolved)) =
        split_core::handler_plan::load_recipe_v2_for_slug(paths, slug)
            .map_err(|e| e.to_string())?
    else {
        return Err(format!("No recipe.toml v2 found for '{slug}'."));
    };
    let saved = split_core::handler_plan::reset_recipe_options(paths, slug, &resolved.recipe)
        .map_err(|e| e.to_string())?;
    Ok(bundle_from_resolved(
        slug,
        src_path.is_some(),
        &resolved,
        &saved,
    ))
}

/// Effective `PerformanceSpec` for `slug` as JSON, with `editable` only when a
/// user-owned `recipe.toml` exists (built-in recipes are read-only).
fn performance_json_for_slug(paths: &SplitPaths, slug: &str) -> Result<String, String> {
    if !valid_slug(slug) {
        return Err("Invalid game slug.".to_string());
    }
    let Some((src_path, resolved)) =
        split_core::handler_plan::load_recipe_v2_for_slug(paths, slug)
            .map_err(|e| e.to_string())?
    else {
        return Err(format!("No recipe.toml v2 found for '{slug}'."));
    };
    Ok(json!({
        "ok": true,
        "editable": src_path.is_some(),
        "performance": serde_json::to_value(&resolved.recipe.performance)
            .map_err(|e| e.to_string())?,
    })
    .to_string())
}

fn parse_performance_json(json_str: &str) -> Result<split_handler_spec::PerformanceSpec, String> {
    serde_json::from_str::<split_handler_spec::PerformanceSpec>(json_str)
        .map_err(|e| format!("Invalid performance JSON: {e}"))
}

fn toml_float(v: f32) -> String {
    let s = format!("{v}");
    if s.contains('.') || s.contains('e') || s.contains('E') {
        s
    } else {
        format!("{s}.0")
    }
}

fn render_performance_table(perf: &split_handler_spec::PerformanceSpec) -> String {
    let mut lines = vec!["[performance]".to_string()];
    let push_u32 = |lines: &mut Vec<String>, key: &str, v: Option<u32>| {
        if let Some(v) = v {
            lines.push(format!("{key} = {v}"));
        }
    };
    push_u32(&mut lines, "cgroups_weight", perf.cgroups_weight);
    push_u32(&mut lines, "cgroups_cpu_weight", perf.cgroups_cpu_weight);
    push_u32(&mut lines, "cgroups_io_weight", perf.cgroups_io_weight);
    lines.push(format!(
        "default_upscaler = \"{}\"",
        match perf.default_upscaler {
            split_handler_spec::UpscalerMode::None => "none",
            split_handler_spec::UpscalerMode::Fsr => "fsr",
            split_handler_spec::UpscalerMode::Nis => "nis",
            split_handler_spec::UpscalerMode::Sgsr => "sgsr",
            split_handler_spec::UpscalerMode::Integer => "integer",
        }
    ));
    if let Some(v) = perf.sharpness {
        lines.push(format!("sharpness = {}", toml_float(v)));
    }
    if let Some(v) = perf.render_scale_default {
        lines.push(format!("render_scale_default = {}", toml_float(v)));
    }
    if let Some(v) = &perf.prefer_vk_device {
        lines.push(format!("prefer_vk_device = \"{v}\""));
    }
    lines.push(format!("allow_frame_gen = {}", perf.allow_frame_gen));
    let tool = match perf.frame_gen_tool {
        split_handler_spec::FrameGenTool::None => "none",
        split_handler_spec::FrameGenTool::LsfgVk => "lsfg-vk",
        split_handler_spec::FrameGenTool::Mako => "mako",
    };
    lines.push(format!("frame_gen_tool = \"{tool}\""));
    lines.push(format!(
        "frame_gen_user_attested = {}",
        perf.frame_gen_user_attested
    ));
    if perf.frame_gen_tool != split_handler_spec::FrameGenTool::None
        && let Some(v) = &perf.frame_gen_version
    {
        lines.push(format!("frame_gen_version = \"{v}\""));
    }
    lines.join("\n") + "\n"
}

/// Replaces (or appends) the top-level `[performance]` table, preserving all
/// other TOML text verbatim. The candidate is re-resolved before writing, so a
/// malformed replacement is never persisted.
fn replace_performance_section(text: &str, rendered: &str) -> String {
    let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let rendered_lines: Vec<String> = rendered.lines().map(|l| l.to_string()).collect();
    let Some(start) = lines.iter().position(|l| l.trim() == "[performance]") else {
        let mut out = lines;
        if !out.is_empty() && !text.ends_with('\n') {
            out.push(String::new());
        }
        out.extend(rendered_lines);
        return out.join("\n") + "\n";
    };
    let end = lines[start + 1..]
        .iter()
        .position(|l| l.trim_start().starts_with('['))
        .map(|i| start + 1 + i)
        .unwrap_or(lines.len());
    let mut out = Vec::with_capacity(lines.len() + rendered_lines.len());
    out.extend(lines[..start].iter().cloned());
    out.extend(rendered_lines);
    out.extend(lines[end..].iter().cloned());
    out.join("\n") + "\n"
}

fn read_recipe_file_capped(path: &Path) -> Result<String, String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    const MAX_BYTES: u64 = 4 * 1024 * 1024;
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_CLOEXEC)
        .open(path)
        .map_err(|e| format!("Cannot read recipe file: {e}"))?;
    let meta = f.metadata().map_err(|e| format!("Cannot stat recipe file: {e}"))?;
    if !meta.file_type().is_file() || meta.len() > MAX_BYTES {
        return Err("Recipe file is not a regular file within size limit.".to_string());
    }
    let mut buf = Vec::with_capacity(meta.len().min(64 * 1024) as usize);
    f.take(MAX_BYTES.saturating_add(1)).read_to_end(&mut buf)
        .map_err(|e| format!("Cannot read recipe file: {e}"))?;
    if buf.len() as u64 > MAX_BYTES {
        return Err("Recipe file exceeds size limit.".to_string());
    }
    String::from_utf8(buf).map_err(|e| format!("Recipe is not valid UTF-8: {e}"))
}

fn save_performance_for_slug(paths: &SplitPaths, slug: &str, json_str: &str) -> Result<(), String> {
    if !valid_slug(slug) {
        return Err("Invalid game slug.".to_string());
    }
    let perf = parse_performance_json(json_str)?;
    split_handler_spec::validate::validate_performance(&perf)
        .map_err(|e| e.to_string())?;
    let Some(path) = split_core::handler_plan::find_recipe_v2_for_slug(paths, slug) else {
        return Err(format!(
            "No user-owned recipe.toml v2 found for '{slug}' (built-in recipes are read-only)."
        ));
    };
    let text = read_recipe_file_capped(&path)?;
    let candidate = replace_performance_section(&text, &render_performance_table(&perf));
    let resolved = split_handler_spec::resolve_recipe_toml(
        &candidate,
        &split_handler_spec::MixinRegistry::builtin(),
    )
    .map_err(|e| e.to_string())?;
    split_handler_spec::validate::validate_performance(&resolved.recipe.performance)
        .map_err(|e| e.to_string())?;
    // Re-check before the atomic replace: refuse a symlink that appeared meanwhile.
    if !fs::symlink_metadata(&path)
        .is_ok_and(|m| m.file_type().is_file() && !m.file_type().is_symlink())
    {
        return Err("Recipe file became a symlink; refusing to write.".to_string());
    }
    split_core::atomic::atomic_write_bytes(&path, candidate.as_bytes(), 0o644)
        .map_err(|e| format!("Cannot write recipe file: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use split_core::config::StringListOrCsv;
    use std::sync::atomic::{AtomicU64, Ordering};

    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> Self {
            let n = SEQ.fetch_add(1, Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!(
                "split-gui-bridge-test-{}-{}",
                std::process::id(),
                n
            ));
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn is_openable_path_requires_allowlist_root_not_extension() {
        let td = TestDir::new();
        let paths = SplitPaths::from_roots(td.path(), td.path(), td.path(), td.path());
        let inside = paths.split_root().join("wall.png");
        fs::create_dir_all(paths.split_root()).unwrap();
        fs::write(&inside, b"x").unwrap();
        let canon = fs::canonicalize(&inside).unwrap();
        assert!(is_openable_path(&paths, &[], &canon));
        let outside = td.path().join("random.txt");
        fs::write(&outside, b"x").unwrap();
        assert!(!is_openable_path(&paths, &[], &fs::canonicalize(&outside).unwrap()));
    }

    #[test]
    fn resolve_pad_order_preserves_custom_pads() {
        let cfg = GameConfig {
            pads: Some(StringListOrCsv(vec!["2".into(), "0".into()])),
            ..Default::default()
        };
        assert_eq!(resolve_pad_order(Some(&cfg), 4), vec![2, 0]);
        assert_eq!(resolve_pad_order(None, 2), vec![0, 1, 2, 3]);
    }

    #[test]
    fn resolve_open_folder_target_rejects_empty_or_traversal_slug() {
        let td = TestDir::new();
        let paths = SplitPaths::from_roots(td.path(), td.path(), td.path(), td.path());
        assert!(resolve_open_folder_target(&paths, "saves", "", &[]).is_none());
        assert!(resolve_open_folder_target(&paths, "overlay", "../etc", &[]).is_none());
        assert!(resolve_open_folder_target(&paths, "game_json", "..", &[]).is_none());
        assert_eq!(
            resolve_open_folder_target(&paths, "game_json", "demo", &[]),
            Some(paths.game_json("demo"))
        );
    }

    #[test]
    fn render_and_replace_performance_section() {
        let perf = split_handler_spec::PerformanceSpec {
            cgroups_cpu_weight: Some(300),
            cgroups_io_weight: Some(100),
            default_upscaler: split_handler_spec::UpscalerMode::Fsr,
            sharpness: Some(10.0),
            render_scale_default: Some(1.5),
            prefer_vk_device: Some("1002:7300".to_string()),
            allow_frame_gen: true,
            frame_gen_tool: split_handler_spec::FrameGenTool::LsfgVk,
            frame_gen_user_attested: true,
            frame_gen_version: Some("2.1.0".to_string()),
            ..Default::default()
        };
        let rendered = render_performance_table(&perf);
        assert!(rendered.contains("cgroups_cpu_weight = 300"));
        assert!(rendered.contains("sharpness = 10.0"));
        assert!(rendered.contains("render_scale_default = 1.5"));
        assert!(rendered.contains("frame_gen_version = \"2.1.0\""));

        let text = "schema = \"x\"\n[performance]\ncgroups_cpu_weight = 1\n[launch]\nexe = \"game\"\n";
        let out = replace_performance_section(text, &rendered);
        assert!(out.contains("[performance]\ncgroups_cpu_weight = 300"));
        assert!(out.contains("[launch]\nexe = \"game\""));
        assert!(!out.contains("cgroups_cpu_weight = 1"));

        let appended = replace_performance_section("schema = \"x\"\n", &rendered);
        assert!(appended.ends_with("frame_gen_version = \"2.1.0\"\n"));
    }

    #[test]
    fn save_performance_rejects_unattested_frame_gen_and_missing_file() {
        let td = TestDir::new();
        let paths = SplitPaths::from_roots(td.path(), td.path(), td.path(), td.path());
        let unattested = json!({
            "allow_frame_gen": true,
            "frame_gen_tool": "lsfg-vk",
            "frame_gen_user_attested": false,
            "frame_gen_version": "2.1.0",
        });
        assert!(save_performance_for_slug(&paths, "demo", &unattested.to_string()).is_err());
        assert!(save_performance_for_slug(&paths, "demo", "{}").is_err());
        assert!(save_performance_for_slug(&paths, "../evil", "{}").is_err());
    }

    #[test]
    fn save_and_load_performance_round_trips_user_recipe() {
        let td = TestDir::new();
        let paths = SplitPaths::from_roots(td.path(), td.path(), td.path(), td.path());
        let dir = paths.handlers_dir().join("demo");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("recipe.toml"),
            r#"schema = "splitgames.recipe/v2"
[meta]
slug = "demo"
name = "Demo"
version = "1.0.0"
min_players = 2
max_players = 2
[capabilities]
network = "none"
[launch]
exe = "game"
runner = "native-linux"
ready_when = "gamescope_ready_fd"
"#,
        )
        .unwrap();
        let perf_json = json!({
            "cgroups_cpu_weight": 300,
            "cgroups_io_weight": 100,
            "default_upscaler": "fsr",
            "sharpness": 10.0,
            "render_scale_default": 1.5,
            "prefer_vk_device": "1002:7300",
            "allow_frame_gen": true,
            "frame_gen_tool": "lsfg-vk",
            "frame_gen_user_attested": true,
            "frame_gen_version": "2.1.0",
        });
        assert!(save_performance_for_slug(&paths, "demo", &perf_json.to_string()).is_ok());
        let loaded = performance_json_for_slug(&paths, "demo").unwrap();
        let v: Value = serde_json::from_str(&loaded).unwrap();
        assert_eq!(v["ok"], true);
        assert_eq!(v["editable"], true);
        assert_eq!(v["performance"]["cgroups_cpu_weight"], 300);
        assert_eq!(v["performance"]["frame_gen_tool"], "lsfg-vk");
    }

    #[test]
    fn build_apply_emu_cfg_cmds_rejects_none_and_bad_slug() {
        assert!(build_apply_emu_cfg_cmds("../evil", &json!({"gb_mode": "dll"})).is_err());
        assert!(
            build_apply_emu_cfg_cmds(
                "demo",
                &json!({"eos_mode": "none", "galaxy_mode": "none", "gb_mode": "none"})
            )
            .is_err()
        );
        let cmds =
            build_apply_emu_cfg_cmds("demo", &json!({"gb_mode": "dll", "gb_port": 99999})).unwrap();
        assert_eq!(cmds.len(), 1);
        assert!(cmds[0].contains(&"65535".to_string()));
    }

    #[test]
    fn atomic_backup_regular_file_rejects_symlink() {
        let td = TestDir::new();
        let real = td.path().join("real.json");
        fs::write(&real, b"{}").unwrap();
        let sym = td.path().join("demo.json");
        std::os::unix::fs::symlink(&real, &sym).unwrap();
        assert!(atomic_backup_regular_file(&sym, td.path(), "demo.json").is_err());
        let first = atomic_backup_regular_file(&real, td.path(), "real.json")
            .unwrap()
            .unwrap();
        assert!(first.is_file());
    }

    #[test]
    fn p0_03_finding_9_apply_fix_preserves_user_handler() {
        let td = TestDir::new();
        let hdir = td.path().join("handlers");
        fs::create_dir_all(&hdir).unwrap();
        let user_fp = hdir.join("demo.json");
        let user_raw = r#"{"pre_hooks":[["echo","hi"]],"patches":[]}"#;
        fs::write(&user_fp, user_raw).unwrap();

        let recipe_layer = json!({
            "copy_files": [],
            "patches": [{"type": "ini", "file": "cfg.ini", "section": "Video", "key": "W", "value": "{iw}"}],
            "delete_on_close": [],
        });
        let (fname, preserved) = write_recipe_handler_layer(&hdir, "demo", &recipe_layer).unwrap();
        assert_eq!(fname, "demo.fix.json");
        assert!(preserved);
        assert_eq!(fs::read_to_string(&user_fp).unwrap(), user_raw);
        let written: Value = serde_json::from_slice(&fs::read(hdir.join("demo.fix.json")).unwrap()).unwrap();
        assert_eq!(written["patches"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn compute_gamepad_state_pauses_during_sleep_session_and_guard() {
        // Normal active Library navigation
        assert_eq!(
            compute_gamepad_effective_state(false, false, true, 0, true, true, false, false),
            (false, true, false)
        );
        // Sleep mode passes window_active=false -> nav disabled
        assert_eq!(
            compute_gamepad_effective_state(false, false, true, 0, false, true, false, false),
            (false, false, false)
        );
        // Running session pauses navigation even if focused
        assert_eq!(
            compute_gamepad_effective_state(false, false, true, 0, true, true, true, false),
            (false, true, true)
        );
        // Launch guard pauses navigation temporarily
        assert_eq!(
            compute_gamepad_effective_state(false, false, true, 0, true, true, false, true),
            (false, true, true)
        );
        // Pads page test mode pauses navigation
        assert_eq!(
            compute_gamepad_effective_state(true, false, true, 3, true, true, false, false),
            (true, true, true)
        );
        // Hidden window disables both test and navigation
        assert_eq!(
            compute_gamepad_effective_state(true, true, true, 3, true, false, false, false),
            (false, false, false)
        );
    }

    #[test]
    fn recipe_options_bridge_helpers_load_validate_step_and_reset() {
        let td = TestDir::new();
        let paths = SplitPaths::from_roots(td.path(), td.path(), td.path(), td.path());
        let hdir = paths.handlers_dir().join("gui-opts");
        fs::create_dir_all(&hdir).unwrap();
        fs::write(
            hdir.join("recipe.toml"),
            r#"
schema = "splitgames.recipe/v2"
options = [
  { id = "fullscreen_hud", type = "bool", default = false, label = "Fullscreen HUD" },
  { id = "mode", type = "enum", default = "coop", label = "Mode", choices = ["coop", "zm"] },
  { id = "port", type = "int", default = 4981, label = "LAN Port", min = 4980, max = 4983 },
  { id = "tag", type = "string", default = "room1", label = "Room Tag", pattern = "^[a-z0-9_]{1,8}$" },
]
[meta]
slug = "gui-opts"
name = "GUI Opts Demo"
version = "2.0.0"
min_players = 2
max_players = 4
[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "lan"
[launch]
exe = "Game.exe"
runner = "umu"
umu_gameid = "umu-480"
umu_store = "steam"
args = ["-mode", "{opt.mode}", "-port", "{opt.port}"]
ready_when = "gamescope_ready_fd"
"#,
        )
        .unwrap();

        let initial = build_recipe_options_bundle(&paths, "gui-opts").unwrap();
        assert_eq!(initial.rows.len(), 4);
        assert_eq!(initial.source_kind, "user");
        assert_eq!(initial.rows[0].value, "false");
        assert_eq!(initial.rows[1].value, "coop");
        assert_eq!(initial.rows[2].value, "4981");
        assert_eq!(initial.rows[3].value, "room1");

        // Step bool and enum
        let (v, b) = step_recipe_option_for_slug(&paths, "gui-opts", "fullscreen_hud", 1)
            .unwrap()
            .unwrap();
        assert_eq!(v, "true");
        assert_eq!(b.rows[0].value, "true");

        let (v, _) = step_recipe_option_for_slug(&paths, "gui-opts", "mode", -1)
            .unwrap()
            .unwrap();
        assert_eq!(v, "zm");

        // Step int clamped at max 4983
        let (v, _) = step_recipe_option_for_slug(&paths, "gui-opts", "port", 10)
            .unwrap()
            .unwrap();
        assert_eq!(v, "4983");

        // Reject invalid string regex and out-of-bounds int
        assert!(set_recipe_option_for_slug(&paths, "gui-opts", "tag", "BAD!").is_err());
        assert!(set_recipe_option_for_slug(&paths, "gui-opts", "port", "9999").is_err());

        // Accept valid string and persist
        let (v, b) = set_recipe_option_for_slug(&paths, "gui-opts", "tag", "team_a").unwrap();
        assert_eq!(v, "team_a");
        assert_eq!(b.rows[3].value, "team_a");

        // Reload from disk via build_recipe_options_bundle
        let reloaded = build_recipe_options_bundle(&paths, "gui-opts").unwrap();
        assert_eq!(reloaded.rows[0].value, "true");
        assert_eq!(reloaded.rows[1].value, "zm");
        assert_eq!(reloaded.rows[2].value, "4983");
        assert_eq!(reloaded.rows[3].value, "team_a");

        // Reset restores defaults
        let reset = reset_recipe_options_for_slug(&paths, "gui-opts").unwrap();
        assert_eq!(reset.rows[0].value, "false");
        assert_eq!(reset.rows[1].value, "coop");
        assert_eq!(reset.rows[2].value, "4981");
        assert_eq!(reset.rows[3].value, "room1");
    }

    const TRUST_RECIPE_V1: &str = r#"
schema = "splitgames.recipe/v2"

[meta]
slug = "trust-gui"
name = "Trust GUI Demo"
version = "1.0.0"
min_players = 1
max_players = 2

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "lan"

[launch]
exe = "Game.exe"
umu_gameid = "480"
umu_store = "steam"
ready_when = "gamescope_ready_fd"
"#;

    const TRUST_RECIPE_V2: &str = r#"
schema = "splitgames.recipe/v2"

[meta]
slug = "trust-gui"
name = "Trust GUI Demo"
version = "2.0.0"
min_players = 1
max_players = 2

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES"]
network = "lan"
allowed_ports = [{ proto = "tcp", port = 47584 }]

[launch]
exe = "Game.exe"
umu_gameid = "480"
umu_store = "steam"
ready_when = "gamescope_ready_fd"
"#;

    #[test]
    fn trust_card_bundle_tracks_first_load_diff_and_approval() {
        let td = TestDir::new();
        let paths = SplitPaths::from_roots(td.path(), td.path(), td.path(), td.path());
        let hdir = paths.handlers_dir().join("trust-gui");
        fs::create_dir_all(&hdir).unwrap();
        let recipe_path = hdir.join("recipe.toml");

        // First load: baseline written, no diff, QR payload built from the recipe SHA-256.
        fs::write(&recipe_path, TRUST_RECIPE_V1).unwrap();
        let first = build_trust_card_bundle(&paths, "trust-gui").unwrap();
        crate::models::publish_trust_card(first.clone());
        assert!(!first.needs_approval);
        assert!(first.has_baseline);
        assert_eq!(first.baseline_version, "1.0.0");
        assert_eq!(first.tier, "tier0");
        assert_eq!(first.trust, "unsigned");
        assert!(first.diff_rows.is_empty());
        assert!(!first.sha256.is_empty());
        assert!(first.qr_uri.starts_with("splitgames://verify?slug=trust-gui"));
        assert!(first.qr_uri.contains(&format!("sha256={}", first.sha256)));
        let qr: Value = serde_json::from_str(&first.qr_matrix_json).unwrap();
        let size = qr["size"].as_i64().unwrap() as usize;
        let quiet = qr["quiet"].as_i64().unwrap() as usize;
        let rows = qr["rows"].as_array().unwrap();
        assert_eq!(rows.len(), size);
        assert!(size >= 21 + 8); // version 1+ plus quiet zone
        assert_eq!(quiet, split_core::qr::QUIET_ZONE);
        assert!(!crate::models::trust_needs_approval("trust-gui"));

        // Recipe update adds a port permission: diff requires approval, launch is blocked.
        fs::write(&recipe_path, TRUST_RECIPE_V2).unwrap();
        let second = build_trust_card_bundle(&paths, "trust-gui").unwrap();
        crate::models::publish_trust_card(second.clone());
        assert!(second.needs_approval);
        assert!(!second.tier_raised);
        assert!(second
            .diff_rows
            .iter()
            .any(|r| r.added && r.id == "port:tcp/47584"));
        assert!(second.permissions.iter().any(|p| p.added && p.id == "port:tcp/47584"));
        assert_eq!(second.baseline_version, "1.0.0");
        assert!(crate::models::trust_needs_approval("trust-gui"));

        // Approve the new baseline; the diff clears and launching is allowed again.
        let resolved = split_core::handler_plan::load_recipe_v2_for_slug(&paths, "trust-gui")
            .unwrap()
            .map(|(_, r)| r)
            .expect("recipe present");
        split_core::trust_card::approve_trust_baseline(&paths, "trust-gui", &resolved).unwrap();
        let third = build_trust_card_bundle(&paths, "trust-gui").unwrap();
        crate::models::publish_trust_card(third.clone());
        assert!(!third.needs_approval);
        assert!(third.diff_rows.is_empty());
        assert_eq!(third.baseline_version, "2.0.0");
        assert!(!crate::models::trust_needs_approval("trust-gui"));
    }

    #[test]
    fn trust_card_bundle_invalid_slug_yields_default() {
        let td = TestDir::new();
        let paths = SplitPaths::from_roots(td.path(), td.path(), td.path(), td.path());
        let bundle = build_trust_card_bundle(&paths, "../evil").unwrap();
        assert_eq!(bundle.slug, "../evil");
        assert!(!bundle.has_baseline);
        assert!(bundle.qr_uri.is_empty());
        assert!(bundle.qr_matrix_json.is_empty());
    }
}
