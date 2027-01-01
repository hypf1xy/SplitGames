pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic as Basic
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import io.splitgames.ui

Item {
    id: st
    required property var backend
    required property var pal
    required property var rootWin

    property int tabIdx: 0 // 0: Appearance & Window, 1: New Game Defaults, 2: Hotkeys & Paths, 3: Global Env
    property string loadedSnap: ""
    property string msgTitle: ""
    property string msgBody: ""
    property bool dirty: false
    property string capturingAction: ""
    readonly property bool capturingShortcut: capturingAction.length > 0
    readonly property var padBtnChoices: ["A", "B", "X", "Y", "LB", "RB", "LT", "RT", "Start", "Select", "None"]

    function cancelCapture() { capturingAction = "" }
    function beginCapture(act, item) {
        capturingAction = (capturingAction === act) ? "" : act
        if (capturingAction.length > 0 && item) item.forceActiveFocus()
    }
    function handleCapturedKey(act, ev) {
        if (capturingAction !== act) return false
        ev.accepted = true
        if (ev.key === Qt.Key_Escape && ev.modifiers === Qt.NoModifier) {
            cancelCapture()
            return true
        }
        const seq = st.backend.formatKeySequence(ev.key, ev.modifiers)
        if (!seq || seq.length === 0) return true
        const err = st.backend.setKeyBinding(act, seq)
        cancelCapture()
        if (err && err.length > 0) st.showMsg(I18n.t("common.error"), err)
        return true
    }
    onTabIdxChanged: cancelCapture()

    readonly property bool wideNav: st.width >= 820
    readonly property var runnersList: {
        try { const a = JSON.parse(st.backend.runnersJson || "[]"); return Array.isArray(a) ? a : [] }
        catch (e) { return [] }
    }
    readonly property var themeMeta: [
        { id: "obsidian", name: "Obsidian Peach", bg: "#111214", surf: "#1C1E22", acc: "#EBC3A6" },
        { id: "slate",    name: "Nordic Slate",   bg: "#101216", surf: "#1B1F27", acc: "#9AB8E0" },
        { id: "moss",     name: "Mineral Moss",   bg: "#101312", surf: "#1B201E", acc: "#9AC7B2" },
        { id: "paper",    name: "Warm Paper",     bg: "#F5F2EC", surf: "#FFFFFF", acc: "#A85E38" },
        { id: "system",   name: I18n.tr("Follow System", "Sistemi İzle"), bg: "#16171A", surf: "#ECE8DF", acc: "#EBC3A6" }
    ]
    property string chosenTheme: "obsidian"

    function showMsg(t, b) { msgTitle = t; msgBody = b; infoDlg.open() }
    function mapLegacyTheme(v) {
        const s = String(v || "obsidian").toLowerCase()
        if (s === "midnight") return "obsidian"
        if (s === "graphite") return "slate"
        if (s === "emerald") return "moss"
        const ids = ["obsidian", "slate", "moss", "paper", "system"]
        return ids.indexOf(s) >= 0 ? s : "obsidian"
    }
    function setCombo(cb, val, fb) {
        const s = String(val === undefined || val === null ? fb : val).toLowerCase()
        const idx = cb.find(s)
        cb.currentIndex = idx >= 0 ? idx : Math.max(0, cb.find(fb))
    }

    function loadFromJson(jsonStr) {
        let d = {}
        try { d = JSON.parse(jsonStr || "{}") } catch (e) { return }
        edProfs.text = Array.isArray(d.default_profiles) ? d.default_profiles.join(", ") : "Player1, Player2, Player3, Player4"
        cbProton.editText = (d.default_proton === null || d.default_proton === undefined) ? "" : String(d.default_proton).trim()
        spPlayers.value = Math.min(4, Math.max(1, parseInt(d.default_players ?? 2) || 2))
        cbVert.checked = d.default_vertical_2p !== undefined ? !!d.default_vertical_2p : true
        cbSingle.checked = !!d.default_single_monitor_split
        cb169.checked = !!d.default_force_16_9
        spRw.value = Math.min(7680, Math.max(320, parseInt(d.default_render_w ?? 1280) || 1280))
        spRh.value = Math.min(4320, Math.max(240, parseInt(d.default_render_h ?? 720) || 720))
        setCombo(cbScaler, d.default_scaler || "", "")
        cbStretchWide.checked = !!d.default_stretch_wide
        cb600p.checked = !!d.default_lowres_600p
        spFps.value = Math.min(360, Math.max(0, parseInt(d.default_fps_limit ?? 60) || 0))
        spAf.value = Math.min(16, Math.max(0, parseInt(d.default_mangohud_af ?? 16) || 0))
        setCombo(cbVkbasalt, d.default_vkbasalt, "auto")
        cbGrab.checked = !!d.default_grab_cursor
        spPause.value = Math.min(1500, Math.max(0, Math.round((Number(d.default_pause_between_starts ?? 1.0) || 0) * 100)))
        cbAutoReg.checked = d.default_auto_register !== undefined ? !!d.default_auto_register : true
        setCombo(cbLayoutMode, d.default_layout_mode, "auto")
        spDivider.value = Math.min(16, Math.max(0, parseInt(d.default_divider_px ?? 0) || 0))
        edBcolor.text = String(d.default_border_color || "")
        cbHidePanels.checked = !!d.default_hide_panels
        cbCpuAff.checked = String(d.default_cpu_affinity || "") === "auto"
        cbExitChord.checked = d.default_exit_chord !== undefined ? !!d.default_exit_chord : true
        cbBackdrop.checked = !!d.default_black_backdrop
        setCombo(cbWm, d.default_wm_backend, "auto")
        setCombo(cbWow64, d.default_wow64, "auto")
        cbSony.checked = d.default_sony_xinput !== undefined ? !!d.default_sony_xinput : true
        setCombo(cbHidraw, d.default_hidraw, "auto")
        setCombo(cbGbMode, d.default_goldberg_mode, "auto")
        setCombo(cbGbWin, d.default_goldberg_variant_win, "experimental")
        setCombo(cbGbLin, d.default_goldberg_variant_linux, "regular")
        setCombo(cbEos, d.default_eos_mode, "auto")
        setCombo(cbGalaxy, d.default_galaxy_mode, "auto")
        setCombo(cbNetns, d.default_netns_mode, "auto")
        setCombo(cbNetBackend, d.default_net_backend, "auto")
        setCombo(cbOvlMode, d.default_no_overlay_mode, "auto")
        setCombo(cbSrt, d.default_steam_runtime, "auto")
        cbIsoTmp.checked = !!d.default_isolate_tmp
        cbIsoDbus.checked = !!d.default_isolate_dbus
        cbExpWl.checked = !!d.default_expose_wayland
        cbIsoDev.checked = !!d.default_isolate_dev

        spWinW.value = Math.min(7680, Math.max(760, parseInt(d.width ?? 1280) || 1280))
        spWinH.value = Math.min(4320, Math.max(520, parseInt(d.height ?? 820) || 820))
        chosenTheme = mapLegacyTheme(d.ui_theme)
        Theme.themeId = chosenTheme
        edRecipeUrl.text = String(d.recipe_index_url || "")
        edEmerg.text = String(d.emergency_shortcut || "Meta+Shift+Escape")
        cbHideLaunch.checked = d.hide_on_launch !== undefined ? !!d.hide_on_launch : true
        cbTrayClose.checked = d.minimize_on_close !== undefined ? !!d.minimize_on_close : true
        cbLogOpen.checked = !!d.log_open
        cbPadNav.checked = !!d.pad_nav
        cbDefGs.checked = d.default_use_gamescope !== undefined ? !!d.default_use_gamescope : true
        cbWarnUnsaved.checked = d.warn_unsaved_nav !== undefined ? !!d.warn_unsaved_nav : true
        spPrune.value = Math.min(50, Math.max(0, parseInt(d.prune_backups_keep ?? 2) || 0))

        gEnvModel.clear()
        if (d.default_env && typeof d.default_env === "object") {
            const keys = Object.keys(d.default_env)
            for (let i = 0; i < keys.length; i++) gEnvModel.append({ envKey: keys[i], envVal: String(d.default_env[keys[i]] ?? "") })
        }
        loadedSnap = JSON.stringify(collectObj())
        dirty = false
    }

    function collectObj() {
        const envObj = {}
        for (let r = 0; r < gEnvModel.count; r++) {
            const it = gEnvModel.get(r)
            const k = String(it.envKey || "").trim()
            if (k) envObj[k] = String(it.envVal || "")
        }
        return {
            width: spWinW.value, height: spWinH.value, ui_theme: chosenTheme,
            recipe_index_url: edRecipeUrl.text.trim(), emergency_shortcut: edEmerg.text.trim(),
            hide_on_launch: cbHideLaunch.checked, minimize_on_close: cbTrayClose.checked,
            log_open: cbLogOpen.checked, pad_nav: cbPadNav.checked,
            default_use_gamescope: cbDefGs.checked, prune_backups_keep: spPrune.value,
            warn_unsaved_nav: cbWarnUnsaved.checked,
            default_profiles: edProfs.text.split(",").map(s => s.trim()).filter(Boolean),
            default_proton: cbProton.editText.trim(), default_players: spPlayers.value,
            default_vertical_2p: cbVert.checked, default_single_monitor_split: cbSingle.checked,
            default_force_16_9: cb169.checked, default_render_w: spRw.value, default_render_h: spRh.value,
            default_scaler: cbScaler.currentText, default_stretch_wide: cbStretchWide.checked,
            default_lowres_600p: cb600p.checked, default_fps_limit: spFps.value, default_mangohud_af: spAf.value,
            default_vkbasalt: cbVkbasalt.currentText, default_grab_cursor: cbGrab.checked,
            default_pause_between_starts: spPause.value / 100.0, default_auto_register: cbAutoReg.checked,
            default_layout_mode: cbLayoutMode.currentText, default_divider_px: spDivider.value,
            default_border_color: edBcolor.text.trim(), default_hide_panels: cbHidePanels.checked,
            default_cpu_affinity: cbCpuAff.checked ? "auto" : "", default_exit_chord: cbExitChord.checked,
            default_black_backdrop: cbBackdrop.checked, default_wm_backend: cbWm.currentText,
            default_wow64: cbWow64.currentText, default_sony_xinput: cbSony.checked,
            default_hidraw: cbHidraw.currentText, default_goldberg_mode: cbGbMode.currentText,
            default_goldberg_variant_win: cbGbWin.currentText, default_goldberg_variant_linux: cbGbLin.currentText,
            default_eos_mode: cbEos.currentText, default_galaxy_mode: cbGalaxy.currentText,
            default_netns_mode: cbNetns.currentText, default_net_backend: cbNetBackend.currentText,
            default_no_overlay_mode: cbOvlMode.currentText, default_steam_runtime: cbSrt.currentText,
            default_isolate_tmp: cbIsoTmp.checked, default_isolate_dbus: cbIsoDbus.checked,
            default_expose_wayland: cbExpWl.checked, default_isolate_dev: cbIsoDev.checked,
            default_env: envObj
        }
    }

    function hasUnsavedChanges() { return loadedSnap.length > 0 && JSON.stringify(collectObj()) !== loadedSnap }
    function saveCurrent() {
        if (gEnvModel.count > 64) { showMsg(I18n.t("common.error"), I18n.tr("Too many default environment variables (max 64).", "Çok fazla varsayılan ortam değişkeni (en fazla 64).")); return }
        for (let r = 0; r < gEnvModel.count; r++) { const k = String(gEnvModel.get(r).envKey || "").trim(); if (k && !/^[A-Za-z_][A-Za-z0-9_]*$/.test(k)) { showMsg(I18n.t("common.error"), I18n.tr("Invalid environment key: ", "Geçersiz ortam anahtarı: ") + k); return } }
        if (edRecipeUrl.text.trim() && !edRecipeUrl.text.trim().toLowerCase().startsWith("https://")) { showMsg(I18n.t("common.error"), I18n.tr("Recipe index URL must start with https://.", "Tarif indeks URL'si https:// ile başlamalıdır.")); return }
        const err = st.backend.saveGlobalSettings(JSON.stringify(collectObj()))
        if (err && err.length > 0) { showMsg(I18n.t("common.error"), err); return }
        loadedSnap = JSON.stringify(collectObj())
        dirty = false
        st.rootWin.syncGamepad()
    }

    readonly property var navItems: [
        { idx: 0, label: I18n.tr("Appearance & App", "Görünüm ve Uygulama") },
        { idx: 1, label: I18n.tr("New Game Defaults", "Yeni Oyun Varsayılanı") },
        { idx: 2, label: I18n.tr("Hotkeys & Paths", "Kısayol ve Yollar") },
        { idx: 3, label: I18n.tr("Global Env", "Genel Ortam (Env)") }
    ]

    Connections {
        target: st.backend
        function onNativePicked(tok, fp) { if (tok === "settings_proton") cbProton.editText = fp; else if (tok === "settings_wall") { const e = st.backend.setWallpaper(fp); if (e) st.showMsg(I18n.t("common.error"), e) } }
        function onNativePickerFallback(tok) { if (tok === "settings_proton") { protonDirDlg.currentFolder = st.backend.runnersUrl; protonDirDlg.open() } else if (tok === "settings_wall") { wallFileDlg.currentFolder = st.backend.homeUrl; wallFileDlg.open() } }
    }
    Component.onCompleted: loadFromJson(st.backend.uiCfgJson)
    ListModel { id: gEnvModel }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        // Matching 62px page header
        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 62
            color: "transparent"
            RowLayout {
                anchors.fill: parent; anchors.leftMargin: 24; anchors.rightMargin: 24; spacing: 10
                Text { text: I18n.t("nav.settings"); color: Theme.text; font.pixelSize: Theme.fontXl; font.weight: Font.DemiBold }
                Rectangle {
                    visible: st.dirty || st.hasUnsavedChanges()
                    Layout.preferredWidth: 8; Layout.preferredHeight: 8; radius: 4; color: Theme.accent
                }
                Item { Layout.fillWidth: true }
                SgButton { iconName: "folder"; text: st.width >= 760 ? "ui.json" : ""; tipText: I18n.tr("Open ~/.config/split-gui/ui.json", "~/.config/split-gui/ui.json dosyasını aç"); onClicked: st.backend.openFolder("ui_json") }
                SgButton { text: I18n.tr("Modern 2026", "Modern 2026"); tipText: I18n.tr("Load modern 2026 defaults (gamescope, fit, 60 FPS, black backdrop, hide panels, CPU affinity, NTSync, WOW64=auto, grab_cursor=off).", "Modern 2026 varsayılanlarını yükle (gamescope, fit, 60 FPS, siyah perde, panel gizle, CPU affinity, NTSync, WOW64=auto, grab_cursor=kapalı)."); onClicked: factoryDlg.open() }
                SgButton { variant: "primary"; text: I18n.t("common.save"); onClicked: st.saveCurrent() }
            }
            Rectangle { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right; height: 1; color: Theme.border }
        }

        // Compact horizontal pills when narrow
        Flow {
            visible: !st.wideNav
            Layout.fillWidth: true
            Layout.leftMargin: 18; Layout.rightMargin: 18; Layout.topMargin: 12
            spacing: 6
            Repeater {
                model: st.navItems
                delegate: SgButton {
                    required property var modelData
                    implicitHeight: 30
                    variant: st.tabIdx === modelData.idx ? "secondary" : "ghost"
                    checked: st.tabIdx === modelData.idx
                    text: modelData.label
                    onClicked: st.tabIdx = modelData.idx
                }
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 0

            // Left sub-navigation sidebar (Linear/Raycast/Heroic style!)
            Rectangle {
                visible: st.wideNav
                Layout.preferredWidth: 204
                Layout.fillHeight: true
                color: Theme.isDark ? Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.50) : Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.65)
                Rectangle { anchors.right: parent.right; anchors.top: parent.top; anchors.bottom: parent.bottom; width: 1; color: Theme.border }
                ColumnLayout {
                    anchors.fill: parent; anchors.margins: 14; spacing: 4
                    Repeater {
                        model: st.navItems
                        delegate: Rectangle {
                            id: snItem
                            required property var modelData
                            readonly property bool active: st.tabIdx === modelData.idx
                            Layout.fillWidth: true; Layout.preferredHeight: 36; radius: Theme.radiusMd
                            color: active ? Theme.accentSoft : (snMa.containsMouse ? Theme.hover : "transparent")
                            border.width: active ? 1 : 0
                            border.color: Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.28)
                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                anchors.left: parent.left; anchors.leftMargin: 12; anchors.right: parent.right; anchors.rightMargin: 10
                                text: snItem.modelData.label
                                color: snItem.active ? Theme.accent : (snMa.containsMouse ? Theme.text : Theme.textMuted)
                                font.pixelSize: Theme.fontSm
                                font.weight: snItem.active ? Font.DemiBold : Font.Medium
                                elide: Text.ElideRight
                            }
                            MouseArea { id: snMa; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: st.tabIdx = snItem.modelData.idx }
                        }
                    }
                    Item { Layout.fillHeight: true }
                    Text {
                        Layout.fillWidth: true; Layout.leftMargin: 8; Layout.rightMargin: 8
                        text: I18n.tr("Changes to defaults apply only to newly added games.", "Varsayılan değişiklikleri yalnızca yeni eklenen oyunlara uygulanır.")
                        color: Theme.textSubtle; font.pixelSize: Theme.fontXs; wrapMode: Text.WordWrap; lineHeight: 1.3
                    }
                }
            }

            // Centered readable content area (maxWidth: 820px!)
            Basic.ScrollView {
                id: settingspageScroll1
                Layout.fillWidth: true
                Layout.fillHeight: true
                contentWidth: availableWidth
                clip: true
                Basic.ScrollBar.vertical.policy: Basic.ScrollBar.AsNeeded; Basic.ScrollBar.horizontal.policy: Basic.ScrollBar.AlwaysOff
                Binding { target: settingspageScroll1.contentItem; property: "boundsBehavior"; value: Flickable.StopAtBounds; when: settingspageScroll1.contentItem !== null && settingspageScroll1.contentItem.hasOwnProperty("boundsBehavior") }

                Item {
                    width: parent.width
                    implicitHeight: contentCol.implicitHeight + 52

                    ColumnLayout {
                        id: contentCol
                        width: Math.min(820, Math.max(300, parent.width - 48))
                        x: Math.max(24, Math.round((parent.width - width) / 2))
                        y: 22
                        spacing: 22

                        // TAB 0: Appearance & App
                        ColumnLayout {
                            visible: st.tabIdx === 0
                            Layout.fillWidth: true; spacing: 20

                            SgSection {
                                title: I18n.tr("Language & Theme", "Dil ve Tema")
                                subtitle: I18n.tr("Switch interface language and palette immediately.", "Arayüz dilini ve renk paletini yeniden başlatmadan değiştirin.")

                                SgSettingRow {
                                    label: I18n.tr("Language", "Dil"); helpKey: "ui_lang"
                                    RowLayout {
                                        spacing: 8
                                        SgButton { implicitHeight: 32; checked: I18n.lang === "en"; text: "English"; onClicked: st.backend.changeUiLang("en") }
                                        SgButton { implicitHeight: 32; checked: I18n.lang === "tr"; text: "Türkçe"; onClicked: st.backend.changeUiLang("tr") }
                                    }
                                }

                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }

                                SgSettingRow {
                                    label: I18n.tr("Background Wallpaper", "Arka Plan Görseli")
                                    helpText: I18n.tr("PNG, JPG, or WebP displayed softly behind the entire interface (max 25 MB).", "Tüm arayüzün arkasında yumuşak perdeyle gösterilen PNG, JPG veya WebP görseli (maks 25 MB).")
                                    RowLayout {
                                        spacing: 8
                                        SgButton { iconName: "folder"; text: I18n.tr("Choose…", "Seç…"); onClicked: st.backend.pickNative("settings_wall", "open", I18n.tr("Choose Wallpaper", "Duvar Kağıdı Seç"), st.backend.homeUrl, "Images (*.png *.jpg *.jpeg *.webp)") }
                                        SgButton { text: I18n.tr("Default", "Varsayılan"); enabled: String(st.backend.wallpaperMode) !== "builtin"; tipText: I18n.tr("Restore built-in Obsidian Peach ambient wallpaper.", "Yerleşik Obsidian Peach duvar kağıdına dön."); onClicked: st.backend.resetWallpaperDefault() }
                                        SgButton { variant: "danger"; text: I18n.t("common.clear"); enabled: String(st.backend.wallpaperMode) !== "none"; onClicked: st.backend.clearWallpaper() }
                                    }
                                }

                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }

                                Text { text: I18n.tr("Color Palette", "Renk Paleti"); color: Theme.textMuted; font.pixelSize: Theme.fontSm }
                                Flow {
                                    Layout.fillWidth: true; spacing: 10
                                    Repeater {
                                        model: st.themeMeta
                                        delegate: Rectangle {
                                            id: swCard
                                            required property var modelData
                                            readonly property bool isSel: st.chosenTheme === modelData.id
                                            width: 146; height: 68; radius: Theme.radiusMd
                                            color: modelData.bg
                                            border.width: isSel ? 2 : 1
                                            border.color: isSel ? Theme.accent : (swMa.containsMouse ? Theme.borderStrong : Theme.border)
                                            Column {
                                                anchors.fill: parent; anchors.margins: 10; spacing: 8
                                                Row {
                                                    spacing: 6
                                                    Rectangle { width: 16; height: 16; radius: 8; color: swCard.modelData.surf; border.width: 1; border.color: "#44888888" }
                                                    Rectangle { width: 16; height: 16; radius: 8; color: swCard.modelData.acc }
                                                }
                                                Text {
                                                    width: parent.width
                                                    text: swCard.modelData.name
                                                    color: swCard.modelData.id === "paper" ? "#1C1B19" : "#F0F1F4"
                                                    font.pixelSize: Theme.fontXs
                                                    font.weight: swCard.isSel ? Font.DemiBold : Font.Medium
                                                    elide: Text.ElideRight
                                                }
                                            }
                                            MouseArea {
                                                id: swMa; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor
                                                onClicked: { st.chosenTheme = swCard.modelData.id; Theme.themeId = swCard.modelData.id; st.dirty = st.hasUnsavedChanges() }
                                            }
                                        }
                                    }
                                }
                            }

                            SgSection {
                                title: I18n.tr("Window & Tray", "Pencere ve Sistem Tepsisi")
                                SgSettingRow { label: I18n.tr("Hide on launch", "Başlatınca gizle"); helpKey: "hide_on_launch"; SgSwitch { id: cbHideLaunch; text: I18n.tr("Tray in Normal mode, sleep UI in Big Picture", "Normal modda tepsiye gizle, Big Picture'da uyku moduna al") } }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: I18n.tr("Minimize on close", "Kapatınca küçült"); helpKey: "minimize_on_close"; SgSwitch { id: cbTrayClose; text: I18n.tr("Keep running in system tray", "Çıkmak yerine tepside çalıştır") } }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: I18n.tr("Startup log drawer", "Açılışta kayıtlar"); helpKey: "log_open"; SgSwitch { id: cbLogOpen; text: I18n.tr("Open log panel automatically", "Alt kayıt panelini otomatik aç") } }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: I18n.tr("Gamepad navigation", "Gamepad gezinmesi"); helpKey: "pad_nav"; SgSwitch { id: cbPadNav; text: I18n.tr("Control UI with D-pad, stick & shoulder buttons", "Arayüzü D-pad, analog çubuk ve üst tuşlarla yönet") } }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: I18n.tr("Default gamescope", "Varsayılan gamescope"); helpKey: "use_gamescope"; SgSwitch { id: cbDefGs; text: I18n.tr("Pre-check Use gamescope in Library", "Kütüphanede gamescope seçili gelsin") } }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: I18n.tr("Unsaved warning", "Kaydedilmemiş uyarı"); helpKey: "warn_unsaved_nav"; SgSwitch { id: cbWarnUnsaved; text: I18n.tr("Prompt before leaving edited pages", "Değişiklik varsa sayfa geçişinde sor") } }
                            }
                        }

                        // TAB 1: New Game Defaults (neatly grouped into 4 calm cards!)
                        ColumnLayout {
                            visible: st.tabIdx === 1
                            Layout.fillWidth: true; spacing: 20

                            SgSection {
                                title: I18n.tr("Profiles & Runner", "Profiller ve Çalıştırıcı")
                                SgSettingRow { label: I18n.tr("Default Profiles", "Varsayılan Profiller"); helpText: I18n.tr("Default profile folder names assigned to newly added games.", "Yeni eklenen oyunlara atanan profil klasör adları."); SgTextField { id: edProfs; Layout.fillWidth: true } }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: I18n.tr("Default Proton", "Varsayılan Proton"); helpKey: "proton"; SgComboBox { id: cbProton; editable: true; Layout.fillWidth: true; model: st.runnersList } SgButton { text: I18n.t("common.browse"); onClicked: st.backend.pickNative("settings_proton", "dir", "Proton", st.backend.runnersUrl, "") } SgButton { variant: "ghost"; text: I18n.t("common.reset"); onClicked: cbProton.editText = "Proton-GE Latest" } }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: I18n.tr("Default Players", "Varsayılan Oyuncu"); helpText: I18n.tr("Default split-screen player count (1–4).", "Varsayılan oyuncu sayısı (1–4)."); SgSpinBox { id: spPlayers; from: 1; to: 4 } }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: "Steam Runtime"; helpKey: "steam_runtime"; SgComboBox { id: cbSrt; model: ["auto", "none", "scout", "soldier", "sniper", "4"] } }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: "auto_register"; helpKey: "no_register"; SgSwitch { id: cbAutoReg; text: I18n.tr("Create desktop shortcut on add", "Oyun eklerken kısayol oluştur") } }
                            }

                            SgSection {
                                title: I18n.tr("Display & Performance", "Ekran ve Performans")
                                SgSettingRow { label: I18n.tr("Side-by-side 2P", "Yan yana 2P"); helpKey: "vertical_2p"; SgSwitch { id: cbVert; text: "vertical_2p" } }
                                SgSettingRow { label: I18n.tr("Single monitor", "Tek monitör"); helpKey: "single_monitor_split"; SgSwitch { id: cbSingle; text: "single_monitor_split" } }
                                SgSettingRow { label: "16:9"; helpKey: "force_16_9"; SgSwitch { id: cb169; text: "force_16_9" } }
                                SgSettingRow { label: I18n.tr("Render Resolution", "Render Çözünürlüğü"); helpKey: "render_res"; SgSpinBox { id: spRw; from: 320; to: 7680; editable: true } Text { text: "×"; color: Theme.textMuted } SgSpinBox { id: spRh; from: 240; to: 4320; editable: true } }
                                SgSettingRow { label: I18n.tr("Scaler", "Ölçekleyici"); helpKey: "scaler"; SgComboBox { id: cbScaler; model: ["", "fit", "stretch", "fill", "integer"] } }
                                SgSettingRow { label: "stretch_wide"; helpKey: "stretch_wide"; SgSwitch { id: cbStretchWide; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "lowres_600p"; helpKey: "lowres_600p"; SgSwitch { id: cb600p; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: I18n.tr("FPS Limit", "FPS Sınırı"); helpKey: "fps_limit"; SgSpinBox { id: spFps; from: 0; to: 360; editable: true } }
                                SgSettingRow { label: "MangoHud AF"; helpKey: "mangohud_af"; SgSpinBox { id: spAf; from: 0; to: 16 } }
                                SgSettingRow { label: "vkBasalt"; helpKey: "vkbasalt"; SgComboBox { id: cbVkbasalt; model: ["auto", "true", "false"] } }
                                SgSettingRow { label: "grab_cursor"; helpKey: "grab_cursor"; SgSwitch { id: cbGrab; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: I18n.tr("Launch Delay (s)", "Başlatma Gecikmesi (sn)"); helpKey: "pause_between_starts"; SgSpinBox { id: spPause; from: 0; to: 1500; stepSize: 25; textFromValue: (v) => (v / 100.0).toFixed(2); valueFromText: (t) => Math.round((parseFloat(t) || 0) * 100) } }
                                SgSettingRow { label: I18n.tr("3P Layout Mode", "3P Düzen Modu"); helpKey: "layout_mode"; SgComboBox { id: cbLayoutMode; model: ["auto", "3x1", "1x3"] } }
                                SgSettingRow { label: I18n.tr("Divider Gap (px)", "Ayırıcı Boşluk (px)"); helpKey: "divider_px"; SgSpinBox { id: spDivider; from: 0; to: 16 } }
                                SgSettingRow { label: I18n.tr("Border Color", "Kenar Rengi"); helpKey: "border_color"; SgTextField { id: edBcolor; placeholderText: "#111214"; Layout.preferredWidth: 160 } }
                                SgSettingRow { label: "hide_panels"; helpKey: "hide_panels"; SgSwitch { id: cbHidePanels; text: I18n.tr("Hide KDE panels", "KDE panellerini gizle") } }
                                SgSettingRow { label: "cpu_affinity"; helpKey: "cpu_affinity"; SgSwitch { id: cbCpuAff; text: "auto" } }
                                SgSettingRow { label: "exit_chord"; helpKey: "exit_chord"; SgSwitch { id: cbExitChord; text: "Start + Select" } }
                                SgSettingRow { label: "black_backdrop"; helpKey: "black_backdrop"; SgSwitch { id: cbBackdrop; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: I18n.tr("WM Backend", "WM Altyapısı"); helpKey: "wm_backend"; SgComboBox { id: cbWm; model: ["auto", "kwin", "hyprland", "niri"] } }
                            }

                            SgSection {
                                title: I18n.tr("Controllers & Emulators", "Kontrolcü ve Emülatörler")
                                SgSettingRow { label: "WOW64"; helpKey: "wow64"; SgComboBox { id: cbWow64; model: ["auto", "true", "false"] } }
                                SgSettingRow { label: "sony_xinput"; helpKey: "sony_xinput"; SgSwitch { id: cbSony; text: "PROTON_SONY_HIDRAW_XINPUT=1" } }
                                SgSettingRow { label: "hidraw"; helpKey: "hidraw"; SgComboBox { id: cbHidraw; model: ["auto", "true", "false"] } }
                                SgSettingRow { label: "Goldberg Mode"; helpKey: "goldberg_mode"; SgComboBox { id: cbGbMode; model: ["auto", "dll", "steamclient", "none"] } }
                                SgSettingRow { label: "Goldberg Win"; helpKey: "goldberg_variant"; SgComboBox { id: cbGbWin; model: ["experimental", "regular"] } }
                                SgSettingRow { label: "Goldberg Linux"; helpKey: "goldberg_variant"; SgComboBox { id: cbGbLin; model: ["regular", "experimental"] } }
                                SgSettingRow { label: "EOS Mode"; helpKey: "eos_mode"; SgComboBox { id: cbEos; model: ["auto", "dll", "none"] } }
                                SgSettingRow { label: "Galaxy Mode"; helpKey: "galaxy_mode"; SgComboBox { id: cbGalaxy; model: ["auto", "dll", "none"] } }
                            }

                            SgSection {
                                title: I18n.tr("Network & Isolation", "Ağ ve İzolasyon")
                                SgSettingRow { label: "netns"; helpKey: "netns"; SgComboBox { id: cbNetns; model: ["auto", "true", "false"] } }
                                SgSettingRow { label: "Net Backend"; helpKey: "net_backend"; SgComboBox { id: cbNetBackend; model: ["auto", "netns", "pasta", "none"] } }
                                SgSettingRow { label: "no_overlay"; helpKey: "no_overlay"; SgComboBox { id: cbOvlMode; model: ["auto", "true", "false"] } }
                                SgSettingRow { label: "isolate_tmp"; helpKey: "isolate_tmp"; SgSwitch { id: cbIsoTmp; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "isolate_dbus"; helpKey: "isolate_dbus"; SgSwitch { id: cbIsoDbus; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "expose_wayland"; helpKey: "expose_wayland"; SgSwitch { id: cbExpWl; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "isolate_dev"; helpKey: "isolate_dev"; SgSwitch { id: cbIsoDev; text: I18n.tr("Enabled", "Açık") } }
                            }
                        }

                        // TAB 2: Hotkeys & Paths
                        ColumnLayout {
                            visible: st.tabIdx === 2
                            Layout.fillWidth: true; spacing: 20

                            SgSection {
                                title: I18n.tr("Shortcuts", "Kısayollar")
                                SgSettingRow {
                                    label: I18n.tr("Emergency Stop Key", "Acil Durdurma Tuşu"); helpKey: "emergency_shortcut"
                                    SgTextField { id: edEmerg; Layout.fillWidth: true; placeholderText: "Meta+Shift+Escape" }
                                    SgButton { text: I18n.t("common.apply"); onClicked: { const e = st.backend.applyEmergencyShortcut(edEmerg.text); if (e) st.showMsg(I18n.t("common.error"), e); else st.showMsg(I18n.t("common.ok"), I18n.tr("split-stop.desktop updated atomically.", "split-stop.desktop atomik olarak güncellendi.")) } }
                                }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                GridLayout {
                                    Layout.fillWidth: true
                                    columns: st.width >= 740 ? 2 : 1
                                    columnSpacing: 16
                                    rowSpacing: 8

                                    Repeater {
                                        model: [
                                            { act: "launch",     label: I18n.t("lib.launch"),    seq: st.backend.scLaunch },
                                            { act: "stop",       label: I18n.t("lib.stop"),      seq: st.backend.scStop },
                                            { act: "swap",       label: I18n.t("lib.swap"),      seq: st.backend.scSwap },
                                            { act: "refresh",    label: I18n.t("common.refresh"),seq: st.backend.scRefresh },
                                            { act: "fullscreen", label: "Big Picture",           seq: st.backend.scFullscreen }
                                        ]
                                        delegate: RowLayout {
                                            id: kbRow
                                            required property var modelData
                                            readonly property bool isCap: st.capturingAction === modelData.act
                                            Layout.fillWidth: true
                                            spacing: 10
                                            Text {
                                                Layout.fillWidth: true
                                                text: kbRow.modelData.label
                                                color: Theme.textMuted
                                                font.pixelSize: Theme.fontSm
                                                elide: Text.ElideRight
                                            }
                                            SgButton {
                                                id: capBtn
                                                implicitWidth: 136
                                                implicitHeight: 30
                                                checked: kbRow.isCap
                                                variant: kbRow.isCap ? "secondary" : "ghost"
                                                text: kbRow.isCap ? I18n.tr("Press keys…", "Tuşa basın…") : kbRow.modelData.seq
                                                tipText: kbRow.isCap
                                                         ? I18n.tr("Press a Ctrl/Alt/Meta + key or F1–F12 shortcut (Esc to cancel).", "Ctrl/Alt/Meta + tuş veya F1–F12 kombinasyonuna basın (İptal: Esc).")
                                                         : I18n.tr("Click and press a new key combination.", "Değiştirmek için tıklayıp yeni tuş kombinasyonuna basın.")
                                                onClicked: st.beginCapture(kbRow.modelData.act, capBtn)
                                                onActiveFocusChanged: if (!activeFocus && kbRow.isCap) st.cancelCapture()
                                                Keys.onPressed: (ev) => { st.handleCapturedKey(kbRow.modelData.act, ev) }
                                            }
                                        }
                                    }
                                }
                                RowLayout {
                                    Layout.fillWidth: true
                                    spacing: 10
                                    Text {
                                        Layout.fillWidth: true
                                        color: Theme.textSubtle; font.pixelSize: Theme.fontXs; font.family: Theme.monoFamily
                                        wrapMode: Text.WordWrap
                                        text: I18n.tr("In-app: ", "Uygulama içi: ")
                                              + st.backend.scLaunch + " " + I18n.t("lib.launch")
                                              + " · " + st.backend.scStop + " " + I18n.t("lib.stop")
                                              + " · " + st.backend.scSwap + " " + I18n.t("lib.swap")
                                              + " · " + st.backend.scRefresh + " " + I18n.t("common.refresh")
                                              + " · " + st.backend.scFullscreen + " Big Picture\n"
                                              + I18n.tr(
                                                  "In-game: Emergency Stop Key above or Hold Start+Select (2s)",
                                                  "Oyun içi: Yukarıdaki Acil Durdurma Tuşu veya Start+Select (2 sn basılı)"
                                              )
                                    }
                                    SgButton {
                                        implicitHeight: 28
                                        variant: "ghost"
                                        text: I18n.t("common.reset")
                                        onClicked: { st.cancelCapture(); st.backend.resetKeyBindings() }
                                    }
                                }
                            }

                            SgSection {
                                title: I18n.tr("Gamepad Mappings", "Gamepad Tuşları")
                                subtitle: I18n.tr("Applies immediately when Gamepad navigation is enabled. Picking an assigned button swaps them.", "Gamepad gezinmesi açıkken anında uygulanır. Atanmış bir tuş seçilirse yer değiştirir.")
                                GridLayout {
                                    Layout.fillWidth: true
                                    columns: st.width >= 740 ? 2 : 1
                                    columnSpacing: 16
                                    rowSpacing: 8

                                    Repeater {
                                        model: [
                                            { act: "confirm",     label: I18n.t("lib.launch"),                       val: st.backend.gpConfirm },
                                            { act: "back",        label: I18n.tr("Back / Close", "Geri / Kapat"),    val: st.backend.gpBack },
                                            { act: "layout",      label: I18n.tr("Split Layout", "2P Düzen"),        val: st.backend.gpLayout },
                                            { act: "swap",        label: I18n.tr("Swap Slots", "Yuva Değiştir"),     val: st.backend.gpSwap },
                                            { act: "players_dec", label: I18n.tr("Players −", "Oyuncu −"),           val: st.backend.gpPlayersDec },
                                            { act: "players_inc", label: I18n.tr("Players +", "Oyuncu +"),           val: st.backend.gpPlayersInc },
                                            { act: "prev_page",   label: I18n.tr("Prev Tab", "Önceki Sekme"),        val: st.backend.gpPrevPage },
                                            { act: "next_page",   label: I18n.tr("Next Tab", "Sonraki Sekme"),       val: st.backend.gpNextPage },
                                            { act: "options",     label: I18n.tr("Game Settings", "Oyun Ayarları"),  val: st.backend.gpOptions },
                                            { act: "fullscreen",  label: "Big Picture",                              val: st.backend.gpFullscreen }
                                        ]
                                        delegate: RowLayout {
                                            id: gpRow
                                            required property var modelData
                                            readonly property string curBtn: String(modelData.val || "None")
                                            Layout.fillWidth: true
                                            spacing: 10
                                            onCurBtnChanged: gpCb.currentIndex = Math.max(0, st.padBtnChoices.indexOf(curBtn))
                                            Text {
                                                Layout.fillWidth: true
                                                text: gpRow.modelData.label
                                                color: Theme.textMuted
                                                font.pixelSize: Theme.fontSm
                                                elide: Text.ElideRight
                                            }
                                            SgComboBox {
                                                id: gpCb
                                                implicitWidth: 112
                                                implicitHeight: 30
                                                model: st.padBtnChoices
                                                Component.onCompleted: currentIndex = Math.max(0, st.padBtnChoices.indexOf(gpRow.curBtn))
                                                onActivated: {
                                                    const err = st.backend.setPadBinding(gpRow.modelData.act, gpCb.currentText)
                                                    if (err && err.length > 0) st.showMsg(I18n.t("common.error"), err)
                                                    gpCb.currentIndex = Math.max(0, st.padBtnChoices.indexOf(gpRow.curBtn))
                                                }
                                            }
                                        }
                                    }
                                }
                                RowLayout {
                                    Layout.fillWidth: true
                                    spacing: 10
                                    Text {
                                        Layout.fillWidth: true
                                        color: Theme.textSubtle; font.pixelSize: Theme.fontXs; font.family: Theme.monoFamily
                                        elide: Text.ElideRight
                                        text: I18n.formatPadHint(st.backend)
                                    }
                                    SgButton {
                                        implicitHeight: 28
                                        variant: "ghost"
                                        text: I18n.t("common.reset")
                                        onClicked: st.backend.resetPadBindings()
                                    }
                                }
                            }

                            SgSection {
                                title: I18n.tr("Window & Backups", "Pencere ve Yedekler")
                                SgSettingRow {
                                    label: I18n.tr("Legacy Window Size", "Varsayılan Pencere Boyutu")
                                    helpText: I18n.tr("Normal window size saved in legacy ui.json.", "Pencere modunda ui.json içine yazılan boyut.")
                                    SgSpinBox { id: spWinW; from: 760; to: 7680; editable: true }
                                    Text { text: "×"; color: Theme.textMuted }
                                    SgSpinBox { id: spWinH; from: 520; to: 4320; editable: true }
                                }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: I18n.tr("Backups to Keep", "Tutulacak Yedek"); helpKey: "prune_backups_keep"; SgSpinBox { id: spPrune; from: 0; to: 50 } }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: "Recipe Index URL"; helpKey: "recipe_index_url"; SgTextField { id: edRecipeUrl; Layout.fillWidth: true; placeholderText: "https://…/index.json" } }
                            }
                        }

                        // TAB 3: Global Env
                        SgSection {
                            visible: st.tabIdx === 3
                            title: I18n.tr("Default Environment Variables", "Varsayılan Ortam Değişkenleri")
                            subtitle: I18n.tr("Injected by split-add into newly created game configs.", "Yeni eklenen oyun ayarlarına split-add tarafından eklenir.")

                            RowLayout {
                                spacing: 8
                                SgButton { text: I18n.tr("Add Row", "Satır Ekle"); onClicked: gEnvModel.append({ envKey: "", envVal: "" }) }
                                SgButton { variant: "danger"; text: I18n.tr("Remove Selected", "Seçiliyi Sil"); onClicked: { if (gEnvView.currentIndex >= 0) gEnvModel.remove(gEnvView.currentIndex) } }
                                Item { Layout.fillWidth: true }
                            }
                            ListView {
                                id: gEnvView
                                interactive: false
                                Layout.fillWidth: true
                                Layout.preferredHeight: Math.max(120, gEnvModel.count * 42)
                                clip: true; spacing: 8; model: gEnvModel
                                delegate: RowLayout {
                                    id: envRow; required property int index; required property string envKey; required property string envVal
                                    width: ListView.view ? ListView.view.width : 400; spacing: 8
                                    SgTextField { Layout.preferredWidth: Math.min(240, envRow.width * 0.42); text: envRow.envKey; placeholderText: "KEY"; onTextEdited: gEnvModel.setProperty(envRow.index, "envKey", text); onActiveFocusChanged: { if (activeFocus) gEnvView.currentIndex = envRow.index } }
                                    SgTextField { Layout.fillWidth: true; text: envRow.envVal; placeholderText: "VALUE"; onTextEdited: gEnvModel.setProperty(envRow.index, "envVal", text); onActiveFocusChanged: { if (activeFocus) gEnvView.currentIndex = envRow.index } }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Dialogs.FolderDialog { id: protonDirDlg; onAccepted: cbProton.editText = st.backend.urlToPath(selectedFolder.toString()) }
    Dialogs.FileDialog { id: wallFileDlg; nameFilters: ["Images (*.png *.jpg *.jpeg *.webp)"]; onAccepted: { const e = st.backend.setWallpaper(st.backend.urlToPath(selectedFile.toString())); if (e) st.showMsg(I18n.t("common.error"), e) } }
    Basic.Dialog {
        id: factoryDlg; title: I18n.tr("Modern 2026 Defaults", "Modern 2026 Varsayılanları"); modal: true; anchors.centerIn: parent; implicitWidth: 380; width: Math.min(380, st.width - 40)
        standardButtons: Basic.Dialog.Yes | Basic.Dialog.No
        onAccepted: { const prevSnap = st.loadedSnap; st.loadFromJson(st.backend.factoryUiCfgJson()); st.loadedSnap = prevSnap; st.dirty = st.hasUnsavedChanges() }
        contentItem: Text { text: I18n.tr("Load recommended modern 2026 defaults into the form? Click Save afterwards to apply.", "Önerilen modern 2026 varsayılanları forma yüklensin mi? Uygulamak için ardından Kaydet düğmesine basın."); color: Theme.text; font.pixelSize: Theme.fontMd; wrapMode: Text.WordWrap }
        background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg }
    }
    Basic.Dialog {
        id: infoDlg; title: st.msgTitle; modal: true; anchors.centerIn: parent; implicitWidth: 420; width: Math.min(420, st.width - 40)
        standardButtons: Basic.Dialog.Ok
        contentItem: Text { text: st.msgBody; color: Theme.text; font.pixelSize: Theme.fontMd; wrapMode: Text.WordWrap }
        background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg }
    }
}
