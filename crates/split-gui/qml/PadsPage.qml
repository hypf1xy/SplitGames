pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic as Basic
import QtQuick.Layouts
import io.splitgames.ui

Item {
    id: padsPage
    required property var backend
    required property var rootWin
    required property PadListModel padModel
    required property ProfileListModel profileModel

    property int curPadRow: -1
    property int curProfRow: -1
    property alias padTestChecked: cbPadTest.checked

    Connections {
        target: padsPage.backend
        function onSelectedPadRowChanged() {
            if (padsPage.backend.selectedPadRow >= 0 && padsPage.backend.selectedPadRow < padsPage.padModel.count) {
                padsPage.curPadRow = padsPage.backend.selectedPadRow
            }
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Rectangle {
            Layout.fillWidth: true; Layout.preferredHeight: 62; color: "transparent"
            RowLayout {
                anchors.fill: parent; anchors.leftMargin: 24; anchors.rightMargin: 24; spacing: 10
                Text { text: I18n.t("nav.players"); color: Theme.text; font.pixelSize: Theme.fontXl; font.weight: Font.DemiBold; elide: Text.ElideRight; Layout.fillWidth: true }
                SgButton { iconName: "refresh"; text: I18n.t("common.refresh"); onClicked: padsPage.backend.refreshAll() }
            }
            Rectangle { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right; height: 1; color: Theme.border }
        }

        Basic.ScrollView {
            id: padspageScroll1
            Layout.fillWidth: true; Layout.fillHeight: true
            contentWidth: availableWidth; clip: true
            Basic.ScrollBar.vertical.policy: Basic.ScrollBar.AsNeeded; Basic.ScrollBar.horizontal.policy: Basic.ScrollBar.AlwaysOff
                Binding { target: padspageScroll1.contentItem; property: "boundsBehavior"; value: Flickable.StopAtBounds; when: padspageScroll1.contentItem !== null && padspageScroll1.contentItem.hasOwnProperty("boundsBehavior") }

            Item {
                width: parent.width
                implicitHeight: pCol.implicitHeight + 52

                ColumnLayout {
                    id: pCol
                    width: Math.min(960, Math.max(300, parent.width - 48))
                    x: Math.max(24, Math.round((parent.width - width) / 2))
                    y: 22
                    spacing: 22

                    SgSection {
                        title: I18n.tr("Connected Controllers", "Bağlı Kontrolcüler")
                        subtitle: I18n.tr("Persistent player order saved across launches.", "Başlatmalar arasında korunan kalıcı oyuncu sırası.")

                        Flow {
                            Layout.fillWidth: true; spacing: 8
                            SgButton { text: I18n.tr("Up", "Yukarı"); enabled: padsPage.curPadRow > 0; onClicked: padsPage.backend.movePad(padsPage.curPadRow, -1) }
                            SgButton { text: I18n.tr("Down", "Aşağı"); enabled: padsPage.curPadRow >= 0 && padsPage.curPadRow < padsPage.padModel.count - 1; onClicked: padsPage.backend.movePad(padsPage.curPadRow, 1) }
                            SgButton { iconName: "swap"; text: "P1 ↔ P2"; enabled: padsPage.padModel.count >= 2; onClicked: padsPage.backend.swapPadOrder() }
                            SgButton { variant: "ghost"; text: I18n.t("common.reset"); onClicked: padsPage.backend.resetPadOrder() }
                        }

                        Rectangle {
                            Layout.fillWidth: true
                            Layout.preferredHeight: Math.max(120, Math.min(260, padsPage.padModel.count * 40 + 34))
                            radius: Theme.radiusMd; color: Theme.bg; border.width: 1; border.color: Theme.border; clip: true
                            ColumnLayout {
                                anchors.fill: parent; spacing: 0
                                Rectangle {
                                    Layout.fillWidth: true; Layout.preferredHeight: 32; color: Theme.elevated
                                    RowLayout {
                                        anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 12; spacing: 8
                                        Text { Layout.preferredWidth: 44; text: I18n.tr("Slot", "Sıra"); color: Theme.textMuted; font.pixelSize: Theme.fontXs; font.weight: Font.DemiBold }
                                        Text { Layout.fillWidth: true; text: I18n.tr("Controller", "Kontrolcü"); color: Theme.textMuted; font.pixelSize: Theme.fontXs; font.weight: Font.DemiBold }
                                        Text { Layout.preferredWidth: 140; text: "Event"; color: Theme.textMuted; font.pixelSize: Theme.fontXs; font.weight: Font.DemiBold; visible: pCol.width >= 600 }
                                        Text { Layout.fillWidth: true; text: I18n.tr("Path", "Yol"); color: Theme.textMuted; font.pixelSize: Theme.fontXs; font.weight: Font.DemiBold; visible: pCol.width >= 820 }
                                    }
                                }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                ListView {
                                    Layout.fillWidth: true; Layout.fillHeight: true; clip: true; boundsBehavior: Flickable.StopAtBounds
                                    model: padsPage.padModel
                                    Basic.ScrollBar.vertical: Basic.ScrollBar { policy: Basic.ScrollBar.AsNeeded }
                                    delegate: Rectangle {
                                        id: padRow
                                        required property int index; required property string name; required property string event
                                        required property string jsText; required property string phys; required property string uniq
                                        readonly property bool isSel: padsPage.curPadRow === index
                                        readonly property bool isLive: padsPage.backend.selectedPadRow === index && (cbPadTest.checked || padsPage.backend.assignMode)
                                        width: ListView.view ? ListView.view.width : 400; height: 40
                                        color: isLive ? Theme.accentSoft : (isSel ? Theme.hover : (index % 2 === 1 ? Theme.surface : Theme.bg))
                                        Rectangle { anchors.left: parent.left; anchors.top: parent.top; anchors.bottom: parent.bottom; width: 3; color: Theme.accent; visible: padRow.isSel || padRow.isLive }
                                        MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: padsPage.curPadRow = padRow.index }
                                        RowLayout {
                                            anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 12; spacing: 8
                                            Text { Layout.preferredWidth: 44; text: "P" + (padRow.index + 1); color: (padRow.isSel || padRow.isLive) ? Theme.accent : Theme.textMuted; font.pixelSize: Theme.fontSm; font.weight: Font.DemiBold }
                                            Text { Layout.fillWidth: true; text: padRow.name; color: Theme.text; font.pixelSize: Theme.fontMd; elide: Text.ElideRight }
                                            Text { Layout.preferredWidth: 140; text: padRow.event; color: Theme.textMuted; font.pixelSize: Theme.fontXs; font.family: Theme.monoFamily; elide: Text.ElideRight; visible: pCol.width >= 600 }
                                            Text { Layout.fillWidth: true; text: padRow.phys; color: Theme.textSubtle; font.pixelSize: Theme.fontXs; elide: Text.ElideMiddle; visible: pCol.width >= 820 }
                                        }
                                    }
                                }
                            }
                        }

                        Flow {
                            Layout.fillWidth: true; spacing: 10
                            SgSwitch {
                                id: cbPadTest
                                text: I18n.tr("Press to Identify", "Tuşa Basarak Tanı")
                                tipText: I18n.tr("Listens read-only via evdev (0% idle CPU) to highlight pressed controllers.", "Basılan kontrolcüyü parlatmak için evdev üzerinden salt-okunur dinler.")
                                onToggled: padsPage.rootWin.syncGamepad()
                            }
                            SgButton {
                                variant: padsPage.backend.assignMode ? "danger" : "secondary"
                                text: padsPage.backend.assignMode ? I18n.tr("Cancel Assign", "İptal Et") : I18n.tr("Assign P1 → P4", "Sırayı Ata P1 → P4")
                                onClicked: { padsPage.backend.toggleAssignMode(); padsPage.rootWin.syncGamepad() }
                            }
                        }

                        Rectangle {
                            Layout.fillWidth: true; Layout.preferredHeight: 34; radius: Theme.radiusMd
                            color: padsPage.backend.padTestLevel === 1 ? Theme.okSoft : (padsPage.backend.padTestLevel === 2 ? Theme.warnSoft : Theme.bg)
                            border.width: 1
                            border.color: padsPage.backend.padTestLevel === 1 ? Theme.ok : (padsPage.backend.padTestLevel === 2 ? Theme.warn : Theme.border)
                            Text {
                                anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 12
                                verticalAlignment: Text.AlignVCenter; elide: Text.ElideRight
                                font.pixelSize: Theme.fontSm
                                color: padsPage.backend.padTestLevel === 1 ? Theme.ok : (padsPage.backend.padTestLevel === 2 ? Theme.warn : Theme.textMuted)
                                text: padsPage.backend.padTestText
                            }
                        }
                    }

                    SgSection {
                        title: I18n.tr("Player Profiles", "Oyuncu Profilleri")
                        subtitle: I18n.tr("Isolated save folders and LAN SteamID64 identities.", "İzole kayıt klasörleri ve LAN SteamID64 kimlikleri.")

                        Flow {
                            Layout.fillWidth: true; spacing: 8
                            SgButton {
                                text: I18n.tr("Set SteamID64", "SteamID64 Ayarla")
                                enabled: padsPage.curProfRow >= 0 && padsPage.curProfRow < padsPage.profileModel.count
                                onClicked: {
                                    const curSid = padsPage.profileModel.steamidAt(padsPage.curProfRow)
                                    sidErrLbl.text = ""
                                    sidInput.text = curSid === "-" ? "" : curSid
                                    sidDialog.profName = padsPage.profileModel.nameAt(padsPage.curProfRow)
                                    sidDialog.open()
                                }
                            }
                            SgButton {
                                iconName: "folder"; text: I18n.tr("Open Folder", "Klasörü Aç")
                                enabled: padsPage.profileModel.count > 0
                                onClicked: {
                                    const idx = (padsPage.curProfRow >= 0 && padsPage.curProfRow < padsPage.profileModel.count) ? padsPage.curProfRow : 0
                                    const pth = padsPage.profileModel.pathAt(idx)
                                    if (pth && String(pth).length > 0) padsPage.backend.openPath(pth)
                                }
                            }
                        }

                        Rectangle {
                            Layout.fillWidth: true
                            Layout.preferredHeight: Math.max(120, Math.min(280, padsPage.profileModel.count * 40 + 34))
                            radius: Theme.radiusMd; color: Theme.bg; border.width: 1; border.color: Theme.border; clip: true
                            ColumnLayout {
                                anchors.fill: parent; spacing: 0
                                Rectangle {
                                    Layout.fillWidth: true; Layout.preferredHeight: 32; color: Theme.elevated
                                    RowLayout {
                                        anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 12; spacing: 8
                                        Text { Layout.preferredWidth: 110; text: I18n.tr("Profile", "Profil"); color: Theme.textMuted; font.pixelSize: Theme.fontXs; font.weight: Font.DemiBold }
                                        Text { Layout.preferredWidth: 165; text: "SteamID64"; color: Theme.textMuted; font.pixelSize: Theme.fontXs; font.weight: Font.DemiBold }
                                        Text { Layout.fillWidth: true; text: I18n.tr("Saves", "Kayıtlar"); color: Theme.textMuted; font.pixelSize: Theme.fontXs; font.weight: Font.DemiBold; visible: pCol.width >= 660 }
                                    }
                                }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                ListView {
                                    Layout.fillWidth: true; Layout.fillHeight: true; clip: true; boundsBehavior: Flickable.StopAtBounds
                                    model: padsPage.profileModel
                                    delegate: Rectangle {
                                        id: profRow
                                        required property int index; required property string name; required property string steamid
                                        required property string savesText; required property string path
                                        width: ListView.view ? ListView.view.width : 400; height: 40
                                        color: padsPage.curProfRow === index ? Theme.hover : (index % 2 === 1 ? Theme.surface : Theme.bg)
                                        Rectangle { anchors.left: parent.left; anchors.top: parent.top; anchors.bottom: parent.bottom; width: 3; color: Theme.accent; visible: padsPage.curProfRow === profRow.index }
                                        MouseArea { anchors.fill: parent; cursorShape: Qt.PointingHandCursor; onClicked: padsPage.curProfRow = profRow.index }
                                        RowLayout {
                                            anchors.fill: parent; anchors.leftMargin: 12; anchors.rightMargin: 12; spacing: 8
                                            Text { Layout.preferredWidth: 110; text: profRow.name; color: Theme.text; font.pixelSize: Theme.fontMd; elide: Text.ElideRight }
                                            Text { Layout.preferredWidth: 165; text: profRow.steamid; color: Theme.textMuted; font.pixelSize: Theme.fontSm; font.family: Theme.monoFamily; elide: Text.ElideRight }
                                            Text { Layout.fillWidth: true; text: profRow.savesText; color: Theme.textMuted; font.pixelSize: Theme.fontSm; elide: Text.ElideRight; visible: pCol.width >= 660 }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Basic.Dialog {
        id: sidDialog; property string profName: ""; title: "SteamID64 — " + profName
        modal: true; anchors.centerIn: parent; implicitWidth: 420; width: Math.min(420, padsPage.width - 40)
        standardButtons: Basic.Dialog.Ok | Basic.Dialog.Cancel
        Binding {
            target: sidDialog.standardButton(Basic.Dialog.Ok)
            property: "enabled"
            value: sidInput.acceptableInput
        }
        onAccepted: { if (!sidInput.acceptableInput) { sidErrLbl.text = I18n.tr("Invalid SteamID64.", "Geçersiz SteamID64."); Qt.callLater(function() { sidDialog.open() }); return } const err = padsPage.backend.setProfileSteamId(profName, sidInput.text); if (err && err.length > 0) { sidErrLbl.text = err; Qt.callLater(function() { sidDialog.open() }) } }
        contentItem: ColumnLayout {
            spacing: 8
            Text { text: I18n.tr("17 digits starting with 7656119:", "7656119 ile başlayan 17 haneli numara:"); color: Theme.textMuted; font.pixelSize: Theme.fontSm; wrapMode: Text.WordWrap; Layout.fillWidth: true }
            SgTextField { id: sidInput; Layout.fillWidth: true; maximumLength: 17; placeholderText: "76561198000000001"; validator: RegularExpressionValidator { regularExpression: /^7656119[0-9]{10}$/ } }
            Text { id: sidErrLbl; color: Theme.danger; font.pixelSize: Theme.fontSm; visible: text.length > 0; wrapMode: Text.WordWrap; Layout.fillWidth: true }
        }
        background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg }
    }
}
