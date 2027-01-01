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
    Accessible.name: "?"
    Accessible.description: tipText

    Rectangle {
        anchors.fill: parent
        radius: 9
        color: (ma.containsMouse || root.pinned) ? Theme.accentSoft : "transparent"
        border.width: 1
        border.color: (ma.containsMouse || root.pinned || ma.activeFocus) ? Theme.accent : Theme.borderStrong
        Text {
            anchors.centerIn: parent
            text: "?"
            font.pixelSize: Theme.fontXs
            font.bold: true
            color: (ma.containsMouse || root.pinned) ? Theme.accent : Theme.textMuted
        }
    }
    property bool wasPinned: false
    MouseArea {
        id: ma
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        focus: true
        activeFocusOnTab: true
        onPressed: root.wasPinned = root.pinned
        onClicked: root.pinned = !root.wasPinned
        Keys.onEnterPressed: { root.wasPinned = root.pinned; root.pinned = !root.wasPinned }
        Keys.onSpacePressed: { root.wasPinned = root.pinned; root.pinned = !root.wasPinned }
    }

    SgToolTip {
        anchorTarget: root
        text: root.tipText
        visible: root.tipText.length > 0 && (root.pinned || ma.containsMouse || ma.activeFocus)
        delay: root.pinned ? 0 : Theme.tooltipDelay
        timeout: root.pinned ? -1 : Theme.tooltipTimeout
        closePolicy: Basic.Popup.CloseOnEscape | Basic.Popup.CloseOnPressOutside
        onClosed: root.pinned = false
    }
}
