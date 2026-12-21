import QtQuick
import io.splitgames.ui

Item {
    id: card
    property string slug: ""
    property string gameName: ""
    property bool isNative: false
    property bool hasNetns: false
    property bool hasGb: false
    property bool hasEos: false
    property bool running: false
    property int pids: 0
    property string artUrl: ""
    property string artKind: "cover"
    property bool selected: false
    property bool padFocused: false
    property var pal: ({})
    signal clicked(string slug)

    readonly property bool isHighlighted: selected || padFocused
    readonly property string mainTitle: {
        const m = String(gameName || "").match(/^(.*?)\s*\(([^)]+)\)\s*$/)
        return m ? m[1].trim() : String(gameName || "")
    }
    readonly property string subTag: {
        const m = String(gameName || "").match(/\(([^)]+)\)\s*$/)
        return m ? m[1].trim().toUpperCase() : ""
    }
    readonly property color gradTop: {
        const cols = ["#2A323B", "#25312D", "#362C25", "#2F2A38", "#253139"]
        let sum = 0
        for (let i = 0; i < gameName.length; i++) sum += gameName.charCodeAt(i)
        return cols[sum % cols.length]
    }
    readonly property real posterH: Math.max(120, Math.round(height - 28))

    Column {
        anchors.fill: parent
        spacing: 8

        Rectangle {
            id: posterFrame
            width: card.width
            height: card.posterH
            radius: Theme.radiusLg
            color: Theme.bg
            border.width: card.isHighlighted ? 1.5 : 1
            border.color: card.isHighlighted ? Theme.accent : (ma.containsMouse ? Theme.borderStrong : Theme.border)
            clip: true

            Behavior on border.color { ColorAnimation { duration: Theme.animFast } }

            // Crafted typographic fallback poster (no generic big letters)
            Rectangle {
                anchors.fill: parent
                anchors.margins: card.isHighlighted ? 4 : 1
                radius: card.isHighlighted ? Math.max(4, Theme.radiusLg - 4) : Math.max(4, Theme.radiusLg - 1)
                visible: coverImg.status !== Image.Ready
                clip: true
                gradient: Gradient {
                    GradientStop { position: 0.0; color: card.gradTop }
                    GradientStop { position: 1.0; color: "#15171C" }
                }

                // Subtle geometric SplitGames watermark in upper half of coverless posters
                Canvas {
                    id: wmCanvas
                    Connections { target: Theme; function onThemeIdChanged() { wmCanvas.requestPaint() } function onActiveChanged() { wmCanvas.requestPaint() } }
                    anchors.horizontalCenter: parent.horizontalCenter
                    anchors.top: parent.top
                    anchors.topMargin: Math.round(parent.height * 0.16)
                    width: Math.round(Math.min(parent.width * 0.44, 118))
                    height: width
                    opacity: 0.09
                    onPaint: {
                        const ctx = getContext("2d")
                        const w = width, h = height, r = w * 0.24
                        ctx.reset()
                        ctx.strokeStyle = Theme.text
                        ctx.lineWidth = 2
                        ctx.beginPath()
                        ctx.roundedRect(1, 1, w - 2, h - 2, r, r)
                        ctx.stroke()
                        ctx.beginPath()
                        ctx.moveTo(1, h / 2); ctx.lineTo(w - 1, h / 2)
                        ctx.moveTo(w / 2, 1); ctx.lineTo(w / 2, h / 2)
                        ctx.moveTo(w * 0.12, h * 0.88); ctx.lineTo(w * 0.88, h * 0.12)
                        ctx.stroke()
                    }
                }

                Column {
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.bottom: parent.bottom
                    anchors.margins: 14
                    spacing: 6

                    Rectangle {
                        visible: card.subTag.length > 0
                        height: 19
                        width: tagLbl.implicitWidth + 12
                        radius: 4
                        color: Theme.accentSoft
                        border.width: 1
                        border.color: Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.35)
                        Text {
                            id: tagLbl
                            anchors.centerIn: parent
                            text: card.subTag
                            color: Theme.accent
                            font.pixelSize: 10
                            font.weight: Font.DemiBold
                            font.letterSpacing: 0.5
                        }
                    }

                    Text {
                        width: parent.width
                        text: card.mainTitle.toUpperCase()
                        color: Theme.text
                        opacity: 0.92
                        font.pixelSize: Math.max(13, Math.min(18, Math.round(card.width * 0.095)))
                        font.weight: Font.DemiBold
                        font.letterSpacing: 0.4
                        wrapMode: Text.WordWrap
                        maximumLineCount: 3
                        elide: Text.ElideRight
                        lineHeight: 1.12
                    }

                    Text {
                        text: card.isNative ? "Native" : "Proton"
                        color: Theme.textMuted
                        font.pixelSize: 10
                        font.letterSpacing: 0.3
                    }
                }
            }

            // Cover image
            Image {
                id: coverImg
                anchors.fill: parent
                anchors.margins: card.artKind === "cover" ? (card.isHighlighted ? 4 : 1) : 8
                source: card.artUrl
                fillMode: card.artKind === "cover" ? Image.PreserveAspectCrop : Image.PreserveAspectFit
                asynchronous: true
                smooth: true
                mipmap: true
                visible: status === Image.Ready
            }

            // Subtle running dot (only when active)
            Rectangle {
                visible: card.running
                anchors.top: parent.top
                anchors.right: parent.right
                anchors.margins: 9
                width: 10
                height: 10
                radius: 5
                color: Theme.ok
                border.width: 2
                border.color: Theme.bg
            }

            // Soft hover tint
            Rectangle {
                anchors.fill: parent
                radius: Theme.radiusLg
                color: Theme.accent
                opacity: ma.containsMouse && !card.isHighlighted ? 0.05 : 0.0
                Behavior on opacity { NumberAnimation { duration: Theme.animFast } }
            }
        }

        Text {
            width: card.width
            height: 18
            text: card.gameName.toUpperCase()
            color: card.isHighlighted ? Theme.text : Theme.textMuted
            font.pixelSize: 11
            font.weight: card.isHighlighted ? Font.DemiBold : Font.Medium
            font.letterSpacing: 0.25
            elide: Text.ElideRight
            verticalAlignment: Text.AlignVCenter
        }
    }

    MouseArea {
        id: ma
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: card.clicked(card.slug)
    }

    SgToolTip {
        anchorTarget: card
        visible: ma.containsMouse
        text: {
            const parts = [card.gameName]
            parts.push(card.isNative ? "Native" : "Proton")
            if (card.hasNetns) parts.push("Netns LAN")
            if (card.hasGb) parts.push("Goldberg")
            if (card.hasEos) parts.push("EOS")
            if (card.running) parts.push(I18n.t("common.running") + " (" + card.pids + ")")
            return parts.join(" · ")
        }
    }
}
