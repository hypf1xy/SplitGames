import QtQuick

Item {
    id: preview
    property string slotsJson: "[]"
    property string monLabel: "1920x1080"
    property int picked: -1
    property var slotRects: []
    signal pairSwapRequested(int a, int b)

    implicitWidth: 336
    implicitHeight: 158

    readonly property var playerColors: ["#4f8cff", "#22c55e", "#f59e0b", "#ec4899"]

    onSlotsJsonChanged: {
        const arr = parseSlots()
        if (picked >= arr.length) picked = -1
        canvas.requestPaint()
    }
    onMonLabelChanged: canvas.requestPaint()
    onPickedChanged: canvas.requestPaint()
    onWidthChanged: canvas.requestPaint()
    onHeightChanged: canvas.requestPaint()

    function parseSlots() {
        try {
            const p = JSON.parse(slotsJson || "[]")
            return Array.isArray(p) ? p : []
        } catch (e) {
            return []
        }
    }

    function clearPick() {
        picked = -1
    }

    function elideText(ctx, text, maxW) {
        if (ctx.measureText(text).width <= maxW) return text
        let s = text
        while (s.length > 1 && ctx.measureText(s + "…").width > maxW) {
            s = s.substring(0, s.length - 1)
        }
        return s + "…"
    }

    Canvas {
        id: canvas
        anchors.fill: parent
        antialiasing: true

        onPaint: {
            const ctx = getContext("2d")
            const w = width
            const h = height
            ctx.reset()

            // Arka plan kutusu
            ctx.fillStyle = "#10131a"
            ctx.strokeStyle = "#2e3548"
            ctx.lineWidth = 1
            ctx.beginPath()
            ctx.roundedRect(1, 1, w - 2, h - 2, 10, 10)
            ctx.fill()
            ctx.stroke()

            const slots = preview.parseSlots()
            const rects = []
            if (slots.length === 0) {
                preview.slotRects = rects
                return
            }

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
            const padX = 12, padTop = 22, padBot = 10
            const aw = Math.max(40, w - padX * 2)
            const ah = Math.max(40, h - padTop - padBot)
            const sc = Math.min(aw / tw, ah / th)
            const ox = padX + Math.floor((aw - tw * sc) / 2)
            const oy = padTop + Math.floor((ah - th * sc) / 2)

            ctx.fillStyle = "#7f8aa3"
            ctx.font = "bold 10px sans-serif"
            ctx.textAlign = "center"
            ctx.textBaseline = "middle"
            ctx.fillText(preview.monLabel, w / 2, 11)

            for (let idx = 0; idx < slots.length; idx++) {
                const s = slots[idx]
                const rx = ox + Math.round((s.x - minX) * sc) + 2
                const ry = oy + Math.round((s.y - minY) * sc) + 2
                const rw = Math.max(24, Math.round(s.w * sc) - 4)
                const rh = Math.max(24, Math.round(s.h * sc) - 4)
                rects.push({ x: rx, y: ry, w: rw, h: rh, idx: idx })

                const col = preview.playerColors[idx % preview.playerColors.length]
                ctx.fillStyle = col
                ctx.globalAlpha = (idx === preview.picked) ? 0.47 : 0.27
                ctx.beginPath()
                ctx.roundedRect(rx, ry, rw, rh, 6, 6)
                ctx.fill()

                ctx.globalAlpha = 1.0
                ctx.strokeStyle = (idx === preview.picked) ? "#ffffff" : col
                ctx.lineWidth = (idx === preview.picked) ? 2 : 1
                ctx.beginPath()
                ctx.roundedRect(rx, ry, rw, rh, 6, 6)
                ctx.stroke()

                const cy = ry + rh / 2
                ctx.font = "bold 11px sans-serif"
                ctx.fillStyle = "#f5f7fc"
                ctx.fillText(preview.elideText(ctx, "P" + s.slot + " · " + (s.profile || ""), rw - 8), rx + rw / 2, cy - 12)

                let resTxt = s.w + "x" + s.h
                if (s.stretch) resTxt = s.iw + "x" + s.ih + " -> " + resTxt
                ctx.font = "10px sans-serif"
                ctx.fillStyle = "#d2dcf0"
                ctx.fillText(preview.elideText(ctx, resTxt, rw - 8), rx + rw / 2, cy + 3)

                if (rh >= 52) {
                    ctx.fillStyle = "#9eb0d1"
                    ctx.fillText(preview.elideText(ctx, s.pad_short || "no pad", rw - 8), rx + rw / 2, cy + 17)
                }
            }
            preview.slotRects = rects
        }
    }

    MouseArea {
        anchors.fill: parent
        cursorShape: Qt.PointingHandCursor
        onClicked: (mouse) => {
            const slots = preview.parseSlots()
            if (slots.length < 2) return
            let hit = -1
            for (let i = 0; i < preview.slotRects.length; i++) {
                const rc = preview.slotRects[i]
                if (mouse.x >= rc.x && mouse.x <= rc.x + rc.w && mouse.y >= rc.y && mouse.y <= rc.y + rc.h) {
                    hit = rc.idx
                    break
                }
            }
            if (hit < 0) return
            if (slots.length === 2) {
                preview.pairSwapRequested(0, 1)
                preview.picked = -1
            } else if (preview.picked < 0) {
                preview.picked = hit
            } else if (preview.picked === hit) {
                preview.picked = -1
            } else {
                const a = preview.picked
                preview.picked = -1
                preview.pairSwapRequested(a, hit)
            }
        }
    }
}
