pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts
import QtQuick.Window
import org.kde.kirigami as Kirigami
import io.splitgames.ui

Kirigami.ApplicationWindow {
    id: root
    title: "SplitGames"
    readonly property bool gamepadMode: Qt.application.arguments.indexOf("--gamepad") >= 0
    width: root.gamepadMode ? 1280 : appBackend.winWidth
    height: root.gamepadMode ? 800 : appBackend.winHeight
    minimumWidth: 1020
    minimumHeight: 660
    visibility: root.gamepadMode ? Window.FullScreen : Window.Windowed
    visible: true

    property int pageIndex: 0
    property int pendingPageIndex: -1
    property bool quitting: false
    property bool trayNotified: false

    SplitApp { id: appBackend }
    GameListModel { id: sharedGameModel }
    PadListModel { id: sharedPadModel }
    ProfileListModel { id: sharedProfileModel }

    readonly property var palettes: ({
        system:   { bg: String(Kirigami.Theme.backgroundColor), bar: String(Kirigami.Theme.alternateBackgroundColor), side: String(Kirigami.Theme.backgroundColor), card: String(Kirigami.Theme.alternateBackgroundColor), hover: String(Kirigami.Theme.hoverColor), border: "#3a4152", accent: String(Kirigami.Theme.highlightColor), btn: String(Kirigami.Theme.highlightColor), txt: String(Kirigami.Theme.textColor), sub: "#9aa3b5" },
        midnight: { bg: "#13151b", bar: "#191c24", side: "#171a21", card: "#1b1f29", hover: "#202532", border: "#2a3040", accent: "#4f8cff", btn: "#2563eb", txt: "#e6e9f2", sub: "#8f98ad" },
        graphite: { bg: "#161618", bar: "#1d1d20", side: "#1a1a1d", card: "#212126", hover: "#292930", border: "#35353d", accent: "#f59e0b", btn: "#b45309", txt: "#ececef", sub: "#9c9ca6" },
        emerald:  { bg: "#101715", bar: "#151f1c", side: "#131b19", card: "#192521", hover: "#1f2f29", border: "#2a3f37", accent: "#10b981", btn: "#047857", txt: "#e6f2ee", sub: "#89a59b" }
    })
    readonly property var pal: palettes[appBackend.uiTheme] || palettes.midnight
    color: pal.bg

    function syncGamepad() { appBackend.syncGamepad(padsPage.padTestChecked, root.gamepadMode || appBackend.padNav, root.pageIndex, root.active, root.visible) }
    function openGuiLog() { logDrawer.opened = true; logDrawer.selectIndex(0) }
    function openGameLogs() { logDrawer.opened = true; if (logDrawer.sources.length > 1) logDrawer.selectIndex(1) }
    function openEditorForSelected() { if (String(appBackend.selectedSlug).length > 0) switchPage(1) }

    function applyPageSwitch(idx) {
        root.pageIndex = idx
        if (idx === 1 && String(appBackend.selectedSlug).length > 0 && editorPage.slug !== appBackend.selectedSlug) editorPage.loadGame(appBackend.selectedSlug)
        else if (idx === 2) { appBackend.refreshManagerData(); mgrPage.refreshPlugins() }
        else if (idx === 4) appBackend.refreshRelayStats()
        else if (idx === 5 && !settingsPage.hasUnsavedChanges()) settingsPage.loadFromJson(appBackend.uiCfgJson)
        syncGamepad()
    }
    function switchPage(idx) {
        if (idx === root.pageIndex) return
        if (appBackend.warnUnsavedNav && ((root.pageIndex === 1 && editorPage.hasUnsavedChanges()) || (root.pageIndex === 5 && settingsPage.hasUnsavedChanges()))) {
            root.pendingPageIndex = idx; unsavedDlg.open(); return
        }
        applyPageSwitch(idx)
    }

    onActiveChanged: syncGamepad()
    onVisibleChanged: syncGamepad()
    Component.onCompleted: { sharedGameModel.syncFromStore(); sharedPadModel.syncFromStore(); sharedProfileModel.syncFromStore(); libPage.syncFiltered(); logDrawer.opened = appBackend.logOpenDefault; syncGamepad() }

    onClosing: (close) => {
        appBackend.saveState(root.width, root.height, logDrawer.opened)
        if (!root.quitting && !appBackend.smokeMode && appBackend.trayAvailable && appBackend.minimizeOnClose) {
            close.accepted = false; root.hide(); root.syncGamepad()
            if (!root.trayNotified) { root.trayNotified = true; appBackend.showTrayNotify("Minimized to system tray. Right-click tray icon -> Quit to exit.") }
            return
        }
        if (appBackend.activeTasks > 0 && !appBackend.smokeMode && !root.quitting) { close.accepted = false; quitDialog.open(); return }
        root.quitting = true; appBackend.prepareQuit(); close.accepted = true
    }

    Connections {
        target: appBackend
        function onTrayToggleRequested() { if (root.visible) { root.hide(); root.syncGamepad() } else { root.showNormal(); root.raise(); root.requestActivate(); root.syncGamepad() } }
        function onIpcShowRequested() { root.showNormal(); root.raise(); root.requestActivate(); root.syncGamepad() }
        function onForceQuitRequested() { root.quitting = true; appBackend.saveState(root.width, root.height, logDrawer.opened); appBackend.prepareQuit(); Qt.quit() }
        function onCliTaskFinished(kind, code) {
            if (kind === "launch") { if (code === 0 && appBackend.hideOnLaunch && appBackend.trayAvailable) { root.hide(); root.syncGamepad() } else if (code !== 0) root.openGuiLog() }
            else if (kind === "tool" && code === 0) mgrPage.refreshPlugins()
        }
        function onPadNavAction(action) { if (!appBackend.anySessionRunning && root.pageIndex === 0 && root.active) libPage.handlePadNav(action) }
        function onAnySessionRunningChanged() { root.syncGamepad() }
        function onUiCfgJsonChanged() { if (!settingsPage.hasUnsavedChanges()) settingsPage.loadFromJson(appBackend.uiCfgJson) }
        function onGamesModelUpdated() { sharedGameModel.syncFromStore(); libPage.syncFiltered() }
        function onPadsModelUpdated() { sharedPadModel.syncFromStore() }
        function onProfilesModelUpdated() { sharedProfileModel.syncFromStore() }
    }

    Timer { interval: 2500; running: !appBackend.smokeMode; repeat: true; onTriggered: appBackend.pollStatus() }
    Timer { interval: 800; running: !appBackend.smokeMode && logDrawer.opened; repeat: true; onTriggered: logDrawer.pollIfOpen() }

    Shortcut { sequence: "Ctrl+L"; onActivated: libPage.doLaunch() }
    Shortcut { sequence: "Ctrl+K"; onActivated: appBackend.stopSelected(libPage.selDebug) }
    Shortcut { sequence: "Ctrl+T"; onActivated: appBackend.swapLiveScreens() }
    Shortcut { sequence: "Ctrl+R"; onActivated: appBackend.refreshAll() }

    ColumnLayout {
        anchors.fill: parent; spacing: 0

        Rectangle {
            Layout.fillWidth: true; Layout.preferredHeight: 54; color: root.pal.bar
            Rectangle { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right; height: 1; color: root.pal.border }
            RowLayout {
                anchors.fill: parent; anchors.leftMargin: 16; anchors.rightMargin: 16; spacing: 8
                Rectangle {
                    Layout.preferredWidth: 28; Layout.preferredHeight: 28; radius: 6; color: "#141821"
                    Rectangle { x: 4; y: 5; width: 9; height: 18; radius: 2; color: "#4f8cff" }
                    Rectangle { x: 15; y: 5; width: 9; height: 18; radius: 2; color: "#22c55e" }
                }
                ColumnLayout { spacing: 0; Text { text: "SplitGames"; color: "#f2f4fa"; font.pixelSize: 16; font.bold: true } Text { text: "Lutris / umu-run · " + appBackend.gameCount + " games"; color: root.pal.sub; font.pixelSize: 11 } }
                Item { Layout.fillWidth: true }
                Rectangle { implicitWidth: pNet.implicitWidth + 20; Layout.preferredHeight: 26; radius: 11; color: appBackend.netState === "active" ? "#163325" : "#3b191d"; border.width: 1; border.color: appBackend.netState === "active" ? "#21543a" : "#63282f"; Text { id: pNet; anchors.centerIn: parent; text: "split-net: " + appBackend.netState; color: appBackend.netState === "active" ? "#4ade80" : "#f87171"; font.pixelSize: 11; font.bold: true } }
                Rectangle { implicitWidth: pRel.implicitWidth + 20; Layout.preferredHeight: 26; radius: 11; color: appBackend.relayState === "active" ? "#163325" : "#3b191d"; border.width: 1; border.color: appBackend.relayState === "active" ? "#21543a" : "#63282f"; Text { id: pRel; anchors.centerIn: parent; text: "relay: " + appBackend.relayState; color: appBackend.relayState === "active" ? "#4ade80" : "#f87171"; font.pixelSize: 11; font.bold: true } }
                Rectangle { implicitWidth: pPads.implicitWidth + 20; Layout.preferredHeight: 26; radius: 11; color: appBackend.padCount > 0 ? "#163325" : "#382c12"; border.width: 1; border.color: appBackend.padCount > 0 ? "#21543a" : "#594419"; Text { id: pPads; anchors.centerIn: parent; text: "Pads: " + appBackend.padCount; color: appBackend.padCount > 0 ? "#4ade80" : "#fbbf24"; font.pixelSize: 11; font.bold: true } }
                Rectangle { implicitWidth: pRam.implicitWidth + 20; Layout.preferredHeight: 26; radius: 11; color: appBackend.ramLevel === 1 ? "#163325" : (appBackend.ramLevel === 2 ? "#382c12" : "#3b191d"); border.width: 1; border.color: appBackend.ramLevel === 1 ? "#21543a" : (appBackend.ramLevel === 2 ? "#594419" : "#63282f"); Text { id: pRam; anchors.centerIn: parent; text: appBackend.ramText; color: appBackend.ramLevel === 1 ? "#4ade80" : (appBackend.ramLevel === 2 ? "#fbbf24" : "#f87171"); font.pixelSize: 11; font.bold: true } }
                Controls.Button { text: "Refresh"; onClicked: appBackend.refreshAll() }
            }
        }

        RowLayout {
            Layout.fillWidth: true; Layout.fillHeight: true; spacing: 0
            Rectangle {
                Layout.preferredWidth: 204; Layout.fillHeight: true; color: root.pal.side
                Rectangle { anchors.right: parent.right; anchors.top: parent.top; anchors.bottom: parent.bottom; width: 1; color: root.pal.border }
                ColumnLayout {
                    anchors.fill: parent; anchors.margins: 10; spacing: 5
                    Repeater {
                        model: [
                            { idx: 0, label: "Library" },
                            { idx: 1, label: "Game Settings" },
                            { idx: 2, label: "Add & Remove" },
                            { idx: 3, label: "Controllers & Profiles" },
                            { idx: 4, label: "System & Maintenance" },
                            { idx: 5, label: "Global Settings" }
                        ]
                        delegate: Rectangle {
                            id: navItem
                            required property var modelData
                            Layout.fillWidth: true; Layout.preferredHeight: 36; radius: 9
                            color: (root.pageIndex === modelData.idx || navMa.containsMouse) ? root.pal.hover : "transparent"
                            border.width: root.pageIndex === modelData.idx ? 1 : 0; border.color: root.pal.accent
                            Text { anchors.verticalCenter: parent.verticalCenter; anchors.left: parent.left; anchors.leftMargin: 12; text: navItem.modelData.label; color: root.pageIndex === navItem.modelData.idx ? "#ffffff" : root.pal.sub; font.pixelSize: 13; font.bold: true }
                            MouseArea { id: navMa; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: root.switchPage(navItem.modelData.idx) }
                        }
                    }
                    Item { Layout.fillHeight: true }
                    Controls.CheckBox { text: "Hide to tray on launch"; checked: appBackend.hideOnLaunch; onToggled: { appBackend.setSidebarToggles(checked, appBackend.minimizeOnClose, appBackend.padNav); root.syncGamepad() } }
                    Controls.CheckBox { text: "Minimize to tray on close"; checked: appBackend.minimizeOnClose; onToggled: appBackend.setSidebarToggles(appBackend.hideOnLaunch, checked, appBackend.padNav) }
                    Controls.CheckBox { text: "Gamepad UI navigation"; checked: appBackend.padNav; onToggled: { appBackend.setSidebarToggles(appBackend.hideOnLaunch, appBackend.minimizeOnClose, checked); root.syncGamepad() } }
                    Text { Layout.leftMargin: 4; Layout.topMargin: 4; text: "v" + Qt.application.version + " · CXX-Qt 0.10"; color: root.pal.sub; font.pixelSize: 11 }
                }
            }

            StackLayout {
                Layout.fillWidth: true; Layout.fillHeight: true; currentIndex: root.pageIndex
                LibraryPage  { id: libPage;      backend: appBackend; gameModel: sharedGameModel; pal: root.pal; rootWin: root }
                EditorPage   { id: editorPage;   backend: appBackend; gameModel: sharedGameModel; pal: root.pal; rootWin: root }
                ManagerPage  { id: mgrPage;      backend: appBackend; gameModel: sharedGameModel; pal: root.pal; rootWin: root }
                PadsPage     { id: padsPage;     backend: appBackend; padModel: sharedPadModel; profileModel: sharedProfileModel; pal: root.pal; rootWin: root }
                SystemPage   { id: sysPage;      backend: appBackend; pal: root.pal; rootWin: root }
                SettingsPage { id: settingsPage; backend: appBackend; pal: root.pal; rootWin: root }
            }
        }

        Rectangle {
            Layout.fillWidth: true; Layout.preferredHeight: 38; color: root.pal.side
            Rectangle { anchors.top: parent.top; anchors.left: parent.left; anchors.right: parent.right; height: 1; color: root.pal.border }
            RowLayout {
                anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 12; spacing: 10
                Controls.Button { Layout.preferredWidth: 132; text: logDrawer.opened ? "Log Drawer ▼" : "Log Drawer ▲"; onClicked: logDrawer.opened = !logDrawer.opened }
                Text { Layout.fillWidth: true; text: appBackend.statusMessage; color: root.pal.sub; font.pixelSize: 11; elide: Text.ElideRight }
            }
        }

        LogDrawer { id: logDrawer; Layout.fillWidth: true; backend: appBackend; pal: root.pal }
    }

    Controls.Dialog {
        id: unsavedDlg; title: "Unsaved Changes"; modal: true; anchors.centerIn: parent; standardButtons: Controls.Dialog.Yes | Controls.Dialog.No
        onAccepted: {
            if (root.pageIndex === 1) editorPage.loadGame(editorPage.slug)
            else if (root.pageIndex === 5) settingsPage.loadFromJson(appBackend.uiCfgJson)
            root.applyPageSwitch(root.pendingPageIndex)
        }
        Controls.Label { text: "Discard unsaved changes and switch page?" }
    }
    Controls.Dialog {
        id: quitDialog; title: "Tasks Running"; modal: true; anchors.centerIn: parent; standardButtons: Controls.Dialog.Yes | Controls.Dialog.No
        onAccepted: { root.quitting = true; appBackend.prepareQuit(); Qt.quit() }
        Controls.Label { text: appBackend.activeTasks + " background task(s) are still running. Quit anyway?" }
    }
}
