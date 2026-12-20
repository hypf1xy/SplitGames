import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

Rectangle {
    id: drawer
    required property var backend
    required property var pal
    property bool opened: false

    color: "#0e1015"
    visible: opened
    implicitHeight: opened ? 168 : 0

    readonly property var sources: {
        try { const a = JSON.parse(drawer.backend.logSourcesJson || "[]"); return Array.isArray(a) ? a : [] }
        catch (e) { return [{ label: "GUI Process Output", path: "__gui__" }] }
    }
    readonly property string activePath: {
        const idx = srcCombo.currentIndex
        if (idx >= 0 && idx < sources.length) return sources[idx].path
        return "__gui__"
    }
    readonly property string shownText: activePath === "__gui__" ? drawer.backend.guiLogText : drawer.backend.logFileText

    function selectIndex(idx) {
        if (idx >= 0 && idx < sources.length) srcCombo.currentIndex = idx
    }

    function pollIfOpen() {
        if (opened && activePath !== "__gui__") {
            drawer.backend.tailLog(activePath)
        }
    }

    onOpenedChanged: pollIfOpen()
    onActivePathChanged: pollIfOpen()
    onShownTextChanged: {
        if (logScroll.Controls.ScrollBar.vertical) {
            logScroll.Controls.ScrollBar.vertical.position = Math.max(0, 1 - logScroll.Controls.ScrollBar.vertical.size)
        }
    }

    Rectangle { anchors.top: parent.top; anchors.left: parent.left; anchors.right: parent.right; height: 1; color: drawer.pal.border }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 8
        spacing: 5

        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Controls.Label { text: "Source:"; color: drawer.pal.txt; font.pixelSize: 12 }
            Controls.ComboBox {
                id: srcCombo
                Layout.preferredWidth: 240
                model: drawer.sources.map(s => s.label)
            }
            Item { Layout.fillWidth: true }
            Controls.Button { text: "Copy Log"; onClicked: drawer.backend.copyText(drawer.shownText, "Log copied to clipboard.") }
            Controls.Button { text: "Clear"; onClicked: drawer.backend.clearGuiLog() }
        }

        Controls.ScrollView {
            id: logScroll
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true

            Controls.TextArea {
                readOnly: true
                text: drawer.shownText
                font.family: "monospace"
                font.pixelSize: 11
                color: "#d6dce9"
                wrapMode: Controls.TextArea.NoWrap
                background: Rectangle { color: "#0d0f14"; radius: 6; border.width: 1; border.color: drawer.pal.border }
            }
        }
    }
}
