import QtQuick
import QtQuick.Templates as T
import io.splitgames.ui

T.CheckBox {
    id: control
    property string tipText: ""
    implicitWidth: contentItem.implicitWidth + leftPadding + rightPadding
    implicitHeight: Math.max(26, contentItem.implicitHeight)
    spacing: 8
    hoverEnabled: true
    focusPolicy: Qt.StrongFocus

    indicator: Rectangle {
        implicitWidth: 18
        implicitHeight: 18
        x: control.leftPadding
        y: (control.height - height) / 2
        radius: 5
        color: control.checked ? Theme.accent : (control.hovered ? Theme.hover : Theme.elevated)
        border.width: control.visualFocus ? 2 : 1
        border.color: (control.checked && control.visualFocus) ? Theme.text : (control.visualFocus ? Theme.accent : (control.checked ? Theme.accent : Theme.borderStrong))
        Behavior on color { ColorAnimation { duration: Theme.animFast } }
        SgIcon {
            anchors.centerIn: parent
            visible: control.checked
            name: "check"
            size: 13
            strokeWidth: 2.3
            strokeColor: Theme.accentInk
        }
    }
    contentItem: Text {
        text: control.text
        color: control.enabled ? Theme.text : Theme.textSubtle
        font.pixelSize: Theme.fontMd
        verticalAlignment: Text.AlignVCenter
        leftPadding: control.indicator.width + control.spacing
        elide: Text.ElideRight
    }
    SgToolTip { visible: control.tipText.length > 0 && (control.hovered || control.visualFocus); text: control.tipText }
}
