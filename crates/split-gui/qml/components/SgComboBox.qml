pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic as Basic
import QtQuick.Window
import QtQuick.Templates as T
import io.splitgames.ui

T.ComboBox {
    id: control
    property string tipText: ""
    implicitWidth: 150
    implicitHeight: 34
    leftPadding: 9
    rightPadding: 32
    font.pixelSize: Theme.fontSm
    hoverEnabled: true

    indicator: SgIcon {
        x: control.width - width - 7
        y: (control.height - height) / 2
        name: "chevronDown"
        size: 13
        strokeColor: control.enabled ? Theme.textMuted : Theme.textSubtle
    }
    contentItem: T.TextField {
        leftPadding: 0
        rightPadding: 0
        topPadding: 0
        bottomPadding: 0
        text: control.editable ? control.editText : control.displayText
        enabled: control.editable
        autoScroll: control.editable
        readOnly: control.down
        inputMethodHints: control.inputMethodHints
        validator: control.validator
        font: control.font
        color: control.enabled ? Theme.text : Theme.textSubtle
        selectionColor: Theme.accent
        selectedTextColor: Theme.accentInk
        verticalAlignment: Text.AlignVCenter
        selectByMouse: control.editable
        onTextEdited: { if (control.editable) control.editText = text }
        background: Item {}
    }
    delegate: T.ItemDelegate {
        id: itemDel
        required property var model
        required property int index
        width: ListView.view ? ListView.view.width : control.width
        height: 32
        hoverEnabled: true
        highlighted: control.highlightedIndex === itemDel.index
        contentItem: Text {
            text: {
                if (!itemDel.model) return ""
                if (control.textRole.length > 0) {
                    const v = itemDel.model[control.textRole]
                    if (v !== undefined && v !== null) return String(v)
                    const md = itemDel.model.modelData
                    if (md !== undefined && md !== null && typeof md === "object") return String(md[control.textRole] ?? "")
                    return ""
                }
                const md2 = itemDel.model.modelData
                if (md2 !== undefined && md2 !== null) return String(md2)
                return String(itemDel.model.display ?? "")
            }
            color: itemDel.highlighted ? Theme.accent : Theme.text
            font: control.font
            elide: Text.ElideRight
            verticalAlignment: Text.AlignVCenter
            leftPadding: 10
            rightPadding: 10
        }
        background: Rectangle {
            color: itemDel.highlighted ? Theme.accentSoft : (itemDel.hovered ? Theme.hover : "transparent")
            radius: Theme.radiusSm
        }
    }
    background: Rectangle {
        implicitWidth: 150
        implicitHeight: 34
        radius: Theme.radiusMd
        color: control.enabled ? (control.hovered ? Theme.hover : Theme.elevated) : Theme.surface
        border.width: (control.visualFocus || control.popup.visible) ? 1.5 : 1
        border.color: (control.visualFocus || control.popup.visible) ? Theme.accent : (control.hovered ? Theme.borderStrong : Theme.border)
    }
    popup: T.Popup {
        y: (Window.window && control.mapToGlobal(0, control.height).y + 4 + implicitHeight > Window.window.y + Window.window.height) ? -implicitHeight - 4 : control.height + 4
        width: control.width
        implicitHeight: Math.min(contentItem.implicitHeight + 8, 280)
        padding: 4
        contentItem: ListView {
            clip: true
            implicitHeight: contentHeight
            model: control.popup.visible ? control.delegateModel : null
            currentIndex: control.highlightedIndex
            Basic.ScrollBar.vertical: Basic.ScrollBar { policy: Basic.ScrollBar.AsNeeded }
            boundsBehavior: Flickable.StopAtBounds
        }
        background: Rectangle {
            color: Theme.elevated
            border.width: 1
            border.color: Theme.borderStrong
            radius: Theme.radiusMd
        }
    }
    SgToolTip {
        anchorTarget: control
        visible: control.tipText.length > 0 && (control.hovered || control.visualFocus) && !control.popup.visible
        text: control.tipText
    }
}
