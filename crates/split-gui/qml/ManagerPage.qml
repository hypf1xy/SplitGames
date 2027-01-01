pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic as Basic
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import io.splitgames.ui

Item {
    id: mgr
    required property var backend
    required property var pal
    required property var rootWin
    required property GameListModel gameModel

    property int tabIdx: 0
    property bool addAdvOpen: false
    property int selLutrisRow: -1
    property string selRunner: ""
    property var selMgrSlugs: []
    property int selHandlerRow: -1
    property int selPluginRow: -1
    property var pluginsList: []
    property string dlgMode: ""
    property string msgTitle: ""
    property string msgBody: ""
    property string pendingPathOrSlug: ""

    readonly property bool wideNav: mgr.width >= 860
    readonly property var navItems: [
        { idx: 0, label: I18n.tr("Add Game", "Oyun Ekle") },
        { idx: 1, label: I18n.tr("Remove & Upgrade", "Kaldır ve Güncelle") },
        { idx: 2, label: I18n.tr("Recipes & Modpacks", "Tarif ve Modlar") },
        { idx: 3, label: I18n.tr("Shortcuts & Deps", "Kısayol ve Bağımlılık") }
    ]
    readonly property var lutrisAll: { try { const a = JSON.parse(mgr.backend.lutrisJson || "[]"); return Array.isArray(a) ? a : [] } catch (e) { return [] } }
    readonly property var lutrisFiltered: { const q = edLsearch.text.trim().toLowerCase(); return q ? lutrisAll.filter(r => r.name.toLowerCase().indexOf(q) >= 0 || r.slug.toLowerCase().indexOf(q) >= 0) : lutrisAll }
    readonly property var runnersList: { try { const a = JSON.parse(mgr.backend.runnersJson || "[]"); return Array.isArray(a) ? a : [] } catch (e) { return [] } }
    readonly property var diskUsage: { try { return JSON.parse(mgr.backend.diskUsageJson || "{}") } catch (e) { return {} } }
    readonly property var handlersList: { try { const a = JSON.parse(mgr.backend.handlersJson || "[]"); return Array.isArray(a) ? a : [] } catch (e) { return [] } }

    function showMsg(t, b) { msgTitle = t; msgBody = b; infoDlg.open() }
    function isValidSha256(v) { return /^[0-9a-fA-F]{64}$/.test(String(v || "")) }
    function isSafePath(v) { return typeof v === "string" && v.length > 0 && v.startsWith("/") && v.indexOf("\0") < 0 }
    function isValidPluginName(v) { return typeof v === "string" && /^[A-Za-z0-9._-]+$/.test(v) && !v.startsWith(".") && !v.startsWith("-") }
    function hasGameSlug(sg) { void mgr.gameModel.count; return mgr.gameModel.hasSlug(sg) }
    function toggleMgrSlug(sg) { const c = selMgrSlugs.slice(); const ix = c.indexOf(sg); if (ix >= 0) c.splice(ix, 1); else c.push(sg); selMgrSlugs = c }
    function toolSlug() { return mgr.gameModel.slugAt(cbToolSlug.currentIndex) }
    function mpSlug() { return mgr.gameModel.slugAt(cbMpSlug.currentIndex) }
    function refreshPlugins() { const sg = mpSlug(); if (!sg) { pluginsList = []; return } try { pluginsList = JSON.parse(mgr.backend.listPluginsJson(sg) || "[]") } catch (e) { pluginsList = [] } selPluginRow = -1 }

    function applyPicked(mode, fp) {
        if (!fp) return
        if (mode === "appimage" || mode === "gb_archive" || mode === "gb_dir" || mode === "export_recipe" || mode === "plugin" || mode === "dep_file" || mode === "import_recipe") {
            if (!mgr.isSafePath(fp)) { mgr.showMsg(I18n.t("common.error"), I18n.tr("Invalid file path.", "Geçersiz dosya yolu.")); return }
        }
        if (mode === "appimage" && (!mgr.selMgrSlugs.length || !mgr.backend.isValidSlug(mgr.selMgrSlugs[0]))) { mgr.showMsg(I18n.t("common.error"), I18n.tr("Invalid slug.", "Geçersiz slug.")); return }
        if (mode === "export_recipe" && !mgr.backend.isValidSlug(mgr.toolSlug())) { mgr.showMsg(I18n.t("common.error"), I18n.tr("Invalid slug.", "Geçersiz slug.")); return }
        if (mode === "plugin" && !mgr.backend.isValidSlug(mgr.mpSlug())) { mgr.showMsg(I18n.t("common.error"), I18n.tr("Invalid slug.", "Geçersiz slug.")); return }
        if (mode === "direct_file") { edTarget.text = fp; mgr.selRunner = "" }
        else if (mode === "add_proton") cbAddProton.editText = fp
        else if (mode === "appimage") {
            if (!mgr.selMgrSlugs.length) return
            const c = ["split-upgrade", mgr.selMgrSlugs[0], "--appimage", fp]
            if (cbUpgNoCtx.checked) c.push("--no-context")
            mgr.rootWin.openGuiLog()
            mgr.backend.runToolAction("Upgrade AppImage", c)
        }
        else if (mode === "gb_archive" || mode === "gb_dir") { const c = ["split-upgrade", "--goldberg", fp, "--all"]; if (cbUpgForce.checked) c.push("--force"); if (cbUpgNoCtx.checked) c.push("--no-context"); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Upgrade Goldberg", c) }
        else if (mode === "import_recipe") { mgr.pendingPathOrSlug = fp; impSlugInput.text = mgr.toolSlug(); impRecipeDlg.open() }
        else if (mode === "export_recipe") { if (mgr.toolSlug()) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Export recipe", ["split-recipe", "--export", mgr.toolSlug(), fp]) } }
        else if (mode === "plugin") { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Install plugin", ["split-modpack", "--install-plugin", mgr.mpSlug(), fp]) }
        else if (mode === "vdf") edScVdf.text = fp
        else if (mode === "dep_file") { if (edDepSha.text.trim() && !mgr.isValidSha256(edDepSha.text.trim())) { mgr.showMsg(I18n.t("common.error"), I18n.tr("SHA-256 must be 64 hex characters.", "SHA-256 64 hex karakter olmalıdır.")); return } const c = ["split-deps", "--install-file", fp, "--dest", cbDepDest.currentText]; if (edDepSha.text.trim()) c.push("--sha256", edDepSha.text.trim()); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Install dep (file)", c) }
    }
    function openPicker(kind, mode, startUrl, filter) {
        mgr.dlgMode = kind
        mgr.backend.pickNative("mgr_" + kind, mode, kind, startUrl || mgr.backend.homeUrl, filter || "")
    }
    Connections {
        target: mgr.backend
        function onNativePicked(tok, fp) { if (tok.indexOf("mgr_") === 0) mgr.applyPicked(tok.substring(4), fp) }
        function onNativePickerFallback(tok) {
            if (tok.indexOf("mgr_") !== 0) return
            const k = tok.substring(4); mgr.dlgMode = k
            if (k === "add_proton" || k === "gb_dir") { openDirDlg.currentFolder = k === "add_proton" ? mgr.backend.runnersUrl : mgr.backend.homeUrl; openDirDlg.open() }
            else if (k === "export_recipe") { saveRecipeDlg.currentFolder = mgr.backend.homeUrl; saveRecipeDlg.open() }
            else { openFileDlg.currentFolder = k === "vdf" ? mgr.backend.steamDirUrl : mgr.backend.homeUrl; openFileDlg.open() }
        }
    }

    function runAdd() {
        const tgt = edTarget.text.trim()
        if (!tgt) { showMsg(I18n.tr("Missing Input", "Eksik Girdi"), I18n.tr("Select a game or file first.", "Önce bir oyun veya dosya seçin.")); return }
        const cmd = ["split-add", tgt]
        if (spAddP.value > 0) cmd.push("--players", String(spAddP.value))
        if (edSlug.text.trim()) cmd.push("--slug", edSlug.text.trim())
        const ro = cbAddRunner.currentText
        if (ro === "wine" || ro === "linux") cmd.push("--runner", ro); else if (selRunner === "wine" || selRunner === "linux") cmd.push("--runner", selRunner)
        if (cbAddProton.editText.trim()) cmd.push("--proton", cbAddProton.editText.trim())
        if (cbAddSrt.currentText !== "auto") cmd.push("--steam-runtime", cbAddSrt.currentText)
        const ap = edAddAppid.text.trim(); if (ap) { if (!/^[0-9]+$/.test(ap)) { showMsg(I18n.t("common.error"), I18n.tr("Steam AppID must be numeric.", "Steam AppID yalnızca rakamlardan oluşmalıdır.")); return } cmd.push("--appid", ap) }
        const gb = cbAddGb.currentText; if (gb !== "auto") { cmd.push("--goldberg", gb); if (gb !== "none") cmd.push("--gb-variant", cbAddGbv.currentText) }
        cmd.push("--eos", cbAddEos.currentText); if (edAddEosId.text.trim()) cmd.push("--eos-appid", edAddEosId.text.trim())
        if (cbAddGal.currentText !== "auto") cmd.push("--galaxy", cbAddGal.currentText); if (edAddGalId.text.trim()) cmd.push("--galaxy-appid", edAddGalId.text.trim())
        const fl = [cbAddNet.currentText, cbAddOvl.currentText, cbAddLayout.currentText, cbAddDbus.currentText, cbAddWl.currentText, cbAddReg.currentText]
        for (let i = 0; i < fl.length; i++) if (fl[i] !== "auto") cmd.push("--" + fl[i])
        if (cbAdd600p.checked) cmd.push("--600p"); if (cbAddRst.checked) cmd.push("--reset-ids")
        mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-add: " + tgt, cmd)
    }

    ColumnLayout {
        anchors.fill: parent; spacing: 0

        Rectangle {
            Layout.fillWidth: true; Layout.preferredHeight: 62; color: "transparent"
            RowLayout {
                anchors.fill: parent; anchors.leftMargin: 24; anchors.rightMargin: 24; spacing: 10
                Text { text: I18n.t("nav.manage"); color: Theme.text; font.pixelSize: Theme.fontXl; font.weight: Font.DemiBold }
                Item { Layout.fillWidth: true }
                SgButton { iconName: "refresh"; text: I18n.t("common.refresh"); onClicked: mgr.backend.refreshManagerData() }
            }
            Rectangle { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right; height: 1; color: Theme.border }
        }

        Flow {
            visible: !mgr.wideNav; Layout.fillWidth: true; Layout.leftMargin: 18; Layout.rightMargin: 18; Layout.topMargin: 10; spacing: 6
            Repeater {
                model: mgr.navItems
                delegate: SgButton { required property var modelData; implicitHeight: 28; variant: mgr.tabIdx === modelData.idx ? "secondary" : "ghost"; checked: mgr.tabIdx === modelData.idx; text: modelData.label; onClicked: mgr.tabIdx = modelData.idx }
            }
        }

        RowLayout {
            Layout.fillWidth: true; Layout.fillHeight: true; spacing: 0

            Rectangle {
                visible: mgr.wideNav; Layout.preferredWidth: 204; Layout.fillHeight: true; color: Theme.isDark ? Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.50) : Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.65)
                Rectangle { anchors.right: parent.right; anchors.top: parent.top; anchors.bottom: parent.bottom; width: 1; color: Theme.border }
                ColumnLayout {
                    anchors.fill: parent; anchors.margins: 14; spacing: 4
                    Repeater {
                        model: mgr.navItems
                        delegate: Rectangle {
                            id: snItem; required property var modelData; readonly property bool active: mgr.tabIdx === modelData.idx
                            Layout.fillWidth: true; Layout.preferredHeight: 36; radius: Theme.radiusMd
                            color: active ? Theme.accentSoft : (snMa.containsMouse ? Theme.hover : "transparent")
                            border.width: active ? 1 : 0; border.color: Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.28)
                            Text { anchors.verticalCenter: parent.verticalCenter; anchors.left: parent.left; anchors.leftMargin: 12; anchors.right: parent.right; anchors.rightMargin: 10; text: snItem.modelData.label; color: snItem.active ? Theme.accent : (snMa.containsMouse ? Theme.text : Theme.textMuted); font.pixelSize: Theme.fontSm; font.weight: snItem.active ? Font.DemiBold : Font.Medium; elide: Text.ElideRight }
                            MouseArea { id: snMa; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: mgr.tabIdx = snItem.modelData.idx }
                        }
                    }
                    Item { Layout.fillHeight: true }
                }
            }

            Basic.ScrollView {
                id: managerpageScroll1
                Layout.fillWidth: true; Layout.fillHeight: true; contentWidth: availableWidth; clip: true
                Basic.ScrollBar.vertical.policy: Basic.ScrollBar.AsNeeded; Basic.ScrollBar.horizontal.policy: Basic.ScrollBar.AlwaysOff
                Binding { target: managerpageScroll1.contentItem; property: "boundsBehavior"; value: Flickable.StopAtBounds; when: managerpageScroll1.contentItem !== null && managerpageScroll1.contentItem.hasOwnProperty("boundsBehavior") }

                Item {
                    width: parent.width
                    implicitHeight: mCol.implicitHeight + 52

                    ColumnLayout {
                        id: mCol
                        width: Math.min(880, Math.max(300, parent.width - 48))
                        x: Math.max(24, Math.round((parent.width - width) / 2))
                        y: 22
                        spacing: 20

                        // TAB 0: Add Game
                        ColumnLayout {
                            visible: mgr.tabIdx === 0; Layout.fillWidth: true; spacing: 20
                            SgSection {
                                title: I18n.tr("Source", "Kaynak")
                                subtitle: I18n.tr("Pick from Lutris or select an executable / AppImage / YAML file.", "Lutris listesinden seçin veya doğrudan dosya (.exe / .AppImage / .yml) gösterin.")
                                Flow {
                                    Layout.fillWidth: true; spacing: 8
                                    SgTextField { id: edLsearch; width: Math.min(300, Math.max(160, mCol.width * 0.45)); placeholderText: I18n.tr("Search Lutris games…", "Lutris oyunlarında ara…") }
                                    SgButton { iconName: "folder"; text: I18n.tr("Select File", "Dosya Seç"); onClicked: mgr.openPicker("direct_file", "open", mgr.backend.homeUrl, "Games (*.exe *.AppImage *.appimage *.yml *.yaml *.sh)") }
                                }
                                Rectangle {
                                    Layout.fillWidth: true; Layout.preferredHeight: 190; radius: Theme.radiusMd; color: Theme.bg; border.width: 1; border.color: Theme.border; clip: true
                                    ListView {
                                        anchors.fill: parent; clip: true; boundsBehavior: Flickable.StopAtBounds; model: mgr.lutrisFiltered
                                        Basic.ScrollBar.vertical: Basic.ScrollBar { policy: Basic.ScrollBar.AsNeeded }
                                        delegate: Rectangle {
                                            id: lutRow; required property int index; required property var modelData
                                            width: ListView.view ? ListView.view.width : 400; height: 34
                                            color: mgr.selLutrisRow === index ? Theme.accentSoft : (index % 2 === 1 ? Theme.surface : Theme.bg)
                                            MouseArea { anchors.fill: parent; onClicked: { mgr.selLutrisRow = lutRow.index; edTarget.text = lutRow.modelData.slug; mgr.selRunner = String(lutRow.modelData.runner || "").toLowerCase() } }
                                            RowLayout { anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 12; spacing: 8; Text { Layout.fillWidth: true; text: lutRow.modelData.name; color: Theme.text; font.pixelSize: Theme.fontSm; elide: Text.ElideRight } Text { Layout.preferredWidth: 96; text: lutRow.modelData.runner; color: Theme.textMuted; font.pixelSize: Theme.fontXs; visible: mCol.width >= 560 } Text { Layout.preferredWidth: 80; text: mgr.hasGameSlug(lutRow.modelData.slug) ? I18n.tr("Added", "Eklendi") : (lutRow.modelData.installed ? I18n.t("common.ready") : I18n.tr("Missing", "Eksik")); color: mgr.hasGameSlug(lutRow.modelData.slug) ? Theme.ok : Theme.textMuted; font.pixelSize: Theme.fontXs } }
                                        }
                                    }
                                }
                            }
                            SgSection {
                                title: I18n.tr("Quick Setup", "Hızlı Kurulum")
                                SgSettingRow { label: I18n.tr("Target", "Hedef"); SgTextField { id: edTarget; Layout.fillWidth: true; placeholderText: "lutris-slug / path"; onTextEdited: mgr.selRunner = "" } }
                                SgSettingRow { label: "Slug"; SgTextField { id: edSlug; Layout.fillWidth: true; placeholderText: I18n.tr("Optional", "İsteğe bağlı") } }
                                SgSettingRow { label: I18n.tr("Players / Runner", "Oyuncu / Runner"); SgSpinBox { id: spAddP; from: 0; to: 4 } SgComboBox { id: cbAddRunner; implicitWidth: 110; model: ["auto", "wine", "linux"] } }
                                RowLayout {
                                    Layout.fillWidth: true; spacing: 10
                                    SgButton { variant: "ghost"; iconName: mgr.addAdvOpen ? "chevronUp" : "chevronDown"; text: mgr.addAdvOpen ? I18n.tr("Hide advanced flags", "Gelişmiş bayrakları gizle") : I18n.tr("Advanced flags", "Gelişmiş bayraklar"); onClicked: mgr.addAdvOpen = !mgr.addAdvOpen }
                                    Item { Layout.fillWidth: true }
                                    SgButton { variant: "primary"; text: I18n.tr("Add Game (split-add)", "Oyunu Ekle (split-add)"); onClicked: mgr.runAdd() }
                                }
                            }
                            SgSection {
                                visible: mgr.addAdvOpen
                                title: I18n.tr("Advanced split-add Options", "Gelişmiş split-add Seçenekleri")
                                SgSettingRow { label: "Proton"; helpKey: "proton"; SgComboBox { id: cbAddProton; editable: true; Layout.fillWidth: true; model: [""].concat(mgr.runnersList) } SgButton { text: I18n.t("common.browse"); onClicked: mgr.openPicker("add_proton", "dir", mgr.backend.runnersUrl, "") } }
                                SgSettingRow { label: "SteamRT / AppID"; helpKey: "steam_runtime"; SgComboBox { id: cbAddSrt; implicitWidth: 110; model: ["auto", "none", "scout", "soldier", "sniper", "4"] } SgTextField { id: edAddAppid; Layout.fillWidth: true; placeholderText: "AppID" } }
                                SgSettingRow { label: "Goldberg"; helpKey: "goldberg_mode"; SgComboBox { id: cbAddGb; implicitWidth: 120; model: ["auto", "dll", "steamclient", "none"] } SgComboBox { id: cbAddGbv; implicitWidth: 130; model: ["experimental", "regular"]; enabled: cbAddGb.currentText === "dll" || cbAddGb.currentText === "steamclient" } }
                                SgSettingRow { label: "EOS"; helpKey: "eos_mode"; SgComboBox { id: cbAddEos; implicitWidth: 110; model: ["auto", "dll", "none"] } SgTextField { id: edAddEosId; Layout.fillWidth: true; placeholderText: "EOS AppID" } }
                                SgSettingRow { label: "Galaxy"; helpKey: "galaxy_mode"; SgComboBox { id: cbAddGal; implicitWidth: 110; model: ["auto", "dll", "none"] } SgTextField { id: edAddGalId; Layout.fillWidth: true; placeholderText: "Galaxy AppID" } }
                                SgSettingRow { label: "Net / Overlay"; helpKey: "netns"; SgComboBox { id: cbAddNet; Layout.fillWidth: true; model: ["auto", "netns", "no-netns"] } SgComboBox { id: cbAddOvl; Layout.fillWidth: true; model: ["auto", "overlay", "no-overlay"] } }
                                SgSettingRow { label: "Layout / Register"; helpKey: "vertical_2p"; SgComboBox { id: cbAddLayout; Layout.fillWidth: true; model: ["auto", "vertical", "horizontal"] } SgComboBox { id: cbAddReg; Layout.fillWidth: true; model: ["auto", "register", "no-register"] } }
                                SgSettingRow { label: "D-Bus / Wayland"; helpKey: "isolate_dbus"; SgComboBox { id: cbAddDbus; Layout.fillWidth: true; model: ["auto", "isolate-dbus", "no-isolate-dbus"] } SgComboBox { id: cbAddWl; Layout.fillWidth: true; model: ["auto", "expose-wayland", "no-expose-wayland"] } }
                                Flow { Layout.fillWidth: true; spacing: 12; SgSwitch { id: cbAdd600p; text: "--600p"; tipText: I18n.helpBody("lowres_600p") } SgSwitch { id: cbAddRst; text: "--reset-ids" } }
                            }
                        }

                        // TAB 1: Remove & Upgrade
                        ColumnLayout {
                            visible: mgr.tabIdx === 1; Layout.fillWidth: true; spacing: 20
                            SgSection {
                                title: I18n.tr("Installed Games", "Kurulu Oyunlar")
                                Rectangle {
                                    Layout.fillWidth: true; Layout.preferredHeight: Math.max(160, Math.min(340, mgr.gameModel.count * 38 + 34)); radius: Theme.radiusMd; color: Theme.bg; border.width: 1; border.color: Theme.border; clip: true
                                    ListView {
                                        anchors.fill: parent; clip: true; boundsBehavior: Flickable.StopAtBounds; model: mgr.gameModel
                                        Basic.ScrollBar.vertical: Basic.ScrollBar { policy: Basic.ScrollBar.AsNeeded }
                                        delegate: Rectangle {
                                            id: gameRow; required property int index; required property string slug; required property string gameName; required property bool isNative
                                            readonly property bool picked: mgr.selMgrSlugs.indexOf(gameRow.slug) >= 0
                                            readonly property var du: mgr.diskUsage[gameRow.slug] || { app: "-", saves: "-" }
                                            width: ListView.view ? ListView.view.width : 400; height: 38
                                            color: picked ? Theme.accentSoft : (index % 2 === 1 ? Theme.surface : Theme.bg)
                                            MouseArea { anchors.fill: parent; onClicked: mgr.toggleMgrSlug(gameRow.slug) }
                                            RowLayout { anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 12; spacing: 8; Text { Layout.preferredWidth: 22; text: gameRow.picked ? "✓" : "○"; color: gameRow.picked ? Theme.accent : Theme.textSubtle } Text { Layout.fillWidth: true; text: gameRow.gameName; color: Theme.text; font.pixelSize: Theme.fontSm; elide: Text.ElideRight } Text { Layout.preferredWidth: 72; text: gameRow.isNative ? "Native" : "Proton"; color: Theme.textMuted; font.pixelSize: Theme.fontXs; visible: mCol.width >= 560 } Text { Layout.preferredWidth: 92; text: gameRow.du.app; color: Theme.textMuted; font.pixelSize: Theme.fontXs; visible: mCol.width >= 680 } Text { Layout.preferredWidth: 92; text: gameRow.du.saves; color: Theme.textMuted; font.pixelSize: Theme.fontXs; visible: mCol.width >= 780 } }
                                        }
                                    }
                                }
                                Flow { Layout.fillWidth: true; spacing: 12; SgSwitch { id: cbUpgForce; text: "--force" } SgSwitch { id: cbUpgNoCtx; text: "--no-context"; checked: true } SgSpinBox { id: spPrune; from: 0; to: 50; value: mgr.backend.pruneBackupsKeep; tipText: I18n.helpBody("prune_backups_keep") } }
                                Flow {
                                    Layout.fillWidth: true; spacing: 8
                                    SgButton { text: I18n.tr("Upgrade Selected", "Seçiliyi Güncelle"); onClicked: { if (!mgr.selMgrSlugs.length) { mgr.showMsg(I18n.tr("Info", "Bilgi"), I18n.tr("Select game(s) first.", "Önce oyun seçin.")); return } const c = ["split-upgrade"].concat(mgr.selMgrSlugs); if (cbUpgForce.checked) c.push("--force"); if (cbUpgNoCtx.checked) c.push("--no-context"); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-upgrade", c) } }
                                    SgButton { text: I18n.tr("Upgrade All", "Tümünü Güncelle"); onClicked: { const c = ["split-upgrade", "--all"]; if (cbUpgForce.checked) c.push("--force"); if (cbUpgNoCtx.checked) c.push("--no-context"); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-upgrade --all", c) } }
                                    SgButton { text: "AppImage…"; onClicked: { if (mgr.selMgrSlugs.length !== 1) { mgr.showMsg(I18n.tr("Info", "Bilgi"), I18n.tr("Select one game.", "Tek oyun seçin.")); return } mgr.openPicker("appimage", "open", mgr.backend.homeUrl, "AppImage (*.AppImage *.appimage)") } }
                                    SgButton { text: "Goldberg ZIP…"; onClicked: mgr.openPicker("gb_archive", "open", mgr.backend.homeUrl, "Archives (*.zip *.7z *.tar.gz *.tgz *.tar.xz *.tar.zst *.tar)") }
                                    SgButton { text: I18n.tr("Goldberg Folder…", "Goldberg Klasörü…"); onClicked: mgr.openPicker("gb_dir", "dir", mgr.backend.homeUrl, "") }
                                    SgButton { text: I18n.tr("Prune Backups", "Yedekleri Temizle"); onClicked: { const c = ["split-upgrade", "--prune-backups", String(spPrune.value)]; if (cbUpgNoCtx.checked) c.push("--no-context"); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Prune backups", c) } }
                                }
                            }
                            SgSection {
                                title: I18n.tr("Danger Zone", "Kaldırma")
                                Flow {
                                    Layout.fillWidth: true; spacing: 8
                                    SgButton { text: I18n.tr("Remove (Keep Saves)", "Kaldır (Kayıtları Koru)"); onClicked: { if (mgr.selMgrSlugs.length !== 1) { mgr.showMsg(I18n.tr("Info", "Bilgi"), I18n.tr("Select one game.", "Tek oyun seçin.")); return } mgr.pendingPathOrSlug = mgr.selMgrSlugs[0]; removeKeepDlg.open() } }
                                    SgButton { variant: "danger"; text: I18n.tr("Remove + Delete Saves", "Kaldır + Kayıtları Sil"); onClicked: { if (mgr.selMgrSlugs.length !== 1) { mgr.showMsg(I18n.tr("Info", "Bilgi"), I18n.tr("Select one game.", "Tek oyun seçin.")); return } mgr.pendingPathOrSlug = mgr.selMgrSlugs[0]; removeDelStep1.open() } }
                                }
                            }
                        }

                        // TAB 2: Recipes & Modpacks
                        ColumnLayout {
                            visible: mgr.tabIdx === 2; Layout.fillWidth: true; spacing: 20
                            SgSection {
                                title: I18n.tr("Recipes & Handlers", "Tarifler ve Handler Dosyaları")
                                Rectangle {
                                    Layout.fillWidth: true; Layout.preferredHeight: 150; radius: Theme.radiusMd; color: Theme.bg; border.width: 1; border.color: Theme.border; clip: true
                                    ListView {
                                        anchors.fill: parent; clip: true; boundsBehavior: Flickable.StopAtBounds; model: mgr.handlersList
                                        delegate: Rectangle {
                                            id: hRow; required property int index; required property var modelData
                                            width: ListView.view ? ListView.view.width : 400; height: 32
                                            color: mgr.selHandlerRow === index ? Theme.accentSoft : (index % 2 === 1 ? Theme.surface : Theme.bg)
                                            MouseArea { anchors.fill: parent; onClicked: mgr.selHandlerRow = hRow.index }
                                            RowLayout { anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 12; spacing: 8; Text { Layout.preferredWidth: 170; text: hRow.modelData.name; color: Theme.text; font.pixelSize: Theme.fontSm; elide: Text.ElideRight } Text { Layout.preferredWidth: 56; text: hRow.modelData.kind; color: Theme.textMuted; font.pixelSize: Theme.fontXs } Text { Layout.fillWidth: true; text: hRow.modelData.path; color: Theme.textSubtle; font.pixelSize: Theme.fontXs; elide: Text.ElideMiddle; visible: mCol.width >= 600 } }
                                        }
                                    }
                                }
                                Flow {
                                    Layout.fillWidth: true; spacing: 8
                                    SgButton { text: I18n.tr("Import", "İçe Aktar"); onClicked: mgr.openPicker("import_recipe", "open", mgr.backend.homeUrl, "Recipes (*.json *.zip)") }
                                    SgButton { text: I18n.tr("Export", "Dışa Aktar"); onClicked: { if (mgr.toolSlug()) mgr.openPicker("export_recipe", "save", mgr.backend.homeUrl, "ZIP (*.zip)") } }
                                    SgButton { text: I18n.tr("New Template", "Yeni Şablon"); onClicked: { tplSlugInput.text = mgr.toolSlug(); tplDlg.open() } }
                                    SgButton { text: I18n.tr("Fetch Index", "İndeks Çek"); onClicked: { idxUrlInput.text = mgr.backend.recipeIndexUrl; fetchIdxDlg.open() } }
                                    SgButton { text: I18n.t("common.open"); onClicked: { if (mgr.selHandlerRow >= 0 && mgr.selHandlerRow < mgr.handlersList.length) mgr.backend.openPath(mgr.handlersList[mgr.selHandlerRow].path) } }
                                    SgButton { iconName: "folder"; text: I18n.tr("Folder", "Klasör"); onClicked: mgr.backend.openFolder("handlers") }
                                    SgButton { variant: "danger"; text: I18n.t("common.delete"); onClicked: { if (mgr.selHandlerRow >= 0 && mgr.selHandlerRow < mgr.handlersList.length) delHandlerDlg.open() } }
                                }
                            }
                            SgSection {
                                title: I18n.tr("Overlay Modpacks (BepInEx)", "Katman Mod Paketleri (BepInEx)")
                                Flow {
                                    Layout.fillWidth: true; spacing: 8
                                    SgComboBox { id: cbMpSlug; implicitWidth: 220; model: mgr.gameModel; textRole: "displayLabel"; onActivated: mgr.refreshPlugins() }
                                    SgButton { text: "Enable BepInEx"; onClicked: { if (mgr.mpSlug()) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Enable BepInEx", ["split-modpack", "--enable-bepinex", mgr.mpSlug()]) } } }
                                    SgButton { text: I18n.tr("Install Plugin", "Eklenti Kur"); onClicked: { if (mgr.mpSlug()) mgr.openPicker("plugin", "open", mgr.backend.homeUrl, "Plugins (*.zip *.dll)") } }
                                    SgButton { text: "EOSLAN ON"; onClicked: { if (mgr.mpSlug()) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("EOSLAN on", ["split-modpack", "--set-eoslan-env", mgr.mpSlug(), "on"]) } } }
                                    SgButton { text: "EOSLAN OFF"; onClicked: { if (mgr.mpSlug()) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("EOSLAN off", ["split-modpack", "--set-eoslan-env", mgr.mpSlug(), "off"]) } } }
                                }
                                Rectangle {
                                    Layout.fillWidth: true; Layout.preferredHeight: 140; radius: Theme.radiusMd; color: Theme.bg; border.width: 1; border.color: Theme.border; clip: true
                                    ListView {
                                        anchors.fill: parent; clip: true; boundsBehavior: Flickable.StopAtBounds; model: mgr.pluginsList
                                        delegate: Rectangle {
                                            id: plRow; required property int index; required property var modelData
                                            width: ListView.view ? ListView.view.width : 400; height: 32
                                            color: mgr.selPluginRow === index ? Theme.accentSoft : (index % 2 === 1 ? Theme.surface : Theme.bg)
                                            MouseArea { anchors.fill: parent; onClicked: mgr.selPluginRow = plRow.index }
                                            RowLayout { anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 12; Text { Layout.fillWidth: true; text: String(plRow.modelData.name || ""); color: Theme.text; font.pixelSize: Theme.fontSm; elide: Text.ElideRight } Text { Layout.preferredWidth: 64; text: plRow.modelData.enabled ? I18n.t("common.on") : I18n.t("common.off"); color: plRow.modelData.enabled ? Theme.ok : Theme.danger; font.pixelSize: Theme.fontXs } }
                                        }
                                    }
                                }
                                Flow { Layout.fillWidth: true; spacing: 8; SgButton { text: I18n.tr("Toggle", "Aç/Kapat"); onClicked: { if (mgr.selPluginRow < 0 || !mgr.mpSlug()) return; const it = mgr.pluginsList[mgr.selPluginRow]; if (!it || !mgr.isValidPluginName(it.name)) { mgr.showMsg(I18n.t("common.error"), I18n.tr("Invalid plugin name.", "Geçersiz eklenti adı.")); return } mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Toggle plugin", ["split-modpack", "--toggle-plugin", mgr.mpSlug(), it.name, it.enabled ? "off" : "on"]) } } SgButton { variant: "danger"; text: I18n.t("common.remove"); onClicked: { if (mgr.selPluginRow < 0 || !mgr.mpSlug()) return; const it = mgr.pluginsList[mgr.selPluginRow]; if (!it || !mgr.isValidPluginName(it.name)) { mgr.showMsg(I18n.t("common.error"), I18n.tr("Invalid plugin name.", "Geçersiz eklenti adı.")); return } mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Remove plugin", ["split-modpack", "--remove-plugin", mgr.mpSlug(), it.name]) } } SgButton { iconName: "refresh"; text: I18n.t("common.refresh"); onClicked: mgr.refreshPlugins() } }
                            }
                        }

                        // TAB 3: Shortcuts, Stream & Deps
                        ColumnLayout {
                            visible: mgr.tabIdx === 3; Layout.fillWidth: true; spacing: 20
                            SgSection {
                                title: "Steam Shortcut"
                                SgSettingRow { label: I18n.tr("Target Game", "Hedef Oyun"); SgComboBox { id: cbToolSlug; Layout.fillWidth: true; model: mgr.gameModel; textRole: "displayLabel" } }
                                SgSettingRow { label: "shortcuts.vdf"; SgTextField { id: edScVdf; Layout.fillWidth: true; placeholderText: I18n.tr("Optional", "İsteğe bağlı") } SgButton { text: I18n.t("common.browse"); onClicked: mgr.openPicker("vdf", "open", mgr.backend.steamDirUrl, "VDF (*.vdf)") } }
                                Flow { Layout.fillWidth: true; spacing: 10; SgSwitch { id: cbScForce; text: "--force" } SgButton { variant: "primary"; text: I18n.t("common.apply"); onClicked: { const sg = mgr.toolSlug(); if (!sg) return; const c = ["split-steam-shortcut", sg]; if (cbScForce.checked) c.push("--force"); if (edScVdf.text.trim()) c.push("--vdf", edScVdf.text.trim()); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Steam shortcut", c) } } }
                            }
                            SgSection {
                                title: "Remote Play (Sunshine / Apollo)"
                                SgSettingRow { label: I18n.tr("Player Slot", "Oyuncu Yuvası"); SgSpinBox { id: spStreamSlot; from: 1; to: 4 } }
                                Flow {
                                    Layout.fillWidth: true; spacing: 8
                                    SgButton { text: I18n.tr("Check Env", "Kontrol Et"); onClicked: { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-remote --check", ["split-remote", "--check"]) } }
                                    SgButton { text: "Export Sunshine"; onClicked: { const sg = mgr.toolSlug(); if (sg) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-remote", ["split-remote", "--export-sunshine", sg, String(spStreamSlot.value)]) } } }
                                    SgButton { text: "Install Sunshine"; onClicked: { const sg = mgr.toolSlug(); if (sg) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-remote", ["split-remote", "--install-sunshine", sg, String(spStreamSlot.value)]) } } }
                                    SgButton { text: "Cleanup Sinks"; onClicked: { const sg = mgr.toolSlug(); if (sg) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-remote --cleanup", ["split-remote", "--cleanup", sg]) } } }
                                }
                            }
                            SgSection {
                                title: I18n.tr("Dependency Installer", "Bağımlılık Kurucu")
                                SgSettingRow { label: I18n.tr("Target", "Hedef"); SgComboBox { id: cbDepDest; implicitWidth: 150; model: ["goldberg", "bepinex_x64", "bepinex_x86", "tools"] } }
                                SgSettingRow { label: "HTTPS URL"; SgTextField { id: edDepUrl; Layout.fillWidth: true; placeholderText: "https://…" } }
                                SgSettingRow { label: "SHA256"; SgTextField { id: edDepSha; Layout.fillWidth: true; placeholderText: I18n.tr("Optional SHA256 hex", "İsteğe bağlı SHA256 hex") } }
                                Flow {
                                    Layout.fillWidth: true; spacing: 8
                                    SgButton { text: I18n.tr("Check Deps", "Kontrol Et"); onClicked: { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-deps --check", ["split-deps", "--check"]) } }
                                    SgButton { text: I18n.tr("Install URL", "URL'den Kur"); onClicked: { const u = edDepUrl.text.trim(); if (!u.toLowerCase().startsWith("https://")) { mgr.showMsg(I18n.tr("Invalid URL", "Geçersiz URL"), I18n.tr("Use an https:// URL.", "https:// ile başlayan bir URL girin.")); return } if (edDepSha.text.trim() && !mgr.isValidSha256(edDepSha.text.trim())) { mgr.showMsg(I18n.t("common.error"), I18n.tr("SHA-256 must be 64 hex characters.", "SHA-256 64 hex karakter olmalıdır.")); return } const c = ["split-deps", "--install-archive", "--url", u, "--dest", cbDepDest.currentText]; if (edDepSha.text.trim()) c.push("--sha256", edDepSha.text.trim()); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Install dep (URL)", c) } }
                                    SgButton { text: I18n.tr("Install File…", "Dosyadan Kur…"); onClicked: mgr.openPicker("dep_file", "open", mgr.backend.homeUrl, "Archives (*.zip *.7z *.tar.gz *.tgz *.tar.xz *.tar.zst *.tar)") }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Dialogs.FileDialog { id: openFileDlg; onAccepted: mgr.applyPicked(mgr.dlgMode, mgr.backend.urlToPath(selectedFile.toString())) }
    Dialogs.FolderDialog { id: openDirDlg; onAccepted: mgr.applyPicked(mgr.dlgMode, mgr.backend.urlToPath(selectedFolder.toString())) }
    Dialogs.FileDialog { id: saveRecipeDlg; fileMode: Dialogs.FileDialog.SaveFile; nameFilters: ["ZIP (*.zip)"]; onAccepted: mgr.applyPicked("export_recipe", mgr.backend.urlToPath(selectedFile.toString())) }
    Basic.Dialog { id: removeKeepDlg; title: I18n.tr("Remove Game", "Oyunu Kaldır"); modal: true; anchors.centerIn: parent; implicitWidth: 400; width: Math.min(400, mgr.width - 40); standardButtons: Basic.Dialog.Yes | Basic.Dialog.No; onAccepted: { if (!mgr.backend.isValidSlug(mgr.pendingPathOrSlug)) { mgr.showMsg(I18n.t("common.error"), I18n.tr("Invalid slug.", "Geçersiz slug.")); return } mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-remove: " + mgr.pendingPathOrSlug, ["split-remove", mgr.pendingPathOrSlug, "--keep-saves"]) } contentItem: Text { text: I18n.tr("Remove ", "Kaldırılsın mı: ") + mgr.pendingPathOrSlug + I18n.tr("? Saves will be kept.", "? Kayıtlar korunacak."); color: Theme.text; font.pixelSize: Theme.fontMd; wrapMode: Text.WordWrap } background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg } }
    Basic.Dialog { id: removeDelStep1; title: I18n.tr("Delete Saves? (1/2)", "Kayıtları Sil? (1/2)"); modal: true; anchors.centerIn: parent; implicitWidth: 400; width: Math.min(400, mgr.width - 40); standardButtons: Basic.Dialog.Yes | Basic.Dialog.No; onAccepted: removeDelStep2.open(); contentItem: Text { text: I18n.tr("Permanently delete saves for ", "Kayıtlar kalıcı silinecek: ") + mgr.pendingPathOrSlug + "?"; color: Theme.text; font.pixelSize: Theme.fontMd; wrapMode: Text.WordWrap } background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg } }
    Basic.Dialog { id: removeDelStep2; title: I18n.tr("Final Confirm (2/2)", "Son Onay (2/2)"); modal: true; anchors.centerIn: parent; implicitWidth: 400; width: Math.min(400, mgr.width - 40); standardButtons: Basic.Dialog.Yes | Basic.Dialog.No; onAccepted: { if (!mgr.backend.isValidSlug(mgr.pendingPathOrSlug)) { mgr.showMsg(I18n.t("common.error"), I18n.tr("Invalid slug.", "Geçersiz slug.")); return } mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-remove: " + mgr.pendingPathOrSlug, ["split-remove", mgr.pendingPathOrSlug, "--delete-saves", "--yes"]) } contentItem: Text { text: I18n.tr("Cannot be undone! Delete ALL saves for ", "Geri alınamaz! TÜM kayıtlar silinsin mi: ") + mgr.pendingPathOrSlug + "?"; color: Theme.danger; font.pixelSize: Theme.fontMd; wrapMode: Text.WordWrap } background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.danger; radius: Theme.radiusLg } }
    Basic.Dialog { id: delHandlerDlg; title: I18n.tr("Delete Handler", "Handler Sil"); modal: true; anchors.centerIn: parent; implicitWidth: 400; width: Math.min(400, mgr.width - 40); standardButtons: Basic.Dialog.Yes | Basic.Dialog.No; onAccepted: { if (mgr.selHandlerRow >= 0 && mgr.selHandlerRow < mgr.handlersList.length) { const e = mgr.backend.deleteHandler(mgr.handlersList[mgr.selHandlerRow].path); if (e) mgr.showMsg(I18n.t("common.error"), e); mgr.selHandlerRow = -1 } } contentItem: Text { text: I18n.tr("Delete selected handler file/folder?", "Seçili handler dosyası/klasörü silinsin mi?"); color: Theme.text; font.pixelSize: Theme.fontMd; wrapMode: Text.WordWrap } background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg } }
    Basic.Dialog { id: tplDlg; title: I18n.tr("New Template", "Yeni Şablon"); modal: true; anchors.centerIn: parent; implicitWidth: 380; width: Math.min(380, mgr.width - 40); standardButtons: Basic.Dialog.Ok | Basic.Dialog.Cancel; onAccepted: { const e = mgr.backend.createHandlerTemplate(tplSlugInput.text.trim()); if (e) mgr.showMsg(I18n.t("common.error"), e) } contentItem: SgTextField { id: tplSlugInput; placeholderText: "game-slug" } background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg } }
    Basic.Dialog { id: impRecipeDlg; title: I18n.tr("Import Recipe Slug", "Tarif Slug'ı"); modal: true; anchors.centerIn: parent; implicitWidth: 380; width: Math.min(380, mgr.width - 40); standardButtons: Basic.Dialog.Ok | Basic.Dialog.Cancel; onAccepted: { const sg = impSlugInput.text.trim(); if (!mgr.backend.isValidSlug(sg) || !mgr.isSafePath(mgr.pendingPathOrSlug)) { mgr.showMsg(I18n.t("common.error"), I18n.tr("Invalid slug or path.", "Geçersiz slug veya yol.")); return } mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Import recipe", ["split-recipe", "--import", mgr.pendingPathOrSlug, sg]) } contentItem: SgTextField { id: impSlugInput; placeholderText: "target-slug" } background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg } }
    Basic.Dialog { id: fetchIdxDlg; title: I18n.tr("Fetch Recipe Index", "Tarif İndeksi Çek"); modal: true; anchors.centerIn: parent; implicitWidth: 420; width: Math.min(420, mgr.width - 40); standardButtons: Basic.Dialog.Ok | Basic.Dialog.Cancel; onAccepted: { const u = idxUrlInput.text.trim(); if (!u.toLowerCase().startsWith("https://")) { mgr.showMsg(I18n.tr("Invalid URL", "Geçersiz URL"), I18n.tr("Must start with https://", "https:// ile başlamalıdır.")); return } mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-recipe --fetch-index", ["split-recipe", "--fetch-index", u]) } contentItem: SgTextField { id: idxUrlInput; placeholderText: "https://…/index.json" } background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg } }
    Basic.Dialog { id: infoDlg; title: mgr.msgTitle; modal: true; anchors.centerIn: parent; implicitWidth: 420; width: Math.min(420, mgr.width - 40); standardButtons: Basic.Dialog.Ok; contentItem: Text { text: mgr.msgBody; color: Theme.text; font.pixelSize: Theme.fontMd; wrapMode: Text.WordWrap } background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg } }
}
