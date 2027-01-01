// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import io.splitgames.ui

// Trust card for one game: colored capability-tier badge (Tier 0–3 / legacy),
// trust chip, permission list, and QR source verification. Compact mode shows a
// summary row with a QR button; full mode also shows the permission list and an
// inline QR card.
ColumnLayout {
    id: card
    required property var backend
    required property var rootWin
    required property string slug
    required property var trustModel
    property bool compact: false
    signal reviewRequested()

    Layout.fillWidth: true
    spacing: 8
    // Model QString qproperties are normalized to JS values here so string ops work.
    readonly property string tTier: trustModel ? String(trustModel.tier || "") : ""
    readonly property string tTrust: trustModel ? String(trustModel.trust || "") : ""
    readonly property string tVersion: trustModel ? String(trustModel.version || "") : ""
    readonly property string tQrUri: trustModel ? String(trustModel.qrUri || "") : ""
    readonly property string tMatrixJson: trustModel ? String(trustModel.qrMatrixJson || "") : ""
    readonly property string tSha256: trustModel ? String(trustModel.sha256 || "") : ""
    readonly property int tCount: trustModel ? trustModel.count : 0
    readonly property bool tNeedsApproval: trustModel ? trustModel.needsApproval : false

    visible: card.slug.length > 0 && card.tVersion.length > 0

    function tierColor(t) {
        if (t === "tier0") return Theme.ok
        if (t === "tier1") return Theme.warn
        if (t === "tier2") return Theme.accent
        return Theme.danger // tier3 + legacy
    }

    function tierSoftColor(t) {
        if (t === "tier0") return Theme.okSoft
        if (t === "tier1") return Theme.warnSoft
        if (t === "tier2") return Theme.accentSoft
        return Theme.dangerSoft
    }

    function tierLabel(t) {
        if (t === "legacy") return I18n.t("trust.tier_legacy")
        return I18n.tf("trust.tier_n", { n: t.replace("tier", "") })
    }

    function trustLabel(t) {
        if (t === "author_signed") return I18n.t("trust.trust_author_signed")
        if (t === "hub_verified") return I18n.t("trust.trust_hub_verified")
        return I18n.t("trust.trust_unsigned")
    }

    function permKindLabel(k) {
        const key = "perms." + k
        const v = I18n.t(key)
        return v === key ? k : v
    }

    // Header: tier badge + trust chip + version
    RowLayout {
        Layout.fillWidth: true
        spacing: 8

        Rectangle {
            Layout.preferredWidth: tierBadgeRow.implicitWidth + 16
            Layout.preferredHeight: 24
            radius: Theme.radiusMd
            color: card.tierSoftColor(card.tTier)
            border.width: 1
            border.color: card.tierColor(card.tTier)

            RowLayout {
                id: tierBadgeRow
                anchors.centerIn: parent
                spacing: 4
                SgIcon {
                    name: card.tTier === "legacy" ? "stop" : "check"
                    size: 12
                    strokeColor: card.tierColor(card.tTier)
                }
                Text {
                    text: card.tierLabel(card.tTier)
                    color: card.tierColor(card.tTier)
                    font.pixelSize: Theme.fontXs
                    font.weight: Font.DemiBold
                }
            }
        }

        Rectangle {
            Layout.preferredWidth: trustChipRow.implicitWidth + 14
            Layout.preferredHeight: 24
            radius: Theme.radiusMd
            color: Theme.surface
            border.width: 1
            border.color: card.tTrust === "unsigned" ? Theme.border : Theme.ok

            RowLayout {
                id: trustChipRow
                anchors.centerIn: parent
                spacing: 4
                Text {
                    text: card.trustLabel(card.tTrust)
                    color: card.tTrust === "unsigned" ? Theme.textMuted : Theme.ok
                    font.pixelSize: Theme.fontXs
                }
            }
        }

        Item { Layout.fillWidth: true }

        Text {
            text: "v" + card.tVersion
            color: Theme.textSubtle
            font.pixelSize: Theme.fontXs
        }
    }

    // Pending-diff warning (compact + full)
    Rectangle {
        visible: card.tNeedsApproval
        Layout.fillWidth: true
        Layout.preferredHeight: 30
        radius: Theme.radiusMd
        color: Theme.dangerSoft
        border.width: 1
        border.color: Theme.danger

        RowLayout {
            anchors.fill: parent
            anchors.leftMargin: 8
            anchors.rightMargin: 8
            anchors.topMargin: 4
            anchors.bottomMargin: 4
            spacing: 6
            Text {
                text: I18n.t("trust.pending_warning")
                color: Theme.danger
                font.pixelSize: Theme.fontSm
                elide: Text.ElideRight
            }
            Item { Layout.fillWidth: true }
            SgButton {
                variant: "primary"
                implicitHeight: 24
                text: I18n.t("trust.review")
                onClicked: card.reviewRequested()
            }
        }
    }

    // Compact: QR button row. Full: permission list + inline QR.
    RowLayout {
        visible: card.compact && card.tQrUri.length > 0
        Layout.fillWidth: true
        spacing: 8

        Item { Layout.fillWidth: true }

        SgButton {
            iconName: "search"
            implicitHeight: 28
            text: I18n.t("trust.qr_verify")
            onClicked: if (card.rootWin) card.rootWin.openTrustQr(card.slug)
        }
    }

    ColumnLayout {
        visible: !card.compact
        Layout.fillWidth: true
        spacing: 8

        Text {
            visible: card.tCount > 0
            text: I18n.tf("trust.permissions", { count: card.tCount })
            color: Theme.textMuted
            font.pixelSize: Theme.fontXs
        }

        Rectangle {
            visible: card.tCount > 0
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(180, card.tCount * 26)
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
                model: card.trustModel
                delegate: Rectangle {
                    id: permRow
                    required property int index
                    required property string permId
                    required property string permKind
                    required property string permTarget
                    required property bool permAdded
                    required property bool permRemoved
                    width: ListView.view ? ListView.view.width : 300
                    height: 24
                    radius: Theme.radiusSm
                    color: permRow.permAdded ? Theme.okSoft
                         : (permRow.permRemoved ? Theme.dangerSoft : "transparent")

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 6
                        anchors.rightMargin: 6
                        spacing: 6

                        Text {
                            text: permRow.permAdded ? "+" : (permRow.permRemoved ? "−" : "·")
                            color: permRow.permAdded ? Theme.ok : (permRow.permRemoved ? Theme.danger : Theme.textSubtle)
                            font.pixelSize: Theme.fontSm
                            font.weight: Font.Bold
                        }
                        Text {
                            Layout.preferredWidth: 110
                            text: card.permKindLabel(permRow.permKind)
                            color: Theme.textMuted
                            font.pixelSize: Theme.fontXs
                            elide: Text.ElideRight
                        }
                        Text {
                            Layout.fillWidth: true
                            text: permRow.permTarget
                            color: permRow.permRemoved ? Theme.textSubtle : Theme.text
                            font.pixelSize: Theme.fontXs
                            font.strikeout: permRow.permRemoved
                            elide: Text.ElideRight
                        }
                    }
                }
            }
        }

        Text {
            visible: card.tCount === 0
            text: I18n.t("trust.no_permissions")
            color: Theme.textSubtle
            font.pixelSize: Theme.fontXs
        }

        SgQrCode {
            backend: card.backend
            payload: card.tQrUri
            matrixJson: card.tMatrixJson
            renderSize: 176
        }

        Text {
            visible: card.tSha256.length > 0
            Layout.fillWidth: true
            text: "SHA-256: " + card.tSha256
            color: Theme.textSubtle
            font.pixelSize: Theme.fontXs
            font.family: Theme.monoFamily
            wrapMode: Text.WrapAnywhere
            maximumLineCount: 2
            elide: Text.ElideMiddle
        }
    }
}