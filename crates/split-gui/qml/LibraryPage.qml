pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic as Basic
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import io.splitgames.ui

Item {
    id: lib
    required property var backend
    required property var pal
    required property var rootWin
    required property GameListModel gameModel

    property int selPlayers: 2
    property bool selVert: true
    property bool selForceSplit: false
    property bool selGamescope: true
    property bool selNetns: false
    property bool selDebug: false
    property bool moreOpen: false
    property bool drawerOpen: false
    property string lastSlug: ""
    property string cfgNetBackend: "none"
    property int cfgFps: 0
    property bool cfgNoOverlay: false
    property string cfgGbMode: "none"
    property string cfgEosMode: "none"
    property string scanTitle: ""
    property string scanBody: ""
    property string selDbus: "Default"
    property string selWl: "Default"
    property string selDev: "Default"
    property string selWm: "auto"
    property int selMon: 0
    property bool recipePadActive: false
    property int recipePadRow: 0
    property bool trustDlgOpen: false
    signal clearPickRequested()

    readonly property bool narrowMode: lib.width < 880
    readonly property int inspectorWidth: Math.min(324, Math.max(264, Math.round(lib.width * 0.275)))
    readonly property var monitors: {
        try { const a = JSON.parse(lib.backend.monitorsJson || "[]"); return Array.isArray(a) ? a : [] }
        catch (e) { return [] }
    }
    readonly property int selectedRow: {
        void lib.gameModel.count
        return lib.gameModel.indexOfSlug(lib.backend.selectedSlug)
    }

    GameListModel { id: filteredGamesModel }
    RecipeOptionsModel { id: libRecipeOpts }
    TrustCardModel { id: libTrust }
    TrustDiffModel { id: libTrustDiff }
    function syncFiltered() { filteredGamesModel.syncFromStore() }

    function refreshSelectedMeta(sg) {
        if (!sg) return
        cfgFps = 0; cfgNoOverlay = false; cfgGbMode = "none"; cfgEosMode = "none"; cfgNetBackend = "none"
        try {
            const d = JSON.parse(lib.backend.loadGameJson(sg) || "{}")
            if (d && typeof d === "object") {
                cfgFps = parseInt(d.fps_limit ?? 0) || 0
                cfgNoOverlay = !!d.no_overlay
                cfgGbMode = String(d.goldberg_mode || "none")
                cfgEosMode = String(d.eos_mode || "none")
                cfgNetBackend = String(d.net_backend || "none").toLowerCase()
            }
        } catch (e) { console.warn("refreshSelectedMeta parse error for " + sg + ": " + String(e)) }
    }

    onMonitorsChanged: if (selMon > monitors.length) selMon = 0

    function syncControlsFromSelected(forceReload) {
        const row = lib.selectedRow
        if (row < 0) {
            lastSlug = ""
            cfgFps = 0; cfgNoOverlay = false; cfgGbMode = "none"; cfgEosMode = "none"; cfgNetBackend = "none"
            return
        }
        const sg = lib.gameModel.slugAt(row)
        if (!forceReload && sg === lastSlug) {
            refreshSelectedMeta(sg)
            libRecipeOpts.syncForSlug(sg)
            libTrust.syncForSlug(sg)
            libTrustDiff.syncForSlug(sg)
            return
        }
        lastSlug = sg
        lib.recipePadActive = false
        lib.recipePadRow = 0
        selMon = 0
        selDbus = "Default"
        selWl = "Default"
        selDev = "Default"
        selWm = "auto"
        selDebug = false
        selPlayers = lib.gameModel.playersAt(row) || 2
        selVert = lib.gameModel.vertical2pAt(row)
        selForceSplit = lib.gameModel.singleMonitorSplitAt(row)
        selGamescope = lib.backend.defaultUseGamescope
        selNetns = lib.gameModel.netnsAt(row)

        refreshSelectedMeta(sg)
        lib.backend.loadRecipeOptions(sg)
        lib.backend.loadTrustCard(sg)

        lib.clearPickRequested()
        lib.backend.updatePreview(selPlayers, selVert, selForceSplit)
        const visIdx = filteredGamesModel.indexOfSlug(sg)
        if (visIdx >= 0) grid.positionViewAtIndex(visIdx, GridView.Contain)
    }

    function metaSummary() {
        if (lib.selectedRow < 0) return ""
        const parts = []
        const dt = String(lib.gameModel.detailTextAt(lib.selectedRow))
        parts.push(dt.indexOf("Native") === 0 ? "Native" : "Proton")
        if (cfgGbMode !== "none") parts.push("SteamLan")
        else if (cfgEosMode !== "none") parts.push("EOS Lan")
        parts.push(selPlayers === 1 ? "1P" : ("1-" + Math.max(2, selPlayers) + "P"))
        return parts.join(" · ")
    }

    function handleScanPath(p) {
        if (!p) return
        try {
            const res = JSON.parse(lib.backend.scanGameDir(p) || "{}")
            if (!res.ok || !res.profile || !res.profile.draft) {
                lib.scanTitle = I18n.t("common.error")
                lib.scanBody = String(res.error || "Scan failed.")
            } else {
                const d = res.profile.draft
                const backs = Array.isArray(d.backends) ? d.backends.map(b => b.kind).filter(Boolean).join(", ") : "-"
                lib.scanTitle = I18n.t("common.scan_folder")
                lib.scanBody = "Name: " + String(d.name || "-") + "\nEngine: " + String(d.engine || "unknown") + "\nArch: " + String(d.arch || "unknown") + "\nExe: " + String(d.executable || "-") + "\nBackends: " + (backs || "-")
            }
        } catch (e) { lib.scanTitle = I18n.t("common.error"); lib.scanBody = String(e) }
        scanInfoDlg.open()
    }
    Connections {
        target: lib.backend
        function onNativePicked(tok, fp) { if (tok === "lib_scan") lib.handleScanPath(fp) }
        function onNativePickerFallback(tok) { if (tok === "lib_scan") { scanDlg.currentFolder = lib.backend.homeUrl; scanDlg.open() } }
        function onGameSaved(savedSlug) {
            if (savedSlug === lib.backend.selectedSlug) lib.syncControlsFromSelected(true)
        }
        function onRecipeOptionsModelUpdated(updatedSlug) {
            if (!updatedSlug || updatedSlug === lib.backend.selectedSlug) {
                libRecipeOpts.syncForSlug(lib.backend.selectedSlug)
                if (lib.recipePadRow >= libRecipeOpts.count) lib.recipePadRow = Math.max(0, libRecipeOpts.count - 1)
                if (libRecipeOpts.count === 0) lib.recipePadActive = false
            }
        }
        function onTrustCardModelUpdated(updatedSlug) {
            if (!updatedSlug || updatedSlug === lib.backend.selectedSlug) {
                const sg = lib.backend.selectedSlug
                libTrust.syncForSlug(sg)
                libTrustDiff.syncForSlug(sg)
                if (libTrust.needsApproval && !lib.trustDlgOpen) {
                    lib.trustDlgOpen = true
                    trustUpdateDlg.open()
                }
            }
        }
    }
    function doLaunch() {
        if (lib.selectedRow < 0) return
        lib.backend.launchSelected(
            selPlayers, selVert, selForceSplit, selGamescope, selNetns,
            lib.selDbus, lib.selWl, lib.selDev, lib.selWm,
            lib.selMon - 1
        )
    }

    function handlePadNav(act) {
        if (scanInfoDlg.opened) {
            if (act === "confirm" || act === "back") scanInfoDlg.close()
            return true
        }
        if (searchEdit.activeFocus) {
            if (act === "back") searchEdit.focus = false
            return true
        }
        if (act === "players_inc") { selPlayers = Math.min(4, selPlayers + 1); lib.backend.updatePreview(selPlayers, selVert, selForceSplit); return true }
        if (act === "players_dec") { selPlayers = Math.max(1, selPlayers - 1); lib.backend.updatePreview(selPlayers, selVert, selForceSplit); return true }
        if (act === "layout" && selPlayers === 2) { selVert = !selVert; lib.backend.updatePreview(selPlayers, selVert, selForceSplit); return true }
        if (act === "swap" && selPlayers >= 2) { lib.backend.swapPreviewPads(0, 1, selPlayers, selVert, selForceSplit); return true }
        if (act === "options") { lib.rootWin.openEditorForSelected(); return true }
        if (lib.recipePadActive && libRecipeOpts.count > 0) {
            const cnt = libRecipeOpts.count
            if (act === "back") { lib.recipePadActive = false; return true }
            if (act === "up") { lib.recipePadRow = (lib.recipePadRow + cnt - 1) % cnt; return true }
            if (act === "down") { lib.recipePadRow = (lib.recipePadRow + 1) % cnt; return true }
            if (act === "left") {
                lib.backend.stepRecipeOption(lib.backend.selectedSlug, libRecipeOpts.idAt(lib.recipePadRow), -1)
                return true
            }
            if (act === "right" || act === "confirm") {
                lib.backend.stepRecipeOption(lib.backend.selectedSlug, libRecipeOpts.idAt(lib.recipePadRow), 1)
                return true
            }
        }
        if (act === "back") {
            if (lib.drawerOpen) { lib.drawerOpen = false; return true }
            if (lib.moreOpen) { lib.moreOpen = false; return true }
            if (searchEdit.text.length > 0) { searchEdit.text = ""; return true }
            return false
        }

        const n = filteredGamesModel.count
        if (n === 0) return false
        const cols = Math.max(1, gridArea.cols)
        const cur = filteredGamesModel.indexOfSlug(lib.backend.selectedSlug)
        const curIdx = cur >= 0 ? cur : 0
        let nextIdx = curIdx
        if (act === "right") { nextIdx = (curIdx + 1) % n; lib.backend.selectGame(filteredGamesModel.slugAt(nextIdx)) }
        else if (act === "left") { nextIdx = (curIdx - 1 + n) % n; lib.backend.selectGame(filteredGamesModel.slugAt(nextIdx)) }
        else if (act === "down") {
            nextIdx = (curIdx + cols < n) ? (curIdx + cols) : curIdx
            if (nextIdx !== curIdx) lib.backend.selectGame(filteredGamesModel.slugAt(nextIdx))
        }
        else if (act === "up") {
            nextIdx = (curIdx - cols >= 0) ? (curIdx - cols) : curIdx
            if (nextIdx !== curIdx) lib.backend.selectGame(filteredGamesModel.slugAt(nextIdx))
        }
        else if (act === "confirm") doLaunch()
        grid.positionViewAtIndex(nextIdx, GridView.Contain)
        return true
    }

    onSelectedRowChanged: syncControlsFromSelected(false)
    onVisibleChanged: if (visible && lib.selectedRow >= 0) refreshSelectedMeta(lib.gameModel.slugAt(lib.selectedRow))
    Component.onCompleted: syncControlsFromSelected(true)

    RowLayout {
        anchors.fill: parent
        spacing: 0

        // LEFT: Header + Responsive Poster Grid
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            // Top header bar
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: 62
                color: "transparent"

                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 22
                    anchors.rightMargin: 22
                    spacing: 12

                    Text {
                        text: I18n.t("lib.title")
                        color: Theme.text
                        font.pixelSize: Theme.fontXl
                        font.weight: Font.DemiBold
                        elide: Text.ElideRight
                    }

                    Item { Layout.fillWidth: true }

                    // Search field with icon
                    Item {
                        Layout.preferredWidth: Math.min(280, Math.max(140, lib.width * 0.24))
                        Layout.preferredHeight: 36

                        SgTextField {
                            id: searchEdit
                            anchors.fill: parent
                            leftPadding: 34
                            placeholderText: I18n.t("common.search_games"); tipText: I18n.tr("Filter games by name or slug.", "İsim veya slug ile oyun ara.")
                            onTextChanged: filteredGamesModel.setFilter(text)
                        }
                        SgIcon {
                            anchors.left: parent.left
                            anchors.leftMargin: 11
                            anchors.verticalCenter: parent.verticalCenter
                            name: "search"
                            size: 15
                            strokeColor: Theme.textSubtle
                        }
                    }

                    SgButton {
                        text: lib.width >= 760 ? I18n.t("common.scan_folder") : ""
                        iconName: "scan"
                        tipText: I18n.t("common.scan_folder")
                        onClicked: lib.backend.pickNative("lib_scan", "dir", I18n.t("common.scan_folder"), lib.backend.homeUrl, "")
                    }

                    SgButton {
                        text: lib.width >= 940 ? I18n.tr("Add Game", "Oyun Ekle") : ""
                        variant: "ghost"
                        tipText: I18n.t("nav.manage")
                        onClicked: lib.rootWin.switchPage(2)
                    }

                    SgButton {
                        visible: lib.narrowMode && lib.selectedRow >= 0
                        iconName: "info"
                        checked: lib.drawerOpen
                        tipText: I18n.t("lib.layout")
                        onClicked: lib.drawerOpen = !lib.drawerOpen
                    }
                }

                Rectangle {
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                    height: 1
                    color: Theme.border
                }
            }

            // Grid area
            Item {
                id: gridArea
                Layout.fillWidth: true
                Layout.fillHeight: true

                readonly property int pad: 22
                readonly property int gap: 16
                readonly property real availW: Math.max(240, width - pad * 2)
                readonly property int maxCols: Math.max(2, Math.floor((availW + gap) / (168 + gap)))
                readonly property int cols: Math.max(2, Math.min(maxCols, Math.floor((availW + gap) / (196 + gap))))
                readonly property real cardW: Math.min(212, Math.max(156, Math.floor((availW - gap * (cols - 1)) / cols)))
                readonly property real cardH: Math.round(cardW * 1.38) + 26

                GridView {
                    id: grid
                    anchors.fill: parent
                    anchors.leftMargin: parent.pad
                    anchors.topMargin: parent.pad
                    anchors.bottomMargin: parent.pad
                    anchors.rightMargin: parent.pad - parent.gap
                    clip: true
                    cellWidth: parent.cardW + parent.gap
                    cellHeight: parent.cardH + parent.gap
                    model: filteredGamesModel
                    Basic.ScrollBar.vertical: Basic.ScrollBar { policy: Basic.ScrollBar.AsNeeded }
                    boundsBehavior: Flickable.StopAtBounds

                    delegate: Item {
                        id: slot
                        required property string slug
                        required property string gameName
                        required property bool isNative
                        required property bool netns
                        required property bool hasGb
                        required property bool hasEos
                        required property bool running
                        required property int pids
                        required property string artUrl
                        required property string artKind
                        width: grid.cellWidth
                        height: grid.cellHeight

                        GameCard {
                            width: Math.max(100, grid.cellWidth - 16)
                            height: Math.max(140, grid.cellHeight - 16)
                            anchors.top: parent.top
                            anchors.left: parent.left
                            slug: slot.slug
                            gameName: slot.gameName
                            isNative: slot.isNative
                            hasNetns: slot.netns
                            hasGb: slot.hasGb
                            hasEos: slot.hasEos
                            running: slot.running
                            pids: slot.pids
                            artUrl: slot.artUrl
                            artKind: slot.artKind
                            selected: lib.backend.selectedSlug === slot.slug
                            padFocused: lib.rootWin.navEnabled && lib.backend.selectedSlug === slot.slug
                            onClicked: (sg) => {
                                lib.backend.selectGame(sg)
                                if (lib.narrowMode) lib.drawerOpen = true
                            }
                        }
                    }
                }

                // Empty library state
                Column {
                    anchors.centerIn: parent
                    spacing: 12
                    visible: filteredGamesModel.count === 0
                    SgIcon { anchors.horizontalCenter: parent.horizontalCenter; name: "library"; size: 36; strokeColor: Theme.textSubtle }
                    Text {
                        anchors.horizontalCenter: parent.horizontalCenter
                        text: I18n.t("lib.empty")
                        color: Theme.textMuted
                        font.pixelSize: Theme.fontMd
                        wrapMode: Text.WordWrap
                        horizontalAlignment: Text.AlignHCenter
                        width: Math.min(340, lib.width - 64)
                    }
                }

                // Subtle gamepad hint strip when enabled
                Rectangle {
                    visible: lib.rootWin.navEnabled
                    anchors.bottom: parent.bottom
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.margins: 14
                    height: 30
                    radius: Theme.radiusMd
                    color: Theme.elevated
                    border.width: 1
                    border.color: Theme.border
                    Text {
                        anchors.fill: parent
                        anchors.leftMargin: 12
                        anchors.rightMargin: 12
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        color: Theme.accent
                        font.pixelSize: Theme.fontXs
                        text: (lib.backend.anySessionRunning || !lib.rootWin.active)
                              ? I18n.t("lib.pad_nav_paused")
                              : I18n.formatPadHint(lib.backend)
                    }
                }
            }
        }

        // RIGHT: Calm Inspector Panel (side-by-side when wide, overlay drawer when narrow)
        Rectangle {
            id: inspector
            visible: !lib.narrowMode
            Layout.preferredWidth: lib.inspectorWidth
            Layout.fillHeight: true
            color: lib.rootWin.hasWallpaper ? Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.70) : Theme.surface

            Rectangle {
                anchors.left: parent.left
                anchors.top: parent.top
                anchors.bottom: parent.bottom
                width: 1
                color: Theme.border
            }

            Loader {
                anchors.fill: parent
                active: !lib.narrowMode
                sourceComponent: inspectorBody
            }
        }
    }

    // Narrow-window slide-over drawer
    Rectangle {
        anchors.fill: parent
        visible: lib.narrowMode && lib.drawerOpen
        color: Theme.scrim
        MouseArea { anchors.fill: parent; onClicked: lib.drawerOpen = false }
    }
    Rectangle {
        visible: lib.narrowMode && lib.drawerOpen
        anchors.top: parent.top
        anchors.bottom: parent.bottom
        anchors.right: parent.right
        width: Math.min(320, lib.width - 28)
        color: Theme.surface
        border.width: 1
        border.color: Theme.border

        Loader {
            anchors.fill: parent
            active: lib.narrowMode && lib.drawerOpen
            sourceComponent: inspectorBody
        }
    }

    Component {
        id: inspectorBody

        ColumnLayout {
            spacing: 0

            Basic.ScrollView {
                id: librarypageScroll1
                Layout.fillWidth: true
                Layout.fillHeight: true
                contentWidth: availableWidth
                clip: true
                Basic.ScrollBar.vertical.policy: Basic.ScrollBar.AsNeeded; Basic.ScrollBar.horizontal.policy: Basic.ScrollBar.AlwaysOff
                Binding { target: librarypageScroll1.contentItem; property: "boundsBehavior"; value: Flickable.StopAtBounds; when: librarypageScroll1.contentItem !== null && librarypageScroll1.contentItem.hasOwnProperty("boundsBehavior") }

                ColumnLayout {
                    width: parent.width - 36
                    x: 18
                    y: 18
                    spacing: 16

                    // Game mini header
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 12

                        Rectangle {
                            Layout.preferredWidth: 50
                            Layout.preferredHeight: 62
                            radius: Theme.radiusMd
                            color: Theme.elevated
                            border.width: 1
                            border.color: Theme.border
                            clip: true

                            SgIcon {
                                anchors.centerIn: parent
                                name: "gamepad"
                                size: 22
                                strokeColor: Theme.accent
                                visible: miniImg.status !== Image.Ready
                            }
                            Image {
                                id: miniImg
                                anchors.fill: parent
                                source: {
                                    void lib.gameModel.count
                                    const u = lib.selectedRow >= 0 ? String(lib.gameModel.artUrlAt(lib.selectedRow)) : ""
                                    return u.length > 0 ? Qt.url(u) : Qt.url("")
                                }
                                sourceSize: Qt.size(Math.ceil(50 * Screen.devicePixelRatio), Math.ceil(62 * Screen.devicePixelRatio))
                                asynchronous: true
                                smooth: true
                                mipmap: false
                                visible: status === Image.Ready
                                fillMode: Image.PreserveAspectCrop
                            }
                        }

                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 3

                            Text {
                                Layout.fillWidth: true
                                text: {
                                    void lib.gameModel.count
                                    return lib.selectedRow >= 0 ? String(lib.gameModel.nameAt(lib.selectedRow)).toUpperCase() : I18n.t("lib.select_game")
                                }
                                color: Theme.text
                                font.pixelSize: Theme.fontLg
                                font.weight: Font.DemiBold
                                wrapMode: Text.WordWrap
                                maximumLineCount: 2
                                elide: Text.ElideRight
                            }

                            Text {
                                Layout.fillWidth: true
                                text: lib.selectedRow >= 0 ? lib.metaSummary() : ""
                                color: Theme.textMuted
                                font.pixelSize: Theme.fontSm
                                elide: Text.ElideRight
                            }

                            RowLayout {
                                visible: lib.backend.selectedRunning
                                spacing: 5
                                Rectangle { Layout.preferredWidth: 7; Layout.preferredHeight: 7; radius: 4; color: Theme.ok }
                                Text { text: lib.backend.selectedStateText; color: Theme.ok; font.pixelSize: Theme.fontXs; elide: Text.ElideRight }
                            }
                        }

                        SgButton {
                            visible: lib.narrowMode
                            variant: "ghost"
                            iconName: "close"
                            onClicked: lib.drawerOpen = false
                        }
                    }

                    Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }

                    // Layout section
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        RowLayout {
                            Layout.fillWidth: true
                            Text { text: I18n.t("lib.layout"); color: Theme.textMuted; font.pixelSize: Theme.fontSm; font.weight: Font.Medium }
                            Item { Layout.fillWidth: true }
                            Row {
                                spacing: 4
                                Repeater {
                                    model: [1, 2, 3, 4]
                                    delegate: SgButton {
                                        required property int modelData
                                        implicitHeight: 24
                                        leftPadding: 7
                                        rightPadding: 7
                                        text: modelData + "P"
                                        tipText: I18n.tr("Launch " + modelData + " player instance(s).", modelData + " oyunculu oturum başlat.")
                                        variant: lib.selPlayers === modelData ? "secondary" : "ghost"
                                        checked: lib.selPlayers === modelData
                                        onClicked: {
                                            lib.selPlayers = modelData
                                            lib.backend.updatePreview(lib.selPlayers, lib.selVert, lib.selForceSplit)
                                        }
                                    }
                                }
                            }
                        }

                        Connections { target: lib; function onClearPickRequested() { layoutPreview.clearPick() } }
                        LayoutPreview {
                            id: layoutPreview
                            Layout.fillWidth: true
                            Layout.preferredHeight: 132
                            slotsJson: lib.backend.previewSlotsJson
                            monLabel: lib.backend.previewMonLabel
                            onPairSwapRequested: (a, b) => lib.backend.swapPreviewPads(a, b, lib.selPlayers, lib.selVert, lib.selForceSplit)
                        }

                        RowLayout {
                            visible: lib.selPlayers === 2
                            Layout.fillWidth: true
                            spacing: 6
                            SgButton {
                                Layout.fillWidth: true; implicitHeight: 28
                                text: I18n.t("lib.side_by_side")
                                checked: lib.selVert
                                tipText: I18n.helpBody("vertical_2p")
                                onClicked: { lib.selVert = true; lib.backend.updatePreview(lib.selPlayers, lib.selVert, lib.selForceSplit) }
                            }
                            SgButton {
                                Layout.fillWidth: true; implicitHeight: 28
                                text: I18n.t("lib.top_bottom")
                                checked: !lib.selVert
                                tipText: I18n.helpBody("vertical_2p")
                                onClicked: { lib.selVert = false; lib.backend.updatePreview(lib.selPlayers, lib.selVert, lib.selForceSplit) }
                            }
                        }
                    }

                    Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }

                    // Clean key-value summary rows (click Network to toggle)
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 0

                        // Network row
                        Item {
                            Layout.fillWidth: true
                            Layout.preferredHeight: 36
                            RowLayout {
                                anchors.fill: parent
                                Text { text: I18n.t("lib.network"); color: Theme.textMuted; font.pixelSize: Theme.fontMd }
                                Item { Layout.fillWidth: true }
                                Text {
                                    text: lib.selNetns ? I18n.t("lib.network_netns") : (lib.cfgNetBackend === "none" ? I18n.t("lib.network_host") : I18n.t("lib.network_userspace"))
                                    color: lib.selNetns ? Theme.accent : Theme.text
                                    font.pixelSize: Theme.fontMd
                                    font.weight: Font.Medium
                                }
                            }
                            MouseArea {
                                id: netMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: lib.selNetns = !lib.selNetns
                            }
                            SgToolTip { visible: netMa.containsMouse; text: I18n.helpBody("netns") }
                        }
                        Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }

                        // Save row
                        Item {
                            Layout.fillWidth: true
                            Layout.preferredHeight: 36
                            RowLayout {
                                anchors.fill: parent
                                Text { text: I18n.t("lib.save_mode"); color: Theme.textMuted; font.pixelSize: Theme.fontMd }
                                Item { Layout.fillWidth: true }
                                Text {
                                    text: lib.cfgNoOverlay ? I18n.t("lib.save_shared") : I18n.t("lib.save_isolate")
                                    color: Theme.text
                                    font.pixelSize: Theme.fontMd
                                    font.weight: Font.Medium
                                }
                            }
                            MouseArea { id: saveMa; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.NoButton }
                            SgToolTip { visible: saveMa.containsMouse; text: I18n.helpBody("no_overlay") }
                        }
                        Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }

                        // FPS Limit row
                        Item {
                            Layout.fillWidth: true
                            Layout.preferredHeight: 36
                            RowLayout {
                                anchors.fill: parent
                                Text { text: I18n.t("lib.fps_limit"); color: Theme.textMuted; font.pixelSize: Theme.fontMd }
                                Item { Layout.fillWidth: true }
                                Text {
                                    text: lib.cfgFps > 0 ? String(lib.cfgFps) : I18n.t("lib.fps_unlimited")
                                    color: Theme.text
                                    font.pixelSize: Theme.fontMd
                                    font.weight: Font.Medium
                                }
                            }
                            MouseArea { id: fpsMa; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.NoButton }
                            SgToolTip { visible: fpsMa.containsMouse; text: I18n.helpBody("fps_limit") }
                        }
                    }

                    // Dynamic Recipe v2 [[options]] section (shown only when recipe declares options)
                    RecipeOptionsSection {
                        backend: lib.backend
                        slug: lib.backend.selectedSlug
                        optionsModel: libRecipeOpts
                        compact: true
                        padActive: lib.recipePadActive
                        padRow: lib.recipePadRow
                        onPadToggleRequested: {
                            lib.recipePadActive = !lib.recipePadActive
                            lib.recipePadRow = 0
                        }
                        onPadRowSelected: (r) => {
                            lib.recipePadRow = r
                        }
                    }

                    // Trust card: tier badge, trust chip, pending permission diff (compact).
                    TrustCard {
                        backend: lib.backend
                        rootWin: lib.rootWin
                        slug: lib.backend.selectedSlug
                        trustModel: libTrust
                        compact: true
                        onReviewRequested: {
                            lib.trustDlgOpen = true
                            trustUpdateDlg.open()
                        }
                    }

                    // Collapsible Advanced Overrides (keeps mockup razor clean!)
                    SgButton {
                        Layout.fillWidth: true
                        variant: "ghost"
                        implicitHeight: 30
                        iconName: lib.moreOpen ? "chevronUp" : "chevronDown"
                        text: lib.moreOpen ? I18n.t("common.less_options") : I18n.t("common.more_options")
                        onClicked: lib.moreOpen = !lib.moreOpen
                    }

                    ColumnLayout {
                        visible: lib.moreOpen
                        Layout.fillWidth: true
                        spacing: 8

                        SgCheck { text: I18n.t("lib.gamescope"); checked: lib.selGamescope; tipText: I18n.helpBody("use_gamescope"); onToggled: lib.selGamescope = checked }
                        SgCheck { text: I18n.t("lib.force_split"); checked: lib.selForceSplit; enabled: lib.monitors.length >= 2; tipText: I18n.helpBody("single_monitor_split"); onToggled: { lib.selForceSplit = checked; lib.backend.updatePreview(lib.selPlayers, lib.selVert, lib.selForceSplit) } }
                        SgCheck { text: I18n.t("lib.debug_env"); checked: lib.selDebug; tipText: I18n.helpBody("debug_env"); onToggled: lib.selDebug = checked }

                        GridLayout {
                            Layout.fillWidth: true
                            columns: 2
                            columnSpacing: 10
                            rowSpacing: 8

                            RowLayout { Layout.preferredWidth: 96; spacing: 5; Text { text: "D-Bus"; font.pixelSize: Theme.fontSm; color: Theme.textMuted; Layout.fillWidth: true; elide: Text.ElideRight } SgInfoTip { tipText: I18n.helpBody("isolate_dbus") } }
                            SgComboBox { id: cbDbus; Layout.fillWidth: true; implicitHeight: 30; model: ["Default", "On", "Off"]; currentIndex: model.indexOf(lib.selDbus); onActivated: lib.selDbus = currentText; tipText: I18n.helpBody("isolate_dbus") }

                            RowLayout { Layout.preferredWidth: 96; spacing: 5; Text { text: "Wayland"; font.pixelSize: Theme.fontSm; color: Theme.textMuted; Layout.fillWidth: true; elide: Text.ElideRight } SgInfoTip { tipText: I18n.helpBody("expose_wayland") } }
                            SgComboBox { id: cbWl; Layout.fillWidth: true; implicitHeight: 30; model: ["Default", "On", "Off"]; currentIndex: model.indexOf(lib.selWl); onActivated: lib.selWl = currentText; tipText: I18n.helpBody("expose_wayland") }

                            RowLayout { Layout.preferredWidth: 96; spacing: 5; Text { text: "/dev"; font.pixelSize: Theme.fontSm; color: Theme.textMuted; Layout.fillWidth: true; elide: Text.ElideRight } SgInfoTip { tipText: I18n.helpBody("isolate_dev") } }
                            SgComboBox { id: cbDev; Layout.fillWidth: true; implicitHeight: 30; model: ["Default", "On", "Off"]; currentIndex: model.indexOf(lib.selDev); onActivated: lib.selDev = currentText; tipText: I18n.helpBody("isolate_dev") }

                            RowLayout { Layout.preferredWidth: 96; spacing: 5; Text { text: "WM"; font.pixelSize: Theme.fontSm; color: Theme.textMuted; Layout.fillWidth: true; elide: Text.ElideRight } SgInfoTip { tipText: I18n.helpBody("wm_backend") } }
                            SgComboBox { id: cbWm; Layout.fillWidth: true; implicitHeight: 30; model: ["auto", "kwin", "hyprland", "niri"]; currentIndex: model.indexOf(lib.selWm); onActivated: lib.selWm = currentText; tipText: I18n.helpBody("wm_backend") }

                            RowLayout { Layout.preferredWidth: 96; spacing: 5; Text { text: I18n.tr("Monitor", "Monitör"); font.pixelSize: Theme.fontSm; color: Theme.textMuted; Layout.fillWidth: true; elide: Text.ElideRight } SgInfoTip { tipText: I18n.tr("Override which display hosts the split session.", "Oturumun hangi monitörde açılacağını geçici olarak seçer.") } }
                            SgComboBox {
                                id: cbMon
                                Layout.fillWidth: true; implicitHeight: 30
                                currentIndex: lib.selMon
                                onActivated: (i) => { lib.selMon = i }
                                tipText: I18n.tr("Override target monitor for this launch.", "Bu başlatma için hedef monitörü seçer.")
                                model: {
                                    const arr = [I18n.t("common.auto")]
                                    for (let i = 0; i < lib.monitors.length; i++) arr.push("Mon " + i)
                                    return arr
                                }
                            }
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6
                            SgButton { Layout.fillWidth: true; implicitHeight: 28; text: "P1↔P2"; tipText: I18n.tr("Swap Player 1 and Player 2 controller slots for this launch.", "Bu başlatma için P1 ve P2 kontrolcü yuvalarını değiştir."); onClicked: lib.backend.swapPreviewPads(0, 1, lib.selPlayers, lib.selVert, lib.selForceSplit) }
                            SgButton { Layout.fillWidth: true; implicitHeight: 28; text: I18n.t("common.reset"); tipText: I18n.tr("Restore default controller order.", "Varsayılan kontrolcü sırasına dön."); onClicked: { lib.clearPickRequested(); lib.backend.resetLaunchPads(lib.selPlayers, lib.selVert, lib.selForceSplit) } }
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6
                            SgButton { Layout.fillWidth: true; implicitHeight: 28; text: I18n.t("lib.saves"); tipText: I18n.tr("Open isolated game saves folder.", "İzole oyun kayıtları klasörünü aç."); onClicked: lib.backend.openFolder("saves") }
                            SgButton { Layout.fillWidth: true; implicitHeight: 28; text: I18n.t("lib.overlay"); tipText: I18n.tr("Open fuse-overlayfs game overlay folder.", "Oyun katman (overlay) klasörünü aç."); onClicked: lib.backend.openFolder("overlay") }
                            SgButton { Layout.fillWidth: true; implicitHeight: 28; text: I18n.t("nav.logs"); tipText: I18n.tr("Open launch logs for this game.", "Bu oyunun başlatma kayıtlarını aç."); onClicked: lib.rootWin.openGameLogs() }
                        }
                    }

                    Item { Layout.preferredHeight: 8 }
                }
            }

            // Bottom pinned Launch + Settings button (matches mockup!)
            Rectangle {
                Layout.fillWidth: true
                Layout.preferredHeight: lib.backend.selectedRunning || lib.backend.anySessionRunning ? 108 : 70
                color: "transparent"

                Rectangle { anchors.top: parent.top; anchors.left: parent.left; anchors.right: parent.right; height: 1; color: Theme.border }

                ColumnLayout {
                    anchors.fill: parent
                    anchors.margins: 16
                    spacing: 8

                    RowLayout {
                        visible: lib.backend.selectedRunning || lib.backend.anySessionRunning
                        Layout.fillWidth: true
                        spacing: 8
                        SgButton {
                            Layout.fillWidth: true
                            implicitHeight: 32
                            variant: "danger"
                            iconName: "stop"
                            text: I18n.t("lib.stop")
                            enabled: lib.backend.selectedRunning
                            tipText: lib.backend.scStop + " " + I18n.t("lib.stop")
                            onClicked: lib.backend.stopSelected(lib.selDebug)
                        }
                        SgButton {
                            Layout.fillWidth: true
                            implicitHeight: 32
                            iconName: "swap"
                            text: I18n.t("lib.swap")
                            enabled: lib.backend.anySessionRunning
                            tipText: lib.backend.scSwap + " " + I18n.t("lib.swap")
                            onClicked: lib.backend.swapLiveScreens()
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8
                        SgButton {
                            Layout.fillWidth: true
                            implicitHeight: 40
                            variant: "primary"
                            text: I18n.t("lib.launch")
                            enabled: lib.selectedRow >= 0
                            tipText: lib.backend.scLaunch + " " + I18n.t("lib.launch")
                            onClicked: lib.doLaunch()
                        }
                        SgButton {
                            Layout.preferredWidth: 40
                            Layout.preferredHeight: 40
                            leftPadding: 0
                            rightPadding: 0
                            topPadding: 0
                            bottomPadding: 0
                            iconName: "settings"
                            enabled: lib.selectedRow >= 0
                            tipText: I18n.t("lib.game_settings")
                            onClicked: lib.rootWin.openEditorForSelected()
                        }
                    }
                }
            }
        }
    }

    Dialogs.FolderDialog {
        id: scanDlg
        onAccepted: {
            const p = lib.backend.urlToPath(selectedFolder.toString())
            if (!p) return
            try {
                const res = JSON.parse(lib.backend.scanGameDir(p) || "{}")
                if (!res.ok || !res.profile || !res.profile.draft) {
                    lib.scanTitle = I18n.t("common.error")
                    lib.scanBody = String(res.error || "Scan failed.")
                } else {
                    const d = res.profile.draft
                    const backs = Array.isArray(d.backends) ? d.backends.map(b => b.kind).filter(Boolean).join(", ") : "-"
                    lib.scanTitle = I18n.t("common.scan_folder")
                    lib.scanBody = "Name: " + String(d.name || "-")
                        + "\nEngine: " + String(d.engine || "unknown")
                        + "\nArch: " + String(d.arch || "unknown")
                        + "\nExe: " + String(d.executable || "-")
                        + "\nBackends: " + (backs || "-")
                }
            } catch (e) {
                lib.scanTitle = I18n.t("common.error")
                lib.scanBody = String(e)
            }
            scanInfoDlg.open()
        }
    }

    Basic.Dialog {
        id: scanInfoDlg
        title: lib.scanTitle
        modal: true
        anchors.centerIn: parent
        width: Math.min(440, lib.width - 40)
        standardButtons: Basic.Dialog.Ok
        contentItem: Text {
            text: lib.scanBody
            color: Theme.text
            font.pixelSize: Theme.fontMd
            wrapMode: Text.WordWrap
        }
        background: Rectangle {
            color: Theme.elevated
            border.width: 1
            border.color: Theme.borderStrong
            radius: Theme.radiusLg
        }
    }

    TrustUpdateDialog {
        id: trustUpdateDlg
        backend: lib.backend
        diffModel: libTrustDiff
        slug: lib.backend.selectedSlug
        onClosed: lib.trustDlgOpen = false
    }
}
