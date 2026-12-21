import QtQuick
import QtQuick.Controls.Basic as Basic
import io.splitgames.ui

Item {
    id: root
    property string tipText: ""
    property bool pinned: false
    visible: tipText.length > 0
    implicitWidth: 18
    implicitHeight: 18
    width: 18
    height: 18

    Rectangle {
        anchors.fill: parent
        radius: 9
        color: (ma.containsMouse || root.pinned) ? Theme.accentSoft : "transparent"
        border.width: 1
        border.color: (ma.containsMouse || root.pinned) ? Theme.accent : Theme.borderStrong
        Text {
            anchors.centerIn: parent
            text: "?"
            font.pixelSize: 10
            font.bold: true
            color: (ma.containsMouse || root.pinned) ? Theme.accent : Theme.textMuted
        }
    }
    MouseArea {
        id: ma
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: root.pinned = !root.pinned
    }

    SgToolTip {
        anchorTarget: root
        text: root.tipText
        visible: root.tipText.length > 0 && (root.pinned || ma.containsMouse)
        delay: root.pinned ? 0 : Theme.tooltipDelay
        timeout: root.pinned ? -1 : Theme.tooltipTimeout
        closePolicy: Basic.Popup.CloseOnEscape | Basic.Popup.CloseOnPressOutside
        onClosed: root.pinned = false
    }
}
