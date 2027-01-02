// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import io.splitgames.ui

Item {
    id: perfRoot
    required property var backend
    required property string slug

    property bool editable: false
    property bool loaded: false
    property string errMsg: ""

    Layout.fillWidth: true
    visible: perfRoot.slug.length > 0
    implicitHeight: visible ? perfSection.implicitHeight : 0

    function setCombo(cb, val, fallback) {
        const idx = cb.find(String(val || fallback))
        cb.currentIndex = idx >= 0 ? idx : Math.max(0, cb.find(fallback))
    }

    function applyPerf(p) {
        if (!p || !p.performance) {
            perfRoot.loaded = false
            perfRoot.editable = false
            perfRoot.errMsg = I18n.tr("Performance settings could not be loaded.", "Performans ayarları yüklenemedi.")
            return
        }
        perfRoot.editable = !!p.editable
        perfRoot.loaded = true
        perfRoot.errMsg = ""
        spLegacy.value = Number(p.performance.cgroups_weight || 0)
        spCpu.value = Number(p.performance.cgroups_cpu_weight || 0)
        spIo.value = Number(p.performance.cgroups_io_weight || 0)
        setCombo(cbUpscaler, p.performance.default_upscaler || "none", "none")
        tfSharpness.text = p.performance.sharpness !== null && p.performance.sharpness !== undefined ? String(p.performance.sharpness) : ""
        tfScale.text = p.performance.render_scale_default !== null && p.performance.render_scale_default !== undefined ? String(p.performance.render_scale_default) : ""
        tfDevice.text = String(p.performance.prefer_vk_device || "")
        swAllow.checked = !!p.performance.allow_frame_gen
        setCombo(cbFrameGen, p.performance.frame_gen_tool || "none", "none")
        swAttested.checked = !!p.performance.frame_gen_user_attested
    }

    function reload() {
        if (!perfRoot.slug) return
        let parsed = {}
        try { parsed = JSON.parse(String(perfRoot.backend.loadPerformanceJson(perfRoot.slug) || "{}")) } catch (e) {
            perfRoot.loaded = false
            perfRoot.editable = false
            perfRoot.errMsg = I18n.tr("Performance settings could not be parsed.", "Performans ayarları ayrıştırılamadı.")
            return
        }
        if (!parsed || !parsed.ok) {
            perfRoot.loaded = false
            perfRoot.editable = false
            perfRoot.errMsg = String(parsed.error || I18n.tr("Performance settings could not be loaded.", "Performans ayarları yüklenemedi."))
            return
        }
        applyPerf(parsed)
    }

    function collect() {
        const numOrNull = (v) => { const s = String(v ?? "").trim(); if (s === "") return null; const n = Number(s); return Number.isFinite(n) ? n : null }
        const sharpness = numOrNull(tfSharpness.text)
        const scale = numOrNull(tfScale.text)
        const weight = (v) => { const n = parseInt(v, 10) || 0; return n > 0 ? n : null }
        const tool = cbFrameGen.currentText
        return {
            cgroups_weight: weight(spLegacy.value),
            cgroups_cpu_weight: weight(spCpu.value),
            cgroups_io_weight: weight(spIo.value),
            default_upscaler: cbUpscaler.currentText,
            sharpness: (sharpness !== null && sharpness >= 0 && sharpness <= 20) ? sharpness : null,
            render_scale_default: (scale !== null && scale >= 1 && scale <= 4) ? scale : null,
            prefer_vk_device: tfDevice.text.trim() || null,
            allow_frame_gen: swAllow.checked,
            frame_gen_tool: tool,
            frame_gen_user_attested: swAttested.checked,
            frame_gen_version: tool === "lsfg-vk" ? "2.1.0" : (tool === "mako" ? "5.9.0" : null)
        }
    }

    function save() {
        if (!perfRoot.slug || !perfRoot.editable) return
        const err = String(perfRoot.backend.savePerformanceJson(perfRoot.slug, JSON.stringify(collect())) || "")
        if (err.length > 0) {
            perfRoot.errMsg = err
            return
        }
        reload()
    }

    onSlugChanged: reload()

    Component.onCompleted: reload()

    SgSection {
        id: perfSection
        title: I18n.tr("Recipe Performance", "Tarif Performansı")
        subtitle: perfRoot.editable
            ? I18n.tr("Saved to the user-owned recipe.toml [performance] table; validated before writing.", "Kullanıcının sahip olduğu recipe.toml [performance] tablosuna kaydedilir; yazmadan önce doğrulanır.")
            : I18n.tr("Built-in recipe: performance settings are read-only.", "Dahili tarif: performans ayarları salt okunur.")

        Rectangle {
            visible: perfRoot.errMsg.length > 0
            Layout.fillWidth: true
            implicitHeight: errText.implicitHeight + 14
            radius: Theme.radiusMd
            color: Theme.dangerSoft
            border.width: 1
            border.color: Theme.danger
            Text {
                id: errText
                anchors.fill: parent
                anchors.margins: 7
                text: perfRoot.errMsg
                color: Theme.danger
                font.pixelSize: Theme.fontXs
                wrapMode: Text.WordWrap
            }
        }

        SgSettingRow {
            label: I18n.tr("Legacy weight (both)", "Eski ağırlık (her iki)")
            helpText: I18n.tr("cgroups v2 weight applied to both CPU and IO when split weights are unset. 0 = unset.", "CPU ve IO ağırlıklarının ayrı belirtilmediği durumda her ikisine uygulanan cgroups v2 ağırlığı. 0 = belirtilmemiş.")
            SgSpinBox { id: spLegacy; from: 0; to: 10000; editable: true; enabled: perfRoot.editable }
        }
        SgSettingRow {
            label: I18n.tr("CPU weight", "CPU ağırlığı")
            helpText: I18n.tr("cgroups v2 cpu.weight (1–10000). 0 = unset.", "cgroups v2 cpu.weight (1–10000). 0 = belirtilmemiş.")
            SgSpinBox { id: spCpu; from: 0; to: 10000; editable: true; enabled: perfRoot.editable }
        }
        SgSettingRow {
            label: I18n.tr("IO weight", "IO ağırlığı")
            helpText: I18n.tr("cgroups v2 io.weight (1–10000). 0 = unset.", "cgroups v2 io.weight (1–10000). 0 = belirtilmemiş.")
            SgSpinBox { id: spIo; from: 0; to: 10000; editable: true; enabled: perfRoot.editable }
        }
        SgSettingRow {
            label: I18n.tr("Default upscaler", "Varsayılan ölçekleyici")
            helpText: I18n.tr("gamescope upscaling filter.", "gamescope ölçekleme filtresi.")
            SgComboBox { id: cbUpscaler; model: ["none", "fsr", "nis", "sgsr", "integer"]; enabled: perfRoot.editable }
        }
        SgSettingRow {
            label: I18n.tr("Sharpness", "Keskinlik")
            helpText: I18n.tr("gamescope --sharpness (0–20). Empty = unset.", "gamescope --sharpness (0–20). Boş = belirtilmemiş.")
            SgTextField { id: tfSharpness; Layout.fillWidth: true; placeholderText: "0.0 – 20.0"; enabled: perfRoot.editable; validator: RegularExpressionValidator { regularExpression: /^[0-9]*\.?[0-9]*$/ } }
        }
        SgSettingRow {
            label: I18n.tr("Render scale", "Render ölçeği")
            helpText: I18n.tr("gamescope -m maximum scale factor (0–4]. Empty = unset.", "gamescope -m maksimum ölçek çarpanı (0–4]. Boş = belirtilmemiş.")
            SgTextField { id: tfScale; Layout.fillWidth: true; placeholderText: "1.0 – 4.0"; enabled: perfRoot.editable; validator: RegularExpressionValidator { regularExpression: /^[0-9]*\.?[0-9]*$/ } }
        }
        SgSettingRow {
            label: I18n.tr("Prefer Vulkan device", "Vulkan cihazını tercih et")
            helpText: I18n.tr("PCI id like 1002:7300. Empty = unset.", "1002:7300 gibi PCI kimliği. Boş = belirtilmemiş.")
            SgTextField { id: tfDevice; Layout.fillWidth: true; placeholderText: "1002:7300"; enabled: perfRoot.editable; validator: RegularExpressionValidator { regularExpression: /^[0-9a-fA-F]{4}:[0-9a-fA-F]{4}$/ } }
        }
        SgSettingRow {
            label: I18n.tr("Allow frame generation", "Frame üretimine izin ver")
            helpText: I18n.tr("Opt-in only. The tool itself is never distributed.", "Yalnızca isteğe bağlı. Araç kendisi asla dağıtılmaz.")
            SgSwitch { id: swAllow; enabled: perfRoot.editable }
        }
        SgSettingRow {
            label: I18n.tr("Frame-gen tool", "Frame-gen aracı")
            helpText: I18n.tr("Pinned versions: lsfg-vk 2.1.0, MAKO 5.9.0.", "Sabit sürümler: lsfg-vk 2.1.0, MAKO 5.9.0.")
            SgComboBox { id: cbFrameGen; model: ["none", "lsfg-vk", "mako"]; enabled: perfRoot.editable }
        }
        SgSettingRow {
            label: I18n.tr("User attested installation", "Kullanıcı kurulumu onayladı")
            helpText: I18n.tr("Required when a frame-gen tool is selected.", "Frame-gen aracı seçildiğinde gereklidir.")
            SgSwitch { id: swAttested; enabled: perfRoot.editable }
        }

        SgButton {
            text: I18n.tr("Save performance", "Performansı kaydet")
            variant: "primary"
            enabled: perfRoot.editable
            onClicked: perfRoot.save()
        }
    }
}
