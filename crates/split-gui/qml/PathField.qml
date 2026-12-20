import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

RowLayout {
    id: pf
    property alias text: field.text
    property alias placeholderText: field.placeholderText
    signal browseClicked()
    spacing: 6

    Controls.TextField { id: field; Layout.fillWidth: true }
    Controls.Button { text: "Browse..."; onClicked: pf.browseClicked() }
}
