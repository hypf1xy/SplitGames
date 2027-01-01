import QtQuick
import QtQuick.Layouts
import io.splitgames.ui

RowLayout {
    id: row
    property string label: ""
    property string helpKey: ""
    property string helpText: ""
    property int labelWidth: 190
    readonly property string resolvedTip: helpText.length > 0 ? helpText : (helpKey.length > 0 ? I18n.helpBody(helpKey) : "")
    default property alias controlData: controlSlot.data

    Layout.fillWidth: true
    Layout.minimumWidth: 0
    spacing: 12

    RowLayout {
        Layout.preferredWidth: row.labelWidth
        Layout.alignment: Qt.AlignVCenter
        spacing: 6
        Text {
            id: labelText
            Layout.fillWidth: true
            Layout.minimumWidth: 0
            text: row.label
            color: Theme.textMuted
            font.pixelSize: Theme.fontMd
            elide: Text.ElideRight
            MouseArea { id: lblHover; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.NoButton }
            SgToolTip { visible: lblHover.containsMouse && (row.resolvedTip.length > 0 || labelText.implicitWidth > labelText.width); text: row.resolvedTip.length > 0 ? row.resolvedTip : row.label }
        }
        SgInfoTip { tipText: row.resolvedTip }
    }
    RowLayout {
        id: controlSlot
        Layout.fillWidth: true
        Layout.minimumWidth: 0
        Layout.alignment: Qt.AlignVCenter
        spacing: 6
    }
}
