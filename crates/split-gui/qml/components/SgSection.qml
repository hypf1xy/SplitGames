import QtQuick
import QtQuick.Layouts
import io.splitgames.ui

ColumnLayout {
    id: sec
    property string title: ""
    property string subtitle: ""
    default property alias body: bodyCol.data

    Layout.fillWidth: true
    Layout.minimumWidth: 0
    spacing: 8

    ColumnLayout {
        visible: sec.title.length > 0 || sec.subtitle.length > 0
        Layout.fillWidth: true
        spacing: 2
        Text {
            visible: sec.title.length > 0
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            text: I18n.lang === "tr" ? sec.title.toLocaleUpperCase("tr-TR") : sec.title.toUpperCase()
            color: Theme.textSubtle
            font.pixelSize: Theme.fontXs
            font.weight: Font.DemiBold
            font.letterSpacing: 0.7
            elide: Text.ElideRight
        }
        Text {
            visible: sec.subtitle.length > 0
            Layout.fillWidth: true
            text: sec.subtitle
            color: Theme.textMuted
            font.pixelSize: Theme.fontSm
            wrapMode: Text.WordWrap
        }
    }

    Rectangle {
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        clip: true
        implicitHeight: bodyCol.implicitHeight + 32
        radius: Theme.radiusLg
        color: Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, Theme.isDark ? 0.76 : 0.88)
        border.width: 1
        border.color: Theme.border

        ColumnLayout {
            id: bodyCol
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: 16
            spacing: 10
        }
    }
}
