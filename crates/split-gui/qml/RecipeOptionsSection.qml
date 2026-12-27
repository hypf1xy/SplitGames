// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import io.splitgames.ui

Item {
    id: secRoot
    required property var backend
    required property string slug
    required property RecipeOptionsModel optionsModel
    property bool compact: false
    property bool padActive: false
    property int padRow: 0

    signal padToggleRequested()
    signal padRowSelected(int row)

    property string errMsg: ""

    readonly property bool hasOptions: optionsModel.count > 0
    visible: hasOptions
    Layout.fillWidth: true
    implicitHeight: hasOptions ? mainCol.implicitHeight : 0

    function formatHelp(optId, optType, defVal, choicesText, hasMin, minVal, hasMax, maxVal, pattern) {
        const parts = ["ID: " + optId]
        if (optType === "enum" && choicesText.length > 0) parts.push(I18n.tr("Choices", "Seçenekler") + ": " + choicesText)
        else if (optType === "int") {
            const lo = hasMin ? String(minVal) : "-∞"
            const hi = hasMax ? String(maxVal) : "+∞"
            parts.push(I18n.tr("Range", "Aralık") + ": " + lo + ".." + hi)
        } else if (optType === "string" && pattern.length > 0) {
            parts.push(I18n.tr("Pattern", "Desen") + ": " + pattern)
        }
        parts.push(I18n.t("common.default") + ": " + defVal)
        return parts.join(" · ")
    }

    function applyOption(optId, newValue) {
        if (!secRoot.slug) return false
        const err = String(secRoot.backend.setRecipeOption(secRoot.slug, optId, String(newValue)) || "")
        if (err.length > 0) {
            secRoot.errMsg = err
            return false
        }
        secRoot.errMsg = ""
        return true
    }

    function resetAll() {
        if (!secRoot.slug) return
        const err = String(secRoot.backend.resetRecipeOptions(secRoot.slug) || "")
        secRoot.errMsg = err
    }

    onSlugChanged: secRoot.errMsg = ""

    ColumnLayout {
        id: mainCol
        anchors.left: parent.left
        anchors.right: parent.right
        spacing: secRoot.compact ? 8 : 10

        // Compact header for LibraryPage inspector
        RowLayout {
            visible: secRoot.compact
            Layout.fillWidth: true
            spacing: 6

            Text {
                text: I18n.t("recopts.title")
                color: Theme.textMuted
                font.pixelSize: Theme.fontSm
                font.weight: Font.Medium
                elide: Text.ElideRight
            }

            Rectangle {
                visible: String(secRoot.optionsModel.tier || "").length > 0
                radius: Theme.radiusSm
                color: Theme.accentSoft
                border.width: 1
                border.color: Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.30)
                implicitWidth: tierLbl.implicitWidth + 10
                implicitHeight: 18
                Text {
                    id: tierLbl
                    anchors.centerIn: parent
                    text: secRoot.optionsModel.tier
                    color: Theme.accent
                    font.pixelSize: 10
                    font.weight: Font.DemiBold
                }
            }

            Item { Layout.fillWidth: true }

            SgButton {
                visible: secRoot.optionsModel.count > 0
                implicitHeight: 22
                leftPadding: 6
                rightPadding: 6
                variant: secRoot.padActive ? "secondary" : "ghost"
                checked: secRoot.padActive
                iconName: "gamepad"
                iconSize: 12
                tipText: I18n.t("recopts.pad_tip")
                onClicked: secRoot.padToggleRequested()
            }

            SgButton {
                implicitHeight: 22
                leftPadding: 6
                rightPadding: 6
                variant: "ghost"
                iconName: "refresh"
                iconSize: 12
                tipText: I18n.t("recopts.reset_tip")
                onClicked: secRoot.resetAll()
            }
        }

        // Full header + card for EditorPage
        SgSection {
            visible: !secRoot.compact
            title: I18n.t("recopts.title")
            subtitle: {
                const nm = secRoot.optionsModel.recipeName
                const ver = secRoot.optionsModel.recipeVersion
                const tr = secRoot.optionsModel.tier
                if (!nm) return ""
                return nm + (ver ? (" v" + ver) : "") + (tr ? (" · " + tr) : "")
            }

            RowLayout {
                Layout.fillWidth: true
                spacing: 8
                Text {
                    Layout.fillWidth: true
                    text: I18n.t("recopts.subtitle")
                    color: Theme.textMuted
                    font.pixelSize: Theme.fontSm
                    wrapMode: Text.WordWrap
                }
                SgButton {
                    text: I18n.t("common.reset")
                    iconName: "refresh"
                    tipText: I18n.t("recopts.reset_tip")
                    onClicked: secRoot.resetAll()
                }
            }

            Rectangle {
                visible: secRoot.errMsg.length > 0
                Layout.fillWidth: true
                implicitHeight: edErrText.implicitHeight + 14
                radius: Theme.radiusMd
                color: Theme.dangerSoft
                border.width: 1
                border.color: Theme.danger
                Text {
                    id: edErrText
                    anchors.fill: parent
                    anchors.margins: 7
                    text: secRoot.errMsg
                    color: Theme.danger
                    font.pixelSize: Theme.fontXs
                    wrapMode: Text.WordWrap
                }
            }

            Repeater {
                model: secRoot.optionsModel
                delegate: SgSettingRow {
                    id: fullRow
                    required property int index
                    required property string optId
                    required property string optType
                    required property string optLabel
                    required property string optValue
                    required property string optDefault
                    required property bool optHasMin
                    required property int optMin
                    required property bool optHasMax
                    required property int optMax
                    required property string optPattern
                    required property string optChoicesText

                    label: fullRow.optLabel
                    helpText: secRoot.formatHelp(
                        fullRow.optId, fullRow.optType, fullRow.optDefault,
                        fullRow.optChoicesText, fullRow.optHasMin, fullRow.optMin,
                        fullRow.optHasMax, fullRow.optMax, fullRow.optPattern
                    )

                    onOptValueChanged: {
                        if (fullSwitch.visible) fullSwitch.checked = (fullRow.optValue === "true")
                        if (fullCombo.visible) {
                            const idx = fullCombo.find(fullRow.optValue)
                            if (idx >= 0) fullCombo.currentIndex = idx
                        }
                        if (fullSpin.visible) fullSpin.value = parseInt(fullRow.optValue, 10) || 0
                        if (fullField.visible && !fullField.activeFocus) fullField.text = fullRow.optValue
                    }

                    SgSwitch {
                        id: fullSwitch
                        visible: fullRow.optType === "bool"
                        checked: fullRow.optValue === "true"
                        text: checked ? I18n.t("common.on") : I18n.t("common.off")
                        onToggled: {
                            if (!secRoot.applyOption(fullRow.optId, checked ? "true" : "false")) {
                                checked = (fullRow.optValue === "true")
                            }
                        }
                    }

                    SgComboBox {
                        id: fullCombo
                        visible: fullRow.optType === "enum"
                        Layout.preferredWidth: 180
                        model: secRoot.optionsModel.choicesAt(fullRow.index)
                        currentIndex: Math.max(0, model.indexOf(fullRow.optValue))
                        onActivated: {
                            if (!secRoot.applyOption(fullRow.optId, currentText)) {
                                const idx = find(fullRow.optValue)
                                if (idx >= 0) currentIndex = idx
                            }
                        }
                    }

                    SgSpinBox {
                        id: fullSpin
                        visible: fullRow.optType === "int"
                        from: fullRow.optHasMin ? fullRow.optMin : -100000000
                        to: fullRow.optHasMax ? fullRow.optMax : 100000000
                        editable: true
                        value: parseInt(fullRow.optValue, 10) || 0
                        onValueModified: {
                            if (!secRoot.applyOption(fullRow.optId, String(value))) {
                                value = parseInt(fullRow.optValue, 10) || 0
                            }
                        }
                    }

                    SgTextField {
                        id: fullField
                        visible: fullRow.optType === "string"
                        Layout.fillWidth: true
                        text: fullRow.optValue
                        placeholderText: fullRow.optDefault
                        onAccepted: {
                            if (!secRoot.applyOption(fullRow.optId, text)) {
                                text = fullRow.optValue
                            }
                        }
                    }

                    SgButton {
                        visible: fullRow.optType === "string"
                        text: I18n.t("common.apply")
                        enabled: fullField.text !== fullRow.optValue
                        onClicked: {
                            if (!secRoot.applyOption(fullRow.optId, fullField.text)) {
                                fullField.text = fullRow.optValue
                            }
                        }
                    }
                }
            }
        }

        // Compact error banner for LibraryPage inspector
        Rectangle {
            visible: secRoot.compact && secRoot.errMsg.length > 0
            Layout.fillWidth: true
            implicitHeight: libErrText.implicitHeight + 12
            radius: Theme.radiusMd
            color: Theme.dangerSoft
            border.width: 1
            border.color: Theme.danger
            Text {
                id: libErrText
                anchors.fill: parent
                anchors.margins: 6
                text: secRoot.errMsg
                color: Theme.danger
                font.pixelSize: Theme.fontXs
                wrapMode: Text.WordWrap
            }
        }

        // Compact rows for LibraryPage inspector
        ColumnLayout {
            visible: secRoot.compact
            Layout.fillWidth: true
            spacing: 8

            Repeater {
                model: secRoot.optionsModel
                delegate: Rectangle {
                    id: cmpRow
                    required property int index
                    required property string optId
                    required property string optType
                    required property string optLabel
                    required property string optValue
                    required property string optDefault
                    required property bool optHasMin
                    required property int optMin
                    required property bool optHasMax
                    required property int optMax
                    required property string optPattern
                    required property string optChoicesText

                    readonly property bool isPadHighlighted: secRoot.padActive && secRoot.padRow === cmpRow.index

                    Layout.fillWidth: true
                    implicitHeight: cmpCol.implicitHeight + 14
                    radius: Theme.radiusMd
                    color: cmpRow.isPadHighlighted
                           ? Theme.accentSoft
                           : Qt.rgba(Theme.elevated.r, Theme.elevated.g, Theme.elevated.b, 0.72)
                    border.width: cmpRow.isPadHighlighted ? 1.5 : 1
                    border.color: cmpRow.isPadHighlighted ? Theme.accent : Theme.border

                    onOptValueChanged: {
                        if (cmpSwitch.visible) cmpSwitch.checked = (cmpRow.optValue === "true")
                        if (cmpCombo.visible) {
                            const idx = cmpCombo.find(cmpRow.optValue)
                            if (idx >= 0) cmpCombo.currentIndex = idx
                        }
                        if (cmpSpin.visible) cmpSpin.value = parseInt(cmpRow.optValue, 10) || 0
                        if (cmpField.visible && !cmpField.activeFocus) cmpField.text = cmpRow.optValue
                    }

                    ColumnLayout {
                        id: cmpCol
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.top: parent.top
                        anchors.margins: 7
                        spacing: 6

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 6
                            Text {
                                Layout.fillWidth: true
                                text: cmpRow.optLabel
                                color: Theme.text
                                font.pixelSize: Theme.fontSm
                                font.weight: Font.Medium
                                elide: Text.ElideRight
                            }
                            SgInfoTip {
                                tipText: secRoot.formatHelp(
                                    cmpRow.optId, cmpRow.optType, cmpRow.optDefault,
                                    cmpRow.optChoicesText, cmpRow.optHasMin, cmpRow.optMin,
                                    cmpRow.optHasMax, cmpRow.optMax, cmpRow.optPattern
                                )
                            }
                            SgSwitch {
                                id: cmpSwitch
                                visible: cmpRow.optType === "bool"
                                checked: cmpRow.optValue === "true"
                                onToggled: {
                                    secRoot.padRowSelected(cmpRow.index)
                                    if (!secRoot.applyOption(cmpRow.optId, checked ? "true" : "false")) {
                                        checked = (cmpRow.optValue === "true")
                                    }
                                }
                            }
                        }

                        SgComboBox {
                            id: cmpCombo
                            visible: cmpRow.optType === "enum"
                            Layout.fillWidth: true
                            implicitHeight: 30
                            model: secRoot.optionsModel.choicesAt(cmpRow.index)
                            currentIndex: Math.max(0, model.indexOf(cmpRow.optValue))
                            onActivated: {
                                if (!secRoot.applyOption(cmpRow.optId, currentText)) {
                                    const idx = find(cmpRow.optValue)
                                    if (idx >= 0) currentIndex = idx
                                }
                            }
                        }

                        SgSpinBox {
                            id: cmpSpin
                            visible: cmpRow.optType === "int"
                            Layout.fillWidth: true
                            implicitHeight: 30
                            from: cmpRow.optHasMin ? cmpRow.optMin : -100000000
                            to: cmpRow.optHasMax ? cmpRow.optMax : 100000000
                            editable: true
                            value: parseInt(cmpRow.optValue, 10) || 0
                            onValueModified: {
                                if (!secRoot.applyOption(cmpRow.optId, String(value))) {
                                    value = parseInt(cmpRow.optValue, 10) || 0
                                }
                            }
                        }

                        RowLayout {
                            visible: cmpRow.optType === "string"
                            Layout.fillWidth: true
                            spacing: 6
                            SgTextField {
                                id: cmpField
                                Layout.fillWidth: true
                                implicitHeight: 30
                                text: cmpRow.optValue
                                placeholderText: cmpRow.optDefault
                                onAccepted: {
                                    if (!secRoot.applyOption(cmpRow.optId, text)) {
                                        text = cmpRow.optValue
                                    }
                                }
                            }
                            SgButton {
                                implicitHeight: 30
                                leftPadding: 10
                                rightPadding: 10
                                text: I18n.t("common.apply")
                                enabled: cmpField.text !== cmpRow.optValue
                                onClicked: {
                                    if (!secRoot.applyOption(cmpRow.optId, cmpField.text)) {
                                        cmpField.text = cmpRow.optValue
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
