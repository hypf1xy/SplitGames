pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic as Basic
import QtQuick.Dialogs as Dialogs
import QtQuick.Layouts
import io.splitgames.ui

Item {
    id: ed
    required property var backend
    required property var pal
    required property var rootWin
    required property GameListModel gameModel

    property string slug: ""
    property var rawObj: ({})
    property bool jsonDirty: false
    property bool loading: false
    property string loadedSnap: ""
    property string msgTitle: ""
    property string msgBody: ""
    property bool msgOfferAdd: false
    property string pickTarget: ""
    property int tabIdx: 0

    RecipeOptionsModel { id: edRecipeOpts }
    TrustCardModel { id: edTrust }
    TrustDiffModel { id: edTrustDiff }
    property bool trustDlgOpen: false

    readonly property bool wideNav: ed.width >= 860
    readonly property var runnersList: { try { const a = JSON.parse(backend.runnersJson || "[]"); return Array.isArray(a) ? a : [] } catch (e) { return [] } }
    readonly property var sinksList: { try { const a = JSON.parse(backend.audioSinksJson || "[]"); return Array.isArray(a) ? a : [] } catch (e) { return [] } }
    readonly property var kbmList: { try { const a = JSON.parse(backend.kbmDevicesJson || "[]"); return Array.isArray(a) ? a : [] } catch (e) { return [] } }
    readonly property bool isRunning: { void ed.gameModel.count; return ed.gameModel.isRunningSlug(slug) }
    readonly property var navItems: [
        { idx: 0, label: I18n.tr("Display & Perf", "Ekran ve Perf") },
        { idx: 1, label: I18n.tr("Runner & Emu", "Runner ve Emu") },
        { idx: 2, label: I18n.tr("Isolation & Paths", "İzolasyon ve Yollar") },
        { idx: 3, label: I18n.tr("Input (KBM)", "Giriş (KBM)") },
        { idx: 4, label: I18n.tr("Identity & DLC", "Kimlik ve DLC") },
        { idx: 5, label: I18n.tr("Environment", "Ortam (Env)") },
        { idx: 6, label: I18n.tr("Raw JSON", "Ham JSON") }
    ]

    function showMsg(t, b, offerAdd) { msgTitle = t; msgBody = b; msgOfferAdd = !!offerAdd; infoDialog.open() }
    function setCombo(cb, val, fb) { const idx = cb.find(val); cb.currentIndex = idx >= 0 ? idx : Math.max(0, cb.find(fb)) }

    function applyPicked(kind, fp) {
        if (!fp) return
        if (kind === "proton") cbProton.editText = fp
        else if (kind === "seed") edSeed.text = fp
        else if (kind === "gb_win") edGbWin.text = fp
        else if (kind === "gb_lin") edGbLin.text = fp
        else if (kind === "gse_app") edGseApp.text = fp
        else if (kind === "root") edRoot.text = fp
        else if (kind === "gptokeyb") edGptokeyb.text = fp
        else if (kind === "exe") {
            let res = {}; try { res = JSON.parse(backend.exeRelativeToRoot(backend.pathToUrl(fp), edRoot.text) || "{}") } catch (e) { ed.showMsg(I18n.t("common.error"), String(e)); return }
            if (!res || typeof res !== "object") { ed.showMsg(I18n.t("common.error"), I18n.tr("Invalid response.", "Geçersiz yanıt.")); return }
            if (res.err) ed.showMsg(I18n.tr("Outside Game Root", "Klasör Dışında"), res.err)
            else { edRoot.text = res.root; edExe.text = res.exe }
        } else if (kind === "scan") {
            if (!fp || !fp.startsWith("/") || fp.indexOf("\0") >= 0) { ed.showMsg(I18n.t("common.error"), I18n.tr("Invalid scan path.", "Geçersiz tarama yolu.")); return }
            edRoot.text = fp
            ed.applyScanResult(backend.scanGameDir(fp))
        } else if (kind === "export_recipe") {
            if (!fp || !fp.startsWith("/") || fp.indexOf("\0") >= 0) { ed.showMsg(I18n.t("common.error"), I18n.tr("Invalid export path.", "Geçersiz dışa aktarım yolu.")); return }
            rootWin.openGuiLog()
            backend.runToolAction("Export recipe: " + ed.slug, ["split-recipe", "--export", ed.slug, fp])
        }
    }

    function openPicker(kind, mode, startUrl, filter) {
        pickTarget = kind
        backend.pickNative("ed_" + kind, mode, kind, startUrl || backend.homeUrl, filter || "")
    }

    Connections {
        target: ed.backend
        function onNativePicked(tok, fp) {
            if (tok.indexOf("ed_") === 0) ed.applyPicked(tok.substring(3), fp)
        }
        function onNativePickerFallback(tok) {
            if (tok.indexOf("ed_") !== 0) return
            const k = tok.substring(3)
            ed.pickTarget = k
            if (k === "scan") { scanDirDlg.currentFolder = edRoot.text ? backend.pathToUrl(edRoot.text) : backend.homeUrl; scanDirDlg.open() }
            else if (k === "export_recipe") { exportRecipeDlg.currentFolder = backend.homeUrl; exportRecipeDlg.open() }
            else if (k === "gptokeyb" || k === "exe") { fileDlg.currentFolder = (k === "exe" && edRoot.text) ? backend.pathToUrl(edRoot.text) : backend.homeUrl; fileDlg.open() }
            else { dirDlg.currentFolder = k === "proton" ? backend.runnersUrl : ((k === "gb_win" || k === "gb_lin") ? backend.goldbergUrl : backend.homeUrl); dirDlg.open() }
        }
        function onRecipeOptionsModelUpdated(updatedSlug) {
            if (!updatedSlug || updatedSlug === ed.slug) edRecipeOpts.syncForSlug(ed.slug)
        }
        function onTrustCardModelUpdated(updatedSlug) {
            if (!updatedSlug || updatedSlug === ed.slug) {
                edTrust.syncForSlug(ed.slug)
                edTrustDiff.syncForSlug(ed.slug)
                if (edTrust.needsApproval && !ed.trustDlgOpen) {
                    ed.trustDlgOpen = true
                    edTrustUpdateDlg.open()
                }
            }
        }
    }

    function loadGame(targetSlug) {
        if (!targetSlug) return
        let d = {}
        try { d = JSON.parse(backend.loadGameJson(targetSlug) || "{}") } catch (e) { showMsg(I18n.tr("JSON Error", "JSON Hatası"), String(e)); return }
        if (!d || typeof d !== "object" || Array.isArray(d)) { showMsg(I18n.tr("JSON Error", "JSON Hatası"), I18n.tr("Root JSON must be an object.", "Kök JSON bir nesne olmalıdır.")); return }
        loading = true; slug = targetSlug; rawObj = d
        const gIdx = ed.gameModel.indexOfSlug(targetSlug); if (gIdx >= 0) gameCombo.currentIndex = gIdx
        edName.text = String(d.name !== undefined ? d.name : targetSlug)
        spPlayers.value = Math.min(4, Math.max(1, parseInt(d.players ?? 2) || 2))
        cbVert.checked = d.vertical_2p !== undefined ? !!d.vertical_2p : true
        cbSingle.checked = !!d.single_monitor_split; cb169.checked = !!d.force_16_9
        spRw.value = Math.min(7680, Math.max(320, parseInt(d.render_w ?? 1280) || 1280))
        spRh.value = Math.min(4320, Math.max(240, parseInt(d.render_h ?? 720) || 720))
        setCombo(cbScaler, String(d.scaler || ""), ""); cbStretchWide.checked = !!d.stretch_wide; cb600p.checked = !!d.lowres_600p
        spFps.value = Math.min(360, Math.max(0, parseInt(d.fps_limit ?? 60) || 0))
        spAf.value = Math.min(16, Math.max(0, parseInt(d.mangohud_af ?? 16) || 0))
        cbVkbasalt.checked = d.vkbasalt !== undefined ? !!d.vkbasalt : true; cbGrab.checked = !!d.grab_cursor
        spPause.value = Math.min(1500, Math.max(0, Math.round((Number(d.pause_between_starts ?? 1.0) || 0) * 100)))
        setCombo(cbLayoutMode, String(d.layout_mode || "auto").toLowerCase(), "auto")
        spDivider.value = Math.min(16, Math.max(0, parseInt(d.divider_px ?? 0) || 0))
        edBcolor.text = String(d.border_color || ""); edPmons.text = Array.isArray(d.player_monitors) ? d.player_monitors.join(", ") : ""
        cbHidePanels.checked = !!d.hide_panels; cbCpuAff.checked = String(d.cpu_affinity || "") === "auto"
        spNice.value = Math.min(19, Math.max(0, parseInt(d.nice ?? 0) || 0))
        cbExitChord.checked = d.exit_chord !== undefined ? !!d.exit_chord : true
        spChordSec.value = Math.min(1000, Math.max(80, Math.round((Number(d.exit_chord_sec ?? 2.0) || 2.0) * 100)))
        edAudio.text = Array.isArray(d.audio_sinks) ? d.audio_sinks.join(", ") : ""; cbAudioMaster.editText = String(d.audio_master || "")
        cbNative.checked = !!d.native; setCombo(cbArch, String(d.arch || "x64"), "x64")
        cbProton.editText = String(d.proton || ""); edSeed.text = String(d.seed_prefix || "")
        cbWow64.checked = d.wow64 !== undefined ? !!d.wow64 : true; cbSony.checked = d.sony_xinput !== undefined ? !!d.sony_xinput : true
        setCombo(cbHidraw, d.hidraw === true ? "true" : (d.hidraw === false ? "false" : "auto"), "auto")
        cbAllowSteamIn.checked = !!d.allow_steam_input; edAppid.text = (d.steam_appid === null || d.steam_appid === undefined) ? "" : String(d.steam_appid)
        setCombo(cbGbMode, String(d.goldberg_mode || "none"), "none"); setCombo(cbGbVar, String(d.goldberg_variant || "experimental"), "experimental")
        edGbWin.text = String(d.goldberg_win_dir || ""); edGbLin.text = String(d.goldberg_linux_dir || ""); edGseApp.text = String(d.gse_app_path || "")
        cbCcStub.checked = !!d.coldclient_overlay_stub; setCombo(cbEos, String(d.eos_mode || "none"), "none"); setCombo(cbGalaxy, String(d.galaxy_mode || "none"), "none")
        setCombo(cbSrt, String(d.steam_runtime || "auto").toLowerCase(), "auto"); edUmu.text = String(d.umu_gameid || "")
        edVerb.text = String(d.proton_verb || ""); edArgs.text = String(d.args || "")
        cbNetns.checked = !!d.netns; setCombo(cbNetBackend, String(d.net_backend || "auto").toLowerCase(), "auto")
        setCombo(cbWm, String(d.wm_backend || "auto").toLowerCase(), "auto"); cbBackdrop.checked = !!d.black_backdrop
        spWaitWin.value = Math.min(60, Math.max(0, parseInt(d.wait_for_window_sec ?? 0) || 0)); edGptokeyb.text = String(d.gptokeyb_profile || "")
        cbIsoTmp.checked = !!d.isolate_tmp; cbIsoDbus.checked = !!d.isolate_dbus; cbExpWl.checked = !!d.expose_wayland; cbIsoDev.checked = !!d.isolate_dev
        cbNoOvl.checked = !!d.no_overlay; cbRwRoot.checked = !!d.rw_gameroot; cbHooks.checked = !!d.allow_handler_hooks; cbNoReg.checked = !!d.no_register
        edProfs.text = Array.isArray(d.profiles) ? d.profiles.join(", ") : "Player1, Player2, Player3, Player4"
        edPads.text = Array.isArray(d.pads) ? d.pads.join(", ") : (typeof d.pads === "string" ? d.pads : "")
        edExe.text = String(d.exe || ""); edRoot.text = String(d.gameroot || "")
        edRo.text = Array.isArray(d.host_ro_binds) ? d.host_ro_binds.join("\n") : ""; edRw.text = Array.isArray(d.host_binds) ? d.host_binds.join("\n") : ""
        const pk = Array.isArray(d.player_kbd_events) ? d.player_kbd_events : [], pm = Array.isArray(d.player_mouse_events) ? d.player_mouse_events : []
        edKbd0.text = (pk[0] || []).join(", "); edMouse0.text = (pm[0] || []).join(", ")
        edKbd1.text = (pk[1] || []).join(", "); edMouse1.text = (pm[1] || []).join(", ")
        edKbd2.text = (pk[2] || []).join(", "); edMouse2.text = (pm[2] || []).join(", ")
        edKbd3.text = (pk[3] || []).join(", "); edMouse3.text = (pm[3] || []).join(", ")
        edKbdLegacy.text = Array.isArray(d.kbd_events) ? d.kbd_events.join(", ") : ""; edMouseLegacy.text = Array.isArray(d.mouse_events) ? d.mouse_events.join(", ") : ""
        envModel.clear()
        if (d.env && typeof d.env === "object") { const keys = Object.keys(d.env); for (let i = 0; i < keys.length; i++) envModel.append({ envKey: keys[i], envVal: String(d.env[keys[i]] ?? "") }) }
        jsonEdit.text = JSON.stringify(d, null, 2); jsonDirty = false; loading = false; loadedSnap = JSON.stringify(collectDict(false)); loadEmuCfg()
        backend.loadRecipeOptions(targetSlug)
        backend.loadTrustCard(targetSlug)
    }
    function loadEmuCfg() {
        if (!slug) return
        let d = {}; try { d = JSON.parse(backend.loadEmuCfgJson(slug) || "{}") } catch (e) { return }
        const eos = d.eos || {}
        if (eos["1"] && eos["1"].EOSEmu) {
            const e1 = eos["1"].EOSEmu
            cbEosDlcs.checked = !!(e1.Ecom && e1.Ecom.UnlockDlcs); cbEosVoice.checked = !!(e1.User && e1.User.EnableVoiceChat)
            edEosLang.text = String((e1.User && e1.User.Language) || ""); edEosAppid.text = String((e1.Application && e1.Application.AppId) || "")
        }
        const ef = [edEpic0, edEpic1, edEpic2, edEpic3], pf = [edPuid0, edPuid1, edPuid2, edPuid3], gf = [edGid0, edGid1, edGid2, edGid3]
        for (let sl = 0; sl < 4; sl++) {
            const eu = (eos[String(sl + 1)] && eos[String(sl + 1)].EOSEmu && eos[String(sl + 1)].EOSEmu.User) || {}
            ef[sl].text = String(eu.EpicId || ""); pf[sl].text = String(eu.ProductUserId || ""); gf[sl].text = String(((d.galaxy && d.galaxy[String(sl + 1)]) || {}).galaxyid || "")
        }
        const gal1 = (d.galaxy && d.galaxy["1"]) || {}; edGalLang.text = String(gal1.language || ""); edGalPid.text = String(gal1.productid || ""); cbGalOvl.checked = !!gal1.enable_overlay
        const gb = d.goldberg || {}, mc = (gb.main && gb.main["main::connectivity"]) || {}
        cbGbOffline.checked = String(mc.offline || "0") === "1"; spGbPort.value = Math.min(65535, Math.max(1024, parseInt(mc.listen_port || 47584) || 47584))
        cbGbUnlock.checked = String((gb.app && gb.app["app::dlcs"] && gb.app["app::dlcs"].unlock_all) || "0") === "1"
        edGbLang.text = String((gb.user && gb.user["user::general"] && gb.user["user::general"].language) || "")
    }
    function applyEmuCfg() {
        if (!slug) return
        const payload = {
            eos_mode: cbEos.currentText, eos_dlcs: cbEosDlcs.checked, eos_voice: cbEosVoice.checked, eos_lang: edEosLang.text.trim(), eos_appid: edEosAppid.text.trim(),
            galaxy_mode: cbGalaxy.currentText, gal_lang: edGalLang.text.trim(), gal_pid: edGalPid.text.trim(), gal_ovl: cbGalOvl.checked,
            gb_mode: cbGbMode.currentText, gb_unlock: cbGbUnlock.checked, gb_offline: cbGbOffline.checked, gb_port: spGbPort.value, gb_lang: edGbLang.text.trim(),
            slots: [{ epic: edEpic0.text.trim(), puid: edPuid0.text.trim(), gid: edGid0.text.trim() }, { epic: edEpic1.text.trim(), puid: edPuid1.text.trim(), gid: edGid1.text.trim() }, { epic: edEpic2.text.trim(), puid: edPuid2.text.trim(), gid: edGid2.text.trim() }, { epic: edEpic3.text.trim(), puid: edPuid3.text.trim(), gid: edGid3.text.trim() }]
        }
        const err = backend.applyEmuCfg(slug, JSON.stringify(payload))
        if (err && err.length > 0) showMsg(I18n.t("common.error"), err); else showMsg(I18n.t("common.ok"), I18n.tr("Overlay settings updated.", "Katman ayarları güncellendi."))
    }
    function parseInts(raw, minVal, label, validate) {
        const toks = raw.split(",").map(s => s.trim()).filter(Boolean), out = []
        for (let i = 0; i < toks.length; i++) {
            if (!/^-?[0-9]+$/.test(toks[i])) { if (validate) showMsg(I18n.t("common.error"), label + ": '" + toks[i] + "'"); return null }
            const v = parseInt(toks[i], 10); if (v < minVal) { if (validate) showMsg(I18n.t("common.error"), label + " >= " + minVal); return null }
            out.push(v)
        }
        return out
    }
    function collectDict(validate) {
        const d = JSON.parse(JSON.stringify(rawObj || {}))
        const opt = (k, val, em) => { const isE = Array.isArray(val) ? val.length === 0 : (val === em || val === "" || val === null || val === undefined); if (!isE) d[k] = val; else delete d[k] }
        d.name = edName.text.trim() || slug; d.players = spPlayers.value; d.vertical_2p = cbVert.checked; d.single_monitor_split = cbSingle.checked; d.force_16_9 = cb169.checked
        d.render_w = spRw.value; d.render_h = spRh.value; d.stretch_wide = cbStretchWide.checked; d.lowres_600p = cb600p.checked; d.fps_limit = spFps.value
        d.mangohud_af = spAf.value; d.vkbasalt = cbVkbasalt.checked; d.grab_cursor = cbGrab.checked; d.pause_between_starts = spPause.value / 100.0
        d.native = cbNative.checked; d.arch = cbArch.currentText || "x64"; d.proton = cbProton.editText.trim(); d.seed_prefix = edSeed.text.trim()
        d.wow64 = cbWow64.checked; d.sony_xinput = cbSony.checked; d.goldberg_mode = cbGbMode.currentText; d.goldberg_variant = cbGbVar.currentText
        d.eos_mode = cbEos.currentText; d.steam_runtime = cbSrt.currentText; d.args = edArgs.text.trim(); d.netns = cbNetns.checked
        d.isolate_tmp = cbIsoTmp.checked; d.isolate_dbus = cbIsoDbus.checked; d.expose_wayland = cbExpWl.checked; d.isolate_dev = cbIsoDev.checked
        d.no_overlay = cbNoOvl.checked; d.exe = edExe.text.trim(); d.gameroot = edRoot.text.trim()
        const pmons = parseInts(edPmons.text, -1, "player_monitors", validate); if (pmons === null) return null
        const pads = parseInts(edPads.text, -1, "pads", validate); if (pads === null) return null
        opt("scaler", cbScaler.currentText, ""); opt("layout_mode", cbLayoutMode.currentText, "auto"); opt("divider_px", spDivider.value, 0)
        opt("border_color", edBcolor.text.trim(), ""); opt("player_monitors", pmons, []); opt("hide_panels", cbHidePanels.checked, false)
        opt("cpu_affinity", cbCpuAff.checked ? "auto" : "", ""); opt("nice", spNice.value, 0)
        opt("exit_chord_sec", Math.abs(spChordSec.value - 200) >= 1 ? (spChordSec.value / 100.0) : null, null)
        opt("audio_sinks", edAudio.text.split(",").map(s => s.trim()).filter(Boolean), []); opt("audio_master", cbAudioMaster.editText.trim(), "")
        opt("allow_steam_input", cbAllowSteamIn.checked, false); opt("goldberg_win_dir", edGbWin.text.trim(), ""); opt("goldberg_linux_dir", edGbLin.text.trim(), "")
        opt("gse_app_path", edGseApp.text.trim(), ""); opt("coldclient_overlay_stub", cbCcStub.checked, false); opt("galaxy_mode", cbGalaxy.currentText, "none")
        opt("umu_gameid", edUmu.text.trim(), ""); opt("proton_verb", edVerb.text.trim(), ""); opt("net_backend", cbNetBackend.currentText, "auto")
        opt("wm_backend", cbWm.currentText, "auto"); opt("black_backdrop", cbBackdrop.checked, false); opt("wait_for_window_sec", spWaitWin.value, 0)
        opt("gptokeyb_profile", edGptokeyb.text.trim(), ""); opt("rw_gameroot", cbRwRoot.checked, false); opt("allow_handler_hooks", cbHooks.checked, false)
        opt("no_register", cbNoReg.checked, false); opt("pads", pads, [])
        const roBinds = edRo.text.split("\n").map(s => s.trim()).filter(Boolean)
        const rwBinds = edRw.text.split("\n").map(s => s.trim()).filter(Boolean)
        if (validate) {
            if (roBinds.length > 64 || rwBinds.length > 64) { showMsg(I18n.t("common.error"), I18n.tr("Too many bind mounts (max 64).", "Çok fazla bağlama (en fazla 64).")); return null }
            for (const b of roBinds.concat(rwBinds)) {
                if (b.length > 4096 || !b.startsWith("/") || b.indexOf("\0") >= 0) { showMsg(I18n.t("common.error"), I18n.tr("Bind mount paths must be absolute paths.", "Bağlama yolları mutlak yol olmalıdır.")); return null }
            }
        }
        opt("host_ro_binds", roBinds, []); opt("host_binds", rwBinds, [])
        if (!cbExitChord.checked) d.exit_chord = false; else delete d.exit_chord
        if (cbHidraw.currentText === "true") d.hidraw = true; else if (cbHidraw.currentText === "false") d.hidraw = false; else delete d.hidraw
        const ap = edAppid.text.trim()
        if (ap && !/^[0-9]+$/.test(ap)) { if (validate) { showMsg(I18n.t("common.error"), I18n.tr("Steam AppID must be numeric.", "Steam AppID yalnızca rakamlardan oluşmalıdır.")); return null } d.steam_appid = ap }
        else if (ap && validate && (parseInt(ap, 10) < 1 || parseInt(ap, 10) > 4294967295)) { showMsg(I18n.t("common.error"), I18n.tr("Steam AppID out of range.", "Steam AppID aralığı dışında.")); return null }
        else d.steam_appid = ap ? parseInt(ap, 10) : null
        const profs = edProfs.text.split(",").map(s => s.trim()).filter(Boolean); if (profs.length > 0) d.profiles = profs; else delete d.profiles
        const bMat = (rows) => { const mat = []; let last = -1; for (let i = 0; i < 4; i++) { const t = rows[i].split(",").map(s => s.trim()).filter(Boolean); mat.push(t); if (t.length > 0) last = i } return last >= 0 ? mat.slice(0, last + 1) : null }
        const pkm = bMat([edKbd0.text, edKbd1.text, edKbd2.text, edKbd3.text]); if (pkm) d.player_kbd_events = pkm; else delete d.player_kbd_events
        const pmm = bMat([edMouse0.text, edMouse1.text, edMouse2.text, edMouse3.text]); if (pmm) d.player_mouse_events = pmm; else delete d.player_mouse_events
        opt("kbd_events", edKbdLegacy.text.split(",").map(s => s.trim()).filter(Boolean), []); opt("mouse_events", edMouseLegacy.text.split(",").map(s => s.trim()).filter(Boolean), [])
        if (validate && envModel.count > 64) { showMsg(I18n.t("common.error"), I18n.tr("Too many environment variables (max 64).", "Çok fazla ortam değişkeni (en fazla 64).")); return null }
        const eo = {}; for (let r = 0; r < envModel.count; r++) { const it = envModel.get(r); const k = String(it.envKey || "").trim(); if (k) { if (validate && !/^[A-Za-z_][A-Za-z0-9_]*$/.test(k)) { showMsg(I18n.t("common.error"), I18n.tr("Invalid environment key: ", "Geçersiz ortam anahtarı: ") + k); return null } eo[k] = String(it.envVal || "") } }
        d.env = eo; return d
    }
    function hasUnsavedChanges() { if (!slug) return false; if (jsonDirty) return true; const cur = collectDict(false); return cur ? JSON.stringify(cur) !== loadedSnap : false }
    property string pendingSavePayload: ""
    function doSave(payload) {
        let res = {}; try { res = JSON.parse(backend.saveGameJson(slug, payload) || "{}") } catch (e) { showMsg(I18n.tr("Save Error", "Kayıt Hatası"), String(e)); return }
        if (res.err) { showMsg(I18n.tr("Save Error", "Kayıt Hatası"), res.err); return }
        loadGame(slug)
        if (res.need_add) showMsg(I18n.tr("DLL Update Needed", "DLL Güncellemesi Gerekli"), I18n.tr("Emulator settings changed. Run split-add to update overlay DLLs.", "Emülatör ayarları değişti. Katman DLL'lerini güncellemek için split-add çalıştırın."), true)
    }
    function saveCurrent() {
        if (!slug) return
        let payload = ""; if (jsonDirty) payload = jsonEdit.text; else { const d = collectDict(true); if (!d) return; payload = JSON.stringify(d) }
        // Raw-JSON edits must not bypass the rw/hooks confirmation: inspect
        // the parsed payload as well as the form checkboxes.
        let jsonSensitive = false
        if (jsonDirty) {
            try { const parsed = JSON.parse(payload); jsonSensitive = parsed.rw_gameroot === true || parsed.allow_handler_hooks === true } catch (e) { jsonSensitive = false }
        }
        if (jsonSensitive || cbRwRoot.checked || cbHooks.checked) { pendingSavePayload = payload; saveConfirmDlg.open(); return }
        doSave(payload)
    }
    function applyScanResult(rawJson) {
        let res = {}; try { res = JSON.parse(rawJson || "{}") } catch (e) { showMsg(I18n.tr("Scan Error", "Tarama Hatası"), String(e)); return }
        if (!res.ok || !res.profile || !res.profile.draft) { showMsg(I18n.tr("Scan Failed", "Tarama Başarısız"), String(res.error || I18n.tr("Unknown error.", "Bilinmeyen hata."))); return }
        const draft = res.profile.draft, signals = Array.isArray(res.profile.signals) ? res.profile.signals : []
        const warns = (Array.isArray(res.profile.warnings) ? res.profile.warnings : []).concat(Array.isArray(res.validation_warnings) ? res.validation_warnings : [])
        const backs = Array.isArray(draft.backends) ? draft.backends.map(b => b && b.kind).filter(Boolean) : []
        if (draft.name) edName.text = String(draft.name)
        if (draft.executable) {
            try { const rr = JSON.parse(backend.exeRelativeToRoot(backend.pathToUrl(String(draft.executable)), edRoot.text) || "{}"); if (!rr.err && rr.root && rr.exe) { edRoot.text = rr.root; edExe.text = rr.exe } else edExe.text = String(draft.executable) } catch (e) { edExe.text = String(draft.executable) }
        }
        if (draft.arch === "x64" || draft.arch === "x86") setCombo(cbArch, draft.arch, "x64")
        cbNative.checked = (draft.engine === "native_linux")
        if (backs.indexOf("steam_lan") >= 0 && cbGbMode.currentText === "none") setCombo(cbGbMode, "dll", "none")
        if (backs.indexOf("eos_lan") >= 0) setCombo(cbEos, "dll", "none")
        if (backs.indexOf("galaxy_lan") >= 0) setCombo(cbGalaxy, "dll", "none")
        let summary = "Engine: " + String(draft.engine || "unknown") + "\nArch: " + String(draft.arch || "unknown") + "\nExe: " + edExe.text + "\nBackends: " + (backs.join(", ") || "none") + "\nSignals: " + signals.length
        if (warns.length > 0) summary += "\n\nWarnings:\n- " + warns.join("\n- ")
        showMsg(I18n.tr("Scan Complete", "Tarama Tamamlandı"), summary)
    }
    function runSlugAct(label, tool, extraArgs) {
        if (!slug) return
        const args = (tool === "split-stream") ? [tool, extraArgs[0], slug, extraArgs[1]] : [tool, slug].concat(extraArgs)
        rootWin.openGuiLog(); backend.runToolAction(label + ": " + slug, args)
    }

    ListModel { id: envModel }

    ColumnLayout {
        anchors.fill: parent; spacing: 0

        // Matching 62px header
        Rectangle {
            Layout.fillWidth: true; Layout.preferredHeight: 62; color: "transparent"
            RowLayout {
                anchors.fill: parent; anchors.leftMargin: 20; anchors.rightMargin: 24; spacing: 8
                SgButton { variant: "ghost"; iconName: "library"; tipText: I18n.t("nav.library"); onClicked: ed.rootWin.switchPage(0) }
                SgComboBox { id: gameCombo; Layout.preferredWidth: Math.min(260, Math.max(140, ed.width * 0.25)); model: ed.gameModel; textRole: "displayLabel"; onActivated: (idx) => { const sg = ed.gameModel.slugAt(idx); if (sg && sg !== ed.slug) ed.loadGame(sg) } }
                Item { Layout.fillWidth: true }
                SgButton { iconName: "scan"; text: ed.width >= 900 ? I18n.t("common.scan_folder") : ""; tipText: I18n.t("common.scan_folder"); enabled: ed.slug.length > 0; onClicked: ed.openPicker("scan", "dir", edRoot.text ? backend.pathToUrl(edRoot.text) : backend.homeUrl, "") }
                SgButton { iconName: "refresh"; text: ed.width >= 1020 ? I18n.t("common.reload") : ""; tipText: I18n.t("common.reload"); onClicked: ed.loadGame(ed.slug) }
                SgButton {
                    text: I18n.tr("Actions ▾", "İşlemler ▾"); onClicked: actionsMenu.open()
                    Basic.Menu {
                        id: actionsMenu; y: parent.height
                        background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusMd }
                        Basic.MenuItem { text: I18n.tr("Refresh Shortcut", "Kısayolu Yenile"); onTriggered: ed.runSlugAct("split-register", "split-register", []) }
                        Basic.MenuItem { text: I18n.tr("Add Steam Shortcut", "Steam Kısayolu Ekle"); onTriggered: ed.runSlugAct("split-steam-shortcut", "split-steam-shortcut", []) }
                        Basic.MenuItem { text: I18n.tr("Upgrade Game", "Oyunu Güncelle"); onTriggered: ed.runSlugAct("split-upgrade", "split-upgrade", ["--no-context"]) }
                        Basic.MenuItem { text: I18n.tr("Upgrade (--force)", "Güncelle (--force)"); onTriggered: ed.runSlugAct("split-upgrade", "split-upgrade", ["--force", "--no-context"]) }
                        Basic.MenuItem { text: I18n.tr("Run Checks", "Kontrolleri Çalıştır"); onTriggered: ed.runSlugAct("split-doctor", "split-doctor", []) }
                        Basic.MenuItem { text: I18n.tr("Prepare Stream P1", "Yayın P1 Hazırla"); onTriggered: ed.runSlugAct("split-stream", "split-stream", ["--prepare", "1"]) }
                        Basic.MenuItem { text: I18n.tr("Export Recipe ZIP…", "Tarif ZIP Dışa Aktar…"); onTriggered: { if (ed.slug) ed.openPicker("export_recipe", "save", backend.homeUrl, "ZIP (*.zip)") } }
                    }
                }
                SgButton { variant: "primary"; text: I18n.t("common.save"); enabled: ed.slug.length > 0; onClicked: ed.saveCurrent() }
            }
            Rectangle { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right; height: 1; color: Theme.border }
        }

        // Narrow horizontal nav pills
        Flow {
            visible: !ed.wideNav; Layout.fillWidth: true; Layout.leftMargin: 18; Layout.rightMargin: 18; Layout.topMargin: 10; spacing: 6
            Repeater {
                model: ed.navItems
                delegate: SgButton { required property var modelData; implicitHeight: 28; variant: ed.tabIdx === modelData.idx ? "secondary" : "ghost"; checked: ed.tabIdx === modelData.idx; text: modelData.label; onClicked: ed.tabIdx = modelData.idx }
            }
        }

        RowLayout {
            Layout.fillWidth: true; Layout.fillHeight: true; spacing: 0

            // Left sub-nav rail
            Rectangle {
                visible: ed.wideNav; Layout.preferredWidth: 204; Layout.fillHeight: true; color: Theme.isDark ? Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.50) : Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, 0.65)
                Rectangle { anchors.right: parent.right; anchors.top: parent.top; anchors.bottom: parent.bottom; width: 1; color: Theme.border }
                ColumnLayout {
                    anchors.fill: parent; anchors.margins: 14; spacing: 4
                    Repeater {
                        model: ed.navItems
                        delegate: Rectangle {
                            id: snItem; required property var modelData; readonly property bool active: ed.tabIdx === modelData.idx
                            Layout.fillWidth: true; Layout.preferredHeight: 36; radius: Theme.radiusMd
                            color: active ? Theme.accentSoft : (snMa.containsMouse ? Theme.hover : "transparent")
                            border.width: active ? 1 : 0; border.color: Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.28)
                            Text { anchors.verticalCenter: parent.verticalCenter; anchors.left: parent.left; anchors.leftMargin: 12; anchors.right: parent.right; anchors.rightMargin: 10; text: snItem.modelData.label; color: snItem.active ? Theme.accent : (snMa.containsMouse ? Theme.text : Theme.textMuted); font.pixelSize: Theme.fontSm; font.weight: snItem.active ? Font.DemiBold : Font.Medium; elide: Text.ElideRight }
                            MouseArea { id: snMa; anchors.fill: parent; hoverEnabled: true; cursorShape: Qt.PointingHandCursor; onClicked: ed.tabIdx = snItem.modelData.idx }
                        }
                    }
                    Item { Layout.fillHeight: true }
                }
            }

            // Centered content area (maxWidth: 840px)
            Basic.ScrollView {
                id: editorpageScroll1
                Layout.fillWidth: true; Layout.fillHeight: true; contentWidth: availableWidth; clip: true
                Basic.ScrollBar.vertical.policy: Basic.ScrollBar.AsNeeded; Basic.ScrollBar.horizontal.policy: Basic.ScrollBar.AlwaysOff
                Binding { target: editorpageScroll1.contentItem; property: "boundsBehavior"; value: Flickable.StopAtBounds; when: editorpageScroll1.contentItem !== null && editorpageScroll1.contentItem.hasOwnProperty("boundsBehavior") }

                Item {
                    width: parent.width
                    implicitHeight: edCol.implicitHeight + 52

                    ColumnLayout {
                        id: edCol
                        width: Math.min(840, Math.max(300, parent.width - 48))
                        x: Math.max(24, Math.round((parent.width - width) / 2))
                        y: 22
                        spacing: 20

                        Rectangle {
                            visible: ed.isRunning; Layout.fillWidth: true; Layout.preferredHeight: 34; radius: Theme.radiusMd
                            color: Theme.warnSoft; border.width: 1; border.color: Theme.warn
                            Text { anchors.centerIn: parent; text: I18n.tr("Game is running. Changes apply on next launch.", "Oyun çalışıyor. Değişiklikler sonraki açılışta uygulanır."); color: Theme.warn; font.pixelSize: Theme.fontSm }
                        }

                        // TAB 0: Display & Perf
                        ColumnLayout {
                            visible: ed.tabIdx === 0; Layout.fillWidth: true; spacing: 20
                            RecipeOptionsSection {
                                backend: ed.backend
                                slug: ed.slug
                                optionsModel: edRecipeOpts
                                compact: false
                            }
                            PerformanceBuilder {
                                backend: ed.backend
                                slug: ed.slug
                            }
                            TrustCard {
                                backend: ed.backend
                                rootWin: ed.rootWin
                                slug: ed.slug
                                trustModel: edTrust
                                compact: false
                                onReviewRequested: {
                                    ed.trustDlgOpen = true
                                    edTrustUpdateDlg.open()
                                }
                            }
                            SgSection {
                                title: I18n.tr("General & Screen", "Genel ve Ekran")
                                SgSettingRow { label: I18n.tr("Game Name", "Oyun Adı"); helpText: I18n.tr("Display name shown in Library.", "Kütüphanede görünen oyun adı."); SgTextField { id: edName; Layout.fillWidth: true } }
                                SgSettingRow { label: I18n.tr("Default Players", "Oyuncu Sayısı"); helpText: I18n.tr("Default player count (1–4).", "Varsayılan oyuncu sayısı (1–4)."); SgSpinBox { id: spPlayers; from: 1; to: 4 } }
                                SgSettingRow { label: I18n.tr("Side-by-side 2P", "Yan yana 2P"); helpKey: "vertical_2p"; SgSwitch { id: cbVert; text: "vertical_2p" } }
                                SgSettingRow { label: I18n.tr("Single monitor", "Tek monitör"); helpKey: "single_monitor_split"; SgSwitch { id: cbSingle; text: "single_monitor_split" } }
                                SgSettingRow { label: I18n.tr("Render Resolution", "Render Çözünürlüğü"); helpKey: "render_res"; SgSpinBox { id: spRw; from: 320; to: 7680; editable: true } Text { text: "×"; color: Theme.textMuted } SgSpinBox { id: spRh; from: 240; to: 4320; editable: true } }
                                SgSettingRow { label: I18n.tr("FPS Limit", "FPS Sınırı"); helpKey: "fps_limit"; SgSpinBox { id: spFps; from: 0; to: 360; editable: true } }
                                SgSettingRow { label: I18n.tr("Scaler", "Ölçekleyici"); helpKey: "scaler"; SgComboBox { id: cbScaler; model: ["", "fit", "stretch", "fill", "integer"] } }
                                SgSettingRow { label: "16:9"; helpKey: "force_16_9"; SgSwitch { id: cb169; text: "force_16_9" } }
                            }
                            SgSection {
                                title: I18n.tr("Audio & Timing", "Ses ve Zamanlama")
                                SgSettingRow { label: "audio_sinks"; helpKey: "audio_sinks"; SgTextField { id: edAudio; Layout.fillWidth: true; placeholderText: "left, right" } SgButton { text: "L/R"; onClicked: edAudio.text = "left, right" } SgButton { text: "null×2"; onClicked: edAudio.text = "null, null" } }
                                SgSettingRow { label: "audio_master"; helpKey: "audio_master"; SgComboBox { id: cbAudioMaster; editable: true; Layout.fillWidth: true; model: [""].concat(ed.sinksList.map(x => x.name)) } SgButton { iconName: "refresh"; onClicked: backend.refreshEditorAux() } }
                                SgSettingRow { label: I18n.tr("Launch Delay (s)", "Açılış Gecikmesi (sn)"); helpKey: "pause_between_starts"; SgSpinBox { id: spPause; from: 0; to: 1500; stepSize: 25; textFromValue: (v) => (v / 100.0).toFixed(2); valueFromText: (t) => Math.round((parseFloat(t) || 0) * 100) } }
                                SgSettingRow { label: "exit_chord"; helpKey: "exit_chord"; SgSwitch { id: cbExitChord; text: "Start + Select" } }
                                SgSettingRow { label: "exit_chord_sec"; helpKey: "exit_chord_sec"; SgSpinBox { id: spChordSec; from: 80; to: 1000; stepSize: 20; textFromValue: (v) => (v / 100.0).toFixed(2); valueFromText: (t) => Math.round((parseFloat(t) || 2.0) * 100) } }
                            }
                            SgSection {
                                title: I18n.tr("Advanced Tuning", "İnce Ayarlar")
                                SgSettingRow { label: "stretch_wide"; helpKey: "stretch_wide"; SgSwitch { id: cbStretchWide; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "lowres_600p"; helpKey: "lowres_600p"; SgSwitch { id: cb600p; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "MangoHud AF"; helpKey: "mangohud_af"; SgSpinBox { id: spAf; from: 0; to: 16 } }
                                SgSettingRow { label: "vkBasalt"; helpKey: "vkbasalt"; SgSwitch { id: cbVkbasalt; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "grab_cursor"; helpKey: "grab_cursor"; SgSwitch { id: cbGrab; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: I18n.tr("3P Layout", "3P Düzen"); helpKey: "layout_mode"; SgComboBox { id: cbLayoutMode; model: ["auto", "3x1", "1x3"] } }
                                SgSettingRow { label: I18n.tr("Divider (px)", "Ayırıcı (px)"); helpKey: "divider_px"; SgSpinBox { id: spDivider; from: 0; to: 16 } }
                                SgSettingRow { label: I18n.tr("Border Color", "Kenar Rengi"); helpKey: "border_color"; SgTextField { id: edBcolor; placeholderText: "#111214"; Layout.preferredWidth: 160 } }
                                SgSettingRow { label: "player_monitors"; helpKey: "player_monitors"; SgTextField { id: edPmons; placeholderText: "0, 1"; Layout.fillWidth: true } }
                                SgSettingRow { label: "hide_panels"; helpKey: "hide_panels"; SgSwitch { id: cbHidePanels; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "cpu_affinity"; helpKey: "cpu_affinity"; SgSwitch { id: cbCpuAff; text: "auto" } }
                                SgSettingRow { label: "nice"; helpKey: "nice"; SgSpinBox { id: spNice; from: 0; to: 19 } }
                            }
                        }

                        // TAB 1: Runner & Emu
                        ColumnLayout {
                            visible: ed.tabIdx === 1; Layout.fillWidth: true; spacing: 20
                            SgSection {
                                title: I18n.tr("Runner", "Çalıştırıcı")
                                SgSettingRow { label: I18n.tr("Native Linux", "Yerel Linux"); helpKey: "native"; SgSwitch { id: cbNative; text: "native" } }
                                SgSettingRow { label: I18n.tr("Arch", "Mimari"); helpKey: "arch"; SgComboBox { id: cbArch; model: ["x64", "x86", "ARM64"] } }
                                SgSettingRow { label: "Proton"; helpKey: "proton"; SgComboBox { id: cbProton; editable: true; Layout.fillWidth: true; model: ed.runnersList } SgButton { text: I18n.t("common.browse"); onClicked: ed.openPicker("proton", "dir", backend.runnersUrl, "") } }
                                SgSettingRow { label: "seed_prefix"; helpKey: "seed_prefix"; PathField { id: edSeed; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("seed", "dir", backend.homeUrl, "") } }
                                SgSettingRow { label: "Steam Runtime"; helpKey: "steam_runtime"; SgComboBox { id: cbSrt; model: ["auto", "none", "scout", "soldier", "sniper", "4"] } }
                                SgSettingRow { label: "UMU GameID"; helpKey: "umu_gameid"; SgTextField { id: edUmu; Layout.fillWidth: true } }
                                SgSettingRow { label: "proton_verb"; helpKey: "proton_verb"; SgTextField { id: edVerb; Layout.fillWidth: true } }
                                SgSettingRow { label: "Game Args"; helpText: I18n.tr("Extra command-line arguments passed to the game.", "Oyun dosyasına iletilen ek parametreler."); SgTextField { id: edArgs; Layout.fillWidth: true } }
                            }
                            SgSection {
                                title: I18n.tr("Controllers", "Kontrolcü Uyumluluğu")
                                SgSettingRow { label: "WOW64"; helpKey: "wow64"; SgSwitch { id: cbWow64; text: "PROTON_USE_WOW64=1" } }
                                SgSettingRow { label: "sony_xinput"; helpKey: "sony_xinput"; SgSwitch { id: cbSony; text: "PROTON_SONY_HIDRAW_XINPUT=1" } }
                                SgSettingRow { label: "hidraw"; helpKey: "hidraw"; SgComboBox { id: cbHidraw; model: ["auto", "true", "false"] } }
                                SgSettingRow { label: "allow_steam_input"; helpKey: "allow_steam_input"; SgSwitch { id: cbAllowSteamIn; text: I18n.tr("Enabled", "Açık") } }
                            }
                            SgSection {
                                title: I18n.tr("LAN Emulators", "LAN Emülatörleri")
                                SgSettingRow { label: "Steam AppID"; helpKey: "steam_appid"; SgTextField { id: edAppid; placeholderText: "934700"; Layout.preferredWidth: 180 } }
                                SgSettingRow { label: "Goldberg Mode"; helpKey: "goldberg_mode"; SgComboBox { id: cbGbMode; model: ["none", "dll", "steamclient"] } }
                                SgSettingRow { label: "Goldberg Variant"; helpKey: "goldberg_variant"; SgComboBox { id: cbGbVar; model: ["experimental", "regular"] } }
                                SgSettingRow { label: "Goldberg Win"; helpKey: "goldberg_win_dir"; PathField { id: edGbWin; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("gb_win", "dir", backend.goldbergUrl, "") } }
                                SgSettingRow { label: "Goldberg Linux"; helpKey: "goldberg_linux_dir"; PathField { id: edGbLin; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("gb_lin", "dir", backend.goldbergUrl, "") } }
                                SgSettingRow { label: "gse_app_path"; helpKey: "gse_app_path"; PathField { id: edGseApp; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("gse_app", "dir", backend.homeUrl, "") } }
                                SgSettingRow { label: "coldclient_overlay"; helpKey: "coldclient_overlay_stub"; SgSwitch { id: cbCcStub; text: "ForceInjectGameOverlayRenderer=1" } }
                                SgSettingRow { label: "EOS Mode"; helpKey: "eos_mode"; SgComboBox { id: cbEos; model: ["none", "dll"] } }
                                SgSettingRow { label: "Galaxy Mode"; helpKey: "galaxy_mode"; SgComboBox { id: cbGalaxy; model: ["none", "dll"] } }
                            }
                        }

                        // TAB 2: Isolation & Paths
                        ColumnLayout {
                            visible: ed.tabIdx === 2; Layout.fillWidth: true; spacing: 20
                            SgSection {
                                title: I18n.tr("Network & Sandbox", "Ağ ve İzolasyon")
                                SgSettingRow { label: "netns"; helpKey: "netns"; SgSwitch { id: cbNetns; text: I18n.tr("Virtual LAN isolation", "Sanal LAN izolasyonu") } }
                                SgSettingRow { label: "Net Backend"; helpKey: "net_backend"; SgComboBox { id: cbNetBackend; model: ["auto", "netns", "pasta", "none"] } }
                                SgSettingRow { label: "WM Backend"; helpKey: "wm_backend"; SgComboBox { id: cbWm; model: ["auto", "kwin", "hyprland", "niri"] } }
                                SgSettingRow { label: "black_backdrop"; helpKey: "black_backdrop"; SgSwitch { id: cbBackdrop; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "wait_for_window_sec"; helpKey: "wait_for_window_sec"; SgSpinBox { id: spWaitWin; from: 0; to: 60 } }
                                SgSettingRow { label: "isolate_tmp"; helpKey: "isolate_tmp"; SgSwitch { id: cbIsoTmp; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "isolate_dbus"; helpKey: "isolate_dbus"; SgSwitch { id: cbIsoDbus; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "expose_wayland"; helpKey: "expose_wayland"; SgSwitch { id: cbExpWl; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "isolate_dev"; helpKey: "isolate_dev"; SgSwitch { id: cbIsoDev; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "no_overlay"; helpKey: "no_overlay"; SgSwitch { id: cbNoOvl; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "rw_gameroot"; helpKey: "rw_gameroot"; SgSwitch { id: cbRwRoot; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "allow_handler_hooks"; helpKey: "allow_handler_hooks"; SgSwitch { id: cbHooks; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "no_register"; helpKey: "no_register"; SgSwitch { id: cbNoReg; text: I18n.tr("Enabled", "Açık") } }
                            }
                            SgSection {
                                title: I18n.tr("Paths & Binds", "Dosya Yolları ve Bağlamalar")
                                SgSettingRow { label: "profiles"; helpText: I18n.tr("Comma-separated player profile folder names.", "Virgülle ayrılmış oyuncu profil adları."); SgTextField { id: edProfs; Layout.fillWidth: true } }
                                SgSettingRow { label: "pads"; helpText: I18n.tr("Default controller indices (e.g. 0, 1).", "Varsayılan kontrolcü sırası (ör. 0, 1)."); SgTextField { id: edPads; Layout.fillWidth: true } }
                                SgSettingRow { label: "gptokeyb_profile"; helpKey: "gptokeyb_profile"; PathField { id: edGptokeyb; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("gptokeyb", "open", backend.homeUrl, "") } }
                                SgSettingRow { label: "EXE (relative)"; helpText: I18n.tr("Executable relative to gameroot.", "gameroot klasörüne göre çalıştırılabilir dosya."); PathField { id: edExe; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("exe", "open", edRoot.text ? backend.pathToUrl(edRoot.text) : backend.homeUrl, "") } }
                                SgSettingRow { label: "gameroot"; helpText: I18n.tr("Game installation folder.", "Oyunun kurulu olduğu ana klasör."); PathField { id: edRoot; Layout.fillWidth: true; onBrowseClicked: ed.openPicker("root", "dir", backend.homeUrl, "") } }
                                SgSettingRow { label: "host_ro_binds"; helpText: I18n.tr("Read-only bind mounts (one path per line).", "Salt-okunur bağlamalar (satır başına bir yol)."); Basic.TextArea { id: edRo; Layout.fillWidth: true; Layout.preferredHeight: 68; color: Theme.text; font.family: Theme.monoFamily; font.pixelSize: Theme.fontXs; background: Rectangle { color: Theme.bg; radius: Theme.radiusMd; border.width: 1; border.color: Theme.border } } }
                                SgSettingRow { label: "host_binds"; helpText: I18n.tr("Read-write bind mounts (one path per line).", "Yazılabilir bağlamalar (satır başına bir yol)."); Basic.TextArea { id: edRw; Layout.fillWidth: true; Layout.preferredHeight: 68; color: Theme.text; font.family: Theme.monoFamily; font.pixelSize: Theme.fontXs; background: Rectangle { color: Theme.bg; radius: Theme.radiusMd; border.width: 1; border.color: Theme.border } } }
                            }
                        }

                        // TAB 3: Input (KBM)
                        SgSection {
                            id: kbmTab; property int selKbmRow: -1
                            visible: ed.tabIdx === 3
                            title: I18n.tr("Keyboard & Mouse Assignment", "Klavye ve Fare Atama")
                            Rectangle {
                                visible: !backend.hasGsEvdev; Layout.fillWidth: true; Layout.preferredHeight: 32; radius: Theme.radiusMd
                                color: Theme.warnSoft; border.width: 1; border.color: Theme.warn
                                Text { anchors.centerIn: parent; text: I18n.tr("No --evdev gamescope found (~/.local/bin/gamescope-kbm).", "--evdev gamescope bulunamadı (~/.local/bin/gamescope-kbm)."); color: Theme.warn; font.pixelSize: Theme.fontSm }
                            }
                            RowLayout { Layout.fillWidth: true; Text { text: I18n.tr("Detected Devices", "Algılanan Cihazlar"); color: Theme.textMuted; font.pixelSize: Theme.fontSm } Item { Layout.fillWidth: true } SgButton { iconName: "refresh"; text: I18n.t("common.refresh"); onClicked: backend.refreshEditorAux() } }
                            Rectangle {
                                Layout.fillWidth: true; Layout.preferredHeight: 150; radius: Theme.radiusMd; color: Theme.bg; border.width: 1; border.color: Theme.border; clip: true
                                ListView {
                                    anchors.fill: parent; clip: true; boundsBehavior: Flickable.StopAtBounds; model: ed.kbmList
                                    delegate: Rectangle {
                                        id: kRow; required property int index; required property var modelData
                                        width: ListView.view ? ListView.view.width : 400; height: 32
                                        color: kbmTab.selKbmRow === index ? Theme.accentSoft : (index % 2 === 1 ? Theme.surface : Theme.bg)
                                        MouseArea { anchors.fill: parent; onClicked: kbmTab.selKbmRow = kRow.index }
                                        RowLayout { anchors.fill: parent; anchors.leftMargin: 10; anchors.rightMargin: 10; spacing: 8; Text { Layout.preferredWidth: 56; text: kRow.modelData.kind; color: Theme.textMuted; font.pixelSize: Theme.fontXs } Text { Layout.preferredWidth: 150; text: kRow.modelData.event; color: Theme.text; font.family: Theme.monoFamily; font.pixelSize: Theme.fontXs } Text { Layout.fillWidth: true; text: kRow.modelData.name; color: Theme.text; font.pixelSize: Theme.fontSm; elide: Text.ElideRight } }
                                    }
                                }
                            }
                            Flow {
                                Layout.fillWidth: true; spacing: 6
                                SgComboBox { id: cbKbmSlot; implicitWidth: 80; model: ["P1", "P2", "P3", "P4"] }
                                SgButton { text: I18n.tr("Assign Kbd", "Klavye Ata"); onClicked: { if (kbmTab.selKbmRow < 0) return; const ev = ed.kbmList[kbmTab.selKbmRow].event; const le = [edKbd0, edKbd1, edKbd2, edKbd3][cbKbmSlot.currentIndex]; const c = le.text.split(",").map(x => x.trim()).filter(Boolean); if (c.indexOf(ev) < 0) c.push(ev); le.text = c.join(", ") } }
                                SgButton { text: I18n.tr("Assign Mouse", "Fare Ata"); onClicked: { if (kbmTab.selKbmRow < 0) return; const ev = ed.kbmList[kbmTab.selKbmRow].event; const le = [edMouse0, edMouse1, edMouse2, edMouse3][cbKbmSlot.currentIndex]; const c = le.text.split(",").map(x => x.trim()).filter(Boolean); if (c.indexOf(ev) < 0) c.push(ev); le.text = c.join(", ") } }
                                SgButton { variant: "danger"; text: I18n.t("common.clear"); onClicked: { const i = cbKbmSlot.currentIndex; [edKbd0, edKbd1, edKbd2, edKbd3][i].text = ""; [edMouse0, edMouse1, edMouse2, edMouse3][i].text = "" } }
                            }
                            SgSettingRow { label: "P1 Kbd / Mouse"; SgTextField { id: edKbd0; Layout.fillWidth: true; placeholderText: "Kbd" } SgTextField { id: edMouse0; Layout.fillWidth: true; placeholderText: "Mouse" } }
                            SgSettingRow { label: "P2 Kbd / Mouse"; SgTextField { id: edKbd1; Layout.fillWidth: true } SgTextField { id: edMouse1; Layout.fillWidth: true } }
                            SgSettingRow { label: "P3 Kbd / Mouse"; SgTextField { id: edKbd2; Layout.fillWidth: true } SgTextField { id: edMouse2; Layout.fillWidth: true } }
                            SgSettingRow { label: "P4 Kbd / Mouse"; SgTextField { id: edKbd3; Layout.fillWidth: true } SgTextField { id: edMouse3; Layout.fillWidth: true } }
                            SgSettingRow { label: "Legacy"; SgTextField { id: edKbdLegacy; Layout.fillWidth: true; placeholderText: "kbd_events" } SgTextField { id: edMouseLegacy; Layout.fillWidth: true; placeholderText: "mouse_events" } }
                        }

                        // TAB 4: Identity & DLC
                        ColumnLayout {
                            visible: ed.tabIdx === 4; Layout.fillWidth: true; spacing: 20
                            SgSection {
                                title: "EOS / Goldberg / GOG Galaxy"
                                SgSettingRow { label: "EOS UnlockDlcs"; helpText: I18n.tr("Unlocks all DLC entitlements in EOSEmu.", "EOSEmu içinde tüm DLC'leri açar."); SgSwitch { id: cbEosDlcs; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "EOS VoiceChat"; helpText: I18n.tr("Enables emulated EOS voice chat.", "EOS sesli sohbet öykünmesini açar."); SgSwitch { id: cbEosVoice; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "EOS Language"; SgTextField { id: edEosLang; Layout.preferredWidth: 180 } }
                                SgSettingRow { label: "EOS AppId"; SgTextField { id: edEosAppid; Layout.fillWidth: true } }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: "Goldberg unlock_all"; helpText: I18n.tr("Unlocks all Steam DLCs inside Goldberg.", "Goldberg içinde tüm Steam DLC'lerini açar."); SgSwitch { id: cbGbUnlock; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "Goldberg offline=1"; helpText: I18n.tr("Forces offline LAN mode.", "Çevrimdışı LAN modunu zorlar."); SgSwitch { id: cbGbOffline; text: I18n.tr("Enabled", "Açık") } }
                                SgSettingRow { label: "Goldberg Port"; helpText: I18n.tr("UDP broadcast port (default 47584).", "UDP keşif portu (varsayılan 47584)."); SgSpinBox { id: spGbPort; from: 1024; to: 65535; editable: true } }
                                SgSettingRow { label: "Goldberg Lang"; SgTextField { id: edGbLang; Layout.preferredWidth: 180 } }
                                Rectangle { Layout.fillWidth: true; Layout.preferredHeight: 1; color: Theme.border }
                                SgSettingRow { label: "Galaxy Lang"; SgTextField { id: edGalLang; Layout.preferredWidth: 180 } }
                                SgSettingRow { label: "Galaxy ProductId"; SgTextField { id: edGalPid; Layout.preferredWidth: 180 } }
                                SgSettingRow { label: "Galaxy Overlay"; SgSwitch { id: cbGalOvl; text: I18n.tr("Enabled", "Açık") } }
                            }
                            SgSection {
                                title: I18n.tr("Player Identity Slots", "Oyuncu Kimlik Yuvaları")
                                SgSettingRow { label: "P1"; SgTextField { id: edEpic0; Layout.fillWidth: true; placeholderText: "EpicId" } SgTextField { id: edPuid0; Layout.fillWidth: true; placeholderText: "PUID" } SgTextField { id: edGid0; Layout.fillWidth: true; placeholderText: "GalaxyId" } }
                                SgSettingRow { label: "P2"; SgTextField { id: edEpic1; Layout.fillWidth: true } SgTextField { id: edPuid1; Layout.fillWidth: true } SgTextField { id: edGid1; Layout.fillWidth: true } }
                                SgSettingRow { label: "P3"; SgTextField { id: edEpic2; Layout.fillWidth: true } SgTextField { id: edPuid2; Layout.fillWidth: true } SgTextField { id: edGid2; Layout.fillWidth: true } }
                                SgSettingRow { label: "P4"; SgTextField { id: edEpic3; Layout.fillWidth: true } SgTextField { id: edPuid3; Layout.fillWidth: true } SgTextField { id: edGid3; Layout.fillWidth: true } }
                                RowLayout { spacing: 8; SgButton { text: I18n.tr("Reload Overlay", "Katmanı Yenile"); onClicked: ed.loadEmuCfg() } SgButton { variant: "primary"; text: I18n.tr("Apply Identity & DLC", "Kimlik ve DLC Uygula"); onClicked: ed.applyEmuCfg() } }
                            }
                        }

                        // TAB 5: Env
                        SgSection {
                            visible: ed.tabIdx === 5
                            title: I18n.tr("Game Environment Variables", "Oyun Ortam Değişkenleri")
                            RowLayout { spacing: 8; SgButton { text: I18n.tr("Add Row", "Satır Ekle"); onClicked: envModel.append({ envKey: "", envVal: "" }) } SgButton { variant: "danger"; text: I18n.tr("Remove Selected", "Seçiliyi Sil"); onClicked: { if (envView.currentIndex >= 0) envModel.remove(envView.currentIndex) } } Item { Layout.fillWidth: true } }
                            ListView {
                                id: envView; interactive: false; Layout.fillWidth: true; Layout.preferredHeight: Math.max(120, envModel.count * 42); clip: true; boundsBehavior: Flickable.StopAtBounds; spacing: 8; model: envModel
                                delegate: RowLayout {
                                    id: eRow; required property int index; required property string envKey; required property string envVal
                                    width: ListView.view ? ListView.view.width : 400; spacing: 8
                                    SgTextField { Layout.preferredWidth: Math.min(240, eRow.width * 0.42); text: eRow.envKey; placeholderText: "KEY"; onTextEdited: envModel.setProperty(eRow.index, "envKey", text); onActiveFocusChanged: { if (activeFocus) envView.currentIndex = eRow.index } }
                                    SgTextField { Layout.fillWidth: true; text: eRow.envVal; placeholderText: "VALUE"; onTextEdited: envModel.setProperty(eRow.index, "envVal", text); onActiveFocusChanged: { if (activeFocus) envView.currentIndex = eRow.index } }
                                }
                            }
                        }

                        // TAB 6: Raw JSON
                        SgSection {
                            visible: ed.tabIdx === 6
                            title: I18n.tr("Raw Configuration JSON", "Ham Yapılandırma JSON")
                            RowLayout { SgButton { text: I18n.tr("Generate from Form", "Formdan Üret"); onClicked: { const d = ed.collectDict(true); if (!d) return; ed.loading = true; jsonEdit.text = JSON.stringify(d, null, 2); ed.loading = false; ed.jsonDirty = false } } Item { Layout.fillWidth: true } }
                            Basic.TextArea {
                                id: jsonEdit; Layout.fillWidth: true; Layout.preferredHeight: 440; font.family: Theme.monoFamily; font.pixelSize: Theme.fontSm; color: Theme.text; wrapMode: Basic.TextArea.NoWrap
                                onTextChanged: { if (!ed.loading) ed.jsonDirty = true }
                                background: Rectangle { color: Theme.bg; radius: Theme.radiusMd; border.width: 1; border.color: Theme.border }
                            }
                        }
                    }
                }
            }
        }
    }

    Dialogs.FolderDialog { id: dirDlg; onAccepted: ed.applyPicked(ed.pickTarget, backend.urlToPath(selectedFolder.toString())) }
    Dialogs.FileDialog { id: fileDlg; onAccepted: ed.applyPicked(ed.pickTarget, backend.urlToPath(selectedFile.toString())) }
    Dialogs.FolderDialog { id: scanDirDlg; onAccepted: ed.applyPicked("scan", backend.urlToPath(selectedFolder.toString())) }
    Dialogs.FileDialog { id: exportRecipeDlg; fileMode: Dialogs.FileDialog.SaveFile; nameFilters: ["ZIP (*.zip)"]; onAccepted: ed.applyPicked("export_recipe", backend.urlToPath(selectedFile.toString())) }
    Basic.Dialog {
        id: saveConfirmDlg; modal: true; anchors.centerIn: parent; implicitWidth: 440; width: Math.min(440, ed.width - 40); standardButtons: Basic.Dialog.Ok | Basic.Dialog.Cancel
        title: I18n.tr("Confirm Risky Setting", "Riskli Ayarı Onayla")
        onAccepted: ed.doSave(ed.pendingSavePayload)
        contentItem: ColumnLayout { spacing: 8; Text { Layout.fillWidth: true; text: I18n.tr("rw_gameroot or allow_handler_hooks is enabled. This grants write access to the game root or handler hooks. Save anyway?", "rw_gameroot veya allow_handler_hooks açık. Bu, oyun köküne yazma erişimi veya handler hook'ları verir. Yine de kaydedilsin mi?"); color: Theme.text; font.pixelSize: Theme.fontSm; wrapMode: Text.WordWrap } }
        background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg }
    }
    Basic.Dialog {
        id: infoDialog; title: ed.msgTitle; modal: true; anchors.centerIn: parent; implicitWidth: 440; width: Math.min(440, ed.width - 40); standardButtons: Basic.Dialog.Ok
        contentItem: ColumnLayout { spacing: 12; Text { text: ed.msgBody; color: Theme.text; font.pixelSize: Theme.fontMd; wrapMode: Text.WordWrap; Layout.fillWidth: true } SgButton { visible: ed.msgOfferAdd && ed.slug.length > 0; variant: "primary"; text: I18n.tr("Run split-add now", "Şimdi split-add çalıştır"); onClicked: { infoDialog.close(); ed.runSlugAct("split-add", "split-add", []) } } }
        background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg }
    }

    TrustUpdateDialog {
        id: edTrustUpdateDlg
        backend: ed.backend
        diffModel: edTrustDiff
        slug: ed.slug
        onClosed: ed.trustDlgOpen = false
    }
}
