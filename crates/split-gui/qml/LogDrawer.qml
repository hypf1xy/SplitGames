import QtQuick
import QtQuick.Controls.Basic as Basic
import QtQuick.Layouts
import io.splitgames.ui

Rectangle {
    id: drawer
    required property var backend
    property bool opened: false

    color: Theme.surface
    visible: opened
    implicitHeight: opened ? 182 : 0

    readonly property var sources: {
        try { const a = JSON.parse(drawer.backend.logSourcesJson || "[]"); return Array.isArray(a) ? a : [] }
        catch (e) { return [{ label: "GUI Process Output", path: "__gui__" }] }
    }
    readonly property string activePath: {
        const idx = srcCombo.currentIndex
        if (idx >= 0 && idx < sources.length && sources[idx]) return sources[idx].path
        return "__gui__"
    }
    readonly property string shownText: activePath === "__gui__" ? drawer.backend.guiLogText : drawer.backend.logFileText

    function selectIndex(idx) {
        if (idx >= 0 && idx < sources.length) srcCombo.currentIndex = idx
    }
    function pollIfOpen() {
        if (opened && activePath !== "__gui__") drawer.backend.tailLog(activePath)
    }

    onOpenedChanged: pollIfOpen()
    onSourcesChanged: { if (srcCombo.currentIndex >= sources.length) srcCombo.currentIndex = Math.max(0, sources.length - 1) }
    onActivePathChanged: pollIfOpen()
    onShownTextChanged: {
        if (logScroll.Basic.ScrollBar.vertical) {
            logScroll.Basic.ScrollBar.vertical.position = Math.max(0, 1 - logScroll.Basic.ScrollBar.vertical.size)
        }
    }

    Rectangle { anchors.top: parent.top; anchors.left: parent.left; anchors.right: parent.right; height: 1; color: Theme.border }

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 10
        spacing: 6

        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            Text { text: I18n.t("nav.logs") + ":"; color: Theme.textMuted; font.pixelSize: Theme.fontSm }
            SgComboBox {
                id: srcCombo
                Layout.preferredWidth: Math.min(260, Math.max(140, drawer.width * 0.35))
                implicitHeight: 30
                model: drawer.sources.map(s => s.label)
            }
            Item { Layout.fillWidth: true }
            SgButton { implicitHeight: 30; iconName: "copy"; text: drawer.width >= 600 ? I18n.t("common.copy") : ""; tipText: I18n.t("common.copy"); onClicked: drawer.backend.copyText(drawer.shownText, I18n.tr("Log copied.", "Kayıt kopyalandı.")) }
            SgButton { implicitHeight: 30; text: I18n.t("common.clear"); enabled: drawer.activePath === "__gui__"; onClicked: drawer.backend.clearGuiLog() }
            SgButton { implicitHeight: 30; variant: "ghost"; iconName: "close"; tipText: I18n.t("common.close"); onClicked: drawer.opened = false }
        }

        Basic.ScrollView {
            id: logScroll
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            Basic.ScrollBar.vertical.policy: Basic.ScrollBar.AsNeeded; Basic.ScrollBar.horizontal.policy: Basic.ScrollBar.AsNeeded
                Binding { target: logScroll.contentItem; property: "boundsBehavior"; value: Flickable.StopAtBounds; when: logScroll.contentItem !== null && logScroll.contentItem.hasOwnProperty("boundsBehavior") }

            Basic.TextArea {
                readOnly: true
                text: drawer.shownText
                font.family: Theme.monoFamily
                font.pixelSize: Theme.fontXs
                color: Theme.text
                wrapMode: Basic.TextArea.NoWrap
                background: Rectangle {
                    color: Theme.bg
                    radius: Theme.radiusMd
                    border.width: 1
                    border.color: Theme.border
                }
            }
        }
    }
}
