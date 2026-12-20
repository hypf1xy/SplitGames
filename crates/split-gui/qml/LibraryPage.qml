pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

Item {
    id: lib
    required property var backend
    required property var pal
    required property var rootWin

    property int selPlayers: 2
    property bool selVert: true
    property bool selForceSplit: false
    property bool selGamescope: true
    property bool selNetns: false
    property bool selDebug: false
    property string lastSlug: ""

    readonly property var allGames: {
        try { const a = JSON.parse(lib.backend.gamesJson || "[]"); return Array.isArray(a) ? a : [] }
        catch (e) { return [] }
    }
    readonly property var monitors: {
        try { const a = JSON.parse(lib.backend.monitorsJson || "[]"); return Array.isArray(a) ? a : [] }
        catch (e) { return [] }
    }
    readonly property var filteredGames: {
        const q = searchEdit.text.trim().toLowerCase()
        if (!q) return allGames
        return allGames.filter(g => g.name.toLowerCase().indexOf(q) >= 0 || g.slug.toLowerCase().indexOf(q) >= 0)
    }
    readonly property var selectedGame: {
        for (let i = 0; i < allGames.length; i++) {
            if (allGames[i].slug === lib.backend.selectedSlug) return allGames[i]
        }
        return null
    }

    function syncControlsFromSelected() {
        const g = selectedGame
        if (!g) return
        if (g.slug === lastSlug) return
        lastSlug = g.slug
        selPlayers = g.players || 2
        selVert = !!g.vertical_2p
        selForceSplit = !!g.single_monitor_split
        selGamescope = lib.backend.defaultUseGamescope
        selNetns = !!g.netns
        layoutPreview.clearPick()
        lib.backend.updatePreview(selPlayers, selVert, selForceSplit)
    }

    function doLaunch() {
        if (!selectedGame) return
        lib.backend.launchSelected(
            selPlayers, selVert, selForceSplit, selGamescope, selNetns,
            cbDbus.currentText, cbWl.currentText, cbDev.currentText, cbWm.currentText,
            cbMon.currentIndex - 1
        )
    }

    function handlePadNav(act) {
        if (searchEdit.activeFocus || filteredGames.length === 0) return
        let curIdx = 0
        for (let i = 0; i < filteredGames.length; i++) {
            if (filteredGames[i].slug === lib.backend.selectedSlug) { curIdx = i; break }
        }
        if (act === "right") lib.backend.selectGame(filteredGames[(curIdx + 1) % filteredGames.length].slug)
        else if (act === "left") lib.backend.selectGame(filteredGames[(curIdx - 1 + filteredGames.length) % filteredGames.length].slug)
        else if (act === "up") { selPlayers = Math.min(4, selPlayers + 1); lib.backend.updatePreview(selPlayers, selVert, selForceSplit) }
        else if (act === "down") { selPlayers = Math.max(1, selPlayers - 1); lib.backend.updatePreview(selPlayers, selVert, selForceSplit) }
        else if (act === "layout" && selPlayers === 2) { selVert = !selVert; lib.backend.updatePreview(selPlayers, selVert, selForceSplit) }
        else if (act === "swap" && selPlayers >= 2) lib.backend.swapPreviewPads(0, 1, selPlayers, selVert, selForceSplit)
        else if (act === "back") searchEdit.text = ""
        else if (act === "confirm") doLaunch()
    }

    onSelectedGameChanged: syncControlsFromSelected()
    Component.onCompleted: syncControlsFromSelected()

    RowLayout {
        anchors.fill: parent
        spacing: 0

        // Sol oyun kart ızgarası
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.margins: 14
            spacing: 10

            Controls.TextField {
                id: searchEdit
                Layout.fillWidth: true
                placeholderText: "Search games..."
            }

            GridView {
                id: grid
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                cellWidth: 208
                cellHeight: 332
                model: lib.filteredGames

                delegate: Item {
                    id: cardSlot
                    required property var modelData
                    width: grid.cellWidth
                    height: grid.cellHeight

                    GameCard {
                        anchors.centerIn: parent
                        slug: cardSlot.modelData.slug
                        gameName: cardSlot.modelData.name
                        isNative: cardSlot.modelData.native
                        hasNetns: cardSlot.modelData.netns
                        hasGb: cardSlot.modelData.goldberg_mode !== "none"
                        hasEos: cardSlot.modelData.eos_mode !== "none"
                        running: cardSlot.modelData.running
                        pids: cardSlot.modelData.pids
                        artUrl: cardSlot.modelData.art_url
                        artKind: cardSlot.modelData.art_kind
                        selected: lib.backend.selectedSlug === cardSlot.modelData.slug
                        pal: lib.pal
                        onClicked: (sg) => lib.backend.selectGame(sg)
                    }
                }
            }

            Rectangle {
                visible: lib.backend.padNav
                Layout.fillWidth: true
                implicitHeight: padHint.implicitHeight + 10
                radius: 10
                color: lib.pal.hover
                border.width: 1
                border.color: lib.pal.border
                Text {
                    id: padHint
                    anchors.fill: parent
                    anchors.margins: 6
                    wrapMode: Text.WordWrap
                    color: "#93c5fd"
                    font.pixelSize: 11
                    font.bold: true
                    text: (lib.backend.anySessionRunning || !lib.rootWin.active)
                          ? "Gamepad navigation paused while a game is running or unfocused."
                          : "Gamepad Nav Active: ◄► Game · ▲▼ 1-4P · X Layout · Y Swap Pads · A Launch"
                }
            }
        }

        // Sağ kontrol paneli (382 px)
        Rectangle {
            Layout.preferredWidth: 382
            Layout.fillHeight: true
            color: lib.pal.bar
            Rectangle { anchors.left: parent.left; anchors.top: parent.top; anchors.bottom: parent.bottom; width: 1; color: lib.pal.border }

            Controls.ScrollView {
                anchors.fill: parent
                contentWidth: availableWidth
                clip: true

                ColumnLayout {
                    width: parent.width - 28
                    x: 14
                    y: 10
                    spacing: 7

                    Text {
                        Layout.fillWidth: true
                        text: lib.selectedGame ? lib.selectedGame.name : "Select a game"
                        color: "#f4f7fc"
                        font.pixelSize: 17
                        font.bold: true
                        wrapMode: Text.WordWrap
                    }

                    Text {
                        Layout.fillWidth: true
                        color: lib.pal.sub
                        font.pixelSize: 11
                        wrapMode: Text.WordWrap
                        text: {
                            const g = lib.selectedGame
                            if (!g) return "-"
                            const mode = g.native ? ("Native (" + g.arch + ")") : g.proton
                            const aid = g.steam_appid ? String(g.steam_appid) : "-"
                            return mode + " · AppID: " + aid + "\n" + g.exe
                        }
                    }

                    Rectangle {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 24
                        radius: 11
                        color: lib.backend.selectedRunning ? "#163325" : lib.pal.hover
                        border.width: 1
                        border.color: lib.backend.selectedRunning ? "#21543a" : lib.pal.border
                        Text {
                            anchors.centerIn: parent
                            text: lib.backend.selectedStateText
                            color: lib.backend.selectedRunning ? "#4ade80" : "#93c5fd"
                            font.pixelSize: 11
                            font.bold: true
                        }
                    }

                    Text { text: "SCREEN PREVIEW"; color: lib.pal.sub; font.pixelSize: 11; font.bold: true; Layout.topMargin: 2 }

                    LayoutPreview {
                        id: layoutPreview
                        Layout.fillWidth: true
                        Layout.preferredHeight: 158
                        slotsJson: lib.backend.previewSlotsJson
                        monLabel: lib.backend.previewMonLabel
                        onPairSwapRequested: (a, b) => lib.backend.swapPreviewPads(a, b, lib.selPlayers, lib.selVert, lib.selForceSplit)
                    }

                    Text {
                        Layout.fillWidth: true
                        text: "Click slots to swap launch controller mapping."
                        color: lib.pal.sub
                        font.pixelSize: 11
                        wrapMode: Text.WordWrap
                    }

                    Text { text: "PLAYERS"; color: lib.pal.sub; font.pixelSize: 11; font.bold: true; Layout.topMargin: 2 }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 6
                        Repeater {
                            model: [1, 2, 3, 4]
                            delegate: Controls.Button {
                                required property int modelData
                                Layout.fillWidth: true
                                text: modelData + "P"
                                checkable: true
                                checked: lib.selPlayers === modelData
                                onClicked: {
                                    lib.selPlayers = modelData
                                    lib.backend.updatePreview(lib.selPlayers, lib.selVert, lib.selForceSplit)
                                }
                            }
                        }
                    }

                    Text { text: "SPLIT LAYOUT (2P)"; color: lib.pal.sub; font.pixelSize: 11; font.bold: true; Layout.topMargin: 2 }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 6
                        Controls.Button {
                            Layout.fillWidth: true
                            text: "Side by Side"
                            enabled: lib.selPlayers === 2
                            checkable: true
                            checked: lib.selVert
                            onClicked: { lib.selVert = true; lib.backend.updatePreview(lib.selPlayers, lib.selVert, lib.selForceSplit) }
                        }
                        Controls.Button {
                            Layout.fillWidth: true
                            text: "Top / Bottom"
                            enabled: lib.selPlayers === 2
                            checkable: true
                            checked: !lib.selVert
                            onClicked: { lib.selVert = false; lib.backend.updatePreview(lib.selPlayers, lib.selVert, lib.selForceSplit) }
                        }
                    }

                    Controls.CheckBox {
                        text: "Force single monitor (--split)"
                        checked: lib.selForceSplit
                        enabled: lib.monitors.length >= 2
                        onToggled: { lib.selForceSplit = checked; lib.backend.updatePreview(lib.selPlayers, lib.selVert, lib.selForceSplit) }
                    }
                    Controls.CheckBox {
                        text: "Use gamescope"
                        checked: lib.selGamescope
                        onToggled: lib.selGamescope = checked
                    }
                    Controls.CheckBox {
                        text: "Virtual LAN isolation (netns)"
                        checked: lib.selNetns
                        onToggled: lib.selNetns = checked
                    }

                    GridLayout {
                        Layout.fillWidth: true
                        columns: 3
                        columnSpacing: 4
                        rowSpacing: 4

                        Controls.Label { text: "D-Bus"; font.pixelSize: 11; color: lib.pal.sub }
                        Controls.Label { text: "Wayland"; font.pixelSize: 11; color: lib.pal.sub }
                        Controls.Label { text: "/dev"; font.pixelSize: 11; color: lib.pal.sub }
                        Controls.ComboBox { id: cbDbus; Layout.fillWidth: true; model: ["Default", "On", "Off"] }
                        Controls.ComboBox { id: cbWl; Layout.fillWidth: true; model: ["Default", "On", "Off"] }
                        Controls.ComboBox { id: cbDev; Layout.fillWidth: true; model: ["Default", "On", "Off"] }

                        Controls.Label { text: "WM"; font.pixelSize: 11; color: lib.pal.sub }
                        Controls.ComboBox { id: cbWm; Layout.fillWidth: true; model: ["auto", "kwin", "hyprland", "niri"] }
                        Controls.ComboBox {
                            id: cbMon
                            Layout.fillWidth: true
                            model: {
                                const arr = ["Auto"]
                                for (let i = 0; i < lib.monitors.length; i++) arr.push("Mon " + i)
                                return arr
                            }
                        }
                    }

                    Controls.CheckBox {
                        text: "Debug env (SPLIT_DEBUG=1)"
                        checked: lib.selDebug
                        onToggled: lib.selDebug = checked
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        Text { text: "CONTROLLER MAPPING"; color: lib.pal.sub; font.pixelSize: 11; font.bold: true }
                        Item { Layout.fillWidth: true }
                        Controls.Button {
                            text: "Swap P1↔P2"
                            onClicked: lib.backend.swapPreviewPads(0, 1, lib.selPlayers, lib.selVert, lib.selForceSplit)
                        }
                        Controls.Button {
                            text: "Reset"
                            onClicked: { layoutPreview.clearPick(); lib.backend.resetLaunchPads(lib.selPlayers, lib.selVert, lib.selForceSplit) }
                        }
                    }

                    Text {
                        Layout.fillWidth: true
                        text: lib.backend.padMapText
                        color: lib.pal.sub
                        font.pixelSize: 11
                        wrapMode: Text.WordWrap
                    }

                    Controls.Button {
                        Layout.fillWidth: true
                        Layout.preferredHeight: 40
                        text: "LAUNCH"
                        highlighted: true
                        enabled: !!lib.selectedGame
                        onClicked: lib.doLaunch()
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 6
                        Controls.Button {
                            Layout.fillWidth: true
                            text: "Swap Screens"
                            enabled: lib.backend.anySessionRunning
                            onClicked: lib.backend.swapLiveScreens()
                        }
                        Controls.Button {
                            Layout.fillWidth: true
                            text: "Stop"
                            enabled: lib.backend.selectedRunning
                            onClicked: lib.backend.stopSelected(lib.selDebug)
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 4
                        Controls.Button { Layout.fillWidth: true; text: "Edit"; onClicked: lib.rootWin.openEditorForSelected() }
                        Controls.Button { Layout.fillWidth: true; text: "Saves"; onClicked: lib.backend.openFolder("saves") }
                        Controls.Button { Layout.fillWidth: true; text: "Overlay"; onClicked: lib.backend.openFolder("overlay") }
                        Controls.Button { Layout.fillWidth: true; text: "Logs"; onClicked: lib.rootWin.openGameLogs() }
                    }

                    Item { Layout.preferredHeight: 12 }
                }
            }
        }
    }
}
