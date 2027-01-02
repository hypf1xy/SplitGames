pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic as Basic
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import io.splitgames.ui

Item {
    id: fx
    required property var backend
    required property var pal
    required property var rootWin
    required property GameListModel gameModel

    property string slug: ""
    property bool matchedOnly: false
    property var matches: []
    property int catalogCount: 0
    property string msgTitle: ""
    property string msgBody: ""
    property bool msgOfferAdd: false
    property string pendingFixId: ""
    property string pendingVariantId: ""
    property string pendingFixLabel: ""
    property string pendingFixSlug: ""

    readonly property var shownFixes: {
        const list = Array.isArray(fx.matches) ? fx.matches : []
        if (!fx.slug || !fx.matchedOnly) return list
        return list.filter(item => item && item.tier !== "no_match")
    }
    readonly property int matchedCount: {
        const list = Array.isArray(fx.matches) ? fx.matches : []
        let n = 0
        for (let i = 0; i < list.length; i++) {
            if (list[i] && list[i].tier !== "no_match") n++
        }
        return n
    }
    readonly property int errorCount: {
        const list = Array.isArray(fx.matches) ? fx.matches : []
        let n = 0
        for (let i = 0; i < list.length; i++) {
            if (list[i] && list[i].has_errors) n++
        }
        return n
    }
    readonly property int warnCount: {
        const list = Array.isArray(fx.matches) ? fx.matches : []
        let n = 0
        for (let i = 0; i < list.length; i++) {
            if (list[i] && list[i].has_warnings) n++
        }
        return n
    }

    function tierLabel(tier) {
        if (tier === "exact") return I18n.tr("Exact", "Kesin")
        if (tier === "high") return I18n.tr("High", "Yüksek")
        if (tier === "metadata") return I18n.tr("PE Metadata", "PE Üstveri")
        if (tier === "suggested") return I18n.tr("Suggested", "Öneri")
        return I18n.tr("Catalog", "Katalog")
    }
    function tierColor(tier) {
        if (tier === "exact") return Theme.ok
        if (tier === "high" || tier === "metadata") return Theme.accent
        if (tier === "suggested") return Theme.warn
        return Theme.textSubtle
    }
    function tierBg(tier) {
        if (tier === "exact") return Theme.okSoft
        if (tier === "high" || tier === "metadata") return Theme.accentSoft
        if (tier === "suggested") return Theme.warnSoft
        return Theme.elevated
    }
    function checkDotColor(chk) {
        if (!chk || typeof chk !== "object") return Theme.textMuted
        if (chk.passed) return Theme.ok
        if (chk.severity === "error") return Theme.danger
        if (chk.severity === "warn") return Theme.warn
        return Theme.textMuted
    }
    function showMsg(t, b, offerAdd) {
        fx.msgTitle = t
        fx.msgBody = b
        fx.msgOfferAdd = !!offerAdd
        infoDlg.open()
    }
    function refresh() {
        const wanted = String(fx.slug || fx.backend.selectedSlug || "")
        if (wanted && fx.gameModel.hasSlug(wanted)) {
            fx.slug = wanted
            const gi = fx.gameModel.indexOfSlug(wanted)
            if (gi >= 0) gameCombo.currentIndex = gi
        } else if (wanted && !fx.gameModel.hasSlug(wanted)) {
            fx.slug = ""
        } else if (fx.gameModel.count > 0 && !fx.slug) {
            fx.slug = String(fx.gameModel.slugAt(0))
            gameCombo.currentIndex = 0
        }
        let res = {}
        try {
            res = JSON.parse(fx.backend.fixesCatalogJson(fx.slug) || "{}")
        } catch (e) {
            fx.showMsg(I18n.t("common.error"), String(e), false)
            return
        }
        if (!res.ok) {
            fx.matches = []
            fx.catalogCount = 0
            return
        }
        fx.matches = Array.isArray(res.matches) ? res.matches : []
        fx.catalogCount = parseInt(res.catalog_count ?? 0) || 0
    }
    function clearPendingFix() {
        fx.pendingFixId = ""
        fx.pendingVariantId = ""
        fx.pendingFixSlug = ""
        fx.pendingFixLabel = ""
    }
    function doApply(fixId, variantId, confirmed) {
        if (!fx.backend) return
        // Confirmed applies use the slug captured when the dialog opened.
        // Unconfirmed applies must never read a stale pending slug.
        const targetSlug = (confirmed && fx.pendingFixSlug) ? fx.pendingFixSlug : fx.slug
        if (!targetSlug) {
            fx.showMsg(I18n.t("common.warning"), I18n.tr("Select a game first.", "Önce bir oyun seçin."), false)
            return
        }
        let res = {}
        try {
            res = JSON.parse(fx.backend.applyFixJson(targetSlug, fixId, variantId || "", !!confirmed) || "{}")
        } catch (e) {
            fx.showMsg(I18n.t("common.error"), String(e), false)
            return
        }
        if (res.err === "confirmation_required") {
            fx.pendingFixId = fixId
            fx.pendingVariantId = variantId || ""
            fx.pendingFixSlug = fx.slug
            fx.pendingFixLabel = fixId
            confirmDlg.open()
            return
        }
        if (res.err || res.ok === false) {
            fx.clearPendingFix()
            fx.showMsg(I18n.t("common.error"), String(res.err || "apply failed"), false)
            return
        }
        fx.clearPendingFix()
        fx.refresh()
        const body = res.need_add
            ? I18n.tr("Fix applied. Emulator settings changed — run split-add to update overlay DLLs.", "Düzeltme uygulandı. Emülatör ayarı değiştiği için overlay DLL'lerini güncellemek üzere split-add çalıştırın.")
            : I18n.tr("Fix applied cleanly (backup created).", "Düzeltme güvenle uygulandı (yedek alındı).")
        fx.showMsg(I18n.t("common.ok"), body + (res.notes ? "\n\n" + String(res.notes) : ""), !!res.need_add)
    }
    function requestApply(item, variantObj) {
        if (!item || typeof item !== "object") return
        const fid = String(item.id || "")
        const vid = variantObj ? String(variantObj.id || "") : ""
        fx.pendingFixLabel = variantObj ? (String(item.name || "") + " — " + String(variantObj.label || "")) : String(item.name || "")
        if (item.needs_confirmation || item.tier === "no_match") {
            fx.pendingFixId = fid
            fx.pendingVariantId = vid
            fx.pendingFixSlug = fx.slug
            confirmDlg.open()
            return
        }
        fx.doApply(fid, vid, false)
    }
    function importPath(fp) {
        if (!fp) return
        const err = fx.backend.importFixFile(fp)
        if (err && err.length > 0) fx.showMsg(I18n.t("common.error"), err, false)
        else {
            fx.refresh()
            fx.showMsg(I18n.t("common.ok"), I18n.tr("Fix recipe imported into ~/.local/share/split-screen/recipes/.", "Düzeltme tarifi ~/.local/share/split-screen/recipes/ klasörüne aktarıldı."), false)
        }
    }

    Connections {
        target: fx.backend
        function onNativePicked(tok, fp) {
            if (tok === "fx_import") fx.importPath(fp)
        }
        function onNativePickerFallback(tok) {
            if (tok === "fx_import") {
                impDlg.currentFolder = fx.backend.homeUrl
                impDlg.open()
            }
        }
    }

    Component.onCompleted: fx.refresh()

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        // 62px matching header
        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 62
            color: "transparent"

            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 24
                anchors.rightMargin: 24
                spacing: 8

                Text {
                    text: I18n.t("nav.fixes")
                    color: Theme.text
                    font.pixelSize: Theme.fontXl
                    font.weight: Font.DemiBold
                }
                SgComboBox {
                    id: gameCombo
                    Layout.preferredWidth: Math.min(280, Math.max(150, fx.width * 0.27))
                    model: fx.gameModel
                    textRole: "displayLabel"
                    onActivated: (idx) => {
                        const sg = fx.gameModel.slugAt(idx)
                        if (sg) {
                            fx.slug = sg
                            fx.refresh()
                        }
                    }
                }
                Item { Layout.fillWidth: true }
                SgButton {
                    text: fx.width >= 900 ? I18n.tr("Import JSON…", "JSON İçe Aktar…") : ""
                    iconName: "scan"
                    tipText: I18n.tr("Import a declarative fix recipe JSON file.", "Bildirimsel düzeltme tarifi JSON dosyası içe aktar.")
                    onClicked: fx.backend.pickNative("fx_import", "open", I18n.tr("Import Fix Recipe", "Düzeltme Tarifi İçe Aktar"), fx.backend.homeUrl, "JSON (*.json)")
                }
                SgButton {
                    iconName: "folder"
                    text: fx.width >= 1020 ? I18n.tr("Recipes", "Tarifler") : ""
                    tipText: I18n.tr("Open ~/.local/share/split-screen/recipes/", "~/.local/share/split-screen/recipes/ klasörünü aç")
                    onClicked: fx.backend.openFolder("recipes")
                }
                SgButton {
                    iconName: "refresh"
                    text: fx.width >= 760 ? I18n.t("common.refresh") : ""
                    tipText: I18n.t("common.refresh")
                    onClicked: fx.refresh()
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                anchors.left: parent.left
                anchors.right: parent.right
                height: 1
                color: Theme.border
            }
        }

        Basic.ScrollView {
            id: fixesScroll
            Layout.fillWidth: true
            Layout.fillHeight: true
            contentWidth: availableWidth
            clip: true
            Basic.ScrollBar.vertical.policy: Basic.ScrollBar.AsNeeded
            Basic.ScrollBar.horizontal.policy: Basic.ScrollBar.AlwaysOff
            Binding {
                target: fixesScroll.contentItem
                property: "boundsBehavior"
                value: Flickable.StopAtBounds
                when: fixesScroll.contentItem !== null && fixesScroll.contentItem.hasOwnProperty("boundsBehavior")
            }

            Item {
                width: parent.width
                implicitHeight: fxCol.implicitHeight + 52

                ColumnLayout {
                    id: fxCol
                    width: Math.min(920, Math.max(300, parent.width - 48))
                    x: Math.max(24, Math.round((parent.width - width) / 2))
                    y: 22
                    spacing: 18

                    // Overview card
                    SgSection {
                        title: I18n.tr("Layered Recognition & Pre-flight", "Katmanlı Tanıma ve Ön Kontrol")
                        subtitle: I18n.tr("Matches games by Store/UMU ID, EXE + case-insensitive marker files, PE VS_VERSIONINFO, and alias fallback. Only declarative settings and patches are applied — no script hooks run.", "Oyunları Mağaza/UMU ID, EXE + büyük/küçük harf duyarsız belirteç dosyaları, PE VS_VERSIONINFO ve isim eşleşmesiyle tanır. Yalnızca bildirimsel ayarlar uygulanır — betik hook çalışmaz.")

                        Flow {
                            Layout.fillWidth: true
                            spacing: 14

                            RowLayout {
                                spacing: 6
                                Rectangle { Layout.preferredWidth: 8; Layout.preferredHeight: 8; radius: 4; color: Theme.accent }
                                Text { text: I18n.tr("Catalog: ", "Katalog: ") + fx.catalogCount; color: Theme.textMuted; font.pixelSize: Theme.fontSm }
                            }
                            RowLayout {
                                spacing: 6
                                Rectangle { Layout.preferredWidth: 8; Layout.preferredHeight: 8; radius: 4; color: fx.matchedCount > 0 ? Theme.ok : Theme.textSubtle }
                                Text { text: I18n.tr("Matched: ", "Eşleşen: ") + fx.matchedCount; color: Theme.textMuted; font.pixelSize: Theme.fontSm }
                            }
                            RowLayout {
                                visible: fx.errorCount > 0
                                spacing: 6
                                Rectangle { Layout.preferredWidth: 8; Layout.preferredHeight: 8; radius: 4; color: Theme.danger }
                                Text { text: I18n.tr("Errors: ", "Hata: ") + fx.errorCount; color: Theme.danger; font.pixelSize: Theme.fontSm; font.weight: Font.Medium }
                            }
                            RowLayout {
                                visible: fx.warnCount > 0
                                spacing: 6
                                Rectangle { Layout.preferredWidth: 8; Layout.preferredHeight: 8; radius: 4; color: Theme.warn }
                                Text { text: I18n.tr("Warnings: ", "Uyarı: ") + fx.warnCount; color: Theme.warn; font.pixelSize: Theme.fontSm; font.weight: Font.Medium }
                            }
                            SgSwitch {
                                text: I18n.tr("Matched only", "Sadece eşleşenler")
                                checked: fx.matchedOnly
                                onToggled: fx.matchedOnly = checked
                            }
                        }
                    }

                    // Empty filtered state
                    Rectangle {
                        visible: fx.shownFixes.length === 0
                        Layout.fillWidth: true
                        implicitHeight: 96
                        radius: Theme.radiusLg
                        color: Theme.surface
                        border.width: 1
                        border.color: Theme.border
                        Column {
                            anchors.centerIn: parent
                            spacing: 6
                            Text {
                                anchors.horizontalCenter: parent.horizontalCenter
                                text: I18n.tr("No matching fixes found for this game.", "Bu oyun için eşleşen düzeltme bulunamadı.")
                                color: Theme.textMuted
                                font.pixelSize: Theme.fontMd
                            }
                            SgButton {
                                anchors.horizontalCenter: parent.horizontalCenter
                                visible: fx.matchedOnly
                                variant: "ghost"
                                text: I18n.tr("Show full catalog", "Tüm kataloğu göster")
                                onClicked: fx.matchedOnly = false
                            }
                        }
                    }

                    // Fix cards
                    Repeater {
                        model: fx.shownFixes
                        delegate: Rectangle {
                            id: fxCard
                            required property var modelData
                            readonly property var variantsList: Array.isArray(fxCard.modelData.variants) ? fxCard.modelData.variants : []
                            readonly property var checksList: Array.isArray(fxCard.modelData.checks) ? fxCard.modelData.checks : []
                            readonly property var reasonsList: Array.isArray(fxCard.modelData.reasons) ? fxCard.modelData.reasons : []
                            readonly property string tier: String(fxCard.modelData.tier || "no_match")

                            Layout.fillWidth: true
                            implicitHeight: cardCol.implicitHeight + 32
                            radius: Theme.radiusLg
                            color: Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, Theme.isDark ? 0.78 : 0.90)
                            border.width: 1
                            border.color: fxCard.modelData.has_errors ? Theme.danger : (fxCard.modelData.has_warnings ? Theme.warn : (fxCard.tier === "exact" ? Theme.ok : Theme.border))

                            ColumnLayout {
                                id: cardCol
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.top: parent.top
                                anchors.margins: 16
                                spacing: 10

                                // Title + tier badge + source badge
                                RowLayout {
                                    Layout.fillWidth: true
                                    spacing: 8

                                    Text {
                                        Layout.fillWidth: true
                                        text: String(fxCard.modelData.name || fxCard.modelData.id || "")
                                        color: Theme.text
                                        font.pixelSize: Theme.fontLg
                                        font.weight: Font.DemiBold
                                        elide: Text.ElideRight
                                    }

                                    Rectangle {
                                        Layout.preferredHeight: 22
                                        Layout.preferredWidth: tierTxt.implicitWidth + 14
                                        radius: 6
                                        color: fx.tierBg(fxCard.tier)
                                        border.width: 1
                                        border.color: fx.tierColor(fxCard.tier)
                                        Text {
                                            id: tierTxt
                                            anchors.centerIn: parent
                                            color: fx.tierColor(fxCard.tier)
                                            font.pixelSize: Theme.fontXs
                                            font.weight: Font.DemiBold
                                            text: fxCard.tier === "no_match"
                                                  ? fx.tierLabel(fxCard.tier)
                                                  : (fx.tierLabel(fxCard.tier) + " · " + String(fxCard.modelData.confidence || 0) + "%")
                                        }
                                    }

                                    Rectangle {
                                        Layout.preferredHeight: 22
                                        Layout.preferredWidth: srcTxt.implicitWidth + 12
                                        radius: 6
                                        color: Theme.elevated
                                        border.width: 1
                                        border.color: Theme.border
                                        Text {
                                            id: srcTxt
                                            anchors.centerIn: parent
                                            color: Theme.textMuted
                                            font.pixelSize: Theme.fontXs
                                            text: String(fxCard.modelData.source || "builtin")
                                        }
                                    }
                                }

                                Text {
                                    visible: String(fxCard.modelData.description || "").length > 0
                                    Layout.fillWidth: true
                                    text: String(fxCard.modelData.description || "")
                                    color: Theme.textMuted
                                    font.pixelSize: Theme.fontSm
                                    wrapMode: Text.WordWrap
                                }

                                // Why it matched
                                Flow {
                                    visible: fxCard.reasonsList.length > 0
                                    Layout.fillWidth: true
                                    spacing: 6
                                    Repeater {
                                        model: fxCard.reasonsList
                                        delegate: Rectangle {
                                            id: rPill
                                            required property string modelData
                                            height: 22
                                            width: rTxt.implicitWidth + 12
                                            radius: 5
                                            color: Theme.bg
                                            border.width: 1
                                            border.color: Theme.border
                                            Text {
                                                id: rTxt
                                                anchors.centerIn: parent
                                                text: rPill.modelData
                                                color: Theme.textMuted
                                                font.pixelSize: Theme.fontXs
                                                font.family: Theme.monoFamily
                                            }
                                        }
                                    }
                                }

                                // Pre-flight checks
                                ColumnLayout {
                                    visible: fxCard.checksList.length > 0
                                    Layout.fillWidth: true
                                    spacing: 6

                                    Repeater {
                                        model: fxCard.checksList
                                        delegate: Rectangle {
                                            id: chkRow
                                            required property var modelData
                                            Layout.fillWidth: true
                                            implicitHeight: chkCol.implicitHeight + 14
                                            radius: Theme.radiusMd
                                            color: Theme.bg
                                            border.width: 1
                                            border.color: chkRow.modelData.passed ? Theme.border : fx.checkDotColor(chkRow.modelData)

                                            ColumnLayout {
                                                id: chkCol
                                                anchors.left: parent.left
                                                anchors.right: parent.right
                                                anchors.top: parent.top
                                                anchors.margins: 8
                                                spacing: 3

                                                RowLayout {
                                                    Layout.fillWidth: true
                                                    spacing: 7
                                                    Rectangle {
                                                        Layout.preferredWidth: 8
                                                        Layout.preferredHeight: 8
                                                        radius: 4
                                                        color: fx.checkDotColor(chkRow.modelData)
                                                    }
                                                    Text {
                                                        Layout.fillWidth: true
                                                        text: String(chkRow.modelData.message || "")
                                                        color: chkRow.modelData.passed ? Theme.textMuted : Theme.text
                                                        font.pixelSize: Theme.fontSm
                                                        wrapMode: Text.WordWrap
                                                    }
                                                }
                                                Text {
                                                    visible: String(chkRow.modelData.detail || "").length > 0
                                                    Layout.fillWidth: true
                                                    Layout.leftMargin: 15
                                                    text: String(chkRow.modelData.detail || "")
                                                    color: Theme.textSubtle
                                                    font.family: Theme.monoFamily
                                                    font.pixelSize: Theme.fontXs
                                                    wrapMode: Text.WordWrap
                                                }
                                                Text {
                                                    visible: !chkRow.modelData.passed && String(chkRow.modelData.fix_hint || "").length > 0
                                                    Layout.fillWidth: true
                                                    Layout.leftMargin: 15
                                                    text: String(chkRow.modelData.fix_hint || "")
                                                    color: fx.checkDotColor(chkRow.modelData)
                                                    font.pixelSize: Theme.fontXs
                                                    wrapMode: Text.WordWrap
                                                }
                                            }
                                        }
                                    }
                                }

                                // Notes
                                Rectangle {
                                    visible: String(fxCard.modelData.notes || "").length > 0
                                    Layout.fillWidth: true
                                    implicitHeight: noteLbl.implicitHeight + 14
                                    radius: Theme.radiusMd
                                    color: Theme.elevated
                                    border.width: 1
                                    border.color: Theme.border
                                    Text {
                                        id: noteLbl
                                        anchors.left: parent.left
                                        anchors.right: parent.right
                                        anchors.top: parent.top
                                        anchors.margins: 8
                                        text: String(fxCard.modelData.notes || "")
                                        color: Theme.textMuted
                                        font.pixelSize: Theme.fontXs
                                        wrapMode: Text.WordWrap
                                        lineHeight: 1.3
                                    }
                                }

                                // Apply actions (variants or single apply)
                                Flow {
                                    visible: !!fxCard.modelData.can_apply
                                    Layout.fillWidth: true
                                    spacing: 8

                                    Repeater {
                                        model: fxCard.variantsList
                                        delegate: SgButton {
                                            id: vBtn
                                            required property var modelData
                                            variant: fxCard.tier === "exact" || fxCard.tier === "high" ? "primary" : "secondary"
                                            text: I18n.tr("Apply: ", "Uygula: ") + String(vBtn.modelData.label || vBtn.modelData.id || "")
                                            enabled: fx.slug.length > 0
                                            tipText: String(vBtn.modelData.notes || "")
                                            onClicked: fx.requestApply(fxCard.modelData, vBtn.modelData)
                                        }
                                    }

                                    SgButton {
                                        visible: fxCard.variantsList.length === 0
                                        variant: fxCard.tier === "exact" || fxCard.tier === "high" ? "primary" : "secondary"
                                        text: I18n.tr("Apply Fix", "Düzeltmeyi Uygula")
                                        enabled: fx.slug.length > 0
                                        onClicked: fx.requestApply(fxCard.modelData, null)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Dialogs.FileDialog {
        id: impDlg
        nameFilters: ["JSON (*.json)"]
        onAccepted: fx.importPath(fx.backend.urlToPath(selectedFile.toString()))
    }

    Basic.Dialog {
        id: confirmDlg
        title: I18n.tr("Confirm Fix Application", "Düzeltme Uygulama Onayı")
        modal: true
        anchors.centerIn: parent
        implicitWidth: 420
        width: Math.min(420, fx.width - 40)
        standardButtons: Basic.Dialog.Yes | Basic.Dialog.No
        onAccepted: fx.doApply(fx.pendingFixId, fx.pendingVariantId, true)
        onRejected: fx.clearPendingFix()
        onClosed: fx.clearPendingFix()
        contentItem: Text {
            text: I18n.tr("This match has low confidence or came from the general catalog. Apply '", "Bu eşleşme düşük güvenli veya genel katalogdan seçildi. Uygulansın mı: '")
                + fx.pendingFixLabel + "' -> " + fx.slug + "?"
            color: Theme.text
            font.pixelSize: Theme.fontMd
            wrapMode: Text.WordWrap
        }
        background: Rectangle {
            color: Theme.elevated
            border.width: 1
            border.color: Theme.borderStrong
            radius: Theme.radiusLg
        }
    }

    Basic.Dialog {
        id: infoDlg
        title: fx.msgTitle
        modal: true
        anchors.centerIn: parent
        implicitWidth: 440
        width: Math.min(440, fx.width - 40)
        standardButtons: Basic.Dialog.Ok
        contentItem: ColumnLayout {
            spacing: 12
            Text {
                text: fx.msgBody
                color: Theme.text
                font.pixelSize: Theme.fontMd
                wrapMode: Text.WordWrap
                Layout.fillWidth: true
            }
            SgButton {
                visible: fx.msgOfferAdd && fx.slug.length > 0
                variant: "primary"
                text: I18n.tr("Run split-add now", "Şimdi split-add çalıştır")
                onClicked: {
                    // split-add / split-recipe do not support `--`; validate the
                    // slug instead (no leading `-`, no `/`, no `..`, no NUL).
                    if (!/^[A-Za-z0-9._-]+$/.test(fx.slug) || fx.slug.startsWith("-") || fx.slug.startsWith(".") || fx.slug.indexOf("..") >= 0 || fx.slug.indexOf("\0") >= 0) { fx.showMsg(I18n.t("common.error"), I18n.tr("Invalid slug.", "Geçersiz slug.")); return }
                    infoDlg.close()
                    fx.rootWin.openGuiLog()
                    fx.backend.runToolAction("split-add: " + fx.slug, ["split-add", fx.slug])
                }
            }
        }
        background: Rectangle {
            color: Theme.elevated
            border.width: 1
            border.color: Theme.borderStrong
            radius: Theme.radiusLg
        }
    }
}
