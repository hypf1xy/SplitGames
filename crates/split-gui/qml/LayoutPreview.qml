import QtQuick
import io.splitgames.ui

Item {
    id: preview
    property string slotsJson: "[]"
    property string monLabel: "1920x1080"
    property int picked: -1
    property int hoveredIdx: -1
    property var slotRects: []
    property var parsedSlots: []
    signal pairSwapRequested(int a, int b)

    implicitWidth: 280
    implicitHeight: 132

    onSlotsJsonChanged: {
        const arr = parseSlots()
        parsedSlots = arr
        if (picked >= arr.length) picked = -1
        canvas.requestPaint()
    }
    onMonLabelChanged: canvas.requestPaint()
    onPickedChanged: canvas.requestPaint()
    onHoveredIdxChanged: canvas.requestPaint()
    onWidthChanged: canvas.requestPaint()
    onHeightChanged: canvas.requestPaint()

    Connections {
        target: Theme
        function onThemeIdChanged() { canvas.requestPaint() }
        function onActiveChanged() { canvas.requestPaint() }
    }

    function parseSlots() {
        try {
            const p = JSON.parse(slotsJson || "[]")
            if (!Array.isArray(p)) return []
            return p.filter(s => s && typeof s.x === "number" && typeof s.y === "number" && typeof s.w === "number" && typeof s.h === "number" && typeof s.slot === "number")
        } catch (e) {
            return []
        }
    }
    function clearPick() { picked = -1 }
    Component.onCompleted: parsedSlots = parseSlots()

    Canvas {
        id: canvas
        anchors.fill: parent
        antialiasing: true

        onPaint: {
            const ctx = getContext("2d")
            const w = width, h = height
            ctx.reset()

            // Outer single rounded frame matching mockup
            ctx.save()
            ctx.beginPath()
            ctx.roundedRect(0.5, 0.5, w - 1, h - 1, 10, 10)
            ctx.fillStyle = Theme.elevated
            ctx.fill()
            ctx.clip()

            const slots = preview.parsedSlots
            const rects = []
            if (slots.length === 0) {
                preview.slotRects = rects
                ctx.restore()
                ctx.strokeStyle = Theme.border
                ctx.lineWidth = 1
                ctx.beginPath()
                ctx.roundedRect(0.5, 0.5, w - 1, h - 1, 10, 10)
                ctx.stroke()
                return
            }

            if (!slots[0] || typeof slots[0].x !== "number" || typeof slots[0].y !== "number" || typeof slots[0].w !== "number" || typeof slots[0].h !== "number") return
            let minX = slots[0].x, minY = slots[0].y
            let maxX = slots[0].x + slots[0].w, maxY = slots[0].y + slots[0].h
            for (let i = 1; i < slots.length; i++) {
                minX = Math.min(minX, slots[i].x)
                minY = Math.min(minY, slots[i].y)
                maxX = Math.max(maxX, slots[i].x + slots[i].w)
                maxY = Math.max(maxY, slots[i].y + slots[i].h)
            }
            const tw = Math.max(1, maxX - minX)
            const th = Math.max(1, maxY - minY)

            for (let idx = 0; idx < slots.length; idx++) {
                const s = slots[idx]
                if (!s || typeof s.x !== "number" || typeof s.y !== "number" || typeof s.w !== "number" || typeof s.h !== "number") continue
                const rx = ((s.x - minX) / tw) * w
                const ry = ((s.y - minY) / th) * h
                const rw = (s.w / tw) * w
                const rh = (s.h / th) * h
                rects.push({ x: rx, y: ry, w: rw, h: rh, idx: idx })

                const isPick = (idx === preview.picked)
                const isHov = (idx === preview.hoveredIdx)
                if (isPick || isHov) {
                    ctx.fillStyle = isPick ? Theme.accentSoft : Theme.hover
                    ctx.fillRect(rx, ry, rw, rh)
                }

                // Crisp single hairline inner dividers
                ctx.strokeStyle = isPick ? Theme.accent : Theme.border
                ctx.lineWidth = isPick ? 1.5 : 1
                ctx.strokeRect(Math.round(rx) + 0.5, Math.round(ry) + 0.5, Math.round(rw) - 1, Math.round(rh) - 1)

                ctx.textAlign = "center"
                ctx.textBaseline = "middle"
                ctx.fillStyle = isPick ? Theme.accent : Theme.text
                ctx.font = "500 13px sans-serif"
                ctx.fillText("P" + s.slot, rx + rw / 2, ry + rh / 2)
            }
            ctx.restore()

            ctx.strokeStyle = Theme.border
            ctx.lineWidth = 1
            ctx.beginPath()
            ctx.roundedRect(0.5, 0.5, w - 1, h - 1, 10, 10)
            ctx.stroke()
            preview.slotRects = rects
        }
    }

    MouseArea {
        id: ma
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        function hitAt(mx, my) {
            for (let i = 0; i < preview.slotRects.length; i++) {
                const rc = preview.slotRects[i]
                if (mx >= rc.x && mx <= rc.x + rc.w && my >= rc.y && my <= rc.y + rc.h) return rc.idx
            }
            return -1
        }
        onPositionChanged: (m) => { preview.hoveredIdx = hitAt(m.x, m.y) }
        onExited: preview.hoveredIdx = -1
        onClicked: (m) => {
            const slots = preview.parsedSlots
            if (slots.length < 2) return
            const hit = hitAt(m.x, m.y)
            if (hit < 0) return
            if (slots.length === 2) { preview.pairSwapRequested(0, 1); preview.picked = -1 }
            else if (preview.picked < 0) preview.picked = hit
            else if (preview.picked === hit) preview.picked = -1
            else { const a = preview.picked; preview.picked = -1; preview.pairSwapRequested(a, hit) }
        }
    }

    SgToolTip {
        anchorTarget: preview
        visible: ma.containsMouse
        text: {
            const slots = preview.parsedSlots
            if (preview.hoveredIdx >= 0 && preview.hoveredIdx < slots.length) {
                const s = slots[preview.hoveredIdx]
                if (!s || typeof s.slot !== "number" || typeof s.w !== "number" || typeof s.h !== "number") return preview.monLabel + " — " + I18n.t("lib.layout_hint")
                return "P" + s.slot + " · " + (s.profile || "") + " · " + s.w + "×" + s.h
                    + " · " + (s.pad_short || I18n.t("lib.no_pads"))
                    + "\n" + I18n.t("lib.layout_hint")
            }
            return preview.monLabel + " — " + I18n.t("lib.layout_hint")
        }
    }
}
