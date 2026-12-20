pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts

Item {
    id: mgr
    required property var backend
    required property var pal
    required property var rootWin

    property int tabIdx: 0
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

    readonly property var gamesList: { try { const a = JSON.parse(mgr.backend.gamesJson || "[]"); return Array.isArray(a) ? a : [] } catch (e) { return [] } }
    readonly property var lutrisAll: { try { const a = JSON.parse(mgr.backend.lutrisJson || "[]"); return Array.isArray(a) ? a : [] } catch (e) { return [] } }
    readonly property var lutrisFiltered: { const q = edLsearch.text.trim().toLowerCase(); return q ? lutrisAll.filter(r => r.name.toLowerCase().indexOf(q) >= 0 || r.slug.toLowerCase().indexOf(q) >= 0) : lutrisAll }
    readonly property var runnersList: { try { const a = JSON.parse(mgr.backend.runnersJson || "[]"); return Array.isArray(a) ? a : [] } catch (e) { return [] } }
    readonly property var diskUsage: { try { return JSON.parse(mgr.backend.diskUsageJson || "{}") } catch (e) { return {} } }
    readonly property var handlersList: { try { const a = JSON.parse(mgr.backend.handlersJson || "[]"); return Array.isArray(a) ? a : [] } catch (e) { return [] } }

    function showMsg(t, b) { msgTitle = t; msgBody = b; infoDlg.open() }
    function hasGameSlug(sg) { for (let i = 0; i < gamesList.length; i++) if (gamesList[i].slug === sg) return true; return false }
    function toggleMgrSlug(sg) { const c = selMgrSlugs.slice(); const ix = c.indexOf(sg); if (ix >= 0) c.splice(ix, 1); else c.push(sg); selMgrSlugs = c }
    function toolSlug() { const i = cbToolSlug.currentIndex; return (i >= 0 && i < gamesList.length) ? gamesList[i].slug : "" }
    function mpSlug() { const i = cbMpSlug.currentIndex; return (i >= 0 && i < gamesList.length) ? gamesList[i].slug : "" }
    function refreshPlugins() {
        const sg = mpSlug()
        if (!sg) { pluginsList = []; return }
        try { pluginsList = JSON.parse(mgr.backend.listPluginsJson(sg) || "[]") } catch (e) { pluginsList = [] }
        selPluginRow = -1
    }

    function runAdd() {
        const tgt = edTarget.text.trim()
        if (!tgt) { showMsg("Missing Input", "Select a game or file first."); return }
        const cmd = ["split-add", tgt]
        if (spAddP.value > 0) cmd.push("--players", String(spAddP.value))
        if (edSlug.text.trim()) cmd.push("--slug", edSlug.text.trim())
        const ro = cbAddRunner.currentText
        if (ro === "wine" || ro === "linux") cmd.push("--runner", ro)
        else if (selRunner === "wine" || selRunner === "linux") cmd.push("--runner", selRunner)
        if (cbAddProton.editText.trim()) cmd.push("--proton", cbAddProton.editText.trim())
        if (cbAddSrt.currentText !== "auto") cmd.push("--steam-runtime", cbAddSrt.currentText)
        const ap = edAddAppid.text.trim()
        if (ap) { if (!/^[0-9]+$/.test(ap)) { showMsg("Error", "Steam AppID must be numeric."); return } cmd.push("--appid", ap) }
        const gb = cbAddGb.currentText
        if (gb !== "auto") { cmd.push("--goldberg", gb); if (gb !== "none") cmd.push("--gb-variant", cbAddGbv.currentText) }
        cmd.push("--eos", cbAddEos.currentText)
        if (edAddEosId.text.trim()) cmd.push("--eos-appid", edAddEosId.text.trim())
        if (cbAddGal.currentText !== "auto") cmd.push("--galaxy", cbAddGal.currentText)
        if (edAddGalId.text.trim()) cmd.push("--galaxy-appid", edAddGalId.text.trim())
        const fl = [cbAddNet.currentText, cbAddOvl.currentText, cbAddLayout.currentText, cbAddDbus.currentText, cbAddWl.currentText, cbAddReg.currentText]
        for (let i = 0; i < fl.length; i++) if (fl[i] !== "auto") cmd.push("--" + fl[i])
        if (cbAdd600p.checked) cmd.push("--600p")
        if (cbAddRst.checked) cmd.push("--reset-ids")
        mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-add: " + tgt, cmd)
    }

    ColumnLayout {
        anchors.fill: parent; anchors.margins: 16; spacing: 10
        Text { text: "Add, Upgrade, Recipes & Tools"; color: "#f2f4fa"; font.pixelSize: 17; font.bold: true }
        Controls.TabBar {
            Layout.fillWidth: true; currentIndex: mgr.tabIdx; onCurrentIndexChanged: mgr.tabIdx = currentIndex
            Controls.TabButton { text: "Add Game" }
            Controls.TabButton { text: "Remove & Upgrade" }
            Controls.TabButton { text: "Recipes & Modpacks" }
            Controls.TabButton { text: "Shortcuts, Stream & Deps" }
        }
        Rectangle {
            Layout.fillWidth: true; Layout.fillHeight: true; radius: 8
            color: mgr.pal.side; border.width: 1; border.color: mgr.pal.border; clip: true
            StackLayout {
                anchors.fill: parent; currentIndex: mgr.tabIdx

                // 0: Add Game
                Item {
                    ColumnLayout {
                        anchors.fill: parent; anchors.margins: 12; spacing: 8
                        RowLayout {
                            Layout.fillWidth: true; spacing: 6
                            Controls.TextField { id: edLsearch; Layout.fillWidth: true; placeholderText: "Search Lutris games..." }
                            Controls.Button { text: "Select File (.exe/.AppImage/.yml)"; onClicked: { mgr.dlgMode = "direct_file"; openFileDlg.nameFilters = ["Games (*.exe *.AppImage *.appimage *.yml *.yaml *.sh)", "All (*)"]; openFileDlg.currentFolder = mgr.backend.homeUrl; openFileDlg.open() } }
                            Controls.Button { text: "Refresh"; onClicked: mgr.backend.refreshManagerData() }
                        }
                        Rectangle {
                            Layout.fillWidth: true; Layout.fillHeight: true; radius: 8; color: mgr.pal.bar; border.width: 1; border.color: mgr.pal.border; clip: true
                            ColumnLayout {
                                anchors.fill: parent; spacing: 0
                                Rectangle {
                                    Layout.fillWidth: true; Layout.preferredHeight: 28; color: mgr.pal.hover
                                    RowLayout { anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8; spacing: 8; Text { Layout.fillWidth: true; text: "Game Name"; color: mgr.pal.txt; font.bold: true; font.pixelSize: 12 } Text { Layout.fillWidth: true; text: "Slug"; color: mgr.pal.txt; font.bold: true; font.pixelSize: 12 } Text { Layout.preferredWidth: 100; text: "Runner"; color: mgr.pal.txt; font.bold: true; font.pixelSize: 12 } Text { Layout.preferredWidth: 110; text: "Status"; color: mgr.pal.txt; font.bold: true; font.pixelSize: 12 } }
                                }
                                ListView {
                                    Layout.fillWidth: true; Layout.fillHeight: true; clip: true; model: mgr.lutrisFiltered
                                    delegate: Rectangle {
                                        id: lutRow
                                        required property int index; required property var modelData
                                        width: ListView.view.width; height: 28
                                        color: mgr.selLutrisRow === index ? mgr.pal.btn : (index % 2 === 1 ? mgr.pal.card : mgr.pal.bar)
                                        MouseArea { anchors.fill: parent; onClicked: { mgr.selLutrisRow = lutRow.index; edTarget.text = lutRow.modelData.slug; mgr.selRunner = String(lutRow.modelData.runner || "").toLowerCase() } }
                                        RowLayout {
                                            anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8; spacing: 8
                                            Text { Layout.fillWidth: true; text: lutRow.modelData.name; color: mgr.pal.txt; font.pixelSize: 12; elide: Text.ElideRight }
                                            Text { Layout.fillWidth: true; text: lutRow.modelData.slug; color: mgr.pal.txt; font.pixelSize: 12; elide: Text.ElideRight }
                                            Text { Layout.preferredWidth: 100; text: lutRow.modelData.runner; color: mgr.pal.txt; font.pixelSize: 12 }
                                            Text { Layout.preferredWidth: 110; text: mgr.hasGameSlug(lutRow.modelData.slug) ? "Added" : (lutRow.modelData.installed ? "Ready" : "Not installed"); color: mgr.pal.txt; font.pixelSize: 12 }
                                        }
                                    }
                                }
                            }
                        }
                        GridLayout {
                            Layout.fillWidth: true; columns: 4; columnSpacing: 8; rowSpacing: 6
                            Controls.Label { text: "Target:" }
Controls.TextField { id: edTarget; Layout.columnSpan: 3; Layout.fillWidth: true; onTextEdited: mgr.selRunner = "" }
                            Controls.Label { text: "Slug:" }
Controls.TextField { id: edSlug; Layout.fillWidth: true }
                            Controls.Label { text: "Players/Runner:" }
RowLayout { spacing: 5; Controls.SpinBox { id: spAddP; from: 0; to: 4 } Controls.ComboBox { id: cbAddRunner; model: ["auto", "wine", "linux"] } }
                            Controls.Label { text: "Proton:" }
RowLayout { spacing: 4; Layout.fillWidth: true; Controls.ComboBox { id: cbAddProton; editable: true; Layout.fillWidth: true; model: [""].concat(mgr.runnersList) } Controls.Button { text: "..."; onClicked: { mgr.dlgMode = "add_proton"; openDirDlg.currentFolder = mgr.backend.runnersUrl; openDirDlg.open() } } }
                            Controls.Label { text: "SteamRT:" }
Controls.ComboBox { id: cbAddSrt; model: ["auto", "none", "scout", "soldier", "sniper", "4"]; Layout.fillWidth: true }
                            Controls.Label { text: "Steam AppID:" }
Controls.TextField { id: edAddAppid; Layout.fillWidth: true }
                            Controls.Label { text: "Goldberg/Var:" }
RowLayout { spacing: 4; Controls.ComboBox { id: cbAddGb; model: ["auto", "dll", "steamclient", "none"] } Controls.ComboBox { id: cbAddGbv; model: ["experimental", "regular"]; enabled: cbAddGb.currentText === "dll" || cbAddGb.currentText === "steamclient" } }
                            Controls.Label { text: "EOS/AppID:" }
RowLayout { spacing: 4; Layout.fillWidth: true; Controls.ComboBox { id: cbAddEos; model: ["auto", "dll", "none"] } Controls.TextField { id: edAddEosId; Layout.fillWidth: true } }
                            Controls.Label { text: "Galaxy/AppID:" }
RowLayout { spacing: 4; Layout.fillWidth: true; Controls.ComboBox { id: cbAddGal; model: ["auto", "dll", "none"] } Controls.TextField { id: edAddGalId; Layout.fillWidth: true } }
                            Controls.Label { text: "Net/Overlay:" }
RowLayout { spacing: 4; Controls.ComboBox { id: cbAddNet; model: ["auto", "netns", "no-netns"] } Controls.ComboBox { id: cbAddOvl; model: ["auto", "overlay", "no-overlay"] } }
                            Controls.Label { text: "Layout/Reg:" }
RowLayout { spacing: 4; Controls.ComboBox { id: cbAddLayout; model: ["auto", "vertical", "horizontal"] } Controls.ComboBox { id: cbAddReg; model: ["auto", "register", "no-register"] } }
                            Controls.Label { text: "D-Bus/Wayland:" }
RowLayout { spacing: 4; Controls.ComboBox { id: cbAddDbus; model: ["auto", "isolate-dbus", "no-isolate-dbus"] } Controls.ComboBox { id: cbAddWl; model: ["auto", "expose-wayland", "no-expose-wayland"] } }
                            RowLayout { spacing: 6; Controls.CheckBox { id: cbAdd600p; text: "--600p" } Controls.CheckBox { id: cbAddRst; text: "--reset-ids" } }
                            Controls.Button { text: "Add Split-Screen (split-add)"; highlighted: true; Layout.fillWidth: true; onClicked: mgr.runAdd() }
                        }
                    }
                }

                // 1: Remove & Upgrade
                Item {
                    ColumnLayout {
                        anchors.fill: parent; anchors.margins: 12; spacing: 10
                        Rectangle {
                            Layout.fillWidth: true; Layout.fillHeight: true; radius: 8; color: mgr.pal.bar; border.width: 1; border.color: mgr.pal.border; clip: true
                            ColumnLayout {
                                anchors.fill: parent; spacing: 0
                                Rectangle {
                                    Layout.fillWidth: true; Layout.preferredHeight: 28; color: mgr.pal.hover
                                    RowLayout { anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8; spacing: 8; Text { Layout.preferredWidth: 30; text: "✓"; color: mgr.pal.txt; font.bold: true } Text { Layout.fillWidth: true; text: "Game"; color: mgr.pal.txt; font.bold: true; font.pixelSize: 12 } Text { Layout.fillWidth: true; text: "Slug"; color: mgr.pal.txt; font.bold: true; font.pixelSize: 12 } Text { Layout.preferredWidth: 90; text: "Type"; color: mgr.pal.txt; font.bold: true; font.pixelSize: 12 } Text { Layout.preferredWidth: 120; text: "System / Prefix"; color: mgr.pal.txt; font.bold: true; font.pixelSize: 12 } Text { Layout.preferredWidth: 120; text: "Overlay Saves"; color: mgr.pal.txt; font.bold: true; font.pixelSize: 12 } }
                                }
                                ListView {
                                    Layout.fillWidth: true; Layout.fillHeight: true; clip: true; model: mgr.gamesList
                                    delegate: Rectangle {
                                        id: gameRow
                                        required property int index; required property var modelData
                                        readonly property bool picked: mgr.selMgrSlugs.indexOf(modelData.slug) >= 0
                                        readonly property var du: mgr.diskUsage[modelData.slug] || { app: "-", saves: "-" }
                                        width: ListView.view.width; height: 30
                                        color: picked ? mgr.pal.btn : (index % 2 === 1 ? mgr.pal.card : mgr.pal.bar)
                                        MouseArea { anchors.fill: parent; onClicked: mgr.toggleMgrSlug(gameRow.modelData.slug) }
                                        RowLayout {
                                            anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8; spacing: 8
                                            Text { Layout.preferredWidth: 30; text: gameRow.picked ? "☑" : "☐"; color: mgr.pal.txt }
                                            Text { Layout.fillWidth: true; text: gameRow.modelData.name; color: mgr.pal.txt; font.pixelSize: 12; elide: Text.ElideRight }
                                            Text { Layout.fillWidth: true; text: gameRow.modelData.slug; color: mgr.pal.txt; font.pixelSize: 12; elide: Text.ElideRight }
                                            Text { Layout.preferredWidth: 90; text: gameRow.modelData.native ? "Native" : "Proton"; color: mgr.pal.txt; font.pixelSize: 12 }
                                            Text { Layout.preferredWidth: 120; text: gameRow.du.app; color: mgr.pal.txt; font.pixelSize: 12 }
                                            Text { Layout.preferredWidth: 120; text: gameRow.du.saves; color: mgr.pal.txt; font.pixelSize: 12 }
                                        }
                                    }
                                }
                            }
                        }
                        RowLayout { Layout.fillWidth: true; spacing: 8; Controls.CheckBox { id: cbUpgForce; text: "--force" } Controls.CheckBox { id: cbUpgNoCtx; text: "--no-context"; checked: true } Item { Layout.fillWidth: true } Controls.Label { text: "Prune Keep:" } Controls.SpinBox { id: spPrune; from: 0; to: 50; value: mgr.backend.pruneBackupsKeep } }
                        RowLayout {
                            Layout.fillWidth: true; spacing: 6
                            Controls.Button { text: "Upgrade Selected"; onClicked: { if (!mgr.selMgrSlugs.length) { mgr.showMsg("No Selection", "Select game(s) first."); return } const c = ["split-upgrade"].concat(mgr.selMgrSlugs); if (cbUpgForce.checked) c.push("--force"); if (cbUpgNoCtx.checked) c.push("--no-context"); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-upgrade", c) } }
                            Controls.Button { text: "Upgrade All"; onClicked: { const c = ["split-upgrade", "--all"]; if (cbUpgForce.checked) c.push("--force"); if (cbUpgNoCtx.checked) c.push("--no-context"); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-upgrade --all", c) } }
                            Controls.Button { text: "Update AppImage..."; onClicked: { if (mgr.selMgrSlugs.length !== 1) { mgr.showMsg("Select One", "Select one AppImage game."); return } mgr.dlgMode = "appimage"; openFileDlg.nameFilters = ["AppImage (*.AppImage *.appimage)", "All (*)"]; openFileDlg.currentFolder = mgr.backend.homeUrl; openFileDlg.open() } }
                            Controls.Button { text: "Goldberg Archive..."; onClicked: { mgr.dlgMode = "gb_archive"; openFileDlg.nameFilters = ["Archives (*.zip *.7z *.tar.gz *.tgz *.tar.xz *.tar.zst *.tar)", "All (*)"]; openFileDlg.currentFolder = mgr.backend.homeUrl; openFileDlg.open() } }
                            Controls.Button { text: "Goldberg Folder..."; onClicked: { mgr.dlgMode = "gb_dir"; openDirDlg.currentFolder = mgr.backend.homeUrl; openDirDlg.open() } }
                            Item { Layout.fillWidth: true }
                        }
                        RowLayout {
                            Layout.fillWidth: true; spacing: 6
                            Controls.Button { text: "Prune Backups"; onClicked: { const c = ["split-upgrade", "--prune-backups", String(spPrune.value)]; if (cbUpgNoCtx.checked) c.push("--no-context"); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Prune backups", c) } }
                            Controls.Button { text: "Copy --net Cmd"; onClicked: mgr.backend.copyText("split-upgrade --net", "Copied: split-upgrade --net (requires sudo)") }
                            Controls.Button { text: "Refresh Sizes"; onClicked: mgr.backend.refreshManagerData() }
                            Item { Layout.fillWidth: true }
                            Controls.Button { text: "Remove (Keep Saves)"; onClicked: { if (mgr.selMgrSlugs.length !== 1) { mgr.showMsg("Select One", "Select one game."); return } mgr.pendingPathOrSlug = mgr.selMgrSlugs[0]; removeKeepDlg.open() } }
                            Controls.Button { text: "Remove + Delete Saves"; onClicked: { if (mgr.selMgrSlugs.length !== 1) { mgr.showMsg("Select One", "Select one game."); return } mgr.pendingPathOrSlug = mgr.selMgrSlugs[0]; removeDelStep1.open() } }
                        }
                    }
                }

                // 2: Recipes & Modpacks
                Item {
                    ColumnLayout {
                        anchors.fill: parent; anchors.margins: 12; spacing: 8
                        Controls.Label { text: "Portable Recipes & Handlers (split-recipe / split-handler)" }
                        Rectangle {
                            Layout.fillWidth: true; Layout.preferredHeight: 140; radius: 8; color: mgr.pal.bar; border.width: 1; border.color: mgr.pal.border; clip: true
                            ListView {
                                anchors.fill: parent; clip: true; model: mgr.handlersList
                                delegate: Rectangle {
                                    id: hRow
                                    required property int index; required property var modelData
                                    width: ListView.view.width; height: 28
                                    color: mgr.selHandlerRow === index ? mgr.pal.btn : (index % 2 === 1 ? mgr.pal.card : mgr.pal.bar)
                                    MouseArea { anchors.fill: parent; onClicked: mgr.selHandlerRow = hRow.index }
                                    RowLayout { anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8; spacing: 8; Text { Layout.preferredWidth: 190; text: hRow.modelData.name; color: mgr.pal.txt; font.pixelSize: 12 } Text { Layout.preferredWidth: 60; text: hRow.modelData.kind; color: mgr.pal.txt; font.pixelSize: 12 } Text { Layout.preferredWidth: 80; text: hRow.modelData.size_fmt; color: mgr.pal.txt; font.pixelSize: 12 } Text { Layout.fillWidth: true; text: hRow.modelData.path; color: mgr.pal.txt; font.pixelSize: 12; elide: Text.ElideMiddle } }
                                }
                            }
                        }
                        RowLayout {
                            spacing: 5
                            Controls.Button { text: "Import"; onClicked: { mgr.dlgMode = "import_recipe"; openFileDlg.nameFilters = ["Recipes (*.json *.zip)", "All (*)"]; openFileDlg.currentFolder = mgr.backend.homeUrl; openFileDlg.open() } }
                            Controls.Button { text: "Export"; onClicked: { if (mgr.toolSlug()) { saveRecipeDlg.currentFolder = mgr.backend.homeUrl; saveRecipeDlg.open() } } }
                            Controls.Button { text: "New Template"; onClicked: { tplSlugInput.text = mgr.toolSlug(); tplDlg.open() } }
                            Controls.Button { text: "Fetch Index"; onClicked: { idxUrlInput.text = mgr.backend.recipeIndexUrl; fetchIdxDlg.open() } }
                            Controls.Button { text: "Open"; onClicked: { if (mgr.selHandlerRow >= 0 && mgr.selHandlerRow < mgr.handlersList.length) mgr.backend.openPath(mgr.handlersList[mgr.selHandlerRow].path) } }
                            Controls.Button { text: "Folder"; onClicked: mgr.backend.openFolder("handlers") }
                            Controls.Button { text: "Refresh"; onClicked: mgr.backend.refreshManagerData() }
                            Controls.Button { text: "Delete"; onClicked: { if (mgr.selHandlerRow >= 0 && mgr.selHandlerRow < mgr.handlersList.length) delHandlerDlg.open() } }
                        }
                        Controls.Label { text: "Overlay Modpacks & BepInEx Plugins (split-modpack)"; Layout.topMargin: 8 }
                        RowLayout {
                            Layout.fillWidth: true; spacing: 6
                            Controls.Label { text: "Game:" }
                            Controls.ComboBox { id: cbMpSlug; Layout.fillWidth: true; model: mgr.gamesList.map(g => g.name + " (" + g.slug + ")"); onActivated: mgr.refreshPlugins() }
                            Controls.Button { text: "Enable BepInEx"; onClicked: { if (mgr.mpSlug()) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Enable BepInEx", ["split-modpack", "--enable-bepinex", mgr.mpSlug()]) } } }
                            Controls.Button { text: "Install Plugin"; onClicked: { if (mgr.mpSlug()) { mgr.dlgMode = "plugin"; openFileDlg.nameFilters = ["Plugins (*.zip *.dll)", "All (*)"]; openFileDlg.currentFolder = mgr.backend.homeUrl; openFileDlg.open() } } }
                            Controls.Button { text: "EOSLAN ON"; onClicked: { if (mgr.mpSlug()) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("EOSLAN on", ["split-modpack", "--set-eoslan-env", mgr.mpSlug(), "on"]) } } }
                            Controls.Button { text: "EOSLAN OFF"; onClicked: { if (mgr.mpSlug()) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("EOSLAN off", ["split-modpack", "--set-eoslan-env", mgr.mpSlug(), "off"]) } } }
                        }
                        Rectangle {
                            Layout.fillWidth: true; Layout.fillHeight: true; radius: 8; color: mgr.pal.bar; border.width: 1; border.color: mgr.pal.border; clip: true
                            ListView {
                                anchors.fill: parent; clip: true; model: mgr.pluginsList
                                delegate: Rectangle {
                                    id: plRow
                                    required property int index; required property var modelData
                                    width: ListView.view.width; height: 28
                                    color: mgr.selPluginRow === index ? mgr.pal.btn : (index % 2 === 1 ? mgr.pal.card : mgr.pal.bar)
                                    MouseArea { anchors.fill: parent; onClicked: mgr.selPluginRow = plRow.index }
                                    RowLayout { anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8; Text { Layout.fillWidth: true; text: String(plRow.modelData.name || ""); color: mgr.pal.txt; font.pixelSize: 12 } Text { Layout.preferredWidth: 80; text: plRow.modelData.enabled ? "Yes" : "No"; color: plRow.modelData.enabled ? "#4ade80" : "#f87171"; font.pixelSize: 12; font.bold: true } }
                                }
                            }
                        }
                        RowLayout {
                            spacing: 6
                            Controls.Button { text: "Toggle On/Off"; onClicked: { if (mgr.selPluginRow < 0 || !mgr.mpSlug()) return; const it = mgr.pluginsList[mgr.selPluginRow]; mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Toggle plugin", ["split-modpack", "--toggle-plugin", mgr.mpSlug(), it.name, it.enabled ? "off" : "on"]) } }
                            Controls.Button { text: "Remove Plugin"; onClicked: { if (mgr.selPluginRow < 0 || !mgr.mpSlug()) return; const it = mgr.pluginsList[mgr.selPluginRow]; mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Remove plugin", ["split-modpack", "--remove-plugin", mgr.mpSlug(), it.name]) } }
                            Controls.Button { text: "Refresh Plugins"; onClicked: mgr.refreshPlugins() }
                            Item { Layout.fillWidth: true }
                        }
                    }
                }

                // 3: Shortcuts, Stream & Deps
                Controls.ScrollView {
                    contentWidth: availableWidth; clip: true
                    GridLayout {
                        width: parent.width - 32; x: 16; y: 16; columns: 2; columnSpacing: 14; rowSpacing: 12
                        Controls.Label { text: "Target Game:" }
                        Controls.ComboBox { id: cbToolSlug; Layout.fillWidth: true; model: mgr.gamesList.map(g => g.name + " (" + g.slug + ")") }
                        Controls.Label { text: "Steam Shortcut:" }
                        RowLayout {
                            Layout.fillWidth: true; spacing: 6
                            Controls.TextField { id: edScVdf; Layout.fillWidth: true; placeholderText: "Optional shortcuts.vdf (--vdf)" }
                            Controls.Button { text: "Browse..."; onClicked: { mgr.dlgMode = "vdf"; openFileDlg.nameFilters = ["VDF (*.vdf)", "All (*)"]; openFileDlg.currentFolder = mgr.backend.steamDirUrl; openFileDlg.open() } }
                            Controls.CheckBox { id: cbScForce; text: "--force" }
                            Controls.Button { text: "Add/Update"; onClicked: { const sg = mgr.toolSlug(); if (!sg) return; const c = ["split-steam-shortcut", sg]; if (cbScForce.checked) c.push("--force"); if (edScVdf.text.trim()) c.push("--vdf", edScVdf.text.trim()); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Steam shortcut", c) } }
                        }
                        Controls.Label { text: "Remote Play:" }
                        RowLayout {
                            spacing: 6; Controls.Label { text: "Player:" } Controls.SpinBox { id: spStreamSlot; from: 1; to: 4 }
                            Controls.Button { text: "Check Env"; onClicked: { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-remote --check", ["split-remote", "--check"]) } }
                            Controls.Button { text: "Export App JSON"; onClicked: { const sg = mgr.toolSlug(); if (sg) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-remote", ["split-remote", "--export-sunshine", sg, String(spStreamSlot.value)]) } } }
                            Controls.Button { text: "Install to Sunshine"; onClicked: { const sg = mgr.toolSlug(); if (sg) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-remote", ["split-remote", "--install-sunshine", sg, String(spStreamSlot.value)]) } } }
                            Controls.Button { text: "Cleanup Sinks"; onClicked: { const sg = mgr.toolSlug(); if (sg) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-remote --cleanup", ["split-remote", "--cleanup", sg]) } } }
                        }
                        Controls.Label { text: "Dependency Installer:" }
                        RowLayout { Layout.fillWidth: true; spacing: 6; Controls.ComboBox { id: cbDepDest; model: ["goldberg", "bepinex_x64", "bepinex_x86", "tools"] } Controls.TextField { id: edDepUrl; Layout.fillWidth: true; placeholderText: "https://... archive URL" } Controls.TextField { id: edDepSha; Layout.preferredWidth: 200; placeholderText: "Optional SHA256 hex" } }
                        Item {}
                        RowLayout {
                            spacing: 6
                            Controls.Button { text: "Check Deps"; onClicked: { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-deps --check", ["split-deps", "--check"]) } }
                            Controls.Button { text: "Install URL"; onClicked: { const u = edDepUrl.text.trim(); if (!u.toLowerCase().startsWith("https://")) { mgr.showMsg("Invalid URL", "Use an https:// URL."); return } const c = ["split-deps", "--install-archive", "--url", u, "--dest", cbDepDest.currentText]; if (edDepSha.text.trim()) c.push("--sha256", edDepSha.text.trim()); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Install dep (URL)", c) } }
                            Controls.Button { text: "Install File..."; onClicked: { mgr.dlgMode = "dep_file"; openFileDlg.nameFilters = ["Archives (*.zip *.7z *.tar.gz *.tgz *.tar.xz *.tar.zst *.tar)", "All (*)"]; openFileDlg.currentFolder = mgr.backend.homeUrl; openFileDlg.open() } }
                        }
                    }
                }
            }
        }
    }

    Dialogs.FileDialog {
        id: openFileDlg
        onAccepted: {
            const fp = mgr.backend.urlToPath(selectedFile.toString()); if (!fp) return
            if (mgr.dlgMode === "direct_file") { edTarget.text = fp; mgr.selRunner = "" }
            else if (mgr.dlgMode === "appimage") { const c = ["split-upgrade", mgr.selMgrSlugs[0], "--appimage", fp]; if (cbUpgNoCtx.checked) c.push("--no-context"); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Upgrade AppImage", c) }
            else if (mgr.dlgMode === "gb_archive") { const c = ["split-upgrade", "--goldberg", fp, "--all"]; if (cbUpgForce.checked) c.push("--force"); if (cbUpgNoCtx.checked) c.push("--no-context"); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Upgrade Goldberg", c) }
            else if (mgr.dlgMode === "import_recipe") { mgr.pendingPathOrSlug = fp; impSlugInput.text = mgr.toolSlug(); impRecipeDlg.open() }
            else if (mgr.dlgMode === "plugin") { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Install plugin", ["split-modpack", "--install-plugin", mgr.mpSlug(), fp]) }
            else if (mgr.dlgMode === "vdf") edScVdf.text = fp
            else if (mgr.dlgMode === "dep_file") { const c = ["split-deps", "--install-file", fp, "--dest", cbDepDest.currentText]; if (edDepSha.text.trim()) c.push("--sha256", edDepSha.text.trim()); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Install dep (file)", c) }
        }
    }
    Dialogs.FolderDialog {
        id: openDirDlg
        onAccepted: {
            const dp = mgr.backend.urlToPath(selectedFolder.toString()); if (!dp) return
            if (mgr.dlgMode === "add_proton") cbAddProton.editText = dp
            else if (mgr.dlgMode === "gb_dir") { const c = ["split-upgrade", "--goldberg", dp, "--all"]; if (cbUpgForce.checked) c.push("--force"); if (cbUpgNoCtx.checked) c.push("--no-context"); mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Upgrade Goldberg", c) }
        }
    }
    Dialogs.FileDialog {
        id: saveRecipeDlg; fileMode: Dialogs.FileDialog.SaveFile; nameFilters: ["ZIP (*.zip)"]
        onAccepted: { const op = mgr.backend.urlToPath(selectedFile.toString()); if (op && mgr.toolSlug()) { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Export recipe", ["split-recipe", "--export", mgr.toolSlug(), op]) } }
    }
    Controls.Dialog { id: removeKeepDlg; title: "Remove Game"; modal: true; anchors.centerIn: parent; standardButtons: Controls.Dialog.Yes | Controls.Dialog.No; onAccepted: { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-remove: " + mgr.pendingPathOrSlug, ["split-remove", mgr.pendingPathOrSlug, "--keep-saves"]); mgr.selMgrSlugs = [] } Controls.Label { text: "Remove " + mgr.pendingPathOrSlug + "? Saves will be KEPT." } }
    Controls.Dialog { id: removeDelStep1; title: "Delete Saves? (Step 1/2)"; modal: true; anchors.centerIn: parent; standardButtons: Controls.Dialog.Yes | Controls.Dialog.No; onAccepted: removeDelStep2.open(); Controls.Label { text: "Permanently delete overlay saves for " + mgr.pendingPathOrSlug + "?" } }
    Controls.Dialog { id: removeDelStep2; title: "Final Confirm (Step 2/2)"; modal: true; anchors.centerIn: parent; standardButtons: Controls.Dialog.Yes | Controls.Dialog.No; onAccepted: { mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-remove: " + mgr.pendingPathOrSlug, ["split-remove", mgr.pendingPathOrSlug, "--delete-saves", "--yes"]); mgr.selMgrSlugs = [] } Controls.Label { text: "Cannot be undone! Delete ALL saves for " + mgr.pendingPathOrSlug + "?" } }
    Controls.Dialog { id: delHandlerDlg; title: "Delete Handler"; modal: true; anchors.centerIn: parent; standardButtons: Controls.Dialog.Yes | Controls.Dialog.No; onAccepted: { if (mgr.selHandlerRow >= 0 && mgr.selHandlerRow < mgr.handlersList.length) { const e = mgr.backend.deleteHandler(mgr.handlersList[mgr.selHandlerRow].path); if (e) mgr.showMsg("Error", e); mgr.selHandlerRow = -1 } } Controls.Label { text: "Delete selected handler file/folder?" } }
    Controls.Dialog { id: tplDlg; title: "New Handler Template"; modal: true; anchors.centerIn: parent; width: 380; standardButtons: Controls.Dialog.Ok | Controls.Dialog.Cancel; onAccepted: { const e = mgr.backend.createHandlerTemplate(tplSlugInput.text.trim()); if (e) mgr.showMsg("Invalid Slug", e) } Controls.TextField { id: tplSlugInput; width: parent.width; placeholderText: "game-slug" } }
    Controls.Dialog { id: impRecipeDlg; title: "Import Recipe Slug"; modal: true; anchors.centerIn: parent; width: 380; standardButtons: Controls.Dialog.Ok | Controls.Dialog.Cancel; onAccepted: { const sg = impSlugInput.text.trim(); if (!mgr.backend.isValidSlug(sg)) { mgr.showMsg("Invalid Slug", "Enter a valid slug."); return } mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("Import recipe", ["split-recipe", "--import", mgr.pendingPathOrSlug, sg]) } Controls.TextField { id: impSlugInput; width: parent.width; placeholderText: "target-slug" } }
    Controls.Dialog { id: fetchIdxDlg; title: "Fetch Recipe Index"; modal: true; anchors.centerIn: parent; width: 420; standardButtons: Controls.Dialog.Ok | Controls.Dialog.Cancel; onAccepted: { const u = idxUrlInput.text.trim(); if (!u.toLowerCase().startsWith("https://")) { mgr.showMsg("Invalid URL", "Must start with https://"); return } mgr.rootWin.openGuiLog(); mgr.backend.runToolAction("split-recipe --fetch-index", ["split-recipe", "--fetch-index", u]) } Controls.TextField { id: idxUrlInput; width: parent.width; placeholderText: "https://.../index.json" } }
    Controls.Dialog { id: infoDlg; title: mgr.msgTitle; modal: true; anchors.centerIn: parent; width: 420; standardButtons: Controls.Dialog.Ok; Controls.Label { text: mgr.msgBody; wrapMode: Text.WordWrap; width: parent.width } }
}
