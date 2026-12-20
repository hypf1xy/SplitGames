pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

Item {
    id: padsPage
    required property var backend
    required property var pal
    required property var rootWin

    property int curPadRow: -1
    property int curProfRow: -1
    property alias padTestChecked: cbPadTest.checked

    readonly property var padsList: {
        try { const a = JSON.parse(padsPage.backend.padsJson || "[]"); return Array.isArray(a) ? a : [] }
        catch (e) { return [] }
    }
    readonly property var profsList: {
        try { const a = JSON.parse(padsPage.backend.profilesJson || "[]"); return Array.isArray(a) ? a : [] }
        catch (e) { return [] }
    }

    Connections {
        target: padsPage.backend
        function onSelectedPadRowChanged() {
            if (padsPage.backend.selectedPadRow >= 0 && padsPage.backend.selectedPadRow < padsPage.padsList.length) {
                padsPage.curPadRow = padsPage.backend.selectedPadRow
            }
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 18
        spacing: 12

        RowLayout {
            Layout.fillWidth: true
            Text { text: "Connected Controllers (Persistent Order)"; color: "#f2f4fa"; font.pixelSize: 17; font.bold: true }
            Item { Layout.fillWidth: true }
            Controls.Button { text: "Refresh"; onClicked: padsPage.backend.refreshAll() }
            Controls.Button { text: "Up"; onClicked: padsPage.backend.movePad(padsPage.curPadRow, -1) }
            Controls.Button { text: "Down"; onClicked: padsPage.backend.movePad(padsPage.curPadRow, 1) }
            Controls.Button { text: "Swap P1 ↔ P2"; onClicked: padsPage.backend.swapPadOrder() }
            Controls.Button { text: "Reset"; onClicked: padsPage.backend.resetPadOrder() }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 210
            radius: 8
            color: padsPage.pal.bar
            border.width: 1
            border.color: padsPage.pal.border
            clip: true

            ColumnLayout {
                anchors.fill: parent
                spacing: 0

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 30
                    color: padsPage.pal.hover
                    RowLayout {
                        anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8; spacing: 8
                        Text { Layout.preferredWidth: 46; text: "Order"; color: padsPage.pal.txt; font.bold: true; font.pixelSize: 12 }
                        Text { Layout.fillWidth: true; text: "Controller Name"; color: padsPage.pal.txt; font.bold: true; font.pixelSize: 12 }
                        Text { Layout.preferredWidth: 150; text: "Event"; color: padsPage.pal.txt; font.bold: true; font.pixelSize: 12 }
                        Text { Layout.preferredWidth: 80; text: "JS"; color: padsPage.pal.txt; font.bold: true; font.pixelSize: 12 }
                        Text { Layout.fillWidth: true; text: "Physical Path"; color: padsPage.pal.txt; font.bold: true; font.pixelSize: 12 }
                        Text { Layout.preferredWidth: 110; text: "Uniq"; color: padsPage.pal.txt; font.bold: true; font.pixelSize: 12 }
                    }
                }

                ListView {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    model: padsPage.padsList
                    delegate: Rectangle {
                        id: padRow
                        required property int index
                        required property var modelData
                        width: ListView.view.width
                        height: 30
                        color: padsPage.curPadRow === index ? padsPage.pal.btn : (index % 2 === 1 ? padsPage.pal.card : padsPage.pal.bar)
                        MouseArea { anchors.fill: parent; onClicked: padsPage.curPadRow = padRow.index }
                        RowLayout {
                            anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8; spacing: 8
                            Text { Layout.preferredWidth: 46; text: String(padRow.index + 1); color: padsPage.pal.txt; font.pixelSize: 12 }
                            Text { Layout.fillWidth: true; text: String(padRow.modelData.name || ""); color: padsPage.pal.txt; font.pixelSize: 12; elide: Text.ElideRight }
                            Text { Layout.preferredWidth: 150; text: String(padRow.modelData.event || ""); color: padsPage.pal.txt; font.pixelSize: 12; elide: Text.ElideRight }
                            Text { Layout.preferredWidth: 80; text: (Array.isArray(padRow.modelData.js) ? padRow.modelData.js.join(", ") : ""); color: padsPage.pal.txt; font.pixelSize: 12; elide: Text.ElideRight }
                            Text { Layout.fillWidth: true; text: String(padRow.modelData.phys || ""); color: padsPage.pal.txt; font.pixelSize: 12; elide: Text.ElideRight }
                            Text { Layout.preferredWidth: 110; text: String(padRow.modelData.uniq || ""); color: padsPage.pal.txt; font.pixelSize: 12; elide: Text.ElideRight }
                        }
                    }
                }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 54
            radius: 10
            color: padsPage.pal.card
            border.width: 1
            border.color: padsPage.pal.border

            RowLayout {
                anchors.fill: parent
                anchors.margins: 12
                spacing: 10

                Controls.CheckBox {
                    id: cbPadTest
                    text: "Press to Identify (Live Test)"
                    onToggled: padsPage.rootWin.syncGamepad()
                }
                Controls.Button {
                    text: padsPage.backend.assignMode ? "Cancel Assign" : "Press to Assign P1->P4"
                    onClicked: { padsPage.backend.toggleAssignMode(); padsPage.rootWin.syncGamepad() }
                }
                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 28
                    radius: 11
                    color: padsPage.backend.padTestLevel === 1 ? "#163325" : (padsPage.backend.padTestLevel === 2 ? "#382c12" : padsPage.pal.hover)
                    border.width: 1
                    border.color: padsPage.backend.padTestLevel === 1 ? "#21543a" : (padsPage.backend.padTestLevel === 2 ? "#594419" : padsPage.pal.border)
                    Text {
                        anchors.fill: parent; anchors.leftMargin: 10; anchors.rightMargin: 10
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        font.pixelSize: 11; font.bold: true
                        color: padsPage.backend.padTestLevel === 1 ? "#4ade80" : (padsPage.backend.padTestLevel === 2 ? "#fbbf24" : "#93c5fd")
                        text: padsPage.backend.padTestText
                    }
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Text { text: "Player Profiles"; color: "#f2f4fa"; font.pixelSize: 17; font.bold: true }
            Item { Layout.fillWidth: true }
            Controls.Button {
                text: "Set SteamID64"
                onClicked: {
                    if (padsPage.curProfRow < 0 || padsPage.curProfRow >= padsPage.profsList.length) return
                    const pr = padsPage.profsList[padsPage.curProfRow]
                    sidErrLbl.text = ""
                    sidInput.text = pr.steamid === "-" ? "" : pr.steamid
                    sidDialog.profName = pr.name
                    sidDialog.open()
                }
            }
            Controls.Button {
                text: "Open Profile Folder"
                onClicked: {
                    if (padsPage.profsList.length === 0) return
                    const idx = (padsPage.curProfRow >= 0 && padsPage.curProfRow < padsPage.profsList.length) ? padsPage.curProfRow : 0
                    padsPage.backend.openPath(padsPage.profsList[idx].path)
                }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.fillHeight: true
            radius: 8
            color: padsPage.pal.bar
            border.width: 1
            border.color: padsPage.pal.border
            clip: true

            ColumnLayout {
                anchors.fill: parent
                spacing: 0

                Rectangle {
                    Layout.fillWidth: true
                    Layout.preferredHeight: 30
                    color: padsPage.pal.hover
                    RowLayout {
                        anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8; spacing: 8
                        Text { Layout.preferredWidth: 120; text: "Profile"; color: padsPage.pal.txt; font.bold: true; font.pixelSize: 12 }
                        Text { Layout.preferredWidth: 170; text: "SteamID64"; color: padsPage.pal.txt; font.bold: true; font.pixelSize: 12 }
                        Text { Layout.fillWidth: true; text: "Game Saves"; color: padsPage.pal.txt; font.bold: true; font.pixelSize: 12 }
                        Text { Layout.fillWidth: true; text: "Folder"; color: padsPage.pal.txt; font.bold: true; font.pixelSize: 12 }
                    }
                }

                ListView {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    model: padsPage.profsList
                    delegate: Rectangle {
                        id: profRow
                        required property int index
                        required property var modelData
                        width: ListView.view.width
                        height: 30
                        color: padsPage.curProfRow === index ? padsPage.pal.btn : (index % 2 === 1 ? padsPage.pal.card : padsPage.pal.bar)
                        MouseArea { anchors.fill: parent; onClicked: padsPage.curProfRow = profRow.index }
                        RowLayout {
                            anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8; spacing: 8
                            Text { Layout.preferredWidth: 120; text: profRow.modelData.name; color: padsPage.pal.txt; font.pixelSize: 12 }
                            Text { Layout.preferredWidth: 170; text: profRow.modelData.steamid; color: padsPage.pal.txt; font.pixelSize: 12 }
                            Text { Layout.fillWidth: true; text: (profRow.modelData.saves && profRow.modelData.saves.length > 0) ? profRow.modelData.saves.join(", ") : "-"; color: padsPage.pal.txt; font.pixelSize: 12; elide: Text.ElideRight }
                            Text { Layout.fillWidth: true; text: profRow.modelData.path; color: padsPage.pal.txt; font.pixelSize: 12; elide: Text.ElideMiddle }
                        }
                    }
                }
            }
        }
    }

    Controls.Dialog {
        id: sidDialog
        property string profName: ""
        title: "Set SteamID64 — " + profName
        modal: true
        anchors.centerIn: parent
        width: 420
        standardButtons: Controls.Dialog.Ok | Controls.Dialog.Cancel

        onAccepted: {
            const err = padsPage.backend.setProfileSteamId(profName, sidInput.text)
            if (err && err.length > 0) {
                sidErrLbl.text = err
                sidDialog.open()
            }
        }

        ColumnLayout {
            width: parent.width
            spacing: 8
            Controls.Label { text: "17 digits starting with 7656119:"; wrapMode: Text.WordWrap; Layout.fillWidth: true }
            Controls.TextField { id: sidInput; Layout.fillWidth: true; placeholderText: "76561198000000001" }
            Controls.Label { id: sidErrLbl; color: "#f87171"; visible: text.length > 0; wrapMode: Text.WordWrap; Layout.fillWidth: true }
        }
    }
}
