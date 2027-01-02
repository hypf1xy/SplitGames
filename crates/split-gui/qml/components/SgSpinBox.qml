import QtQuick
import QtQuick.Templates as T
import io.splitgames.ui

T.SpinBox {
    id: control
    property string tipText: ""
    implicitWidth: 112
    implicitHeight: 34
    editable: false
    hoverEnabled: true

    contentItem: TextInput {
        leftPadding: 30
        rightPadding: 30
        clip: true
        text: control.displayText
        font.pixelSize: Theme.fontMd
        color: control.enabled ? Theme.text : Theme.textSubtle
        selectionColor: Theme.accent
        selectedTextColor: Theme.accentInk
        horizontalAlignment: Qt.AlignHCenter
        verticalAlignment: Qt.AlignVCenter
        readOnly: !control.editable
        validator: control.validator
        inputMethodHints: Qt.ImhFormattedNumbersOnly
    }
    down.indicator: Rectangle {
        x: 0; height: control.height; implicitWidth: 30
        radius: Theme.radiusMd
        color: control.value <= control.from ? "transparent" : (control.down.pressed ? Theme.pressed : (control.down.hovered ? Theme.hover : "transparent"))
        Text { anchors.centerIn: parent; text: "−"; color: control.value <= control.from ? Theme.textSubtle : Theme.textMuted; font.pixelSize: Theme.fontMd }
    }
    up.indicator: Rectangle {
        x: control.width - width; height: control.height; implicitWidth: 30
        radius: Theme.radiusMd
        color: control.value >= control.to ? "transparent" : (control.up.pressed ? Theme.pressed : (control.up.hovered ? Theme.hover : "transparent"))
        Text { anchors.centerIn: parent; text: "+"; color: control.value >= control.to ? Theme.textSubtle : Theme.textMuted; font.pixelSize: Theme.fontMd }
    }
    background: Rectangle {
        clip: true
        radius: Theme.radiusMd
        color: control.enabled ? Theme.elevated : Theme.surface
        border.width: control.visualFocus ? 1.5 : 1
        border.color: control.visualFocus ? Theme.accent : (control.hovered ? Theme.borderStrong : Theme.border)
    }
    SgToolTip { visible: control.tipText.length > 0 && (control.hovered || control.visualFocus); text: control.tipText }
}
