use cxx_qt::CxxQtType;
use serde_json::Value;
use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::{Arc, OnceLock, RwLock};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameRow {
    pub slug: String,
    pub name: String,
    pub native: bool,
    pub arch: String,
    pub proton: String,
    pub exe: String,
    pub steam_appid: Option<u64>,
    pub netns: bool,
    pub goldberg_mode: String,
    pub eos_mode: String,
    pub players: i32,
    pub vertical_2p: bool,
    pub single_monitor_split: bool,
    pub art_url: String,
    pub art_kind: String,
    pub running: bool,
    pub pids: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PadRow {
    pub name: String,
    pub event: String,
    pub js_text: String,
    pub phys: String,
    pub uniq: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileRow {
    pub name: String,
    pub steamid: String,
    pub saves_text: String,
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecipeOptionRow {
    pub id: String,
    pub opt_type: String,
    pub label: String,
    pub value: String,
    pub default_value: String,
    pub choices: Vec<String>,
    pub has_min: bool,
    pub min_val: i32,
    pub has_max: bool,
    pub max_val: i32,
    pub pattern: String,
}

impl RecipeOptionRow {
    fn same_shape(&self, other: &Self) -> bool {
        self.id == other.id
            && self.opt_type == other.opt_type
            && self.label == other.label
            && self.default_value == other.default_value
            && self.choices == other.choices
            && self.has_min == other.has_min
            && self.min_val == other.min_val
            && self.has_max == other.has_max
            && self.max_val == other.max_val
            && self.pattern == other.pattern
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecipeOptionsBundle {
    pub slug: String,
    pub recipe_name: String,
    pub recipe_version: String,
    pub tier: String,
    pub source_kind: String,
    pub rows: Vec<RecipeOptionRow>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PermissionRow {
    pub id: String,
    pub kind: String,
    pub target: String,
    pub added: bool,
    pub removed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustCardBundle {
    pub slug: String,
    pub name: String,
    pub version: String,
    /// Capability tier label: `tier0`..`tier3` or `legacy`.
    pub tier: String,
    /// Trust tier: `unsigned`, `author_signed`, or `hub_verified`.
    pub trust: String,
    /// SHA-256 of the recipe source (empty when unavailable).
    pub sha256: String,
    /// `splitgames://verify` QR payload (empty when no SHA-256 is available).
    pub qr_uri: String,
    /// JSON `{"size":N,"quiet":4,"rows":["01..",...]}` for the QR canvas (empty on failure).
    pub qr_matrix_json: String,
    pub has_baseline: bool,
    pub baseline_version: String,
    pub needs_approval: bool,
    pub tier_raised: bool,
    pub tier_before: String,
    pub tier_after: String,
    /// Current permissions with `added`/`removed` flags from the pending diff.
    pub permissions: Vec<PermissionRow>,
    /// Only the diff entries (added + removed), for the update dialog.
    pub diff_rows: Vec<PermissionRow>,
}

#[derive(Default)]
struct ModelStore {
    games: Arc<Vec<GameRow>>,
    pads: Arc<Vec<PadRow>>,
    profiles: Arc<Vec<ProfileRow>>,
    recipe_options: BTreeMap<String, Arc<RecipeOptionsBundle>>,
    trust_cards: BTreeMap<String, Arc<TrustCardBundle>>,
}

fn store() -> &'static RwLock<ModelStore> {
    static STORE: OnceLock<RwLock<ModelStore>> = OnceLock::new();
    STORE.get_or_init(|| RwLock::new(ModelStore::default()))
}

pub fn publish_games(rows: Vec<GameRow>) {
    if let Ok(mut s) = store().write() {
        s.games = Arc::new(rows);
    }
}

pub fn publish_pads_from_values(pads: &[Value]) {
    let rows: Vec<PadRow> = pads
        .iter()
        .map(|v| {
            let js_text = v
                .get("js")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            PadRow {
                name: v
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                event: v
                    .get("event")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                js_text,
                phys: v
                    .get("phys")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                uniq: v
                    .get("uniq")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            }
        })
        .collect();
    if let Ok(mut s) = store().write() {
        s.pads = Arc::new(rows);
    }
}

pub fn publish_profiles_from_value(profiles: &Value) {
    let rows: Vec<ProfileRow> = profiles
        .as_array()
        .map(|arr| {
            arr.iter()
                .map(|v| {
                    let saves_text = v
                        .get("saves")
                        .and_then(Value::as_array)
                        .map(|s| {
                            s.iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "-".to_string());
                    ProfileRow {
                        name: v
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        steamid: v
                            .get("steamid")
                            .and_then(Value::as_str)
                            .unwrap_or("-")
                            .to_string(),
                        saves_text,
                        path: v
                            .get("path")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    if let Ok(mut s) = store().write() {
        s.profiles = Arc::new(rows);
    }
}

fn read_games() -> Arc<Vec<GameRow>> {
    store()
        .read()
        .map(|s| Arc::clone(&s.games))
        .unwrap_or_default()
}

fn read_pads() -> Arc<Vec<PadRow>> {
    store()
        .read()
        .map(|s| Arc::clone(&s.pads))
        .unwrap_or_default()
}

fn read_profiles() -> Arc<Vec<ProfileRow>> {
    store()
        .read()
        .map(|s| Arc::clone(&s.profiles))
        .unwrap_or_default()
}

pub fn publish_recipe_options(bundle: RecipeOptionsBundle) {
    if bundle.slug.is_empty() {
        return;
    }
    if let Ok(mut s) = store().write() {
        s.recipe_options
            .insert(bundle.slug.clone(), Arc::new(bundle));
    }
}

pub fn clear_recipe_options(slug: &str) {
    if slug.is_empty() {
        return;
    }
    if let Ok(mut s) = store().write() {
        s.recipe_options.remove(slug);
    }
}

fn read_recipe_options(slug: &str) -> Arc<RecipeOptionsBundle> {
    if slug.is_empty() {
        return Arc::new(RecipeOptionsBundle::default());
    }
    store()
        .read()
        .ok()
        .and_then(|s| s.recipe_options.get(slug).cloned())
        .unwrap_or_else(|| {
            Arc::new(RecipeOptionsBundle {
                slug: slug.to_string(),
                ..Default::default()
            })
        })
}

pub fn publish_trust_card(bundle: TrustCardBundle) {
    if bundle.slug.is_empty() {
        return;
    }
    if let Ok(mut s) = store().write() {
        s.trust_cards.insert(bundle.slug.clone(), Arc::new(bundle));
    }
}

pub fn clear_trust_card(slug: &str) {
    if slug.is_empty() {
        return;
    }
    if let Ok(mut s) = store().write() {
        s.trust_cards.remove(slug);
    }
}

fn read_trust_card(slug: &str) -> Arc<TrustCardBundle> {
    if slug.is_empty() {
        return Arc::new(TrustCardBundle::default());
    }
    store()
        .read()
        .ok()
        .and_then(|s| s.trust_cards.get(slug).cloned())
        .unwrap_or_else(|| {
            Arc::new(TrustCardBundle {
                slug: slug.to_string(),
                ..Default::default()
            })
        })
}

/// True when the selected game has a pending permission/tier approval that blocks launching.
pub fn trust_needs_approval(slug: &str) -> bool {
    if slug.is_empty() {
        return false;
    }
    store()
        .read()
        .ok()
        .and_then(|s| s.trust_cards.get(slug).cloned())
        .is_some_and(|b| b.needs_approval)
}

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!(<QAbstractListModel>);
        type QAbstractListModel;

        include!("cxx-qt-lib/qbytearray.h");
        type QByteArray = cxx_qt_lib::QByteArray;

        include!("cxx-qt-lib/qhash.h");
        type QHash_i32_QByteArray = cxx_qt_lib::QHash<cxx_qt_lib::QHashPair_i32_QByteArray>;

        include!("cxx-qt-lib/qmodelindex.h");
        type QModelIndex = cxx_qt_lib::QModelIndex;

        include!("cxx-qt-lib/qstring.h");
        type QString = cxx_qt_lib::QString;

        include!("cxx-qt-lib/qstringlist.h");
        type QStringList = cxx_qt_lib::QStringList;

        include!("cxx-qt-lib/qvariant.h");
        type QVariant = cxx_qt_lib::QVariant;

        include!("cxx-qt-lib/qvector.h");
        type QVector_i32 = cxx_qt_lib::QVector<i32>;
    }

    unsafe extern "RustQt" {
        // ---- GameListModel ----
        #[qobject]
        #[qml_element]
        #[base = QAbstractListModel]
        #[qproperty(i32, count)]
        type GameListModel = super::GameListModelRust;

        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut GameListModel>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut GameListModel>);

        #[inherit]
        fn index(
            self: &GameListModel,
            row: i32,
            column: i32,
            parent: &QModelIndex,
        ) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut GameListModel>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QVector_i32,
        );

        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &GameListModel, parent: &QModelIndex) -> i32;

        #[cxx_override]
        fn data(self: &GameListModel, index: &QModelIndex, role: i32) -> QVariant;

        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &GameListModel) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_name = "syncFromStore"]
        fn sync_from_store(self: Pin<&mut GameListModel>);

        #[qinvokable]
        #[cxx_name = "setFilter"]
        fn set_filter(self: Pin<&mut GameListModel>, query: &QString);

        #[qinvokable]
        #[cxx_name = "indexOfSlug"]
        fn index_of_slug(self: &GameListModel, slug: &QString) -> i32;

        #[qinvokable]
        #[cxx_name = "hasSlug"]
        fn has_slug(self: &GameListModel, slug: &QString) -> bool;

        #[qinvokable]
        #[cxx_name = "isRunningSlug"]
        fn is_running_slug(self: &GameListModel, slug: &QString) -> bool;

        #[qinvokable]
        #[cxx_name = "slugAt"]
        fn slug_at(self: &GameListModel, row: i32) -> QString;

        #[qinvokable]
        #[cxx_name = "nameAt"]
        fn name_at(self: &GameListModel, row: i32) -> QString;

        #[qinvokable]
        #[cxx_name = "playersAt"]
        fn players_at(self: &GameListModel, row: i32) -> i32;

        #[qinvokable]
        #[cxx_name = "vertical2pAt"]
        fn vertical_2p_at(self: &GameListModel, row: i32) -> bool;

        #[qinvokable]
        #[cxx_name = "singleMonitorSplitAt"]
        fn single_monitor_split_at(self: &GameListModel, row: i32) -> bool;

        #[qinvokable]
        #[cxx_name = "netnsAt"]
        fn netns_at(self: &GameListModel, row: i32) -> bool;

        #[qinvokable]
        #[cxx_name = "detailTextAt"]
        fn detail_text_at(self: &GameListModel, row: i32) -> QString;

        #[qinvokable]
        #[cxx_name = "artUrlAt"]
        fn art_url_at(self: &GameListModel, row: i32) -> QString;

        // ---- PadListModel ----
        #[qobject]
        #[qml_element]
        #[base = QAbstractListModel]
        #[qproperty(i32, count)]
        type PadListModel = super::PadListModelRust;

        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut PadListModel>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut PadListModel>);

        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &PadListModel, parent: &QModelIndex) -> i32;

        #[cxx_override]
        fn data(self: &PadListModel, index: &QModelIndex, role: i32) -> QVariant;

        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &PadListModel) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_name = "syncFromStore"]
        fn sync_from_store(self: Pin<&mut PadListModel>);

        // ---- ProfileListModel ----
        #[qobject]
        #[qml_element]
        #[base = QAbstractListModel]
        #[qproperty(i32, count)]
        type ProfileListModel = super::ProfileListModelRust;

        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut ProfileListModel>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut ProfileListModel>);

        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &ProfileListModel, parent: &QModelIndex) -> i32;

        #[cxx_override]
        fn data(self: &ProfileListModel, index: &QModelIndex, role: i32) -> QVariant;

        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &ProfileListModel) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_name = "syncFromStore"]
        fn sync_from_store(self: Pin<&mut ProfileListModel>);

        #[qinvokable]
        #[cxx_name = "nameAt"]
        fn name_at(self: &ProfileListModel, row: i32) -> QString;

        #[qinvokable]
        #[cxx_name = "steamidAt"]
        fn steamid_at(self: &ProfileListModel, row: i32) -> QString;

        #[qinvokable]
        #[cxx_name = "pathAt"]
        fn path_at(self: &ProfileListModel, row: i32) -> QString;

        // ---- RecipeOptionsModel ----
        #[qobject]
        #[qml_element]
        #[base = QAbstractListModel]
        #[qproperty(i32, count)]
        #[qproperty(QString, slug)]
        #[qproperty(QString, recipe_name, cxx_name = "recipeName")]
        #[qproperty(QString, recipe_version, cxx_name = "recipeVersion")]
        #[qproperty(QString, tier)]
        #[qproperty(QString, source_kind, cxx_name = "sourceKind")]
        type RecipeOptionsModel = super::RecipeOptionsModelRust;

        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut RecipeOptionsModel>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut RecipeOptionsModel>);

        #[inherit]
        fn index(
            self: &RecipeOptionsModel,
            row: i32,
            column: i32,
            parent: &QModelIndex,
        ) -> QModelIndex;

        #[inherit]
        #[qsignal]
        #[cxx_name = "dataChanged"]
        fn data_changed(
            self: Pin<&mut RecipeOptionsModel>,
            top_left: &QModelIndex,
            bottom_right: &QModelIndex,
            roles: &QVector_i32,
        );

        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &RecipeOptionsModel, parent: &QModelIndex) -> i32;

        #[cxx_override]
        fn data(self: &RecipeOptionsModel, index: &QModelIndex, role: i32) -> QVariant;

        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &RecipeOptionsModel) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_name = "syncForSlug"]
        fn sync_for_slug(self: Pin<&mut RecipeOptionsModel>, slug: &QString);

        #[qinvokable]
        #[cxx_name = "syncFromStore"]
        fn sync_from_store(self: Pin<&mut RecipeOptionsModel>);

        #[qinvokable]
        #[cxx_name = "idAt"]
        fn id_at(self: &RecipeOptionsModel, row: i32) -> QString;

        #[qinvokable]
        #[cxx_name = "typeAt"]
        fn type_at(self: &RecipeOptionsModel, row: i32) -> QString;

        #[qinvokable]
        #[cxx_name = "valueAt"]
        fn value_at(self: &RecipeOptionsModel, row: i32) -> QString;

        #[qinvokable]
        #[cxx_name = "choicesAt"]
        fn choices_at(self: &RecipeOptionsModel, row: i32) -> QStringList;

        #[qinvokable]
        #[cxx_name = "minAt"]
        fn min_at(self: &RecipeOptionsModel, row: i32) -> i32;

        #[qinvokable]
        #[cxx_name = "maxAt"]
        fn max_at(self: &RecipeOptionsModel, row: i32) -> i32;

        // ---- TrustCardModel ----
        #[qobject]
        #[qml_element]
        #[base = QAbstractListModel]
        #[qproperty(i32, count)]
        #[qproperty(QString, slug)]
        #[qproperty(QString, name)]
        #[qproperty(QString, version)]
        #[qproperty(QString, tier)]
        #[qproperty(QString, trust)]
        #[qproperty(QString, sha256)]
        #[qproperty(QString, qr_uri, cxx_name = "qrUri")]
        #[qproperty(QString, qr_matrix_json, cxx_name = "qrMatrixJson")]
        #[qproperty(bool, has_baseline, cxx_name = "hasBaseline")]
        #[qproperty(QString, baseline_version, cxx_name = "baselineVersion")]
        #[qproperty(bool, needs_approval, cxx_name = "needsApproval")]
        #[qproperty(bool, tier_raised, cxx_name = "tierRaised")]
        #[qproperty(QString, tier_before, cxx_name = "tierBefore")]
        #[qproperty(QString, tier_after, cxx_name = "tierAfter")]
        type TrustCardModel = super::TrustCardModelRust;

        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut TrustCardModel>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut TrustCardModel>);

        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &TrustCardModel, parent: &QModelIndex) -> i32;

        #[cxx_override]
        fn data(self: &TrustCardModel, index: &QModelIndex, role: i32) -> QVariant;

        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &TrustCardModel) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_name = "syncForSlug"]
        fn sync_for_slug(self: Pin<&mut TrustCardModel>, slug: &QString);

        #[qinvokable]
        #[cxx_name = "syncFromStore"]
        fn sync_from_store(self: Pin<&mut TrustCardModel>);

        // ---- TrustDiffModel ----
        #[qobject]
        #[qml_element]
        #[base = QAbstractListModel]
        #[qproperty(i32, count)]
        #[qproperty(QString, tier_before, cxx_name = "tierBefore")]
        #[qproperty(QString, tier_after, cxx_name = "tierAfter")]
        #[qproperty(bool, tier_raised, cxx_name = "tierRaised")]
        #[qproperty(bool, requires_confirmation, cxx_name = "requiresConfirmation")]
        #[qproperty(i32, added_count, cxx_name = "addedCount")]
        #[qproperty(i32, removed_count, cxx_name = "removedCount")]
        type TrustDiffModel = super::TrustDiffModelRust;

        #[inherit]
        #[cxx_name = "beginResetModel"]
        fn begin_reset_model(self: Pin<&mut TrustDiffModel>);

        #[inherit]
        #[cxx_name = "endResetModel"]
        fn end_reset_model(self: Pin<&mut TrustDiffModel>);

        #[cxx_override]
        #[cxx_name = "rowCount"]
        fn row_count(self: &TrustDiffModel, parent: &QModelIndex) -> i32;

        #[cxx_override]
        fn data(self: &TrustDiffModel, index: &QModelIndex, role: i32) -> QVariant;

        #[cxx_override]
        #[cxx_name = "roleNames"]
        fn role_names(self: &TrustDiffModel) -> QHash_i32_QByteArray;

        #[qinvokable]
        #[cxx_name = "syncForSlug"]
        fn sync_for_slug(self: Pin<&mut TrustDiffModel>, slug: &QString);

        #[qinvokable]
        #[cxx_name = "syncFromStore"]
        fn sync_from_store(self: Pin<&mut TrustDiffModel>);
    }
}

use qobject::{
    QByteArray, QHash_i32_QByteArray, QModelIndex, QString, QStringList, QVariant, QVector_i32,
};

const GAME_ROLE_SLUG: i32 = 257;
const GAME_ROLE_NAME: i32 = 258;
const GAME_ROLE_DISPLAY_LABEL: i32 = 259;
const GAME_ROLE_NATIVE: i32 = 260;
const GAME_ROLE_NETNS: i32 = 261;
const GAME_ROLE_HAS_GB: i32 = 262;
const GAME_ROLE_HAS_EOS: i32 = 263;
const GAME_ROLE_RUNNING: i32 = 264;
const GAME_ROLE_PIDS: i32 = 265;
const GAME_ROLE_ART_URL: i32 = 266;
const GAME_ROLE_ART_KIND: i32 = 267;

const PAD_ROLE_NAME: i32 = 257;
const PAD_ROLE_EVENT: i32 = 258;
const PAD_ROLE_JS_TEXT: i32 = 259;
const PAD_ROLE_PHYS: i32 = 260;
const PAD_ROLE_UNIQ: i32 = 261;

const PROF_ROLE_NAME: i32 = 257;
const PROF_ROLE_STEAMID: i32 = 258;
const PROF_ROLE_SAVES_TEXT: i32 = 259;
const PROF_ROLE_PATH: i32 = 260;

const OPT_ROLE_ID: i32 = 257;
const OPT_ROLE_TYPE: i32 = 258;
const OPT_ROLE_LABEL: i32 = 259;
const OPT_ROLE_VALUE: i32 = 260;
const OPT_ROLE_DEFAULT: i32 = 261;
const OPT_ROLE_HAS_MIN: i32 = 262;
const OPT_ROLE_MIN: i32 = 263;
const OPT_ROLE_HAS_MAX: i32 = 264;
const OPT_ROLE_MAX: i32 = 265;
const OPT_ROLE_PATTERN: i32 = 266;
const OPT_ROLE_CHOICES_TEXT: i32 = 267;

const TRUST_ROLE_ID: i32 = 257;
const TRUST_ROLE_KIND: i32 = 258;
const TRUST_ROLE_TARGET: i32 = 259;
const TRUST_ROLE_ADDED: i32 = 260;
const TRUST_ROLE_REMOVED: i32 = 261;

const DIFF_ROLE_ID: i32 = 257;
const DIFF_ROLE_KIND: i32 = 258;
const DIFF_ROLE_TARGET: i32 = 259;
const DIFF_ROLE_CHANGE: i32 = 260;

#[derive(Default)]
pub struct GameListModelRust {
    count: i32,
    all_rows: Arc<Vec<GameRow>>,
    visible: Vec<usize>,
    filter_lower: String,
}

impl GameListModelRust {
    fn rebuild_visible(&mut self) {
        if self.filter_lower.is_empty() {
            self.visible = (0..self.all_rows.len()).collect();
        } else {
            let q = self.filter_lower.as_str();
            self.visible = self
                .all_rows
                .iter()
                .enumerate()
                .filter(|(_, g)| {
                    g.name.to_lowercase().contains(q)
                        || g.slug.to_lowercase().contains(q)
                })
                .map(|(i, _)| i)
                .collect();
        }
    }

    fn row_ref(&self, vis_row: i32) -> Option<&GameRow> {
        let idx = *self.visible.get(usize::try_from(vis_row).ok()?)?;
        self.all_rows.get(idx)
    }
}

impl qobject::GameListModel {
    fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() {
            return 0;
        }
        self.rust().visible.len() as i32
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Some(g) = self.rust().row_ref(index.row()) else {
            return QVariant::default();
        };
        match role {
            GAME_ROLE_SLUG => QVariant::from(&QString::from(g.slug.as_str())),
            GAME_ROLE_NAME => QVariant::from(&QString::from(g.name.as_str())),
            GAME_ROLE_DISPLAY_LABEL => {
                let lbl = format!("{} ({})", g.name, g.slug);
                QVariant::from(&QString::from(lbl.as_str()))
            }
            GAME_ROLE_NATIVE => QVariant::from(&g.native),
            GAME_ROLE_NETNS => QVariant::from(&g.netns),
            GAME_ROLE_HAS_GB => QVariant::from(&(g.goldberg_mode != "none")),
            GAME_ROLE_HAS_EOS => QVariant::from(&(g.eos_mode != "none")),
            GAME_ROLE_RUNNING => QVariant::from(&g.running),
            GAME_ROLE_PIDS => QVariant::from(&g.pids),
            GAME_ROLE_ART_URL => QVariant::from(&QString::from(g.art_url.as_str())),
            GAME_ROLE_ART_KIND => QVariant::from(&QString::from(g.art_kind.as_str())),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash_i32_QByteArray {
        let mut h = QHash_i32_QByteArray::default();
        h.insert(GAME_ROLE_SLUG, QByteArray::from("slug"));
        h.insert(GAME_ROLE_NAME, QByteArray::from("gameName"));
        h.insert(GAME_ROLE_DISPLAY_LABEL, QByteArray::from("displayLabel"));
        h.insert(GAME_ROLE_NATIVE, QByteArray::from("isNative"));
        h.insert(GAME_ROLE_NETNS, QByteArray::from("netns"));
        h.insert(GAME_ROLE_HAS_GB, QByteArray::from("hasGb"));
        h.insert(GAME_ROLE_HAS_EOS, QByteArray::from("hasEos"));
        h.insert(GAME_ROLE_RUNNING, QByteArray::from("running"));
        h.insert(GAME_ROLE_PIDS, QByteArray::from("pids"));
        h.insert(GAME_ROLE_ART_URL, QByteArray::from("artUrl"));
        h.insert(GAME_ROLE_ART_KIND, QByteArray::from("artKind"));
        h
    }

    pub fn sync_from_store(mut self: Pin<&mut Self>) {
        let next = read_games();
        let filter = self.rust().filter_lower.clone();
        let next_vis: Vec<usize> = if filter.is_empty() {
            (0..next.len()).collect()
        } else {
            next.iter()
                .enumerate()
                .filter(|(_, g)| {
                    g.name.to_lowercase().contains(filter.as_str())
                        || g.slug.to_lowercase().contains(filter.as_str())
                })
                .map(|(i, _)| i)
                .collect()
        };

        let same_shape = self.rust().visible.len() == next_vis.len()
            && self
                .rust()
                .visible
                .iter()
                .zip(next_vis.iter())
                .all(|(&oi, &ni)| {
                    self.rust().all_rows.get(oi).map(|g| g.slug.as_str())
                        == next.get(ni).map(|g| g.slug.as_str())
                });

        if same_shape {
            let changed_rows: Vec<i32> = self
                .rust()
                .visible
                .iter()
                .zip(next_vis.iter())
                .enumerate()
                .filter_map(|(vis_idx, (&oi, &ni))| {
                    (self.rust().all_rows.get(oi) != next.get(ni)).then_some(vis_idx as i32)
                })
                .collect();
            {
                let mut r = self.as_mut().rust_mut();
                r.all_rows = next;
                r.visible = next_vis;
            }
            if !changed_rows.is_empty() {
                let root = QModelIndex::default();
                let roles = QVector_i32::default();
                for row in changed_rows {
                    let idx = self.as_ref().index(row, 0, &root);
                    self.as_mut().data_changed(&idx, &idx, &roles);
                }
            }
            return;
        }

        self.as_mut().begin_reset_model();
        let new_count = {
            let mut r = self.as_mut().rust_mut();
            r.all_rows = next;
            r.visible = next_vis;
            r.visible.len() as i32
        };
        self.as_mut().set_count(new_count);
        self.as_mut().end_reset_model();
    }

    pub fn set_filter(mut self: Pin<&mut Self>, query: &QString) {
        let q = query.to_string().trim().to_lowercase();
        if self.rust().filter_lower == q {
            return;
        }
        self.as_mut().begin_reset_model();
        let new_count = {
            let mut r = self.as_mut().rust_mut();
            r.filter_lower = q;
            r.rebuild_visible();
            r.visible.len() as i32
        };
        self.as_mut().set_count(new_count);
        self.as_mut().end_reset_model();
    }

    pub fn index_of_slug(&self, slug: &QString) -> i32 {
        let target = slug.to_string();
        let r = self.rust();
        r.visible
            .iter()
            .position(|&idx| r.all_rows.get(idx).is_some_and(|g| g.slug == target))
            .map_or(-1, |i| i as i32)
    }

    pub fn has_slug(&self, slug: &QString) -> bool {
        let target = slug.to_string();
        self.rust().all_rows.iter().any(|g| g.slug == target)
    }

    pub fn is_running_slug(&self, slug: &QString) -> bool {
        let target = slug.to_string();
        self.rust()
            .all_rows
            .iter()
            .find(|g| g.slug == target)
            .is_some_and(|g| g.running)
    }

    pub fn slug_at(&self, row: i32) -> QString {
        self.rust()
            .row_ref(row)
            .map(|g| QString::from(g.slug.as_str()))
            .unwrap_or_default()
    }

    pub fn name_at(&self, row: i32) -> QString {
        self.rust()
            .row_ref(row)
            .map(|g| QString::from(g.name.as_str()))
            .unwrap_or_default()
    }

    pub fn players_at(&self, row: i32) -> i32 {
        self.rust().row_ref(row).map_or(2, |g| g.players)
    }

    pub fn vertical_2p_at(&self, row: i32) -> bool {
        self.rust().row_ref(row).is_some_and(|g| g.vertical_2p)
    }

    pub fn single_monitor_split_at(&self, row: i32) -> bool {
        self.rust()
            .row_ref(row)
            .is_some_and(|g| g.single_monitor_split)
    }

    pub fn netns_at(&self, row: i32) -> bool {
        self.rust().row_ref(row).is_some_and(|g| g.netns)
    }

    pub fn art_url_at(&self, row: i32) -> QString {
        self.rust().row_ref(row).map(|g| QString::from(g.art_url.as_str())).unwrap_or_default()
    }

    pub fn detail_text_at(&self, row: i32) -> QString {
        let Some(g) = self.rust().row_ref(row) else {
            return QString::from("-");
        };
        let mode = if g.native {
            format!("Native ({})", g.arch)
        } else {
            g.proton.clone()
        };
        let aid = g
            .steam_appid
            .map(|a| a.to_string())
            .unwrap_or_else(|| "-".to_string());
        let txt = format!("{mode} · AppID: {aid}\n{}", g.exe);
        QString::from(txt.as_str())
    }
}

#[derive(Default)]
pub struct PadListModelRust {
    count: i32,
    rows: Arc<Vec<PadRow>>,
}

impl qobject::PadListModel {
    fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() {
            return 0;
        }
        self.rust().rows.len() as i32
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Ok(idx) = usize::try_from(index.row()) else {
            return QVariant::default();
        };
        let Some(p) = self.rust().rows.get(idx) else {
            return QVariant::default();
        };
        match role {
            PAD_ROLE_NAME => QVariant::from(&QString::from(p.name.as_str())),
            PAD_ROLE_EVENT => QVariant::from(&QString::from(p.event.as_str())),
            PAD_ROLE_JS_TEXT => QVariant::from(&QString::from(p.js_text.as_str())),
            PAD_ROLE_PHYS => QVariant::from(&QString::from(p.phys.as_str())),
            PAD_ROLE_UNIQ => QVariant::from(&QString::from(p.uniq.as_str())),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash_i32_QByteArray {
        let mut h = QHash_i32_QByteArray::default();
        h.insert(PAD_ROLE_NAME, QByteArray::from("name"));
        h.insert(PAD_ROLE_EVENT, QByteArray::from("event"));
        h.insert(PAD_ROLE_JS_TEXT, QByteArray::from("jsText"));
        h.insert(PAD_ROLE_PHYS, QByteArray::from("phys"));
        h.insert(PAD_ROLE_UNIQ, QByteArray::from("uniq"));
        h
    }

    pub fn sync_from_store(mut self: Pin<&mut Self>) {
        let next = read_pads();
        if *self.rust().rows == *next {
            return;
        }
        self.as_mut().begin_reset_model();
        let new_count = {
            let mut r = self.as_mut().rust_mut();
            r.rows = next;
            r.rows.len() as i32
        };
        self.as_mut().set_count(new_count);
        self.as_mut().end_reset_model();
    }
}

#[derive(Default)]
pub struct ProfileListModelRust {
    count: i32,
    rows: Arc<Vec<ProfileRow>>,
}

impl qobject::ProfileListModel {
    fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() {
            return 0;
        }
        self.rust().rows.len() as i32
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Ok(idx) = usize::try_from(index.row()) else {
            return QVariant::default();
        };
        let Some(p) = self.rust().rows.get(idx) else {
            return QVariant::default();
        };
        match role {
            PROF_ROLE_NAME => QVariant::from(&QString::from(p.name.as_str())),
            PROF_ROLE_STEAMID => QVariant::from(&QString::from(p.steamid.as_str())),
            PROF_ROLE_SAVES_TEXT => QVariant::from(&QString::from(p.saves_text.as_str())),
            PROF_ROLE_PATH => QVariant::from(&QString::from(p.path.as_str())),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash_i32_QByteArray {
        let mut h = QHash_i32_QByteArray::default();
        h.insert(PROF_ROLE_NAME, QByteArray::from("name"));
        h.insert(PROF_ROLE_STEAMID, QByteArray::from("steamid"));
        h.insert(PROF_ROLE_SAVES_TEXT, QByteArray::from("savesText"));
        h.insert(PROF_ROLE_PATH, QByteArray::from("path"));
        h
    }

    pub fn sync_from_store(mut self: Pin<&mut Self>) {
        let next = read_profiles();
        if *self.rust().rows == *next {
            return;
        }
        self.as_mut().begin_reset_model();
        let new_count = {
            let mut r = self.as_mut().rust_mut();
            r.rows = next;
            r.rows.len() as i32
        };
        self.as_mut().set_count(new_count);
        self.as_mut().end_reset_model();
    }

    pub fn name_at(&self, row: i32) -> QString {
        usize::try_from(row)
            .ok()
            .and_then(|i| self.rust().rows.get(i))
            .map(|p| QString::from(p.name.as_str()))
            .unwrap_or_default()
    }

    pub fn steamid_at(&self, row: i32) -> QString {
        usize::try_from(row)
            .ok()
            .and_then(|i| self.rust().rows.get(i))
            .map(|p| QString::from(p.steamid.as_str()))
            .unwrap_or_default()
    }

    pub fn path_at(&self, row: i32) -> QString {
        usize::try_from(row)
            .ok()
            .and_then(|i| self.rust().rows.get(i))
            .map(|p| QString::from(p.path.as_str()))
            .unwrap_or_default()
    }
}

#[derive(Default)]
pub struct RecipeOptionsModelRust {
    count: i32,
    slug: QString,
    recipe_name: QString,
    recipe_version: QString,
    tier: QString,
    source_kind: QString,
    bundle: Arc<RecipeOptionsBundle>,
}

impl qobject::RecipeOptionsModel {
    fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() {
            return 0;
        }
        self.rust().bundle.rows.len() as i32
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Ok(idx) = usize::try_from(index.row()) else {
            return QVariant::default();
        };
        let Some(o) = self.rust().bundle.rows.get(idx) else {
            return QVariant::default();
        };
        match role {
            OPT_ROLE_ID => QVariant::from(&QString::from(o.id.as_str())),
            OPT_ROLE_TYPE => QVariant::from(&QString::from(o.opt_type.as_str())),
            OPT_ROLE_LABEL => QVariant::from(&QString::from(o.label.as_str())),
            OPT_ROLE_VALUE => QVariant::from(&QString::from(o.value.as_str())),
            OPT_ROLE_DEFAULT => QVariant::from(&QString::from(o.default_value.as_str())),
            OPT_ROLE_HAS_MIN => QVariant::from(&o.has_min),
            OPT_ROLE_MIN => QVariant::from(&o.min_val),
            OPT_ROLE_HAS_MAX => QVariant::from(&o.has_max),
            OPT_ROLE_MAX => QVariant::from(&o.max_val),
            OPT_ROLE_PATTERN => QVariant::from(&QString::from(o.pattern.as_str())),
            OPT_ROLE_CHOICES_TEXT => {
                let txt = o.choices.join(" / ");
                QVariant::from(&QString::from(txt.as_str()))
            }
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash_i32_QByteArray {
        let mut h = QHash_i32_QByteArray::default();
        h.insert(OPT_ROLE_ID, QByteArray::from("optId"));
        h.insert(OPT_ROLE_TYPE, QByteArray::from("optType"));
        h.insert(OPT_ROLE_LABEL, QByteArray::from("optLabel"));
        h.insert(OPT_ROLE_VALUE, QByteArray::from("optValue"));
        h.insert(OPT_ROLE_DEFAULT, QByteArray::from("optDefault"));
        h.insert(OPT_ROLE_HAS_MIN, QByteArray::from("optHasMin"));
        h.insert(OPT_ROLE_MIN, QByteArray::from("optMin"));
        h.insert(OPT_ROLE_HAS_MAX, QByteArray::from("optHasMax"));
        h.insert(OPT_ROLE_MAX, QByteArray::from("optMax"));
        h.insert(OPT_ROLE_PATTERN, QByteArray::from("optPattern"));
        h.insert(OPT_ROLE_CHOICES_TEXT, QByteArray::from("optChoicesText"));
        h
    }

    pub fn sync_for_slug(mut self: Pin<&mut Self>, slug: &QString) {
        let sg = slug.to_string();
        let next = read_recipe_options(&sg);
        if *self.rust().bundle == *next && self.slug().to_string() == sg {
            return;
        }
        let same_shape = {
            let cur = &self.rust().bundle;
            cur.slug == next.slug
                && cur.rows.len() == next.rows.len()
                && cur
                    .rows
                    .iter()
                    .zip(next.rows.iter())
                    .all(|(a, b)| a.same_shape(b))
        };

        self.as_mut().set_slug(QString::from(sg.as_str()));
        self.as_mut()
            .set_recipe_name(QString::from(next.recipe_name.as_str()));
        self.as_mut()
            .set_recipe_version(QString::from(next.recipe_version.as_str()));
        self.as_mut().set_tier(QString::from(next.tier.as_str()));
        self.as_mut()
            .set_source_kind(QString::from(next.source_kind.as_str()));

        if same_shape {
            let changed_rows: Vec<i32> = self
                .rust()
                .bundle
                .rows
                .iter()
                .zip(next.rows.iter())
                .enumerate()
                .filter_map(|(i, (a, b))| (a != b).then_some(i as i32))
                .collect();
            self.as_mut().rust_mut().bundle = next;
            if !changed_rows.is_empty() {
                let root = QModelIndex::default();
                let mut roles = QVector_i32::default();
                roles.append(OPT_ROLE_VALUE);
                for row in changed_rows {
                    let idx = self.as_ref().index(row, 0, &root);
                    self.as_mut().data_changed(&idx, &idx, &roles);
                }
            }
            return;
        }

        self.as_mut().begin_reset_model();
        let new_count = next.rows.len() as i32;
        self.as_mut().rust_mut().bundle = next;
        self.as_mut().set_count(new_count);
        self.as_mut().end_reset_model();
    }

    pub fn sync_from_store(self: Pin<&mut Self>) {
        let sg = self.slug().clone();
        self.sync_for_slug(&sg);
    }

    pub fn id_at(&self, row: i32) -> QString {
        usize::try_from(row)
            .ok()
            .and_then(|i| self.rust().bundle.rows.get(i))
            .map(|o| QString::from(o.id.as_str()))
            .unwrap_or_default()
    }

    pub fn type_at(&self, row: i32) -> QString {
        usize::try_from(row)
            .ok()
            .and_then(|i| self.rust().bundle.rows.get(i))
            .map(|o| QString::from(o.opt_type.as_str()))
            .unwrap_or_default()
    }

    pub fn value_at(&self, row: i32) -> QString {
        usize::try_from(row)
            .ok()
            .and_then(|i| self.rust().bundle.rows.get(i))
            .map(|o| QString::from(o.value.as_str()))
            .unwrap_or_default()
    }

    pub fn choices_at(&self, row: i32) -> QStringList {
        let mut list = cxx_qt_lib::QList::<QString>::default();
        if let Some(o) = usize::try_from(row)
            .ok()
            .and_then(|i| self.rust().bundle.rows.get(i))
        {
            for c in &o.choices {
                list.append(QString::from(c.as_str()));
            }
        }
        QStringList::from(&list)
    }

    pub fn min_at(&self, row: i32) -> i32 {
        usize::try_from(row)
            .ok()
            .and_then(|i| self.rust().bundle.rows.get(i))
            .map_or(-100_000_000, |o| if o.has_min { o.min_val } else { -100_000_000 })
    }

    pub fn max_at(&self, row: i32) -> i32 {
        usize::try_from(row)
            .ok()
            .and_then(|i| self.rust().bundle.rows.get(i))
            .map_or(100_000_000, |o| if o.has_max { o.max_val } else { 100_000_000 })
    }
}

#[derive(Default)]
pub struct TrustCardModelRust {
    count: i32,
    slug: QString,
    name: QString,
    version: QString,
    tier: QString,
    trust: QString,
    sha256: QString,
    qr_uri: QString,
    qr_matrix_json: QString,
    has_baseline: bool,
    baseline_version: QString,
    needs_approval: bool,
    tier_raised: bool,
    tier_before: QString,
    tier_after: QString,
    bundle: Arc<TrustCardBundle>,
}

impl qobject::TrustCardModel {
    fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() {
            return 0;
        }
        self.rust().bundle.permissions.len() as i32
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Ok(idx) = usize::try_from(index.row()) else {
            return QVariant::default();
        };
        let Some(p) = self.rust().bundle.permissions.get(idx) else {
            return QVariant::default();
        };
        match role {
            TRUST_ROLE_ID => QVariant::from(&QString::from(p.id.as_str())),
            TRUST_ROLE_KIND => QVariant::from(&QString::from(p.kind.as_str())),
            TRUST_ROLE_TARGET => QVariant::from(&QString::from(p.target.as_str())),
            TRUST_ROLE_ADDED => QVariant::from(&p.added),
            TRUST_ROLE_REMOVED => QVariant::from(&p.removed),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash_i32_QByteArray {
        let mut h = QHash_i32_QByteArray::default();
        h.insert(TRUST_ROLE_ID, QByteArray::from("permId"));
        h.insert(TRUST_ROLE_KIND, QByteArray::from("permKind"));
        h.insert(TRUST_ROLE_TARGET, QByteArray::from("permTarget"));
        h.insert(TRUST_ROLE_ADDED, QByteArray::from("permAdded"));
        h.insert(TRUST_ROLE_REMOVED, QByteArray::from("permRemoved"));
        h
    }

    pub fn sync_for_slug(mut self: Pin<&mut Self>, slug: &QString) {
        let sg = slug.to_string();
        let next = read_trust_card(&sg);
        if self.slug().to_string() == sg && *self.rust().bundle == *next {
            return;
        }
        self.as_mut().set_slug(QString::from(sg.as_str()));
        self.as_mut().set_name(QString::from(next.name.as_str()));
        self.as_mut().set_version(QString::from(next.version.as_str()));
        self.as_mut().set_tier(QString::from(next.tier.as_str()));
        self.as_mut().set_trust(QString::from(next.trust.as_str()));
        self.as_mut().set_sha256(QString::from(next.sha256.as_str()));
        self.as_mut().set_qr_uri(QString::from(next.qr_uri.as_str()));
        self.as_mut()
            .set_qr_matrix_json(QString::from(next.qr_matrix_json.as_str()));
        self.as_mut().set_has_baseline(next.has_baseline);
        self.as_mut()
            .set_baseline_version(QString::from(next.baseline_version.as_str()));
        self.as_mut().set_needs_approval(next.needs_approval);
        self.as_mut().set_tier_raised(next.tier_raised);
        self.as_mut()
            .set_tier_before(QString::from(next.tier_before.as_str()));
        self.as_mut()
            .set_tier_after(QString::from(next.tier_after.as_str()));
        self.as_mut().begin_reset_model();
        let new_count = next.permissions.len() as i32;
        self.as_mut().rust_mut().bundle = next;
        self.as_mut().set_count(new_count);
        self.as_mut().end_reset_model();
    }

    pub fn sync_from_store(self: Pin<&mut Self>) {
        let sg = self.slug().clone();
        self.sync_for_slug(&sg);
    }
}

#[derive(Default)]
pub struct TrustDiffModelRust {
    count: i32,
    tier_before: QString,
    tier_after: QString,
    tier_raised: bool,
    requires_confirmation: bool,
    added_count: i32,
    removed_count: i32,
    bundle: Arc<TrustCardBundle>,
}

impl qobject::TrustDiffModel {
    fn row_count(&self, parent: &QModelIndex) -> i32 {
        if parent.is_valid() {
            return 0;
        }
        self.rust().bundle.diff_rows.len() as i32
    }

    fn data(&self, index: &QModelIndex, role: i32) -> QVariant {
        let Ok(idx) = usize::try_from(index.row()) else {
            return QVariant::default();
        };
        let Some(p) = self.rust().bundle.diff_rows.get(idx) else {
            return QVariant::default();
        };
        let change = if p.added { "added" } else if p.removed { "removed" } else { "" };
        match role {
            DIFF_ROLE_ID => QVariant::from(&QString::from(p.id.as_str())),
            DIFF_ROLE_KIND => QVariant::from(&QString::from(p.kind.as_str())),
            DIFF_ROLE_TARGET => QVariant::from(&QString::from(p.target.as_str())),
            DIFF_ROLE_CHANGE => QVariant::from(&QString::from(change)),
            _ => QVariant::default(),
        }
    }

    fn role_names(&self) -> QHash_i32_QByteArray {
        let mut h = QHash_i32_QByteArray::default();
        h.insert(DIFF_ROLE_ID, QByteArray::from("diffId"));
        h.insert(DIFF_ROLE_KIND, QByteArray::from("diffKind"));
        h.insert(DIFF_ROLE_TARGET, QByteArray::from("diffTarget"));
        h.insert(DIFF_ROLE_CHANGE, QByteArray::from("diffChange"));
        h
    }

    pub fn sync_for_slug(mut self: Pin<&mut Self>, slug: &QString) {
        let sg = slug.to_string();
        let next = read_trust_card(&sg);
        let same = *self.rust().bundle == *next
            && self.tier_before().to_string() == next.tier_before
            && self.tier_after().to_string() == next.tier_after
            && *self.tier_raised() == next.tier_raised
            && *self.requires_confirmation() == next.needs_approval;
        if same {
            return;
        }
        self.as_mut().set_tier_before(QString::from(next.tier_before.as_str()));
        self.as_mut().set_tier_after(QString::from(next.tier_after.as_str()));
        self.as_mut().set_tier_raised(next.tier_raised);
        self.as_mut().set_requires_confirmation(next.needs_approval);
        let added_count = next.diff_rows.iter().filter(|p| p.added).count() as i32;
        let removed_count = next.diff_rows.iter().filter(|p| p.removed).count() as i32;
        self.as_mut().set_added_count(added_count);
        self.as_mut().set_removed_count(removed_count);
        self.as_mut().begin_reset_model();
        let new_count = next.diff_rows.len() as i32;
        self.as_mut().rust_mut().bundle = next;
        self.as_mut().set_count(new_count);
        self.as_mut().end_reset_model();
    }

    pub fn sync_from_store(self: Pin<&mut Self>) {
        let sg = self.bundle.slug.clone();
        self.sync_for_slug(&QString::from(sg.as_str()));
    }
}
