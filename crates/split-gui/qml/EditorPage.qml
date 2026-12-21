import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import io.splitgames.ui

Item {
    id: ed
    required property var backend
    required property var pal
    required property var rootWin

    property string slug: ""
    property var rawObj: ({})
    property bool jsonDirty: false
    property bool loading: false
    property string loadedSnap: ""
    property string msgTitle: ""
    property string msgBody: ""
    property string pickTarget: ""
    property int tabIdx: 0

    required property GameListModel gameModel
    readonly property var runnersList: {
        try { const a = JSON.parse(backend.runnersJson || "[]"); return Array.isArray(a) ? a : [] }
        catch (e) { return [] }
    }
    readonly property var sinksList: {
        try { const a = JSON.parse(backend.audioSinksJson || "[]"); return Array.isArray(a) ? a : [] }
        catch (e) { return [] }
    }
    readonly property var kbmList: {
        try { const a = JSON.parse(backend.kbmDevicesJson || "[]"); return Array.isArray(a) ? a : [] }
        catch (e) { return [] }
    }
    readonly property bool isRunning: {
        void ed.gameModel.count
        return ed.gameModel.isRunningSlug(slug)
    }

    function showMsg(t, b) { msgTitle = t; msgBody = b; infoDialog.open() }
    function setCombo(cb, val, fb) {
        const idx = cb.find(val)
        cb.currentIndex = idx >= 0 ? idx : Math.max(0, cb.find(fb))
    }

    function loadGame(targetSlug) {
        if (!targetSlug) return
        let d = {}
        try { d = JSON.parse(backend.loadGameJson(targetSlug) || "{}") } catch (e) { showMsg("JSON Error", String(e)); return }
        if (!d || typeof d !== "object" || Array.isArray(d)) { showMsg("JSON Error", "Root JSON must be an object."); return }
        loading = true
        slug = targetSlug
        rawObj = d
        const gIdx = ed.gameModel.indexOfSlug(targetSlug)
        if (gIdx >= 0) gameCombo.currentIndex = gIdx
        edName.text = String(d.name !== undefined ? d.name : targetSlug)
        spPlayers.value = Math.min(4, Math.max(1, parseInt(d.players ?? 2) || 2))
        cbVert.checked = d.vertical_2p !== undefined ? !!d.vertical_2p : true
        cbSingle.checked = !!d.single_monitor_split
        cb169.checked = !!d.force_16_9
        spRw.value = Math.min(7680, Math.max(320, parseInt(d.render_w ?? 1280) || 1280))
        spRh.value = Math.min(4320, Math.max(240, parseInt(d.render_h ?? 720) || 720))
        setCombo(cbScaler, String(d.scaler || ""), "")
        cbStretchWide.checked = !!d.stretch_wide
        cb600p.checked = !!d.lowres_600p
        spFps.value = Math.min(360, Math.max(0, parseInt(d.fps_limit ?? 60) || 0))
        spAf.value = Math.min(16, Math.max(0, parseInt(d.mangohud_af ?? 16) || 0))
        cbVkbasalt.checked = d.vkbasalt !== undefined ? !!d.vkbasalt : true
        cbGrab.checked = !!d.grab_cursor
        spPause.value = Math.min(1500, Math.max(0, Math.round((Number(d.pause_between_starts ?? 1.0) || 0) * 100)))
        setCombo(cbLayoutMode, String(d.layout_mode || "auto").toLowerCase(), "auto")
        spDivider.value = Math.min(16, Math.max(0, parseInt(d.divider_px ?? 0) || 0))
        edBcolor.text = String(d.border_color || "")
        edPmons.text = Array.isArray(d.player_monitors) ? d.player_monitors.join(", ") : ""
        cbHidePanels.checked = !!d.hide_panels
        cbCpuAff.checked = String(d.cpu_affinity || "") === "auto"
        spNice.value = Math.min(19, Math.max(0, parseInt(d.nice ?? 0) || 0))
        cbExitChord.checked = d.exit_chord !== undefined ? !!d.exit_chord : true
        spChordSec.value = Math.min(1000, Math.max(80, Math.round((Number(d.exit_chord_sec ?? 2.0) || 2.0) * 100)))
        edAudio.text = Array.isArray(d.audio_sinks) ? d.audio_sinks.join(", ") : ""
        cbAudioMaster.editText = String(d.audio_master || "")

        cbNative.checked = !!d.native
        setCombo(cbArch, String(d.arch || "x64"), "x64")
        cbProton.editText = String(d.proton || "")
        edSeed.text = String(d.seed_prefix || "")
        cbWow64.checked = d.wow64 !== undefined ? !!d.wow64 : true
        cbSony.checked = d.sony_xinput !== undefined ? !!d.sony_xinput : true
        setCombo(cbHidraw, d.hidraw === true ? "true" : (d.hidraw === false ? "false" : "auto"), "auto")
        cbAllowSteamIn.checked = !!d.allow_steam_input
        edAppid.text = (d.steam_appid === null || d.steam_appid === undefined) ? "" : String(d.steam_appid)
        setCombo(cbGbMode, String(d.goldberg_mode || "none"), "none")
        setCombo(cbGbVar, String(d.goldberg_variant || "experimental"), "experimental")
        edGbWin.text = String(d.goldberg_win_dir || "")
        edGbLin.text = String(d.goldberg_linux_dir || "")
        edGseApp.text = String(d.gse_app_path || "")
        cbCcStub.checked = !!d.coldclient_overlay_stub
        setCombo(cbEos, String(d.eos_mode || "none"), "none")
        setCombo(cbGalaxy, String(d.galaxy_mode || "none"), "none")
        setCombo(cbSrt, String(d.steam_runtime || "auto").toLowerCase(), "auto")
        edUmu.text = String(d.umu_gameid || "")
        edVerb.text = String(d.proton_verb || "")
        edArgs.text = String(d.args || "")

        cbNetns.checked = !!d.netns
        setCombo(cbNetBackend, String(d.net_backend || "auto").toLowerCase(), "auto")
        setCombo(cbWm, String(d.wm_backend || "auto").toLowerCase(), "auto")
        cbBackdrop.checked = !!d.black_backdrop
        spWaitWin.value = Math.min(60, Math.max(0, parseInt(d.wait_for_window_sec ?? 0) || 0))
        edGptokeyb.text = String(d.gptokeyb_profile || "")
        cbIsoTmp.checked = !!d.isolate_tmp
        cbIsoDbus.checked = !!d.isolate_dbus
        cbExpWl.checked = !!d.expose_wayland
        cbIsoDev.checked = !!d.isolate_dev
        cbNoOvl.checked = !!d.no_overlay
        cbRwRoot.checked = !!d.rw_gameroot
        cbHooks.checked = !!d.allow_handler_hooks
        cbNoReg.checked = !!d.no_register
        edProfs.text = Array.isArray(d.profiles) ? d.profiles.join(", ") : "Player1, Player2, Player3, Player4"
        edPads.text = Array.isArray(d.pads) ? d.pads.join(", ") : (typeof d.pads === "string" ? d.pads : "")
        edExe.text = String(d.exe || "")
        edRoot.text = String(d.gameroot || "")
        edRo.text = Array.isArray(d.host_ro_binds) ? d.host_ro_binds.join("\n") : ""
        edRw.text = Array.isArray(d.host_binds) ? d.host_binds.join("\n") : ""

        const pk = Array.isArray(d.player_kbd_events) ? d.player_kbd_events : []
        const pm = Array.isArray(d.player_mouse_events) ? d.player_mouse_events : []
        edKbd0.text = (pk[0] || []).join(", "); edMouse0.text = (pm[0] || []).join(", ")
        edKbd1.text = (pk[1] || []).join(", "); edMouse1.text = (pm[1] || []).join(", ")
        edKbd2.text = (pk[2] || []).join(", "); edMouse2.text = (pm[2] || []).join(", ")
        edKbd3.text = (pk[3] || []).join(", "); edMouse3.text = (pm[3] || []).join(", ")
        edKbdLegacy.text = Array.isArray(d.kbd_events) ? d.kbd_events.join(", ") : ""
        edMouseLegacy.text = Array.isArray(d.mouse_events) ? d.mouse_events.join(", ") : ""

        envModel.clear()
        if (d.env && typeof d.env === "object") {
            const keys = Object.keys(d.env)
            for (let i = 0; i < keys.length; i++) envModel.append({ envKey: keys[i], envVal: String(d.env[keys[i]] ?? "") })
        }
        jsonEdit.text = JSON.stringify(d, null, 2)
        jsonDirty = false
        loading = false
        loadedSnap = JSON.stringify(collectDict(false))
        loadEmuCfg()
    }

    function loadEmuCfg() {
        if (!slug) return
        let d = {}
        try { d = JSON.parse(backend.loadEmuCfgJson(slug) || "{}") } catch (e) { return }
        const eos = d.eos || {}
        if (eos["1"] && eos["1"].EOSEmu) {
            const e1 = eos["1"].EOSEmu
            cbEosDlcs.checked = !!(e1.Ecom && e1.Ecom.UnlockDlcs)
            cbEosVoice.checked = !!(e1.User && e1.User.EnableVoiceChat)
            edEosLang.text = String((e1.User && e1.User.Language) || "")
            edEosAppid.text = String((e1.Application && e1.Application.AppId) || "")
        }
        const ef = [edEpic0, edEpic1, edEpic2, edEpic3], pf = [edPuid0, edPuid1, edPuid2, edPuid3], gf = [edGid0, edGid1, edGid2, edGid3]
        for (let sl = 0; sl < 4; sl++) {
            const eu = (eos[String(sl + 1)] && eos[String(sl + 1)].EOSEmu && eos[String(sl + 1)].EOSEmu.User) || {}
            ef[sl].text = String(eu.EpicId || ""); pf[sl].text = String(eu.ProductUserId || "")
            gf[sl].text = String(((d.galaxy && d.galaxy[String(sl + 1)]) || {}).galaxyid || "")
        }
        const gal1 = (d.galaxy && d.galaxy["1"]) || {}
        edGalLang.text = String(gal1.language || ""); edGalPid.text = String(gal1.productid || ""); cbGalOvl.checked = !!gal1.enable_overlay
        const gb = d.goldberg || {}, mc = (gb.main && gb.main["main::connectivity"]) || {}
        cbGbOffline.checked = String(mc.offline || "0") === "1"
        spGbPort.value = Math.min(65535, Math.max(1024, parseInt(mc.listen_port || 47584) || 47584))
        cbGbUnlock.checked = String((gb.app && gb.app["app::dlcs"] && gb.app["app::dlcs"].unlock_all) || "0") === "1"
        edGbLang.text = String((gb.user && gb.user["user::general"] && gb.user["user::general"].language) || "")
    }

    function applyEmuCfg() {
        if (!slug) return
        const payload = {
            eos_mode: cbEos.currentText, eos_dlcs: cbEosDlcs.checked, eos_voice: cbEosVoice.checked,
            eos_lang: edEosLang.text.trim(), eos_appid: edEosAppid.text.trim(),
            galaxy_mode: cbGalaxy.currentText, gal_lang: edGalLang.text.trim(), gal_pid: edGalPid.text.trim(), gal_ovl: cbGalOvl.checked,
            gb_mode: cbGbMode.currentText, gb_unlock: cbGbUnlock.checked, gb_offline: cbGbOffline.checked,
            gb_port: spGbPort.value, gb_lang: edGbLang.text.trim(),
            slots: [
                { epic: edEpic0.text.trim(), puid: edPuid0.text.trim(), gid: edGid0.text.trim() },
                { epic: edEpic1.text.trim(), puid: edPuid1.text.trim(), gid: edGid1.text.trim() },
                { epic: edEpic2.text.trim(), puid: edPuid2.text.trim(), gid: edGid2.text.trim() },
                { epic: edEpic3.text.trim(), puid: edPuid3.text.trim(), gid: edGid3.text.trim() }
            ]
        }
        const err = backend.applyEmuCfg(slug, JSON.stringify(payload))
        if (err && err.length > 0) showMsg("Error", err)
        else showMsg("Applied", "Overlay settings updated.")
    }

    function parseInts(raw, minVal, label, validate) {
        const toks = raw.split(",").map(s => s.trim()).filter(Boolean), out = []
        for (let i = 0; i < toks.length; i++) {
            if (!/^-?[0-9]+$/.test(toks[i])) { if (validate) showMsg("Invalid Value", label + ": invalid int '" + toks[i] + "'."); return null }
            const v = parseInt(toks[i], 10)
            if (v < minVal) { if (validate) showMsg("Invalid Value", label + ": must be >= " + minVal + "."); return null }
            out.push(v)
        }
        return out
    }

    function collectDict(validate) {
        const d = JSON.parse(JSON.stringify(rawObj || {}))
        const opt = (k, val, em) => {
            const isE = Array.isArray(val) ? val.length === 0 : (val === em || val === "" || val === null || val === undefined)
            if (!isE) d[k] = val; else delete d[k]
        }
        d.name = edName.text.trim() || slug; d.players = spPlayers.value; d.vertical_2p = cbVert.checked
        d.single_monitor_split = cbSingle.checked; d.force_16_9 = cb169.checked; d.render_w = spRw.value; d.render_h = spRh.value
        d.stretch_wide = cbStretchWide.checked; d.lowres_600p = cb600p.checked; d.fps_limit = spFps.value; d.mangohud_af = spAf.value
        d.vkbasalt = cbVkbasalt.checked; d.grab_cursor = cbGrab.checked; d.pause_between_starts = spPause.value / 100.0
        d.native = cbNative.checked; d.arch = cbArch.currentText || "x64"; d.proton = cbProton.editText.trim(); d.seed_prefix = edSeed.text.trim()
        d.wow64 = cbWow64.checked; d.sony_xinput = cbSony.checked; d.goldberg_mode = cbGbMode.currentText; d.goldberg_variant = cbGbVar.currentText
        d.eos_mode = cbEos.currentText; d.steam_runtime = cbSrt.currentText; d.args = edArgs.text.trim(); d.netns = cbNetns.checked
        d.isolate_tmp = cbIsoTmp.checked; d.isolate_dbus = cbIsoDbus.checked; d.expose_wayland = cbExpWl.checked
        d.isolate_dev = cbIsoDev.checked; d.no_overlay = cbNoOvl.checked; d.exe = edExe.text.trim(); d.gameroot = edRoot.text.trim()

        const pmons = parseInts(edPmons.text, 0, "player_monitors", validate); if (pmons === null) return null
        const pads = parseInts(edPads.text, -1, "pads", validate); if (pads === null) return null
        opt("scaler", cbScaler.currentText, ""); opt("layout_mode", cbLayoutMode.currentText, "auto"); opt("divider_px", spDivider.value, 0)
        opt("border_color", edBcolor.text.trim(), ""); opt("player_monitors", pmons, []); opt("hide_panels", cbHidePanels.checked, false)
        opt("cpu_affinity", cbCpuAff.checked ? "auto" : "", ""); opt("nice", spNice.value, 0)
        opt("exit_chord_sec", Math.abs(spChordSec.value - 200) >= 1 ? (spChordSec.value / 100.0) : null, null)
        opt("audio_sinks", edAudio.text.split(",").map(s => s.trim()).filter(Boolean), [])
        opt("audio_master", cbAudioMaster.editText.trim(), ""); opt("allow_steam_input", cbAllowSteamIn.checked, false)
        opt("goldberg_win_dir", edGbWin.text.trim(), ""); opt("goldberg_linux_dir", edGbLin.text.trim(), "")
        opt("gse_app_path", edGseApp.text.trim(), ""); opt("coldclient_overlay_stub", cbCcStub.checked, false)
        opt("galaxy_mode", cbGalaxy.currentText, "none"); opt("umu_gameid", edUmu.text.trim(), ""); opt("proton_verb", edVerb.text.trim(), "")
        opt("net_backend", cbNetBackend.currentText, "auto"); opt("wm_backend", cbWm.currentText, "auto"); opt("black_backdrop", cbBackdrop.checked, false)
        opt("wait_for_window_sec", spWaitWin.value, 0); opt("gptokeyb_profile", edGptokeyb.text.trim(), "")
        opt("rw_gameroot", cbRwRoot.checked, false); opt("allow_handler_hooks", cbHooks.checked, false); opt("no_register", cbNoReg.checked, false)
        opt("pads", pads, []); opt("host_ro_binds", edRo.text.split("\n").map(s => s.trim()).filter(Boolean), [])
        opt("host_binds", edRw.text.split("\n").map(s => s.trim()).filter(Boolean), [])
        if (!cbExitChord.checked) d.exit_chord = false; else delete d.exit_chord
        if (cbHidraw.currentText === "true") d.hidraw = true; else if (cbHidraw.currentText === "false") d.hidraw = false; else delete d.hidraw
        const ap = edAppid.text.trim()
        if (ap && !/^[0-9]+$/.test(ap)) { if (validate) { showMsg("Error", "Steam AppID must be numeric."); return null } d.steam_appid = ap }
        else d.steam_appid = ap ? parseInt(ap, 10) : null
        const profs = edProfs.text.split(",").map(s => s.trim()).filter(Boolean)
        if (profs.length > 0) d.profiles = profs; else delete d.profiles
        const bMat = (rows) => {
            const mat = []; let last = -1
            for (let i = 0; i < 4; i++) { const t = rows[i].split(",").map(s => s.trim()).filter(Boolean); mat.push(t); if (t.length > 0) last = i }
            return last >= 0 ? mat.slice(0, last + 1) : null
        }
        const pkm = bMat([edKbd0.text, edKbd1.text, edKbd2.text, edKbd3.text]); if (pkm) d.player_kbd_events = pkm; else delete d.player_kbd_events
        const pmm = bMat([edMouse0.text, edMouse1.text, edMouse2.text, edMouse3.text]); if (pmm) d.player_mouse_events = pmm; else delete d.player_mouse_events
        opt("kbd_events", edKbdLegacy.text.split(",").map(s => s.trim()).filter(Boolean), [])
        opt("mouse_events", edMouseLegacy.text.split(",").map(s => s.trim()).filter(Boolean), [])
        const eo = {}
        for (let r = 0; r < envModel.count; r++) { const it = envModel.get(r); const k = String(it.envKey || "").trim(); if (k) eo[k] = String(it.envVal || "") }
        d.env = eo
        return d
    }

    function hasUnsavedChanges() {
        if (!slug) return false
        if (jsonDirty) return true
        const cur = collectDict(false)
        return cur ? JSON.stringify(cur) !== loadedSnap : false
    }

    function saveCurrent() {
        if (!slug) return
        let payload = ""
        if (tabIdx === 6 && jsonDirty) payload = jsonEdit.text
        else { const d = collectDict(true); if (!d) return; payload = JSON.stringify(d) }
        let res = {}
        try { res = JSON.parse(backend.saveGameJson(slug, payload) || "{}") } catch (e) { showMsg("Save Error", String(e)); return }
        if (res.err) { showMsg("Save Error", res.err); return }
        loadGame(slug)
        if (res.need_add) showMsg("Extra Step", "Run split-add " + slug + " to update overlay DLLs.")
    }

    function openPicker(kind, isDir, startUrl) {
        pickTarget = kind
        if (isDir) { dirDlg.currentFolder = startUrl || backend.homeUrl; dirDlg.open() }
        else { fileDlg.currentFolder = startUrl || backend.homeUrl; fileDlg.open() }
    }

    function applyScanResult(rawJson) {
        let res = {}
        try { res = JSON.parse(rawJson || "{}") } catch (e) { showMsg("Scan Error", String(e)); return }
        if (!res.ok || !res.profile || !res.profile.draft) {
            showMsg("Scan Failed", String(res.error || "Unknown scanner error."))
            return
        }
        const draft = res.profile.draft
        const signals = Array.isArray(res.profile.signals) ? res.profile.signals : []
        const warnings = Array.isArray(res.profile.warnings) ? res.profile.warnings : []
        const valWarnings = Array.isArray(res.validation_warnings) ? res.validation_warnings : []
        const backends = Array.isArray(draft.backends) ? draft.backends : []

        if (draft.name) edName.text = String(draft.name)
        if (draft.executable) {
            const rel = backend.exeRelativeToRoot(backend.pathToUrl(String(draft.executable)), edRoot.text)
            try {
                const rr = JSON.parse(rel || "{}")
                if (!rr.err && rr.root && rr.exe) { edRoot.text = rr.root; edExe.text = rr.exe }
                else edExe.text = String(draft.executable)
            } catch (e) { edExe.text = String(draft.executable) }
        }
        if (draft.arch === "x64" || draft.arch === "x86") ed.setCombo(cbArch, draft.arch, "x64")
        cbNative.checked = (draft.engine === "native_linux")

        const backendKinds = []
        for (let i = 0; i < backends.length; i++) {
            const k = backends[i] && backends[i].kind ? String(backends[i].kind) : ""
            if (k && backendKinds.indexOf(k) < 0) backendKinds.push(k)
        }
        if (backendKinds.indexOf("steam_lan") >= 0 && cbGbMode.currentText === "none") ed.setCombo(cbGbMode, "dll", "none")
        if (backendKinds.indexOf("eos_lan") >= 0) ed.setCombo(cbEos, "dll", "none")
        if (backendKinds.indexOf("galaxy_lan") >= 0) ed.setCombo(cbGalaxy, "dll", "none")

        let summary = "Engine: " + String(draft.engine || "unknown")
            + "\nArch: " + String(draft.arch || "unknown")
            + "\nExecutable: " + edExe.text
            + "\nBackends: " + (backendKinds.length > 0 ? backendKinds.join(", ") : "none")
            + "\nSignals: " + signals.length
            + "\n\nReview changes and click Save to persist."
        const allWarns = warnings.concat(valWarnings)
        if (allWarns.length > 0) summary += "\n\nWarnings:\n- " + allWarns.join("\n- ")
        showMsg("Folder Scan Complete", summary)
    }

    function runSlugAct(label, tool, extraArgs) {
        if (!slug) return
        const args = (tool === "split-stream") ? [tool, extraArgs[0], slug, extraArgs[1]] : [tool, slug].concat(extraArgs)
        rootWin.openGuiLog(); backend.runToolAction(label + ": " + slug, args)
    }

    ListModel { id: envModel }

    ColumnLayout {
        anchors.fill: parent; anchors.margins: 16; spacing: 10
        RowLayout {
            Layout.fillWidth: true; spacing: 8
            Text { text: "Game Settings:"; color: "#f2f4fa"; font.pixelSize: 17; font.bold: true }
            Controls.ComboBox {
                id: gameCombo; Layout.preferredWidth: 260
                model: ed.gameModel; textRole: "displayLabel"
                onActivated: (idx) => { const sg = ed.gameModel.slugAt(idx); if (sg && sg !== ed.slug) ed.loadGame(sg) }
            }
            Item { Layout.fillWidth: true }
            Controls.Button { text: "Scan Folder"; enabled: ed.slug.length > 0; onClicked: { scanDirDlg.currentFolder = edRoot.text ? backend.pathToUrl(edRoot.text) : backend.homeUrl; scanDirDlg.open() } }
            Controls.Button { text: "Reload"; onClicked: ed.loadGame(ed.slug) }
            Controls.Button {
                text: "Actions ▾"; onClicked: actionsMenu.open()
                Controls.Menu {
                    id: actionsMenu; y: parent.height
                    Controls.MenuItem { text: "Refresh Shortcut (split-register)"; onTriggered: ed.runSlugAct("split-register", "split-register", []) }
                    Controls.MenuItem { text: "Refresh Shortcut (--no-desktop)"; onTriggered: ed.runSlugAct("split-register", "split-register", ["--no-desktop"]) }
                    Controls.MenuItem { text: "Add Steam Shortcut"; onTriggered: ed.runSlugAct("split-steam-shortcut", "split-steam-shortcut", []) }
                    Controls.MenuItem { text: "Add Steam Shortcut (--force)"; onTriggered: ed.runSlugAct("split-steam-shortcut", "split-steam-shortcut", ["--force"]) }
                    Controls.MenuItem { text: "Upgrade Game"; onTriggered: ed.runSlugAct("split-upgrade", "split-upgrade", ["--no-context"]) }
                    Controls.MenuItem { text: "Upgrade Game (--force)"; onTriggered: ed.runSlugAct("split-upgrade", "split-upgrade", ["--force", "--no-context"]) }
                    Controls.MenuItem { text: "Run Checks (split-update)"; onTriggered: ed.runSlugAct("split-update", "split-update", []) }
                    Controls.MenuItem { text: "Prepare Stream P1"; onTriggered: ed.runSlugAct("split-stream", "split-stream", ["--prepare", "1"]) }
                    Controls.MenuSeparator {}
                    Controls.MenuItem { text: "Export Portable Recipe ZIP..."; onTriggered: { if (ed.slug) { exportRecipeDlg.currentFolder = backend.homeUrl; exportRecipeDlg.open() } } }
                }
            }
            Controls.Button { text: "Save"; highlighted: true; enabled: ed.slug.length > 0; onClicked: ed.saveCurrent() }
        }

        Rectangle {
            visible: ed.isRunning; Layout.fillWidth: true; Layout.preferredHeight: 28; radius: 10
            color: "#382c12"; border.width: 1; border.color: "#594419"
            Text { anchors.centerIn: parent; text: "Warning: Game is running. Changes apply next launch."; color: "#fbbf24"; font.pixelSize: 11; font.bold: true }
        }

        Controls.TabBar {
            Layout.fillWidth: true; currentIndex: ed.tabIdx; onCurrentIndexChanged: ed.tabIdx = currentIndex
            Controls.TabButton { text: "Display & Perf" }
            Controls.TabButton { text: "Runner & Emu" }
            Controls.TabButton { text: "Isolation & Paths" }
            Controls.TabButton { text: "Input (KBM)" }
            Controls.TabButton { text: "Identity & DLC" }
            Controls.TabButton { text: "Env" }
            Controls.TabButton { text: "Raw JSON" }
        }

        Rectangle {
            Layout.fillWidth: true; Layout.fillHeight: true; radius: 8
            color: pal.side; border.width: 1; border.color: pal.border; clip: true

            StackLayout {
                anchors.fill: parent; currentIndex: ed.tabIdx

                // 0: Display & Perf
                Controls.ScrollView {
                    contentWidth: availableWidth; clip: true
                    GridLayout {
                        width: parent.width - 32; x: 16; y: 14; columns: 2; columnSpacing: 14; rowSpacing: 8
                        Controls.Label { text: "Game Name:" }
Controls.TextField { id: edName; Layout.fillWidth: true }
                        Controls.Label { text: "Default Players:" }
Controls.SpinBox { id: spPlayers; from: 1; to: 4 }
                        Item {}
Controls.CheckBox { id: cbVert; text: "Split 2P side-by-side (vertical_2p)" }
                        Item {}
Controls.CheckBox { id: cbSingle; text: "Force single-monitor split (single_monitor_split)" }
                        Item {}
Controls.CheckBox { id: cb169; text: "Force 16:9 aspect (force_16_9)" }
                        Controls.Label { text: "Render Resolution:" }
RowLayout { spacing: 6; Controls.SpinBox { id: spRw; from: 320; to: 7680; editable: true } Controls.Label { text: "x" } Controls.SpinBox { id: spRh; from: 240; to: 4320; editable: true } }
                        Controls.Label { text: "Gamescope Scaler:" }
Controls.ComboBox { id: cbScaler; model: ["", "fit", "stretch", "fill", "integer"] }
                        Item {}
Controls.CheckBox { id: cbStretchWide; text: "Stretch ultrawide panels (stretch_wide)" }
                        Item {}
Controls.CheckBox { id: cb600p; text: "Render sub-540p windows at 600p (lowres_600p)" }
                        Controls.Label { text: "FPS Limit (0=off):" }
Controls.SpinBox { id: spFps; from: 0; to: 360; editable: true }
                        Controls.Label { text: "MangoHud AF:" }
Controls.SpinBox { id: spAf; from: 0; to: 16 }
                        Item {}
Controls.CheckBox { id: cbVkbasalt; text: "Enable vkBasalt (vkbasalt)" }
                        Item {}
Controls.CheckBox { id: cbGrab; text: "Grab mouse cursor (grab_cursor)" }
                        Controls.Label { text: "Launch Delay (s):" }
Controls.SpinBox { id: spPause; from: 0; to: 1500; stepSize: 25; textFromValue: (v) => (v / 100.0).toFixed(2); valueFromText: (t) => Math.round((parseFloat(t) || 0) * 100) }
                        Controls.Label { text: "3P Layout Mode:" }
Controls.ComboBox { id: cbLayoutMode; model: ["auto", "3x1", "1x3"] }
                        Controls.Label { text: "Divider Gap (px):" }
Controls.SpinBox { id: spDivider; from: 0; to: 16 }
                        Controls.Label { text: "Border Color:" }
Controls.TextField { id: edBcolor; placeholderText: "#000000"; Layout.preferredWidth: 180 }
                        Controls.Label { text: "Player Monitors:" }
Controls.TextField { id: edPmons; placeholderText: "e.g. 0, 1"; Layout.fillWidth: true }
                        Controls.Label { text: "Per-Player Audio:" }
                        RowLayout {
                            Layout.fillWidth: true; spacing: 5
                            Controls.TextField { id: edAudio; Layout.fillWidth: true; placeholderText: "left, right or null, null" }
                            Controls.Button { text: "L/R"; onClicked: edAudio.text = "left, right" }
                            Controls.Button { text: "null x2"; onClicked: edAudio.text = "null, null" }
                            Controls.Button { text: "Append"; onClicked: { const s = cbAudioMaster.editText.trim(); if (s) { const a = edAudio.text.split(",").map(x => x.trim()).filter(Boolean); a.push(s); edAudio.text = a.join(", ") } } }
                        }
                        Controls.Label { text: "Audio Master Sink:" }
                        RowLayout { Layout.fillWidth: true; spacing: 5; Controls.ComboBox { id: cbAudioMaster; editable: true; Layout.fillWidth: true; model: [""].concat(ed.sinksList.map(x => x.name)) } Controls.Button { text: "Refresh"; onClicked: backend.refreshEditorAux() } }
                        Item {}
Controls.CheckBox { id: cbHidePanels; text: "Auto-hide KDE panels (hide_panels)" }
                        Item {}
Controls.CheckBox { id: cbCpuAff; text: "Split CPU cores evenly (cpu_affinity=auto)" }
                        Controls.Label { text: "Process Nice:" }
Controls.SpinBox { id: spNice; from: 0; to: 19 }
                        Item {}
Controls.CheckBox { id: cbExitChord; text: "Hold Start+Select to stop game (exit_chord)" }
                        Controls.Label { text: "Exit Chord Hold (s):" }
Controls.SpinBox { id: spChordSec; from: 80; to: 1000; stepSize: 20; textFromValue: (v) => (v / 100.0).toFixed(2); valueFromText: (t) => Math.round((parseFloat(t) || 2.0) * 100) }
                    }
                }

                // 1: Runner & Emu
                Controls.ScrollView {
                    contentWidth: availableWidth; clip: true
                    GridLayout {
                        width: parent.width - 32; x: 16; y: 14; columns: 2; columnSpacing: 14; rowSpacing: 8
                        Item {}
Controls.CheckBox { id: cbNative; text: "Native Linux game (native)" }
                        Controls.Label { text: "Architecture:" }
Controls.ComboBox { id: cbArch; model: ["x64", "x86", "ARM64"] }
                        Controls.Label { text: "Proton Version:" }
RowLayout { Layout.fillWidth: true; spacing: 6; Controls.ComboBox { id: cbProton; editable: true; Layout.fillWidth: true; model: ed.runnersList } Controls.Button { text: "Browse..."; onClicked: ed.openPicker("proton", true, backend.runnersUrl) } }
                        Controls.Label { text: "Seed Prefix:" }
PathField { id: edSeed; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("seed", true, backend.homeUrl) }
                        Item {}
Controls.CheckBox { id: cbWow64; text: "PROTON_USE_WOW64=1 (wow64)" }
                        Item {}
Controls.CheckBox { id: cbSony; text: "PROTON_SONY_HIDRAW_XINPUT=1 (sony_xinput)" }
                        Controls.Label { text: "Hidraw Mode:" }
Controls.ComboBox { id: cbHidraw; model: ["auto", "true", "false"] }
                        Item {}
Controls.CheckBox { id: cbAllowSteamIn; text: "Allow Steam virtual controllers (allow_steam_input)" }
                        Controls.Label { text: "Steam AppID:" }
Controls.TextField { id: edAppid; placeholderText: "e.g. 934700"; Layout.preferredWidth: 180 }
                        Controls.Label { text: "Goldberg Mode:" }
Controls.ComboBox { id: cbGbMode; model: ["none", "dll", "steamclient"] }
                        Controls.Label { text: "Goldberg Variant:" }
Controls.ComboBox { id: cbGbVar; model: ["experimental", "regular"] }
                        Controls.Label { text: "Goldberg Win Dir:" }
PathField { id: edGbWin; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("gb_win", true, backend.goldbergUrl) }
                        Controls.Label { text: "Goldberg Linux Dir:" }
PathField { id: edGbLin; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("gb_lin", true, backend.goldbergUrl) }
                        Controls.Label { text: "GSE App Path:" }
PathField { id: edGseApp; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("gse_app", true, backend.homeUrl) }
                        Item {}
Controls.CheckBox { id: cbCcStub; text: "ForceInjectGameOverlayRenderer=1 (coldclient_overlay_stub)" }
                        Controls.Label { text: "EOS Mode:" }
Controls.ComboBox { id: cbEos; model: ["none", "dll"] }
                        Controls.Label { text: "GOG Galaxy Mode:" }
Controls.ComboBox { id: cbGalaxy; model: ["none", "dll"] }
                        Controls.Label { text: "Steam Runtime:" }
Controls.ComboBox { id: cbSrt; model: ["auto", "none", "scout", "soldier", "sniper", "4"] }
                        Controls.Label { text: "UMU GameID:" }
Controls.TextField { id: edUmu; Layout.fillWidth: true }
                        Controls.Label { text: "Proton Verb:" }
Controls.TextField { id: edVerb; Layout.fillWidth: true }
                        Controls.Label { text: "Game Args:" }
Controls.TextField { id: edArgs; Layout.fillWidth: true }
                    }
                }

                // 2: Isolation & Paths
                Controls.ScrollView {
                    contentWidth: availableWidth; clip: true
                    GridLayout {
                        width: parent.width - 32; x: 16; y: 14; columns: 2; columnSpacing: 14; rowSpacing: 8
                        Item {}
Controls.CheckBox { id: cbNetns; text: "Virtual LAN isolation (netns)" }
                        Controls.Label { text: "Network Backend:" }
Controls.ComboBox { id: cbNetBackend; model: ["auto", "netns", "pasta", "none"] }
                        Controls.Label { text: "Window Manager:" }
Controls.ComboBox { id: cbWm; model: ["auto", "kwin", "hyprland", "niri"] }
                        Item {}
Controls.CheckBox { id: cbBackdrop; text: "Black backdrop / divider curtain (black_backdrop)" }
                        Controls.Label { text: "Sequential Wait (s):" }
Controls.SpinBox { id: spWaitWin; from: 0; to: 60 }
                        Controls.Label { text: "gptokeyb Profile:" }
PathField { id: edGptokeyb; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("gptokeyb", false, backend.homeUrl) }
                        Item {}
Controls.CheckBox { id: cbIsoTmp; text: "Isolate /tmp (isolate_tmp)" }
                        Item {}
Controls.CheckBox { id: cbIsoDbus; text: "Isolate D-Bus (isolate_dbus)" }
                        Item {}
Controls.CheckBox { id: cbExpWl; text: "Expose Wayland (expose_wayland)" }
                        Item {}
Controls.CheckBox { id: cbIsoDev; text: "Minimal /dev (isolate_dev)" }
                        Item {}
Controls.CheckBox { id: cbNoOvl; text: "Disable fuse-overlayfs (no_overlay)" }
                        Item {}
Controls.CheckBox { id: cbRwRoot; text: "Read-write gameroot when no_overlay=true (rw_gameroot)" }
                        Item {}
Controls.CheckBox { id: cbHooks; text: "Allow handler hooks (allow_handler_hooks)" }
                        Item {}
Controls.CheckBox { id: cbNoReg; text: "Skip shortcut registration (no_register)" }
                        Controls.Label { text: "Profiles:" }
Controls.TextField { id: edProfs; Layout.fillWidth: true }
                        Controls.Label { text: "Default Pads:" }
Controls.TextField { id: edPads; Layout.fillWidth: true }
                        Controls.Label { text: "EXE (relative):" }
PathField { id: edExe; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("exe", false, edRoot.text ? backend.pathToUrl(edRoot.text) : backend.homeUrl) }
                        Controls.Label { text: "Game Root Dir:" }
PathField { id: edRoot; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("root", true, backend.homeUrl) }
                        Controls.Label { text: "Read-Only Binds:" }
Controls.TextArea { id: edRo; Layout.fillWidth: true; Layout.preferredHeight: 68; font.family: "monospace"; background: Rectangle { color: "#0d0f14"; radius: 6; border.width: 1; border.color: pal.border } }
                        Controls.Label { text: "Read-Write Binds:" }
Controls.TextArea { id: edRw; Layout.fillWidth: true; Layout.preferredHeight: 68; font.family: "monospace"; background: Rectangle { color: "#0d0f14"; radius: 6; border.width: 1; border.color: pal.border } }
                    }
                }

                // 3: Input (KBM)
                Item {
                    id: kbmTab; property int selKbmRow: -1
                    ColumnLayout {
                        anchors.fill: parent; anchors.margins: 14; spacing: 8
                        Rectangle {
                            visible: !backend.hasGsEvdev; Layout.fillWidth: true; Layout.preferredHeight: 30; radius: 10
                            color: "#382c12"; border.width: 1; border.color: "#594419"
                            Text { anchors.centerIn: parent; text: "No --evdev gamescope binary found. Place gamescope-kbm in ~/.local/bin/gamescope-kbm."; color: "#fbbf24"; font.pixelSize: 11; font.bold: true }
                        }
                        RowLayout { Layout.fillWidth: true; Controls.Label { text: "Detected Keyboards & Mice:" } Item { Layout.fillWidth: true } Controls.Button { text: "Refresh Devices"; onClicked: backend.refreshEditorAux() } }
                        Rectangle {
                            Layout.fillWidth: true; Layout.preferredHeight: 150; radius: 8; color: pal.bar; border.width: 1; border.color: pal.border; clip: true
                            ListView {
                                anchors.fill: parent; clip: true; model: ed.kbmList
                                delegate: Rectangle {
                                    required property int index; required property var modelData
                                    width: ListView.view.width; height: 28
                                    color: kbmTab.selKbmRow === index ? pal.btn : (index % 2 === 1 ? pal.card : pal.bar)
                                    MouseArea { anchors.fill: parent; onClicked: kbmTab.selKbmRow = index }
                                    RowLayout {
                                        anchors.fill: parent; anchors.leftMargin: 8; anchors.rightMargin: 8; spacing: 8
                                        Text { Layout.preferredWidth: 60; text: modelData.kind; color: pal.txt; font.pixelSize: 12 }
                                        Text { Layout.preferredWidth: 160; text: modelData.event; color: pal.txt; font.pixelSize: 12 }
                                        Text { Layout.fillWidth: true; text: modelData.name; color: pal.txt; font.pixelSize: 12; elide: Text.ElideRight }
                                    }
                                }
                            }
                        }
                        RowLayout {
                            spacing: 6
                            Controls.Label { text: "Target:" }
                            Controls.ComboBox { id: cbKbmSlot; model: ["P1", "P2", "P3", "P4"] }
                            Controls.Button { text: "Assign Kbd"; onClicked: { if (kbmTab.selKbmRow < 0) return; const ev = ed.kbmList[kbmTab.selKbmRow].event; const le = [edKbd0, edKbd1, edKbd2, edKbd3][cbKbmSlot.currentIndex]; const c = le.text.split(",").map(x => x.trim()).filter(Boolean); if (c.indexOf(ev) < 0) c.push(ev); le.text = c.join(", ") } }
                            Controls.Button { text: "Assign Mouse"; onClicked: { if (kbmTab.selKbmRow < 0) return; const ev = ed.kbmList[kbmTab.selKbmRow].event; const le = [edMouse0, edMouse1, edMouse2, edMouse3][cbKbmSlot.currentIndex]; const c = le.text.split(",").map(x => x.trim()).filter(Boolean); if (c.indexOf(ev) < 0) c.push(ev); le.text = c.join(", ") } }
                            Controls.Button { text: "Clear"; onClicked: { const i = cbKbmSlot.currentIndex; [edKbd0, edKbd1, edKbd2, edKbd3][i].text = ""; [edMouse0, edMouse1, edMouse2, edMouse3][i].text = "" } }
                        }
                        GridLayout {
                            Layout.fillWidth: true; columns: 5; columnSpacing: 6; rowSpacing: 6
                            Controls.Label { text: "P1:" }
Controls.Label { text: "Kbd:" }
Controls.TextField { id: edKbd0; Layout.fillWidth: true }
Controls.Label { text: "Mouse:" }
Controls.TextField { id: edMouse0; Layout.fillWidth: true }
                            Controls.Label { text: "P2:" }
Controls.Label { text: "Kbd:" }
Controls.TextField { id: edKbd1; Layout.fillWidth: true }
Controls.Label { text: "Mouse:" }
Controls.TextField { id: edMouse1; Layout.fillWidth: true }
                            Controls.Label { text: "P3:" }
Controls.Label { text: "Kbd:" }
Controls.TextField { id: edKbd2; Layout.fillWidth: true }
Controls.Label { text: "Mouse:" }
Controls.TextField { id: edMouse2; Layout.fillWidth: true }
                            Controls.Label { text: "P4:" }
Controls.Label { text: "Kbd:" }
Controls.TextField { id: edKbd3; Layout.fillWidth: true }
Controls.Label { text: "Mouse:" }
Controls.TextField { id: edMouse3; Layout.fillWidth: true }
                        }
                        RowLayout { Layout.fillWidth: true; spacing: 8; Controls.Label { text: "Legacy kbd_events:" }
Controls.TextField { id: edKbdLegacy; Layout.fillWidth: true } Controls.Label { text: "Legacy mouse_events:" }
Controls.TextField { id: edMouseLegacy; Layout.fillWidth: true } }
                        Item { Layout.fillHeight: true }
                    }
                }

                // 4: Identity & DLC
                Controls.ScrollView {
                    contentWidth: availableWidth; clip: true
                    GridLayout {
                        width: parent.width - 32; x: 16; y: 14; columns: 2; columnSpacing: 14; rowSpacing: 8
                        Item {}
Controls.CheckBox { id: cbEosDlcs; text: "EOS UnlockDlcs" }
                        Item {}
Controls.CheckBox { id: cbEosVoice; text: "EOS EnableVoiceChat" }
                        Controls.Label { text: "EOS Language:" }
Controls.TextField { id: edEosLang; Layout.preferredWidth: 200 }
                        Controls.Label { text: "EOS AppId:" }
Controls.TextField { id: edEosAppid; Layout.fillWidth: true }
                        Item {}
Controls.CheckBox { id: cbGbUnlock; text: "Goldberg unlock_all DLCs" }
                        Item {}
Controls.CheckBox { id: cbGbOffline; text: "Goldberg offline=1" }
                        Controls.Label { text: "Goldberg Port:" }
Controls.SpinBox { id: spGbPort; from: 1024; to: 65535; editable: true }
                        Controls.Label { text: "Goldberg Lang:" }
Controls.TextField { id: edGbLang; Layout.preferredWidth: 200 }
                        Controls.Label { text: "Galaxy Lang:" }
Controls.TextField { id: edGalLang; Layout.preferredWidth: 200 }
                        Controls.Label { text: "Galaxy ProductId:" }
Controls.TextField { id: edGalPid; Layout.preferredWidth: 200 }
                        Item {}
Controls.CheckBox { id: cbGalOvl; text: "Galaxy enable_overlay" }
                        Controls.Label { text: "P1:" }
RowLayout { Layout.fillWidth: true; Controls.TextField { id: edEpic0; Layout.fillWidth: true; placeholderText: "EpicId (32 hex)" } Controls.TextField { id: edPuid0; Layout.fillWidth: true; placeholderText: "PUID (32 hex)" } Controls.TextField { id: edGid0; Layout.fillWidth: true; placeholderText: "GalaxyId" } }
                        Controls.Label { text: "P2:" }
RowLayout { Layout.fillWidth: true; Controls.TextField { id: edEpic1; Layout.fillWidth: true } Controls.TextField { id: edPuid1; Layout.fillWidth: true } Controls.TextField { id: edGid1; Layout.fillWidth: true } }
                        Controls.Label { text: "P3:" }
RowLayout { Layout.fillWidth: true; Controls.TextField { id: edEpic2; Layout.fillWidth: true } Controls.TextField { id: edPuid2; Layout.fillWidth: true } Controls.TextField { id: edGid2; Layout.fillWidth: true } }
                        Controls.Label { text: "P4:" }
RowLayout { Layout.fillWidth: true; Controls.TextField { id: edEpic3; Layout.fillWidth: true } Controls.TextField { id: edPuid3; Layout.fillWidth: true } Controls.TextField { id: edGid3; Layout.fillWidth: true } }
                        Item {}
RowLayout { spacing: 8; Controls.Button { text: "Reload Overlay"; onClicked: ed.loadEmuCfg() } Controls.Button { text: "Apply Identity & DLC"; highlighted: true; onClicked: ed.applyEmuCfg() } }
                    }
                }

                // 5: Env
                Item {
                    ColumnLayout {
                        anchors.fill: parent; anchors.margins: 12; spacing: 8
                        RowLayout { Controls.Button { text: "Add Row"; onClicked: envModel.append({ envKey: "", envVal: "" }) } Controls.Button { text: "Remove Selected"; onClicked: { if (envView.currentIndex >= 0) envModel.remove(envView.currentIndex) } } Item { Layout.fillWidth: true } }
                        ListView {
                            id: envView; Layout.fillWidth: true; Layout.fillHeight: true; clip: true; spacing: 6; model: envModel
                            delegate: RowLayout {
                                required property int index; required property string envKey; required property string envVal
                                width: ListView.view.width; spacing: 8
                                Controls.TextField { Layout.preferredWidth: 240; text: envKey; placeholderText: "KEY"; onTextEdited: envModel.setProperty(index, "envKey", text); onActiveFocusChanged: { if (activeFocus) envView.currentIndex = index } }
                                Controls.TextField { Layout.fillWidth: true; text: envVal; placeholderText: "VALUE"; onTextEdited: envModel.setProperty(index, "envVal", text); onActiveFocusChanged: { if (activeFocus) envView.currentIndex = index } }
                            }
                        }
                    }
                }

                // 6: Raw JSON
                Item {
                    ColumnLayout {
                        anchors.fill: parent; anchors.margins: 12; spacing: 8
                        RowLayout {
                            Controls.Button { text: "Generate JSON from Form"; onClicked: { const d = ed.collectDict(true); if (!d) return; ed.loading = true; jsonEdit.text = JSON.stringify(d, null, 2); ed.loading = false; ed.jsonDirty = false } }
                            Item { Layout.fillWidth: true }
                        }
                        Controls.ScrollView {
                            Layout.fillWidth: true; Layout.fillHeight: true; clip: true
                            Controls.TextArea {
                                id: jsonEdit; font.family: "monospace"; font.pixelSize: 12; color: "#d6dce9"; wrapMode: Controls.TextArea.NoWrap
                                onTextChanged: { if (!ed.loading) ed.jsonDirty = true }
                                background: Rectangle { color: "#0d0f14"; radius: 6; border.width: 1; border.color: pal.border }
                            }
                        }
                    }
                }
            }
        }
    }

    Dialogs.FolderDialog {
        id: dirDlg
        onAccepted: {
            const p = backend.urlToPath(selectedFolder.toString())
            if (ed.pickTarget === "proton") cbProton.editText = p
            else if (ed.pickTarget === "seed") edSeed.text = p
            else if (ed.pickTarget === "gb_win") edGbWin.text = p
            else if (ed.pickTarget === "gb_lin") edGbLin.text = p
            else if (ed.pickTarget === "gse_app") edGseApp.text = p
            else if (ed.pickTarget === "root") edRoot.text = p
        }
    }
    Dialogs.FileDialog {
        id: fileDlg
        onAccepted: {
            const u = selectedFile.toString()
            if (ed.pickTarget === "gptokeyb") edGptokeyb.text = backend.urlToPath(u)
            else if (ed.pickTarget === "exe") {
                const res = JSON.parse(backend.exeRelativeToRoot(u, edRoot.text) || "{}")
                if (res.err) ed.showMsg("Outside Game Root", res.err); else { edRoot.text = res.root; edExe.text = res.exe }
            }
        }
    }
    Dialogs.FolderDialog {
        id: scanDirDlg
        onAccepted: {
            const dirPath = backend.urlToPath(selectedFolder.toString())
            if (!dirPath) return
            edRoot.text = dirPath
            ed.applyScanResult(backend.scanGameDir(dirPath))
        }
    }
    Dialogs.FileDialog {
        id: exportRecipeDlg; fileMode: Dialogs.FileDialog.SaveFile; nameFilters: ["ZIP (*.zip)"]
        onAccepted: { const op = backend.urlToPath(selectedFile.toString()); if (op) { rootWin.openGuiLog(); backend.runToolAction("Export recipe: " + ed.slug, ["split-recipe", "--export", ed.slug, op]) } }
    }
    Controls.Dialog {
        id: infoDialog; title: ed.msgTitle; modal: true; anchors.centerIn: parent; width: 420; standardButtons: Controls.Dialog.Ok
        Controls.Label { text: ed.msgBody; wrapMode: Text.WordWrap; width: parent.width }
    }
}
