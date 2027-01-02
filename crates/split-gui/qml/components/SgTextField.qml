import QtQuick
import QtQuick.Templates as T
import io.splitgames.ui

T.TextField {
    id: control
    clip: true
    property string tipText: ""
    // T.TextField (TextInput) has no Control.visualFocus; alias it to
    // activeFocus so border/tooltip styling matches SgSpinBox et al.
    property bool visualFocus: activeFocus
    implicitWidth: 200
    implicitHeight: 34
    leftPadding: 10
    rightPadding: 10
    topPadding: 6
    bottomPadding: 6
    color: control.enabled ? Theme.text : Theme.textSubtle
    placeholderTextColor: Theme.textSubtle
    selectionColor: Theme.accent
    selectedTextColor: Theme.accentInk
    font.pixelSize: Theme.fontMd
    verticalAlignment: TextInput.AlignVCenter
    hoverEnabled: true
    selectByMouse: true

    Text {
        clip: true
        horizontalAlignment: control.horizontalAlignment
        anchors.fill: parent
        leftPadding: control.leftPadding
        rightPadding: control.rightPadding
        topPadding: control.topPadding
        bottomPadding: control.bottomPadding
        text: control.placeholderText
        font: control.font
        color: control.placeholderTextColor
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        visible: control.text.length === 0 && control.preeditText.length === 0
    }

    background: Rectangle {
        radius: Theme.radiusMd
        color: control.enabled ? Theme.elevated : Theme.surface
        border.width: control.visualFocus ? 1.5 : 1
        border.color: control.visualFocus ? Theme.accent : (control.hovered ? Theme.borderStrong : Theme.border)
        Behavior on border.color { ColorAnimation { duration: Theme.animFast } }
    }
    SgToolTip {
        anchorTarget: control
        visible: control.tipText.length > 0 && (control.hovered || control.visualFocus)
        text: control.tipText
    }
}
