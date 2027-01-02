// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic as Basic
import QtQuick.Layouts
import io.splitgames.ui

// Approval dialog shown only when a recipe update adds permissions or raises the
// capability tier. It lists just the permission diff (added/removed) and the tier
// change, then asks for explicit approval before the game can launch again.
Basic.Dialog {
    id: dlg
    required property var backend
    required property var diffModel
    property string slug: ""

    // Model QString qproperties are normalized to JS values here.
    property string approveError: ""
    function permKindLabel(k) {
        const v = I18n.t("perms." + k)
        return v === "perms." + k ? k : v
    }
    readonly property string dTierBefore: diffModel ? String(diffModel.tierBefore || "") : ""
    readonly property string dTierAfter: diffModel ? String(diffModel.tierAfter || "") : ""
    readonly property int dCount: diffModel ? diffModel.count : 0
    readonly property bool dTierRaised: diffModel ? diffModel.tierRaised : false
    readonly property int dAdded: diffModel ? diffModel.addedCount : 0
    readonly property int dRemoved: diffModel ? diffModel.removedCount : 0

    modal: true
    anchors.centerIn: parent
    implicitWidth: 460
    width: parent ? Math.min(460, parent.width - 40) : 460
    onOpened: approveError = ""
    standardButtons: Basic.Dialog.NoButton
    title: I18n.t("trust.update_title")

    contentItem: ColumnLayout {
        spacing: 12

        Text {
            Layout.fillWidth: true
            text: I18n.t("trust.update_body")
            color: Theme.text
            font.pixelSize: Theme.fontMd
            wrapMode: Text.WordWrap
        }

        Text {
            visible: dlg.dTierRaised
            Layout.fillWidth: true
            text: I18n.tf("trust.tier_raise", { before: dlg.dTierBefore, after: dlg.dTierAfter })
            color: Theme.warn
            font.pixelSize: Theme.fontSm
            font.weight: Font.DemiBold
            wrapMode: Text.WordWrap
        }

        Text {
            visible: dlg.dCount > 0
            text: I18n.tf("trust.diff_summary", { added: dlg.dAdded, removed: dlg.dRemoved })
            color: Theme.textMuted
            font.pixelSize: Theme.fontSm
        }

        Rectangle {
            visible: dlg.dCount > 0
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(200, dlg.dCount * 26 + 16)
            radius: Theme.radiusMd
            color: Theme.bg
            border.width: 1
            border.color: Theme.border
            clip: true

            ListView {
                anchors.fill: parent
                anchors.topMargin: 8
                anchors.bottomMargin: 8
                anchors.leftMargin: 4
                anchors.rightMargin: 4
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                model: dlg.diffModel
                delegate: Rectangle {
                    id: diffRow
                    required property int index
                    required property string diffId
                    required property string diffKind
                    required property string diffTarget
                    required property string diffChange
                    width: ListView.view ? ListView.view.width : 300
                    height: 24
                    radius: Theme.radiusSm
                    color: diffRow.diffChange === "added" ? Theme.warnSoft
                         : (diffRow.diffChange === "removed" ? Theme.dangerSoft : "transparent")

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 6
                        anchors.rightMargin: 6
                        spacing: 6

                        Text {
                            text: diffRow.diffChange === "added" ? "+" : (diffRow.diffChange === "removed" ? "−" : "·")
                            color: diffRow.diffChange === "added" ? Theme.ok : (diffRow.diffChange === "removed" ? Theme.danger : Theme.textSubtle)
                            font.pixelSize: Theme.fontSm
                            font.weight: Font.Bold
                        }
                        Text {
                            Layout.preferredWidth: 110
                            text: dlg.permKindLabel(diffRow.diffKind)
                            color: diffRow.diffChange === "added" ? Theme.warn : Theme.textMuted
                            font.pixelSize: Theme.fontXs
                            elide: Text.ElideRight
                        }
                        Text {
                            Layout.fillWidth: true
                            text: diffRow.diffTarget
                            color: diffRow.diffChange === "removed" ? Theme.textSubtle : Theme.text
                            font.pixelSize: Theme.fontXs
                            font.strikeout: diffRow.diffChange === "removed"
                            elide: Text.ElideRight
                        }
                    }
                }
            }
        }

        Text {
            visible: dlg.approveError.length > 0
            Layout.fillWidth: true
            text: dlg.approveError
            color: Theme.danger
            font.pixelSize: Theme.fontSm
            wrapMode: Text.WordWrap
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.topMargin: 4
            spacing: 8

            Item { Layout.fillWidth: true }

            SgButton {
                variant: "ghost"
                implicitHeight: 32
                text: I18n.t("trust.cancel")
                onClicked: dlg.reject()
            }
            SgButton {
                variant: "primary"
                implicitHeight: 32
                text: I18n.t("trust.approve")
                onClicked: {
                    if (dlg.slug.length === 0) { dlg.approveError = I18n.t("trust.no_slug"); return }
                    const err = String(dlg.backend.approveTrustUpdate(dlg.slug) || "")
                    if (!err) { dlg.approveError = ""; dlg.accept() } else dlg.approveError = err
                }
            }
        }
    }

    background: Rectangle {
        color: Theme.elevated
        border.width: 1
        border.color: Theme.borderStrong
        radius: Theme.radiusLg
    }
}