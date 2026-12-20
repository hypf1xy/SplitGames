pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts

Item {
    id: st
    required property var backend
    required property var pal
    required property var rootWin

    property int tabIdx: 0
    property string loadedSnap: ""
    property string msgTitle: ""
    property string msgBody: ""

    readonly property var runnersList: {
        try { const a = JSON.parse(st.backend.runnersJson || "[]"); return Array.isArray(a) ? a : [] }
        catch (e) { return [] }
    }

    function showMsg(t, b) { msgTitle = t; msgBody = b; infoDlg.open() }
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

        spWinW.value = Math.min(7680, Math.max(1020, parseInt(d.width ?? 1280) || 1280))
        spWinH.value = Math.min(4320, Math.max(660, parseInt(d.height ?? 820) || 820))
        setCombo(cbTheme, d.ui_theme, "midnight")
        edRecipeUrl.text = String(d.recipe_index_url || "")
        edEmerg.text = String(d.emergency_shortcut || "Meta+Shift+Escape")
        cbHideLaunch.checked = !!d.hide_on_launch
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
    }

    function collectObj() {
        const envObj = {}
        for (let r = 0; r < gEnvModel.count; r++) {
            const it = gEnvModel.get(r)
            const k = String(it.envKey || "").trim()
            if (k) envObj[k] = String(it.envVal || "")
        }
        return {
            width: spWinW.value, height: spWinH.value, ui_theme: cbTheme.currentText,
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

    function hasUnsavedChanges() {
        return loadedSnap.length > 0 && JSON.stringify(collectObj()) !== loadedSnap
    }

    function saveCurrent() {
        const err = st.backend.saveGlobalSettings(JSON.stringify(collectObj()))
        if (err && err.length > 0) { showMsg("Save Error", err); return }
        loadedSnap = JSON.stringify(collectObj())
        st.rootWin.syncGamepad()
    }

    Component.onCompleted: loadFromJson(st.backend.uiCfgJson)
    ListModel { id: gEnvModel }

    ColumnLayout {
        anchors.fill: parent; anchors.margins: 16; spacing: 10
        RowLayout {
            Layout.fillWidth: true; spacing: 8
            Text { text: "Global Settings"; color: "#f2f4fa"; font.pixelSize: 17; font.bold: true }
            Item { Layout.fillWidth: true }
            Controls.Button { text: "Open ui.json"; onClicked: st.backend.openFolder("ui_json") }
            Controls.Button { text: "Factory Defaults"; onClicked: factoryDlg.open() }
            Controls.Button { text: "Save"; highlighted: true; onClicked: st.saveCurrent() }
        }
        Text {
            Layout.fillWidth: true; color: st.pal.sub; font.pixelSize: 11; wrapMode: Text.WordWrap
            text: "Saved in ~/.config/split-gui/ui.json. Defaults apply only to newly added games and never alter existing saves."
        }
        Controls.TabBar {
            Layout.fillWidth: true; currentIndex: st.tabIdx; onCurrentIndexChanged: st.tabIdx = currentIndex
            Controls.TabButton { text: "New Game Defaults" }
            Controls.TabButton { text: "App, Theme & Hotkeys" }
            Controls.TabButton { text: "Global Env" }
        }
        Rectangle {
            Layout.fillWidth: true; Layout.fillHeight: true; radius: 8
            color: st.pal.side; border.width: 1; border.color: st.pal.border; clip: true
            StackLayout {
                anchors.fill: parent; currentIndex: st.tabIdx

                Controls.ScrollView {
                    contentWidth: availableWidth; clip: true
                    GridLayout {
                        width: parent.width - 32; x: 16; y: 14; columns: 2; columnSpacing: 14; rowSpacing: 8
                        Controls.Label { text: "Default Profiles:" }
Controls.TextField { id: edProfs; Layout.fillWidth: true }
                        Controls.Label { text: "Default Proton:" }
                        RowLayout { Layout.fillWidth: true; spacing: 6; Controls.ComboBox { id: cbProton; editable: true; Layout.fillWidth: true; model: st.runnersList } Controls.Button { text: "Browse..."; onClicked: { protonDirDlg.currentFolder = st.backend.runnersUrl; protonDirDlg.open() } } Controls.Button { text: "Reset"; onClicked: cbProton.editText = "Proton-GE Latest" } }
                        Controls.Label { text: "Default Players:" }
Controls.SpinBox { id: spPlayers; from: 1; to: 4 }
                        Item {}
Controls.CheckBox { id: cbVert; text: "Split 2P side-by-side (vertical_2p)" }
                        Item {}
Controls.CheckBox { id: cbSingle; text: "Force single-monitor split (single_monitor_split)" }
                        Item {}
Controls.CheckBox { id: cb169; text: "Force 16:9 aspect (force_16_9)" }
                        Controls.Label { text: "Render Res:" }
RowLayout { spacing: 6; Controls.SpinBox { id: spRw; from: 320; to: 7680; editable: true } Controls.Label { text: "x" } Controls.SpinBox { id: spRh; from: 240; to: 4320; editable: true } }
                        Controls.Label { text: "Scaler:" }
Controls.ComboBox { id: cbScaler; model: ["", "fit", "stretch", "fill", "integer"] }
                        Item {}
Controls.CheckBox { id: cbStretchWide; text: "Stretch ultrawide panels (stretch_wide)" }
                        Item {}
Controls.CheckBox { id: cb600p; text: "Render sub-600p windows at 600p (lowres_600p)" }
                        Controls.Label { text: "FPS Limit:" }
Controls.SpinBox { id: spFps; from: 0; to: 360; editable: true }
                        Controls.Label { text: "MangoHud AF:" }
Controls.SpinBox { id: spAf; from: 0; to: 16 }
                        Controls.Label { text: "vkBasalt:" }
Controls.ComboBox { id: cbVkbasalt; model: ["auto", "true", "false"] }
                        Item {}
Controls.CheckBox { id: cbGrab; text: "Grab mouse cursor (grab_cursor)" }
                        Controls.Label { text: "Launch Delay (s):" }
Controls.SpinBox { id: spPause; from: 0; to: 1500; stepSize: 25; textFromValue: (v) => (v / 100.0).toFixed(2); valueFromText: (t) => Math.round((parseFloat(t) || 0) * 100) }
                        Item {}
Controls.CheckBox { id: cbAutoReg; text: "Auto-register shortcuts on split-add" }
                        Controls.Label { text: "3P Layout Mode:" }
Controls.ComboBox { id: cbLayoutMode; model: ["auto", "3x1", "1x3"] }
                        Controls.Label { text: "Divider Gap (px):" }
Controls.SpinBox { id: spDivider; from: 0; to: 16 }
                        Controls.Label { text: "Border Color:" }
Controls.TextField { id: edBcolor; placeholderText: "#000000"; Layout.preferredWidth: 180 }
                        Item {}
Controls.CheckBox { id: cbHidePanels; text: "Auto-hide KDE panels (hide_panels)" }
                        Item {}
Controls.CheckBox { id: cbCpuAff; text: "Split CPU cores per player (cpu_affinity=auto)" }
                        Item {}
Controls.CheckBox { id: cbExitChord; text: "Enable Start+Select exit chord" }
                        Item {}
Controls.CheckBox { id: cbBackdrop; text: "Black backdrop / border curtain (black_backdrop)" }
                        Controls.Label { text: "WM Backend:" }
Controls.ComboBox { id: cbWm; model: ["auto", "kwin", "hyprland", "niri"] }
                        Controls.Label { text: "WOW64:" }
Controls.ComboBox { id: cbWow64; model: ["auto", "true", "false"] }
                        Item {}
Controls.CheckBox { id: cbSony; text: "PROTON_SONY_HIDRAW_XINPUT=1 (sony_xinput)" }
                        Controls.Label { text: "Hidraw:" }
Controls.ComboBox { id: cbHidraw; model: ["auto", "true", "false"] }
                        Controls.Label { text: "Goldberg Mode:" }
Controls.ComboBox { id: cbGbMode; model: ["auto", "dll", "steamclient", "none"] }
                        Controls.Label { text: "Goldberg Win Var:" }
Controls.ComboBox { id: cbGbWin; model: ["experimental", "regular"] }
                        Controls.Label { text: "Goldberg Linux Var:" }
Controls.ComboBox { id: cbGbLin; model: ["regular", "experimental"] }
                        Controls.Label { text: "EOS Mode:" }
Controls.ComboBox { id: cbEos; model: ["auto", "dll", "none"] }
                        Controls.Label { text: "Galaxy Mode:" }
Controls.ComboBox { id: cbGalaxy; model: ["auto", "dll", "none"] }
                        Controls.Label { text: "Virtual LAN (netns):" }
Controls.ComboBox { id: cbNetns; model: ["auto", "true", "false"] }
                        Controls.Label { text: "Net Backend:" }
Controls.ComboBox { id: cbNetBackend; model: ["auto", "netns", "pasta", "none"] }
                        Controls.Label { text: "Disable Overlay:" }
Controls.ComboBox { id: cbOvlMode; model: ["auto", "true", "false"] }
                        Controls.Label { text: "Steam Runtime:" }
Controls.ComboBox { id: cbSrt; model: ["auto", "none", "scout", "soldier", "sniper", "4"] }
                        Item {}
Controls.CheckBox { id: cbIsoTmp; text: "Isolate /tmp (isolate_tmp)" }
                        Item {}
Controls.CheckBox { id: cbIsoDbus; text: "Isolate D-Bus (isolate_dbus)" }
                        Item {}
Controls.CheckBox { id: cbExpWl; text: "Expose Wayland (expose_wayland)" }
                        Item {}
Controls.CheckBox { id: cbIsoDev; text: "Minimal /dev (isolate_dev)" }
                    }
                }

                Controls.ScrollView {
                    contentWidth: availableWidth; clip: true
                    GridLayout {
                        width: parent.width - 32; x: 16; y: 14; columns: 2; columnSpacing: 14; rowSpacing: 9
                        Controls.Label { text: "Window Size:" }
                        RowLayout { spacing: 6; Controls.SpinBox { id: spWinW; from: 1020; to: 7680; editable: true } Controls.Label { text: "x" } Controls.SpinBox { id: spWinH; from: 660; to: 4320; editable: true } }
                        Controls.Label { text: "UI Theme:" }
Controls.ComboBox { id: cbTheme; model: ["system", "midnight", "graphite", "emerald"] }
                        Controls.Label { text: "Recipe Index URL:" }
Controls.TextField { id: edRecipeUrl; Layout.fillWidth: true; placeholderText: "Optional https://.../index.json" }
                        Controls.Label { text: "Emergency Stop Key:" }
                        RowLayout {
                            Layout.fillWidth: true; spacing: 6
                            Controls.TextField { id: edEmerg; Layout.fillWidth: true; placeholderText: "Meta+Shift+Escape" }
                            Controls.Button { text: "Update split-stop.desktop"; onClicked: { const e = st.backend.applyEmergencyShortcut(edEmerg.text); if (e) st.showMsg("Error", e); else st.showMsg("Updated", "split-stop.desktop updated atomically. Reload KDE shortcuts to apply.") } }
                        }
                        Item {}
Controls.CheckBox { id: cbHideLaunch; text: "Hide to tray on launch" }
                        Item {}
Controls.CheckBox { id: cbTrayClose; text: "Minimize to tray on close" }
                        Item {}
Controls.CheckBox { id: cbLogOpen; text: "Open log drawer on startup" }
                        Item {}
Controls.CheckBox { id: cbPadNav; text: "Enable gamepad UI navigation" }
                        Item {}
Controls.CheckBox { id: cbDefGs; text: "Check 'Use gamescope' by default" }
                        Item {}
Controls.CheckBox { id: cbWarnUnsaved; text: "Warn on unsaved edits when switching pages" }
                        Controls.Label { text: "Backups to Keep:" }
Controls.SpinBox { id: spPrune; from: 0; to: 50 }
                        Item {}
Text { color: st.pal.sub; font.pixelSize: 11; text: "In-app hotkeys: Ctrl+L Launch | Ctrl+K Stop | Ctrl+T Swap Screens | Ctrl+R Refresh" }
                    }
                }

                Item {
                    ColumnLayout {
                        anchors.fill: parent; anchors.margins: 12; spacing: 8
                        Text { color: st.pal.sub; font.pixelSize: 11; text: "Default env injected by split-add into newly created games." }
                        RowLayout { Controls.Button { text: "Add Row"; onClicked: gEnvModel.append({ envKey: "", envVal: "" }) } Controls.Button { text: "Remove Selected"; onClicked: { if (gEnvView.currentIndex >= 0) gEnvModel.remove(gEnvView.currentIndex) } } Item { Layout.fillWidth: true } }
                        ListView {
                            id: gEnvView; Layout.fillWidth: true; Layout.fillHeight: true; clip: true; spacing: 6; model: gEnvModel
                            delegate: RowLayout {
                                id: envRow
                                required property int index; required property string envKey; required property string envVal
                                width: ListView.view.width; spacing: 8
                                Controls.TextField { Layout.preferredWidth: 240; text: envRow.envKey; placeholderText: "KEY"; onTextEdited: gEnvModel.setProperty(envRow.index, "envKey", text); onActiveFocusChanged: { if (activeFocus) gEnvView.currentIndex = envRow.index } }
                                Controls.TextField { Layout.fillWidth: true; text: envRow.envVal; placeholderText: "VALUE"; onTextEdited: gEnvModel.setProperty(envRow.index, "envVal", text); onActiveFocusChanged: { if (activeFocus) gEnvView.currentIndex = envRow.index } }
                            }
                        }
                    }
                }
            }
        }
    }

    Dialogs.FolderDialog { id: protonDirDlg; onAccepted: cbProton.editText = st.backend.urlToPath(selectedFolder.toString()) }
    Controls.Dialog { id: factoryDlg; title: "Factory Defaults"; modal: true; anchors.centerIn: parent; standardButtons: Controls.Dialog.Yes | Controls.Dialog.No; onAccepted: st.loadFromJson(st.backend.factoryUiCfgJson()); Controls.Label { text: "Load default values into form?" } }
    Controls.Dialog { id: infoDlg; title: st.msgTitle; modal: true; anchors.centerIn: parent; width: 420; standardButtons: Controls.Dialog.Ok; Controls.Label { text: st.msgBody; wrapMode: Text.WordWrap; width: parent.width } }
}
