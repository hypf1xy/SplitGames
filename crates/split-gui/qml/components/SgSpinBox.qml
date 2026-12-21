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
        text: control.textFromValue(control.value, control.locale)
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
        x: 0; height: parent.height; implicitWidth: 30
        radius: Theme.radiusMd
        color: control.down.pressed ? Theme.pressed : (control.down.hovered ? Theme.hover : "transparent")
        Text { anchors.centerIn: parent; text: "−"; color: control.enabled ? Theme.textMuted : Theme.textSubtle; font.pixelSize: 15 }
    }
    up.indicator: Rectangle {
        x: parent.width - width; height: parent.height; implicitWidth: 30
        radius: Theme.radiusMd
        color: control.up.pressed ? Theme.pressed : (control.up.hovered ? Theme.hover : "transparent")
        Text { anchors.centerIn: parent; text: "+"; color: control.enabled ? Theme.textMuted : Theme.textSubtle; font.pixelSize: 15 }
    }
    background: Rectangle {
        radius: Theme.radiusMd
        color: control.enabled ? Theme.elevated : Theme.surface
        border.width: control.activeFocus ? 1.5 : 1
        border.color: control.activeFocus ? Theme.accent : (control.hovered ? Theme.borderStrong : Theme.border)
    }
    SgToolTip { visible: control.tipText.length > 0 && control.hovered && !control.activeFocus; text: control.tipText }
}
