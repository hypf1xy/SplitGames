import QtQuick
import QtQuick.Layouts

Rectangle {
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
    property var pal: ({})
    signal clicked(string slug)

    width: 196
    height: 320
    radius: 12
    color: (selected || hoverArea.containsMouse) ? card.pal.hover : card.pal.card
    border.width: 2
    border.color: (selected || hoverArea.containsMouse) ? card.pal.accent : card.pal.border

    readonly property string abbr: {
        const words = (gameName || "G").trim().split(/\s+/).filter(Boolean)
        if (words.length === 0) return "SP"
        if (words.length > 1) return String(String(words[0]).charAt(0) + String(words[1]).charAt(0)).toUpperCase()
        return words[0].substring(0, 2).toUpperCase()
    }
    readonly property color gradTop: {
        const colors = ["#26427a", "#145334", "#6e470e", "#6b1f47"]
        let sum = 0
        for (let i = 0; i < gameName.length; i++) sum += gameName.charCodeAt(i)
        return colors[sum % colors.length]
    }

    MouseArea {
        id: hoverArea
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: card.clicked(card.slug)
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 10
        spacing: 6

        Rectangle {
            Layout.preferredWidth: 172
            Layout.preferredHeight: 212
            Layout.alignment: Qt.AlignHCenter
            radius: 6
            color: "#11141c"
            border.width: 1
            border.color: card.pal.border
            clip: true

            Rectangle {
                anchors.fill: parent
                visible: coverImg.status !== Image.Ready
                gradient: Gradient {
                    GradientStop { position: 0.0; color: card.gradTop }
                    GradientStop { position: 1.0; color: "#141822" }
                }
                Text {
                    anchors.centerIn: parent
                    text: card.abbr
                    color: "#e6ecfa"
                    font.pixelSize: 40
                    font.bold: true
                }
            }

            Image {
                id: coverImg
                anchors.fill: parent
                anchors.margins: card.artKind === "cover" ? 0 : 4
                source: card.artUrl
                fillMode: card.artKind === "cover" ? Image.PreserveAspectCrop : Image.PreserveAspectFit
                asynchronous: true
                smooth: true
                visible: status === Image.Ready
            }
        }

        Text {
            Layout.fillWidth: true
            Layout.preferredHeight: 40
            text: card.gameName
            color: "#f2f5fb"
            font.pixelSize: 13
            font.bold: true
            wrapMode: Text.WordWrap
            elide: Text.ElideRight
            maximumLineCount: 2
            verticalAlignment: Text.AlignVCenter
        }

        RowLayout {
            Layout.fillWidth: true
            spacing: 4

            Rectangle {
                radius: 6; color: card.pal.hover
                implicitWidth: runnerLbl.implicitWidth + 12; implicitHeight: 19
                Text { id: runnerLbl; anchors.centerIn: parent; text: card.isNative ? "Native" : "Proton"; color: card.pal.txt; font.pixelSize: 10; font.bold: true }
            }
            Rectangle {
                visible: card.hasNetns; radius: 6; color: "#172f4a"
                implicitWidth: netLbl.implicitWidth + 12; implicitHeight: 19
                Text { id: netLbl; anchors.centerIn: parent; text: "netns"; color: "#7dd3fc"; font.pixelSize: 10; font.bold: true }
            }
            Rectangle {
                visible: card.hasGb; radius: 6; color: card.pal.hover
                implicitWidth: gbLbl.implicitWidth + 12; implicitHeight: 19
                Text { id: gbLbl; anchors.centerIn: parent; text: "GB"; color: card.pal.txt; font.pixelSize: 10; font.bold: true }
            }
            Rectangle {
                visible: card.hasEos; radius: 6; color: card.pal.hover
                implicitWidth: eosLbl.implicitWidth + 12; implicitHeight: 19
                Text { id: eosLbl; anchors.centerIn: parent; text: "EOS"; color: card.pal.txt; font.pixelSize: 10; font.bold: true }
            }
            Item { Layout.fillWidth: true }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 20
            radius: 6
            color: card.running ? "#14532d" : card.pal.hover
            Text {
                anchors.centerIn: parent
                text: card.running ? ("RUNNING · " + card.pids + " proc") : "READY"
                color: card.running ? "#86efac" : card.pal.txt
                font.pixelSize: 10
                font.bold: true
            }
        }
    }
}
