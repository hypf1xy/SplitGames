import QtQuick
import QtQuick.Layouts
import io.splitgames.ui

RowLayout {
    id: pf
    property alias text: field.text
    property alias placeholderText: field.placeholderText
    property string tipText: ""
    signal browseClicked()
    spacing: 6

    SgTextField { id: field; Layout.fillWidth: true; tipText: pf.tipText }
    SgButton { text: I18n.t("common.browse"); onClicked: pf.browseClicked() }
}
