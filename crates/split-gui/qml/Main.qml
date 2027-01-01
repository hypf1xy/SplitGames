pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic as Basic
import QtQuick.Layouts
import QtQuick.Window
import io.splitgames.ui

Window {
    id: root
    title: "SplitGames"
    flags: Qt.Window | Qt.FramelessWindowHint
    readonly property bool windowedFlag: Qt.application.arguments.indexOf("--windowed") >= 0
    readonly property bool fullscreenFlag: Qt.application.arguments.indexOf("--gamepad") >= 0 || Qt.application.arguments.indexOf("--fullscreen") >= 0
    readonly property bool navEnabled: root.fullscreenFlag || appBackend.padNav
    readonly property bool bigPictureActive: root.visibility === Window.FullScreen
    readonly property bool capturingShortcut: root.pageIndex === 5 && settingsPage.capturingShortcut

    width: 1240
    height: 780
    minimumWidth: 760
    minimumHeight: 520
    visible: true
    color: Theme.bg
    palette.window: Theme.bg
    palette.windowText: Theme.text
    palette.base: Theme.elevated
    palette.alternateBase: Theme.surface
    palette.text: Theme.text
    palette.button: Theme.elevated
    palette.buttonText: Theme.text
    palette.highlight: Theme.accentSoft
    palette.highlightedText: Theme.text
    palette.placeholderText: Theme.textSubtle

    property int pageIndex: 0
    property int pendingPageIndex: -1
    property bool quitting: false
    property bool trayNotified: false
    property bool restoreDone: false
    property bool sleeping: false
    property bool sleepPendingSession: false
    property bool bpExitOpen: false
    property int bpExitChoice: 0
    property bool trustQrOpen: false
    property string trustQrSlug: ""
    // Normalized JS values from the Big Picture trust card model (QString qproperties).
    readonly property string bpTier: String(bpTrustCard.tier || "")
    readonly property string bpTrust: String(bpTrustCard.trust || "")
    readonly property string bpName: String(bpTrustCard.name || "")
    readonly property string bpVersion: String(bpTrustCard.version || "")
    readonly property string bpQrUri: String(bpTrustCard.qrUri || "")
    readonly property string bpMatrixJson: String(bpTrustCard.qrMatrixJson || "")
    readonly property string bpSha256: String(bpTrustCard.sha256 || "")
    readonly property bool bpNeedsApproval: bpTrustCard.needsApproval
    readonly property string wpMode: String(appBackend.wallpaperMode || "builtin")
    readonly property bool hasWallpaper: (wpMode === "builtin") || (wpMode === "custom" && bgWallpaper.status === Image.Ready)
    property int lastNormalW: 1240
    property int lastNormalH: 780
    property string lastWindowMode: "normal"

    SplitApp { id: appBackend }
    GameListModel { id: sharedGameModel }
    PadListModel { id: sharedPadModel }
    ProfileListModel { id: sharedProfileModel }
    TrustCardModel { id: bpTrustCard }
    TrustDiffModel { id: bpTrustDiff }

    // Legacy alias object so not-yet-rewritten subpages inherit the new palette immediately.
    readonly property var pal: ({
        bg: String(Theme.bg), bar: String(Theme.surface), side: String(Theme.surface),
        card: String(Theme.elevated), hover: String(Theme.hover), border: String(Theme.border),
        accent: String(Theme.accent), btn: String(Theme.accentSoft),
        txt: String(Theme.text), sub: String(Theme.textMuted)
    })

    readonly property bool sysHasIssue: (appBackend.netState !== "active" && appBackend.netState !== "unknown")
        || (appBackend.relayState !== "active" && appBackend.relayState !== "unknown")

    readonly property string footerPadSummary: {
        const lines = String(appBackend.padMapText || "").split("\n").filter(Boolean)
        if (lines.length === 0 || (lines.length === 1 && lines[0] === "-")) {
            return I18n.t("lib.no_pads")
        }
        const out = []
        for (let i = 0; i < Math.min(2, lines.length); i++) {
            const ln = lines[i]
            const tag = "P" + (i + 1) + ": "
            const mid = ln.indexOf("·")
            if (mid >= 0) {
                const name = ln.substring(mid + 1).trim()
                out.push(tag + (name || I18n.t("lib.keyboard")))
            } else if (ln.indexOf("unassigned") >= 0) {
                out.push(tag + I18n.t("lib.keyboard"))
            } else {
                out.push(tag + ln)
            }
        }
        return out.join("  ·  ")
    }

    function syncGamepad() {
        appBackend.syncGamepad(
            padsPage.padTestChecked,
            root.navEnabled,
            root.pageIndex,
            root.active && !root.sleeping,
            root.visible && root.visibility !== Window.Minimized
        )
    }
    function enterBigPictureSleep(pendingSession) {
        if (!root.bigPictureActive) return
        if (root.bpExitOpen) root.closeBpExitDialog()
        if (unsavedDlg.opened) unsavedDlg.reject()
        if (quitDialog.opened) quitDialog.reject()
        root.sleepPendingSession = !!pendingSession && !appBackend.anySessionRunning
        root.sleeping = true
        if (root.sleepPendingSession) sleepGraceTimer.restart()
        else sleepGraceTimer.stop()
        root.syncGamepad()
    }
    function exitBigPictureSleep() {
        sleepGraceTimer.stop()
        root.sleepPendingSession = false
        if (!root.sleeping) return
        root.sleeping = false
        appFocusScope.forceActiveFocus()
        root.syncGamepad()
    }
    function openBpExitDialog() {
        if (root.sleeping) return
        root.bpExitChoice = 0
        root.bpExitOpen = true
        bpExitOverlay.forceActiveFocus()
    }
    function closeBpExitDialog() {
        if (!root.bpExitOpen) return
        root.bpExitOpen = false
        appFocusScope.forceActiveFocus()
    }
    function confirmBpQuit() {
        root.bpExitOpen = false
        root.quitting = true
        root.persistWindowState()
        appBackend.prepareQuit()
        Qt.quit()
    }
    function openTrustQr(slug) {
        if (!slug) return
        root.trustQrSlug = slug
        bpTrustCard.syncForSlug(slug)
        bpTrustDiff.syncForSlug(slug)
        root.trustQrOpen = true
        trustQrOverlay.forceActiveFocus()
    }
    function closeTrustQr() {
        if (!root.trustQrOpen) return
        root.trustQrOpen = false
        appFocusScope.forceActiveFocus()
    }
    function confirmTrustQr() {
        // Approve a pending permission diff, otherwise copy the verification payload.
        if (root.bpNeedsApproval) {
            const err = String(appBackend.approveTrustUpdate(root.trustQrSlug) || "")
            if (!err) { bpTrustCard.syncForSlug(root.trustQrSlug); bpTrustDiff.syncForSlug(root.trustQrSlug) }
        } else if (root.bpQrUri.length > 0) {
            appBackend.copyText(root.bpQrUri, I18n.t("trust.qr_copied"))
        }
    }
    function hideToTrayOrMinimize() {
        if (appBackend.trayAvailable) root.hide()
        else root.showMinimized()
        root.syncGamepad()
    }
    function openGuiLog() { logDrawer.opened = true; logDrawer.selectIndex(0) }
    function openGameLogs() { logDrawer.opened = true; if (logDrawer.sources.length > 1) logDrawer.selectIndex(1) }
    function openEditorForSelected() { if (String(appBackend.selectedSlug).length > 0) switchPage(1) }

    function applyPageSwitch(idx) {
        if (idx !== 5) settingsPage.cancelCapture()
        root.pageIndex = idx
        if (idx === 1) {
            if (String(appBackend.selectedSlug).length > 0 && editorPage.slug !== appBackend.selectedSlug) editorPage.loadGame(appBackend.selectedSlug)
            else if (String(appBackend.selectedSlug).length === 0) { editorPage.slug = ""; editorPage.rawObj = ({}); editorPage.jsonDirty = false; editorPage.loadedSnap = "" }
        }
        else if (idx === 2) { appBackend.refreshManagerData(); mgrPage.refreshPlugins() }
        else if (idx === 4) appBackend.refreshRelayStats()
        else if (idx === 5 && !settingsPage.hasUnsavedChanges()) settingsPage.loadFromJson(appBackend.uiCfgJson)
        else if (idx === 6) fixesPage.refresh()
        syncGamepad()
    }
    function switchPage(idx) {
        if (idx === root.pageIndex) return
        if (appBackend.warnUnsavedNav && ((root.pageIndex === 1 && editorPage.hasUnsavedChanges()) || (root.pageIndex === 5 && settingsPage.hasUnsavedChanges()))) {
            root.pendingPageIndex = idx; unsavedDlg.open(); return
        }
        applyPageSwitch(idx)
    }
    function toggleMaximize() {
        if (root.visibility === Window.Maximized) root.showNormal()
        else root.showMaximized()
    }
    function toggleBigPicture() {
        if (root.visibility === Window.FullScreen) {
            root.lastWindowMode = "normal"
            root.showNormal()
        } else {
            root.lastWindowMode = "fullscreen"
            root.showFullScreen()
        }
        root.persistWindowState()
    }
    function cycleSidebarPage(step) {
        const order = [0, 3, 2, 6, 4, 5]
        const curPage = root.pageIndex === 1 ? 0 : root.pageIndex
        let pos = order.indexOf(curPage)
        if (pos < 0) pos = 0
        const nextPos = (pos + step + order.length) % order.length
        root.switchPage(order[nextPos])
    }
    function persistWindowState() {
        const modeToSave = root.fullscreenFlag ? appBackend.windowMode : root.lastWindowMode
        appBackend.saveWindowState(root.lastNormalW, root.lastNormalH, modeToSave, logDrawer.opened)
    }

    onWidthChanged: {
        if (root.restoreDone && root.visibility === Window.Windowed) root.lastNormalW = Math.max(760, Math.round(root.width))
    }
    onHeightChanged: {
        if (root.restoreDone && root.visibility === Window.Windowed) root.lastNormalH = Math.max(520, Math.round(root.height))
    }
    onVisibilityChanged: {
        if (!root.restoreDone) return
        if (root.visibility === Window.FullScreen) root.lastWindowMode = "fullscreen"
        else if (root.visibility === Window.Maximized) root.lastWindowMode = "maximized"
        else if (root.visibility === Window.Windowed) root.lastWindowMode = "normal"
        syncGamepad()
    }
    onBigPictureActiveChanged: {
        if (!root.bigPictureActive) {
            if (root.sleeping) root.exitBigPictureSleep()
            if (root.bpExitOpen) root.closeBpExitDialog()
        }
    }
    onActiveChanged: syncGamepad()
    onVisibleChanged: syncGamepad()

    Component.onCompleted: {
        Theme.themeId = appBackend.uiTheme
        I18n.setLang(appBackend.uiLang)
        root.lastNormalW = Math.max(760, appBackend.normalWidth)
        root.lastNormalH = Math.max(520, appBackend.normalHeight)
        root.lastWindowMode = root.fullscreenFlag ? "fullscreen"
            : (root.windowedFlag ? "normal" : (appBackend.windowMode || "normal"))
        root.width = root.lastNormalW
        root.height = root.lastNormalH

        sharedGameModel.syncFromStore()
        sharedPadModel.syncFromStore()
        sharedProfileModel.syncFromStore()
        libPage.syncFiltered()
        logDrawer.opened = appBackend.logOpenDefault
        syncGamepad()
        restoreWinTimer.start()
    }

    // Apply Maximized/FullScreen AFTER initial KWin Wayland surface configure commit.
    Timer {
        id: restoreWinTimer
        interval: 60
        repeat: false
        onTriggered: {
            if (root.fullscreenFlag) {
                root.lastWindowMode = "fullscreen"
                root.showFullScreen()
            } else if (root.windowedFlag) {
                if (root.lastWindowMode === "maximized") root.showMaximized()
                else root.lastWindowMode = "normal"
            } else {
                if (root.lastWindowMode === "fullscreen") root.showFullScreen()
                else if (root.lastWindowMode === "maximized") root.showMaximized()
                else root.lastWindowMode = "normal"
            }
            root.restoreDone = true
        }
    }

    onClosing: (close) => {
        if (root.bpExitOpen) root.closeBpExitDialog()
        root.persistWindowState()
        if (!root.quitting && !appBackend.smokeMode && appBackend.trayAvailable && appBackend.minimizeOnClose) {
            close.accepted = false; root.hide(); root.syncGamepad()
            if (!root.trayNotified) { root.trayNotified = true; appBackend.showTrayNotify(I18n.t("dlg.tray_hint")) }
            return
        }
        if (appBackend.activeTasks > 0 && !appBackend.smokeMode && !root.quitting) {
            if (root.sleeping) root.exitBigPictureSleep()
            close.accepted = false; quitDialog.open(); return
        }
        root.quitting = true; appBackend.prepareQuit(); close.accepted = true
    }

    Connections {
        target: appBackend
        function onUiThemeChanged() { Theme.themeId = appBackend.uiTheme }
        function onUiLangChanged() { I18n.setLang(appBackend.uiLang) }
        function onTrayToggleRequested() {
            if (root.sleeping) {
                root.exitBigPictureSleep()
                root.raise(); root.requestActivate()
                return
            }
            if (root.visible && root.visibility !== Window.Minimized) { root.hide(); root.syncGamepad() }
            else {
                if (root.lastWindowMode === "fullscreen") root.showFullScreen()
                else if (root.lastWindowMode === "maximized") root.showMaximized()
                else root.showNormal()
                root.raise(); root.requestActivate(); root.syncGamepad()
            }
        }
        function onIpcShowRequested() {
            if (root.sleeping) root.exitBigPictureSleep()
            if (root.lastWindowMode === "fullscreen") root.showFullScreen()
            else if (root.lastWindowMode === "maximized") root.showMaximized()
            else root.showNormal()
            root.raise(); root.requestActivate(); root.syncGamepad()
        }
        function onForceQuitRequested() { root.quitting = true; root.persistWindowState(); appBackend.prepareQuit(); Qt.quit() }
        function onCliTaskFinished(kind, code) {
            if (kind === "launch") {
                if (code === 0 && appBackend.hideOnLaunch) {
                    if (root.bigPictureActive) root.enterBigPictureSleep(!appBackend.anySessionRunning)
                    else root.hideToTrayOrMinimize()
                } else if (code !== 0) {
                    if (root.sleeping) root.exitBigPictureSleep()
                    root.openGuiLog()
                }
            } else if (kind === "tool" && code === 0) mgrPage.refreshPlugins()
        }
        function onPadNavAction(action) {
            if (root.sleeping || appBackend.anySessionRunning || !root.active || !root.navEnabled) return
            if (root.trustQrOpen) {
                if (action === "back") root.closeTrustQr()
                else if (action === "confirm") root.confirmTrustQr()
                return
            }
            if (root.bpExitOpen) {
                if (action === "back") root.closeBpExitDialog()
                else if (action === "left" || action === "right" || action === "up" || action === "down") {
                    root.bpExitChoice = root.bpExitChoice === 0 ? 1 : 0
                } else if (action === "confirm") {
                    if (root.bpExitChoice === 0) root.confirmBpQuit()
                    else root.closeBpExitDialog()
                }
                return
            }
            if (unsavedDlg.opened) {
                if (action === "confirm") unsavedDlg.accept()
                else if (action === "back") unsavedDlg.reject()
                return
            }
            if (quitDialog.opened) {
                if (action === "confirm") quitDialog.accept()
                else if (action === "back") quitDialog.reject()
                return
            }
            if (action === "fullscreen") { root.toggleBigPicture(); return }
            if (action === "prev_page") { root.cycleSidebarPage(-1); return }
            if (action === "next_page") { root.cycleSidebarPage(1); return }
            if (root.pageIndex === 0) {
                if (!libPage.handlePadNav(action) && action === "back" && root.bigPictureActive) {
                    root.openBpExitDialog()
                }
            }
            else if (action === "back") root.switchPage(0)
            else if (root.pageIndex === 1 && action === "options") root.switchPage(0)
        }
        function onPadNavChanged() { root.syncGamepad() }
        function onAnySessionRunningChanged() {
            if (appBackend.anySessionRunning) {
                sleepGraceTimer.stop()
                root.sleepPendingSession = false
                if (appBackend.hideOnLaunch) {
                    if (root.bigPictureActive) {
                        if (!root.sleeping) root.enterBigPictureSleep(false)
                    } else if (root.visible && root.visibility !== Window.Minimized) {
                        root.hideToTrayOrMinimize()
                    }
                }
            } else if (root.sleeping && !root.sleepPendingSession) {
                root.exitBigPictureSleep()
            }
            root.syncGamepad()
        }
        function onUiCfgJsonChanged() { if (!settingsPage.hasUnsavedChanges()) settingsPage.loadFromJson(appBackend.uiCfgJson) }
        function onGamesModelUpdated() {
            sharedGameModel.syncFromStore()
            libPage.syncFiltered()
            if (editorPage.slug && sharedGameModel.indexOfSlug(editorPage.slug) < 0) {
                editorPage.slug = ""; editorPage.rawObj = ({}); editorPage.jsonDirty = false; editorPage.loadedSnap = ""
            }
            if (root.pageIndex === 6) fixesPage.refresh()
        }
        function onPadsModelUpdated() { sharedPadModel.syncFromStore() }
        function onProfilesModelUpdated() { sharedProfileModel.syncFromStore() }
    }

    // If a detached launch returns 0 but no session ever appears, wake Big Picture back up.
    Timer {
        id: sleepGraceTimer
        interval: 10000
        repeat: false
        onTriggered: {
            root.sleepPendingSession = false
            if (root.sleeping && !appBackend.anySessionRunning) {
                root.exitBigPictureSleep()
            }
        }
    }
    Timer { interval: root.sleeping ? 3000 : 2500; running: !appBackend.smokeMode; repeat: true; onTriggered: appBackend.pollStatus() }
    Timer { interval: 800; running: !appBackend.smokeMode && logDrawer.opened && !root.sleeping; repeat: true; onTriggered: logDrawer.pollIfOpen() }

    // Root focus scope so Qt Quick Shortcuts bind cleanly inside frameless Wayland Window.
    Item {
        id: appFocusScope
        anchors.fill: parent
        focus: true

        Shortcut {
            sequence: appBackend.scLaunch
            context: Qt.ApplicationShortcut
            enabled: !root.capturingShortcut && !root.sleeping && !root.bpExitOpen && root.pageIndex === 0 && String(sequence).length > 0
            onActivated: libPage.doLaunch()
        }
        Shortcut {
            sequence: appBackend.scStop
            context: Qt.ApplicationShortcut
            enabled: !root.capturingShortcut && !root.sleeping && !root.bpExitOpen && !root.trustQrOpen && String(sequence).length > 0
            onActivated: {
                if (appBackend.selectedRunning) appBackend.stopSelected(libPage.selDebug)
                else if (appBackend.anySessionRunning) appBackend.stopAll(libPage.selDebug)
                else appBackend.stopSelected(libPage.selDebug)
            }
        }
        Shortcut {
            sequence: appBackend.scSwap
            context: Qt.ApplicationShortcut
            enabled: !root.capturingShortcut && !root.sleeping && !root.bpExitOpen && !root.trustQrOpen && String(sequence).length > 0
            onActivated: appBackend.swapLiveScreens()
        }
        Shortcut {
            sequence: appBackend.scRefresh
            context: Qt.ApplicationShortcut
            enabled: !root.capturingShortcut && !root.sleeping && !root.bpExitOpen && !root.trustQrOpen && String(sequence).length > 0
            onActivated: appBackend.refreshAll()
        }
        Shortcut {
            sequence: appBackend.scFullscreen
            context: Qt.ApplicationShortcut
            enabled: !root.capturingShortcut && !root.sleeping && !root.bpExitOpen && !root.trustQrOpen && String(sequence).length > 0
            onActivated: root.toggleBigPicture()
        }
    }

    // Built-in default Obsidian Peach geometric wallpaper (zero external files)
    WallpaperArt {
        id: builtinWallpaper
        anchors.fill: parent
        z: -2
        visible: root.wpMode === "builtin" && !root.sleeping
        active: root.wpMode === "builtin" && !root.sleeping
        darkMode: Theme.isDark
    }
    // Optional user-selected custom wallpaper override
    Image {
        id: bgWallpaper
        anchors.fill: parent
        z: -2
        visible: root.wpMode === "custom" && status === Image.Ready && !root.sleeping
        source: (root.wpMode === "custom" && String(appBackend.wallpaperUrl).length > 0) ? Qt.url(String(appBackend.wallpaperUrl)) : Qt.url("")
        sourceSize: Qt.size(Math.min(1920, Screen.width), Math.min(1080, Screen.height))
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        smooth: true
        mipmap: false
        opacity: Theme.isDark ? 0.92 : 0.14
    }
    Rectangle {
        anchors.fill: parent
        z: -1
        visible: root.hasWallpaper && !root.sleeping
        color: Theme.isDark ? Qt.rgba(0.05, 0.05, 0.06, 0.30) : Qt.rgba(0.96, 0.95, 0.93, 0.72)
    }

    ColumnLayout {
        anchors.fill: parent
        visible: !root.sleeping
        spacing: 0

        // Integrated dark title bar matching reference mockup (stays visible in Big Picture with mode toggle & close)
        Rectangle {
            id: titleBar
            Layout.fillWidth: true
            Layout.preferredHeight: 36
            color: root.hasWallpaper ? Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.72) : Theme.surface

            DragHandler {
                target: null
                acceptedButtons: Qt.LeftButton
                onActiveChanged: if (active && !root.bigPictureActive) root.startSystemMove()
            }
            TapHandler {
                acceptedButtons: Qt.LeftButton
                onDoubleTapped: if (!root.bigPictureActive) root.toggleMaximize()
            }

            Row {
                anchors.right: parent.right
                anchors.rightMargin: 10
                anchors.verticalCenter: parent.verticalCenter
                spacing: 4

                Rectangle {
                    id: modeToggleBtn
                    height: 26
                    width: modeToggleRow.implicitWidth + 16
                    radius: 6
                    color: root.bigPictureActive
                           ? (modeMa.containsMouse ? Theme.accentSoft : Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.16))
                           : (modeMa.containsMouse ? Theme.hover : "transparent")
                    border.width: 1
                    border.color: root.bigPictureActive
                                  ? Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.45)
                                  : (modeMa.containsMouse ? Theme.borderStrong : Theme.border)
                    Behavior on color { ColorAnimation { duration: Theme.animFast } }

                    Row {
                        id: modeToggleRow
                        anchors.centerIn: parent
                        spacing: 6
                        SgIcon {
                            anchors.verticalCenter: parent.verticalCenter
                            name: root.bigPictureActive ? "restore" : "fullscreen"
                            size: 13
                            strokeWidth: 1.8
                            strokeColor: root.bigPictureActive ? Theme.accent : (modeMa.containsMouse ? Theme.text : Theme.textMuted)
                        }
                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: root.bigPictureActive ? I18n.t("win.normal_mode") : I18n.t("win.big_picture")
                            color: root.bigPictureActive ? Theme.accent : (modeMa.containsMouse ? Theme.text : Theme.textMuted)
                            font.pixelSize: Theme.fontXs
                            font.weight: Font.Medium
                        }
                    }
                    MouseArea {
                        id: modeMa
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.toggleBigPicture()
                    }
                    SgToolTip {
                        visible: modeMa.containsMouse
                        text: I18n.tr("Toggle Big Picture (fullscreen) / Normal window mode", "Big Picture (Tam Ekran) / Normal pencere modunu değiştir")
                              + " (" + appBackend.scFullscreen
                              + (appBackend.gpFullscreen && appBackend.gpFullscreen !== "None" ? (" / " + appBackend.gpFullscreen) : "")
                              + ")"
                    }
                }

                Rectangle {
                    width: 32; height: 26; radius: 6
                    color: minMa.containsMouse ? Theme.hover : "transparent"
                    SgIcon { anchors.centerIn: parent; name: "minus"; size: 14; strokeWidth: 1.85; strokeColor: minMa.containsMouse ? Theme.text : Theme.textMuted }
                    MouseArea { id: minMa; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: root.showMinimized() }
                }
                Rectangle {
                    visible: !root.bigPictureActive
                    width: 32; height: 26; radius: 6
                    color: maxMa.containsMouse ? Theme.hover : "transparent"
                    SgIcon { anchors.centerIn: parent; name: root.visibility === Window.Maximized ? "restore" : "maximize"; size: 13; strokeWidth: 1.8; strokeColor: maxMa.containsMouse ? Theme.text : Theme.textMuted }
                    MouseArea { id: maxMa; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: root.toggleMaximize() }
                }
                Rectangle {
                    width: 32; height: 26; radius: 6
                    color: closeMa.containsMouse ? Theme.dangerSoft : "transparent"
                    SgIcon { anchors.centerIn: parent; name: "close"; size: 14; strokeWidth: 1.85; strokeColor: closeMa.containsMouse ? Theme.danger : Theme.textMuted }
                    MouseArea { id: closeMa; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: root.close() }
                }
            }

            Text {
                anchors.centerIn: parent
                text: "SplitGames"
                color: Theme.text
                font.pixelSize: Theme.fontSm
                font.weight: Font.DemiBold
            }

            Rectangle { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right; height: 1; color: Theme.border }
        }

        // MAIN ROW: 58px Icon Rail + Active Page
        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            Rectangle {
                Layout.preferredWidth: Theme.railWidth
                Layout.fillHeight: true
                color: root.hasWallpaper ? Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.68) : Theme.surface

                Rectangle { anchors.right: parent.right; anchors.top: parent.top; anchors.bottom: parent.bottom; width: 1; color: Theme.border }

                ColumnLayout {
                    anchors.fill: parent
                    anchors.topMargin: 14
                    anchors.bottomMargin: 12
                    spacing: 8

                    Repeater {
                        model: [
                            { idx: 0, icon: "library", tipKey: "nav.library" },
                            { idx: 3, icon: "players", tipKey: "nav.players" },
                            { idx: 2, icon: "gamepad", tipKey: "nav.manage" },
                            { idx: 6, icon: "fixes",   tipKey: "nav.fixes" },
                            { idx: 4, icon: "system",  tipKey: "nav.system" }
                        ]
                        delegate: Item {
                            id: railBtn
                            required property var modelData
                            readonly property bool isActive: root.pageIndex === modelData.idx || (modelData.idx === 0 && root.pageIndex === 1)
                            Layout.fillWidth: true
                            Layout.preferredHeight: 42

                            Rectangle {
                                visible: railBtn.isActive
                                anchors.left: parent.left
                                anchors.verticalCenter: parent.verticalCenter
                                width: 3
                                height: 22
                                radius: 2
                                color: Theme.accent
                            }
                            Rectangle {
                                anchors.centerIn: parent
                                width: 38
                                height: 38
                                radius: Theme.radiusMd
                                color: railBtn.isActive ? Theme.accentSoft : (railMa.containsMouse ? Theme.hover : "transparent")
                                border.width: railBtn.isActive ? 1 : 0
                                border.color: Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.30)
                                Behavior on color { ColorAnimation { duration: Theme.animFast } }

                                SgIcon {
                                    anchors.centerIn: parent
                                    name: railBtn.modelData.icon
                                    size: 20
                                    strokeColor: railBtn.isActive ? Theme.accent : (railMa.containsMouse ? Theme.text : Theme.textMuted)
                                }
                                Rectangle {
                                    visible: railBtn.modelData.idx === 4 && root.sysHasIssue
                                    anchors.top: parent.top
                                    anchors.right: parent.right
                                    anchors.margins: 6
                                    width: 7
                                    height: 7
                                    radius: 4
                                    color: Theme.warn
                                }
                            }
                            MouseArea {
                                id: railMa
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: root.switchPage(railBtn.modelData.idx)
                            }
                            SgToolTip {
                                visible: railMa.containsMouse
                                text: I18n.t(railBtn.modelData.tipKey)
                            }
                        }
                    }

                    Item { Layout.fillHeight: true }

                    // Instant EN / TR switcher
                    Rectangle {
                        Layout.alignment: Qt.AlignHCenter
                        Layout.preferredWidth: 38
                        Layout.preferredHeight: 28
                        radius: Theme.radiusSm
                        color: langMa.containsMouse ? Theme.hover : "transparent"
                        border.width: 1
                        border.color: langMa.containsMouse ? Theme.borderStrong : Theme.border
                        Text {
                            anchors.centerIn: parent
                            text: I18n.lang === "tr" ? "TR" : "EN"
                            color: Theme.textMuted
                            font.pixelSize: Theme.fontXs
                            font.weight: Font.DemiBold
                        }
                        MouseArea {
                            id: langMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: appBackend.changeUiLang(I18n.lang === "tr" ? "en" : "tr")
                        }
                        SgToolTip {
                            visible: langMa.containsMouse
                            text: I18n.t("nav.language") + " (EN / TR)\n" + I18n.helpBody("ui_lang")
                        }
                    }

                    // Bottom Settings icon
                    Item {
                        id: setBtn
                        Layout.fillWidth: true
                        Layout.preferredHeight: 42
                        readonly property bool isActive: root.pageIndex === 5

                        Rectangle {
                            visible: parent.isActive
                            anchors.left: parent.left
                            anchors.verticalCenter: parent.verticalCenter
                            width: 3
                            height: 22
                            radius: 2
                            color: Theme.accent
                        }
                        Rectangle {
                            anchors.centerIn: parent
                            width: 38
                            height: 38
                            radius: Theme.radiusMd
                            color: parent.isActive ? Theme.accentSoft : (setMa.containsMouse ? Theme.hover : "transparent")
                            SgIcon {
                                anchors.centerIn: parent
                                name: "settings"
                                size: 20
                                strokeColor: setBtn.isActive ? Theme.accent : (setMa.containsMouse ? Theme.text : Theme.textMuted)
                            }
                        }
                        MouseArea {
                            id: setMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.switchPage(5)
                        }
                        SgToolTip { visible: setMa.containsMouse; text: I18n.t("nav.settings") }
                    }
                }
            }

            StackLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                currentIndex: root.pageIndex

                LibraryPage  { id: libPage;      backend: appBackend; gameModel: sharedGameModel; pal: root.pal; rootWin: root }
                EditorPage   { id: editorPage;   backend: appBackend; gameModel: sharedGameModel; pal: root.pal; rootWin: root }
                ManagerPage  { id: mgrPage;      backend: appBackend; gameModel: sharedGameModel; pal: root.pal; rootWin: root }
                PadsPage     { id: padsPage;     backend: appBackend; padModel: sharedPadModel; profileModel: sharedProfileModel; rootWin: root }
                SystemPage   { id: sysPage;      backend: appBackend; rootWin: root }
                SettingsPage { id: settingsPage; backend: appBackend; pal: root.pal; rootWin: root }
                FixesPage    { id: fixesPage;    backend: appBackend; gameModel: sharedGameModel; pal: root.pal; rootWin: root }
            }
        }

        // Log Drawer (hidden by default, expands smoothly from bottom bar)
        LogDrawer { id: logDrawer; Layout.fillWidth: true; backend: appBackend }

        // Minimal 34px Footer Bar (matches reference mockup!)
        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: Theme.footerHeight
            color: root.hasWallpaper ? Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.78) : Theme.surface

            Rectangle { anchors.top: parent.top; anchors.left: parent.left; anchors.right: parent.right; height: 1; color: Theme.border }

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 16
                anchors.rightMargin: 12
                spacing: 12

                Text {
                    id: padFooterLbl
                    Layout.fillWidth: true
                    text: appBackend.activeTasks > 0
                          ? (appBackend.statusMessage || root.footerPadSummary)
                          : root.footerPadSummary
                    color: appBackend.activeTasks > 0 ? Theme.accent : Theme.textMuted
                    font.pixelSize: Theme.fontSm
                    elide: Text.ElideRight

                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.switchPage(3)
                    }
                }

                Row {
                    visible: root.width >= 860
                    spacing: 16
                    Text { text: appBackend.scLaunch + " " + I18n.t("lib.launch"); color: Theme.textSubtle; font.pixelSize: Theme.fontSm }
                    Text { text: appBackend.scStop   + " " + I18n.t("lib.stop");   color: Theme.textSubtle; font.pixelSize: Theme.fontSm }
                    Text { text: appBackend.scSwap   + " " + I18n.t("lib.swap");   color: Theme.textSubtle; font.pixelSize: Theme.fontSm }
                }

                SgButton {
                    Layout.preferredWidth: 32
                    Layout.preferredHeight: 24
                    leftPadding: 0
                    rightPadding: 0
                    topPadding: 0
                    bottomPadding: 0
                    variant: logDrawer.opened ? "secondary" : "ghost"
                    iconName: "terminal"
                    iconSize: 14
                    checked: logDrawer.opened
                    tipText: I18n.t("nav.logs")
                    onClicked: logDrawer.opened = !logDrawer.opened
                }
            }
        }
    }

    Basic.Dialog {
        id: unsavedDlg
        title: I18n.t("dlg.unsaved_title")
        modal: true
        anchors.centerIn: parent
        implicitWidth: 380
        width: Math.min(380, root.width - 40)
        standardButtons: Basic.Dialog.Yes | Basic.Dialog.No
        onAccepted: {
            if (root.pageIndex === 1 && editorPage.slug) editorPage.loadGame(editorPage.slug)
            else if (root.pageIndex === 5) settingsPage.loadFromJson(appBackend.uiCfgJson)
            root.applyPageSwitch(root.pendingPageIndex)
        }
        contentItem: Text { text: I18n.t("dlg.unsaved_body"); color: Theme.text; font.pixelSize: Theme.fontMd; wrapMode: Text.WordWrap }
        background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg }
    }

    Basic.Dialog {
        id: quitDialog
        title: I18n.t("dlg.quit_title")
        modal: true
        anchors.centerIn: parent
        implicitWidth: 380
        width: Math.min(380, root.width - 40)
        standardButtons: Basic.Dialog.Yes | Basic.Dialog.No
        onAccepted: { root.quitting = true; appBackend.prepareQuit(); Qt.quit() }
        contentItem: Text { text: I18n.tf("dlg.quit_body", { count: appBackend.activeTasks }); color: Theme.text; font.pixelSize: Theme.fontMd; wrapMode: Text.WordWrap }
        background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg }
    }

    // Low-power Big Picture Sleep Mode overlay while a game session runs.
    // Keeps backend polling, tray, IPC, and emergency stop shortcut active.
    Rectangle {
        id: sleepOverlay
        anchors.fill: parent
        z: 850
        visible: root.sleeping
        color: "#060608"

        MouseArea { anchors.fill: parent; hoverEnabled: false }

        ColumnLayout {
            anchors.centerIn: parent
            spacing: 14
            width: Math.min(480, root.width - 48)

            Rectangle {
                Layout.alignment: Qt.AlignHCenter
                Layout.preferredWidth: 56
                Layout.preferredHeight: 56
                radius: 28
                color: Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.10)
                border.width: 1
                border.color: Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.28)
                SgIcon {
                    anchors.centerIn: parent
                    name: "gamepad"
                    size: 26
                    strokeColor: Theme.accent
                }
            }

            Text {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                text: I18n.t("bp.sleep_title")
                color: Theme.text
                font.pixelSize: 22
                font.weight: Font.DemiBold
            }

            Text {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WordWrap
                text: appBackend.anySessionRunning
                      ? I18n.t("bp.sleep_running")
                      : I18n.t("bp.sleep_starting")
                color: Theme.textMuted
                font.pixelSize: Theme.fontMd
            }

            Row {
                Layout.alignment: Qt.AlignHCenter
                Layout.topMargin: 10
                spacing: 12

                SgButton {
                    text: I18n.t("bp.wake_btn")
                    variant: "secondary"
                    onClicked: root.exitBigPictureSleep()
                }
                SgButton {
                    text: I18n.t("lib.stop")
                    variant: "danger"
                    visible: appBackend.anySessionRunning
                    onClicked: appBackend.stopAll(libPage.selDebug)
                }
            }
        }
    }

    // Big Picture QR source-verification card (opens from the Library trust card;
    // B/O/Esc closes, A/Enter approves a pending diff or copies the payload).
    Rectangle {
        id: trustQrOverlay
        anchors.fill: parent
        z: 901
        visible: root.trustQrOpen
        focus: root.trustQrOpen
        color: Qt.rgba(0.02, 0.02, 0.03, 0.82)

        Keys.onEscapePressed: (ev) => { root.closeTrustQr(); ev.accepted = true }
        Keys.onReturnPressed: (ev) => { root.confirmTrustQr(); ev.accepted = true }
        Keys.onEnterPressed: (ev) => { root.confirmTrustQr(); ev.accepted = true }

        MouseArea {
            anchors.fill: parent
            onClicked: root.closeTrustQr()
        }

        Rectangle {
            anchors.centerIn: parent
            width: Math.min(480, root.width - 48)
            implicitHeight: trustQrCol.implicitHeight + 48
            radius: Theme.radiusLg
            color: Theme.elevated
            border.width: 1
            border.color: Theme.borderStrong

            MouseArea { anchors.fill: parent }

            ColumnLayout {
                id: trustQrCol
                anchors.fill: parent
                anchors.margins: 24
                spacing: 14

                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: I18n.t("trust.qr_verify")
                    color: Theme.text
                    font.pixelSize: 20
                    font.weight: Font.DemiBold
                }
                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: root.bpName.length > 0 ? root.bpName : root.trustQrSlug
                    color: Theme.textMuted
                    font.pixelSize: Theme.fontMd
                    elide: Text.ElideRight
                }

                RowLayout {
                    Layout.alignment: Qt.AlignHCenter
                    spacing: 8
                    Rectangle {
                        Layout.preferredWidth: badgeRow.implicitWidth + 16
                        Layout.preferredHeight: 24
                        radius: Theme.radiusMd
                        color: root.bpTier === "tier0" ? Theme.okSoft : (root.bpTier === "tier1" ? Theme.warnSoft : (root.bpTier === "tier2" ? Theme.accentSoft : Theme.dangerSoft))
                        border.width: 1
                        border.color: root.bpTier === "tier0" ? Theme.ok : (root.bpTier === "tier1" ? Theme.warn : (root.bpTier === "tier2" ? Theme.accent : Theme.danger))
                        RowLayout {
                            id: badgeRow
                            anchors.centerIn: parent
                            spacing: 4
                            Text {
                                text: root.bpTier === "legacy" ? I18n.t("trust.tier_legacy") : I18n.tf("trust.tier_n", { n: root.bpTier.replace("tier", "") })
                                color: root.bpTier === "tier0" ? Theme.ok : (root.bpTier === "tier1" ? Theme.warn : (root.bpTier === "tier2" ? Theme.accent : Theme.danger))
                                font.pixelSize: Theme.fontXs
                                font.weight: Font.DemiBold
                            }
                        }
                    }
                    Text {
                        text: root.bpTrust === "author_signed" ? I18n.t("trust.trust_author_signed") : (root.bpTrust === "hub_verified" ? I18n.t("trust.trust_hub_verified") : I18n.t("trust.trust_unsigned"))
                        color: root.bpTrust === "unsigned" ? Theme.textMuted : Theme.ok
                        font.pixelSize: Theme.fontXs
                    }
                    Text {
                        visible: root.bpVersion.length > 0
                        text: "v" + root.bpVersion
                        color: Theme.textSubtle
                        font.pixelSize: Theme.fontXs
                    }
                }

                SgQrCode {
                    Layout.alignment: Qt.AlignHCenter
                    backend: appBackend
                    payload: root.bpQrUri
                    matrixJson: root.bpMatrixJson
                    renderSize: 300
                }

                Text {
                    visible: root.bpSha256.length > 0
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: "SHA-256: " + root.bpSha256
                    color: Theme.textSubtle
                    font.pixelSize: Theme.fontXs
                    font.family: Theme.monoFamily
                    wrapMode: Text.WrapAnywhere
                    maximumLineCount: 2
                    elide: Text.ElideMiddle
                }

                Rectangle {
                    visible: root.bpNeedsApproval
                    Layout.fillWidth: true
                    Layout.preferredHeight: 32
                    radius: Theme.radiusMd
                    color: Theme.dangerSoft
                    border.width: 1
                    border.color: Theme.danger
                    Text {
                        anchors.centerIn: parent
                        text: I18n.t("trust.pending_warning")
                        color: Theme.danger
                        font.pixelSize: Theme.fontSm
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    Layout.topMargin: 6
                    spacing: 12

                    Item { Layout.fillWidth: true }

                    SgButton {
                        variant: "ghost"
                        implicitHeight: 40
                        text: I18n.t("common.close")
                        onClicked: root.closeTrustQr()
                    }
                    SgButton {
                        variant: "primary"
                        implicitHeight: 40
                        text: root.bpNeedsApproval ? I18n.t("trust.approve") : I18n.t("common.copy")
                        onClicked: root.confirmTrustQr()
                    }
                }
            }
        }
    }

    // Big Picture Exit Confirmation Overlay (B / PlayStation O opens, A/Enter confirms, B/O/Esc cancels).
    Rectangle {
        id: bpExitOverlay
        anchors.fill: parent
        z: 900
        visible: root.bpExitOpen
        focus: root.bpExitOpen
        color: Qt.rgba(0.02, 0.02, 0.03, 0.78)

        Keys.onEscapePressed: (ev) => { root.closeBpExitDialog(); ev.accepted = true }
        Keys.onLeftPressed: (ev) => { root.bpExitChoice = 0; ev.accepted = true }
        Keys.onRightPressed: (ev) => { root.bpExitChoice = 1; ev.accepted = true }
        Keys.onUpPressed: (ev) => { root.bpExitChoice = 0; ev.accepted = true }
        Keys.onDownPressed: (ev) => { root.bpExitChoice = 1; ev.accepted = true }
        Keys.onReturnPressed: (ev) => {
            if (root.bpExitChoice === 0) root.confirmBpQuit()
            else root.closeBpExitDialog()
            ev.accepted = true
        }
        Keys.onEnterPressed: (ev) => {
            if (root.bpExitChoice === 0) root.confirmBpQuit()
            else root.closeBpExitDialog()
            ev.accepted = true
        }

        MouseArea {
            anchors.fill: parent
            onClicked: root.closeBpExitDialog()
        }

        Rectangle {
            anchors.centerIn: parent
            width: Math.min(460, root.width - 48)
            implicitHeight: bpExitCol.implicitHeight + 48
            radius: Theme.radiusLg
            color: Theme.elevated
            border.width: 1
            border.color: Theme.borderStrong

            MouseArea { anchors.fill: parent }

            ColumnLayout {
                id: bpExitCol
                anchors.fill: parent
                anchors.margins: 24
                spacing: 14

                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    text: I18n.t("bp.exit_title")
                    color: Theme.text
                    font.pixelSize: 20
                    font.weight: Font.DemiBold
                }

                Text {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.WordWrap
                    text: appBackend.activeTasks > 0
                          ? I18n.tf("bp.exit_body_tasks", { count: appBackend.activeTasks })
                          : I18n.t("bp.exit_body")
                    color: Theme.textMuted
                    font.pixelSize: Theme.fontMd
                }

                RowLayout {
                    Layout.fillWidth: true
                    Layout.topMargin: 8
                    spacing: 12

                    Rectangle {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 42
                        radius: Theme.radiusMd
                        color: root.bpExitChoice === 0
                               ? Theme.dangerSoft
                               : (bpYesMa.containsMouse ? Theme.hover : Theme.surface)
                        border.width: root.bpExitChoice === 0 ? 2 : 1
                        border.color: root.bpExitChoice === 0 ? Theme.danger : Theme.border

                        Text {
                            anchors.centerIn: parent
                            text: I18n.t("common.yes")
                            color: root.bpExitChoice === 0 ? Theme.danger : Theme.text
                            font.pixelSize: Theme.fontMd
                            font.weight: Font.DemiBold
                        }
                        MouseArea {
                            id: bpYesMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onEntered: root.bpExitChoice = 0
                            onClicked: root.confirmBpQuit()
                        }
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 42
                        radius: Theme.radiusMd
                        color: root.bpExitChoice === 1
                               ? Theme.accentSoft
                               : (bpNoMa.containsMouse ? Theme.hover : Theme.surface)
                        border.width: root.bpExitChoice === 1 ? 2 : 1
                        border.color: root.bpExitChoice === 1 ? Theme.accent : Theme.border

                        Text {
                            anchors.centerIn: parent
                            text: I18n.t("common.no")
                            color: root.bpExitChoice === 1 ? Theme.accent : Theme.text
                            font.pixelSize: Theme.fontMd
                            font.weight: Font.DemiBold
                        }
                        MouseArea {
                            id: bpNoMa
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onEntered: root.bpExitChoice = 1
                            onClicked: root.closeBpExitDialog()
                        }
                    }
                }

                Text {
                    Layout.fillWidth: true
                    Layout.topMargin: 4
                    horizontalAlignment: Text.AlignHCenter
                    text: I18n.t("bp.exit_hint")
                    color: Theme.textSubtle
                    font.pixelSize: Theme.fontXs
                }
            }
        }
    }

    // Crisp 1px window outline & Wayland edge/corner resize strips when Windowed
    Rectangle {
        anchors.fill: parent
        z: 1000
        color: "transparent"
        border.width: 1
        border.color: Theme.borderStrong
        visible: root.visibility === Window.Windowed
    }
    Item {
        anchors.fill: parent
        z: 1001
        visible: root.visibility === Window.Windowed
        readonly property int e: 5
        readonly property int c: 12
        MouseArea { anchors.left: parent.left; anchors.right: parent.right; anchors.top: parent.top; anchors.leftMargin: parent.c; anchors.rightMargin: parent.c; height: parent.e; cursorShape: Qt.SizeVerCursor; onPressed: root.startSystemResize(Qt.TopEdge) }
        MouseArea { anchors.left: parent.left; anchors.right: parent.right; anchors.bottom: parent.bottom; anchors.leftMargin: parent.c; anchors.rightMargin: parent.c; height: parent.e; cursorShape: Qt.SizeVerCursor; onPressed: root.startSystemResize(Qt.BottomEdge) }
        MouseArea { anchors.top: parent.top; anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.topMargin: parent.c; anchors.bottomMargin: parent.c; width: parent.e; cursorShape: Qt.SizeHorCursor; onPressed: root.startSystemResize(Qt.LeftEdge) }
        MouseArea { anchors.top: parent.top; anchors.bottom: parent.bottom; anchors.right: parent.right; anchors.topMargin: parent.c; anchors.bottomMargin: parent.c; width: parent.e; cursorShape: Qt.SizeHorCursor; onPressed: root.startSystemResize(Qt.RightEdge) }
        MouseArea { anchors.left: parent.left; anchors.top: parent.top; width: parent.c; height: parent.c; cursorShape: Qt.SizeFDiagCursor; onPressed: root.startSystemResize(Qt.TopEdge | Qt.LeftEdge) }
        MouseArea { anchors.right: parent.right; anchors.top: parent.top; width: parent.c; height: parent.c; cursorShape: Qt.SizeBDiagCursor; onPressed: root.startSystemResize(Qt.TopEdge | Qt.RightEdge) }
        MouseArea { anchors.left: parent.left; anchors.bottom: parent.bottom; width: parent.c; height: parent.c; cursorShape: Qt.SizeBDiagCursor; onPressed: root.startSystemResize(Qt.BottomEdge | Qt.LeftEdge) }
        MouseArea { anchors.right: parent.right; anchors.bottom: parent.bottom; width: parent.c; height: parent.c; cursorShape: Qt.SizeFDiagCursor; onPressed: root.startSystemResize(Qt.BottomEdge | Qt.RightEdge) }
    }
}
