import QtQuick
import QtQuick.Templates as T
import io.splitgames.ui

T.Button {
    id: control
    property string variant: "secondary"
    property string iconName: ""
    property int iconSize: 16
    property string tipText: ""

    implicitHeight: 34
    implicitWidth: Math.max(34, btnRow.implicitWidth + leftPadding + rightPadding)
    leftPadding: text.length > 0 ? 14 : 8
    rightPadding: text.length > 0 ? 14 : 8
    topPadding: 5
    bottomPadding: 5
    spacing: 7
    focusPolicy: Qt.StrongFocus
    hoverEnabled: true

    readonly property color fgColor: {
        if (!control.enabled) return Theme.textSubtle
        if (variant === "primary") return Theme.accentInk
        if (variant === "danger") return Theme.danger
        if (variant === "ghost") return (control.hovered || control.checked) ? Theme.text : Theme.textMuted
        return Theme.text
    }
    readonly property color bgColor: {
        if (!control.enabled) return variant === "ghost" ? "transparent" : Theme.surface
        if (variant === "primary") return control.down ? Qt.darker(Theme.accent, 1.08) : (control.hovered ? Theme.accentHover : Theme.accent)
        if (variant === "danger") return control.down ? Qt.darker(Theme.dangerSoft, 1.15) : (control.hovered ? Theme.dangerSoft : "transparent")
        if (variant === "ghost") return control.down ? Theme.pressed : ((control.hovered || control.checked) ? Theme.hover : "transparent")
        if (control.checked) return Theme.accentSoft
        return control.down ? Theme.pressed : (control.hovered ? Theme.hover : Theme.elevated)
    }
    readonly property color bdColor: {
        if (control.visualFocus) return Theme.accent
        if (!control.enabled) return variant === "ghost" ? "transparent" : Theme.border
        if (variant === "primary") return "transparent"
        if (variant === "danger") return Theme.danger
        if (variant === "ghost") return control.checked ? Theme.borderStrong : "transparent"
        if (control.checked) return Theme.accent
        return control.hovered ? Theme.borderStrong : Theme.border
    }

    contentItem: Item {
        implicitWidth: btnRow.implicitWidth
        implicitHeight: btnRow.implicitHeight
        Row {
            id: btnRow
            anchors.centerIn: parent
            spacing: control.text.length > 0 && control.iconName.length > 0 ? control.spacing : 0
            SgIcon {
                visible: control.iconName.length > 0
                anchors.verticalCenter: parent.verticalCenter
                name: control.iconName
                size: control.iconSize
                strokeColor: control.fgColor
            }
            Text {
                width: control.text.length > 0 ? Math.max(0, control.width - control.leftPadding - control.rightPadding - (control.iconName.length > 0 ? control.iconSize + control.spacing : 0)) : 0
                visible: control.text.length > 0
                anchors.verticalCenter: parent.verticalCenter
                text: control.text
                color: control.fgColor
                font.pixelSize: Theme.fontMd
                font.weight: control.variant === "primary" ? Font.DemiBold : Font.Medium
                elide: Text.ElideRight
            }
        }
    }
    background: Rectangle {
        implicitHeight: 34
        radius: Theme.radiusMd
        color: control.bgColor
        border.width: (control.visualFocus || control.variant !== "primary") ? (control.visualFocus ? 1.5 : 1) : 0
        border.color: control.bdColor
        Behavior on color { ColorAnimation { duration: Theme.animFast } }
        Behavior on border.color { ColorAnimation { duration: Theme.animFast } }
    }
    SgToolTip {
        anchorTarget: control
        visible: control.tipText.length > 0 && (control.hovered || control.visualFocus)
        text: control.tipText
    }
}
