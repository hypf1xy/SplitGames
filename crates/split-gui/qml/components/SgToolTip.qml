import QtQuick
import QtQuick.Controls.Basic as Basic
import io.splitgames.ui

Basic.ToolTip {
    id: tip
    property Item anchorTarget: null
    property real maxWidth: 280

    delay: Theme.tooltipDelay
    timeout: Theme.tooltipTimeout
    leftPadding: 11
    rightPadding: 11
    topPadding: 8
    bottomPadding: 8
    popupType: Basic.Popup.Item
    closePolicy: Basic.Popup.CloseOnEscape | Basic.Popup.CloseOnPressOutsideParent

    Text {
        id: measure
        visible: false
        text: tip.text
        font.pixelSize: Theme.fontSm
    }

    readonly property real innerW: Math.max(20, Math.min(tip.maxWidth, Math.ceil(measure.implicitWidth)))

    implicitWidth: tip.innerW + tip.leftPadding + tip.rightPadding
    implicitHeight: Math.ceil(tipLabel.implicitHeight) + tip.topPadding + tip.bottomPadding

    onAboutToShow: {
        const ov = Basic.Overlay.overlay
        const tgt = tip.anchorTarget ? tip.anchorTarget : tip.parent
        if (!ov || !tgt) return
        const pt = tgt.mapToItem(ov, 0, 0)
        const w = tip.implicitWidth
        const h = tip.implicitHeight
        let tx = pt.x + (tgt.width - w) / 2
        tx = Math.max(8, Math.min(ov.width - w - 8, tx))
        let ty = pt.y - h - 8
        if (ty < 8) ty = Math.min(ov.height - h - 8, pt.y + tgt.height + 8)
        const refParent = tip.parent ? tip.parent : ov
        const local = ov.mapToItem(refParent, tx, ty)
        tip.x = Math.round(local.x)
        tip.y = Math.round(local.y)
    }

    contentItem: Text {
        id: tipLabel
        width: tip.innerW
        text: tip.text
        color: Theme.text
        font.pixelSize: Theme.fontSm
        wrapMode: Text.WordWrap
        lineHeight: 1.28
    }

    background: Rectangle {
        color: Theme.elevated
        border.width: 1
        border.color: Theme.borderStrong
        radius: Theme.radiusMd
    }
}
