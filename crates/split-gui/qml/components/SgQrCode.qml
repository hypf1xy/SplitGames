// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import io.splitgames.ui

// Renders a QR matrix (JSON from the backend's qrMatrixJson) as dark modules on a
// light background regardless of the active theme. The 4-module quiet zone is
// baked into the matrix. The payload text is shown and can be copied to the
// clipboard via backend.copyText.
ColumnLayout {
    id: qrRoot
    required property var backend
    property string payload: ""
    property string matrixJson: ""
    property int renderSize: 232

    Layout.fillWidth: true
    spacing: 8
    visible: matrixJson.length > 0 && validSize

    readonly property var matrix: {
        if (matrixJson.length === 0) return null
        try {
            const m = JSON.parse(matrixJson)
            if (!m || !Array.isArray(m.rows) || !Number.isFinite(m.size) || m.size <= 0 || m.rows.length !== m.size) return null
            return m
        } catch (e) { return null }
    }
    readonly property bool validSize: Number.isInteger(renderSize) && renderSize > 0
    readonly property int moduleCount: matrix ? matrix.size : 0
    readonly property int cell: moduleCount > 0 ? Math.max(2, Math.floor(renderSize / moduleCount)) : 0
    readonly property int canvasSize: cell * moduleCount

    // Repaint the canvas whenever a new QR payload is bound in.
    Connections {
        target: qrRoot
        function onMatrixJsonChanged() { qrCanvas.requestPaint() }
    }

    Rectangle {
        clip: true
        Layout.alignment: Qt.AlignHCenter
        Layout.preferredWidth: qrRoot.canvasSize
        Layout.preferredHeight: qrRoot.canvasSize
        radius: Theme.radiusSm
        color: "#FFFFFF"
        border.width: 1
        border.color: Theme.border
        visible: qrRoot.canvasSize > 0

        Canvas {
            clip: true
            id: qrCanvas
            anchors.centerIn: parent
            width: parent.width
            height: parent.height
            onWidthChanged: requestPaint()
            onHeightChanged: requestPaint()
            onPaint: {
                const ctx = getContext("2d")
                ctx.fillStyle = "#FFFFFF"
                ctx.fillRect(0, 0, width, height)
                const m = qrRoot.matrix
                if (!m || !m.rows) return
                const cell = qrRoot.cell
                ctx.fillStyle = "#101010"
                for (let r = 0; r < m.rows.length; r++) {
                    const row = String(m.rows[r])
                    for (let c = 0; c < row.length; c++) {
                        if (row[c] === "1") ctx.fillRect(c * cell, r * cell, cell, cell)
                    }
                }
            }
        }
    }

    Text {
        Layout.fillWidth: true
        text: qrRoot.payload
        color: Theme.textMuted
        font.pixelSize: Theme.fontXs
        font.family: Theme.monoFamily
        wrapMode: Text.WrapAnywhere
        maximumLineCount: 3
        elide: Text.ElideMiddle
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: 8

        Item { Layout.fillWidth: true }

        SgButton {
            iconName: "copy"
            iconSize: 14
            implicitHeight: 30
            text: I18n.t("common.copy")
            visible: qrRoot.payload.length > 0
            onClicked: qrRoot.backend.copyText(qrRoot.payload, I18n.t("trust.qr_copied"))
        }
    }
}