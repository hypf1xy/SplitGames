import QtQuick
import QtQuick.Templates as T
import io.splitgames.ui

T.Switch {
    id: control
    property string tipText: ""
    implicitWidth: indicator.width + (text.length > 0 ? contentItem.implicitWidth + spacing : 0) + leftPadding + rightPadding
    implicitHeight: Math.max(24, indicator.height)
    spacing: 8
    hoverEnabled: true
    focusPolicy: Qt.StrongFocus

    indicator: Rectangle {
        implicitWidth: 38
        implicitHeight: 22
        x: control.leftPadding
        y: (control.height - height) / 2
        radius: 11
        color: control.checked ? Theme.accent : (control.hovered ? Theme.hover : Theme.elevated)
        border.width: control.visualFocus ? 1.5 : 1
        border.color: control.visualFocus ? Theme.accent : (control.checked ? Theme.accent : Theme.borderStrong)
        Behavior on color { ColorAnimation { duration: Theme.animFast } }

        Rectangle {
            width: 16
            height: 16
            radius: 8
            y: 3
            x: control.checked ? parent.width - width - 3 : 3
            color: control.checked ? Theme.accentInk : Theme.textMuted
            Behavior on x { NumberAnimation { duration: Theme.animFast; easing.type: Easing.OutCubic } }
        }
    }

    contentItem: Text {
        visible: control.text.length > 0
        text: control.text
        color: control.enabled ? Theme.text : Theme.textSubtle
        font.pixelSize: Theme.fontSm
        verticalAlignment: Text.AlignVCenter
        leftPadding: control.indicator.width + control.spacing
        elide: Text.ElideRight
    }

    SgToolTip {
        anchorTarget: control
        visible: control.tipText.length > 0 && control.hovered
        text: control.tipText
    }
}
