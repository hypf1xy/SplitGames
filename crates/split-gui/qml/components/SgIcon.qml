import QtQuick
import QtQuick.Window
import io.splitgames.ui

Item {
    id: icon
    property string name: "library"
    property color strokeColor: Theme.text
    property real strokeWidth: 1.65
    property int size: 20

    implicitWidth: size
    implicitHeight: size
    width: size
    height: size

    function cssRgb(col) {
        // Hex, not rgba(): QtSvg rejects rgba() in stroke/fill attributes.
        if (!col) return "#000000"
        const hex = function(v) {
            let h = Math.round(Math.max(0, Math.min(1, v)) * 255).toString(16)
            return h.length < 2 ? "0" + h : h
        }
        return "#" + hex(col.r) + hex(col.g) + hex(col.b)
    }

    function iconBody(n, c, sw) {
        if (n === "library")
            return "<path d='M5 5v14M9.5 5v14M14 5.5l4.5 13.3' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "players")
            return "<circle cx='9' cy='8.5' r='3' stroke='" + c + "' stroke-width='" + sw + "'/><path d='M3.5 19c1.8-4 9.2-4 11 0' stroke='" + c + "' stroke-width='" + sw + "'/><path d='M16.5 7.3a2.2 2.2 0 0 1 0 4.4M15.8 14.8c2.2.2 3.8 1.7 4.7 4.2' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "gamepad")
            return "<rect x='3' y='7' width='18' height='10.5' rx='5' stroke='" + c + "' stroke-width='" + sw + "'/><path d='M7.5 10.5V14M5.8 12.25h3.4' stroke='" + c + "' stroke-width='" + sw + "'/><circle cx='15.2' cy='11.4' r='0.95' fill='" + c + "'/><circle cx='17.4' cy='13.1' r='0.95' fill='" + c + "'/>"
        if (n === "system")
            return "<path d='M3 12h4l3-6 4 12 3-6h4' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "settings")
            return "<circle cx='12' cy='12' r='3' stroke='" + c + "' stroke-width='" + sw + "'/><path d='M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.6.77 1.02 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z' stroke='" + c + "' stroke-width='" + (sw * 0.92) + "'/>"
        if (n === "search")
            return "<circle cx='11' cy='11' r='6' stroke='" + c + "' stroke-width='" + sw + "'/><path d='M15.6 15.6L20 20' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "folder")
            return "<path d='M3.5 7.5h6l2 2h9v9h-17z' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "scan")
            return "<path d='M4 9V5.5A1.5 1.5 0 0 1 5.5 4H9M15 4h3.5A1.5 1.5 0 0 1 20 5.5V9M20 15v3.5a1.5 1.5 0 0 1-1.5 1.5H15M9 20H5.5A1.5 1.5 0 0 1 4 18.5V15M7.5 12h9' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "terminal")
            return "<path d='M5 8l5 4-5 4M12 16h7' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "play")
            return "<polygon points='7,5 19,12 7,19' fill='" + c + "'/>"
        if (n === "stop")
            return "<rect x='6.5' y='6.5' width='11' height='11' rx='2' fill='" + c + "'/>"
        if (n === "swap")
            return "<path d='M5 9h14l-3.5-3.5M19 9l-3.5 3.5M19 15H5l3.5-3.5M5 15l3.5 3.5' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "check")
            return "<path d='M5 12.5l4.8 4.7L19 7.2' stroke='" + c + "' stroke-width='" + (sw + 0.5) + "'/>"
        if (n === "chevronDown")
            return "<path d='M6.5 9.5l5.5 5.5 5.5-5.5' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "chevronUp")
            return "<path d='M6.5 14.5L12 9l5.5 5.5' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "chevronRight")
            return "<path d='M9.5 6.5L15 12l-5.5 5.5' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "close")
            return "<path d='M7 7l10 10M17 7L7 17' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "minus")
            return "<path d='M6.5 12h11' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "maximize")
            return "<rect x='6.5' y='6.5' width='11' height='11' rx='1.5' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "restore")
            return "<rect x='5.5' y='8.5' width='9' height='9' rx='1.2' stroke='" + c + "' stroke-width='" + sw + "'/><path d='M9.5 8.5V6.5a1 1 0 0 1 1-1h7a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1h-2' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "fullscreen")
            return "<path d='M4 9V5.5A1.5 1.5 0 0 1 5.5 4H9M15 4h3.5A1.5 1.5 0 0 1 20 5.5V9M20 15v3.5a1.5 1.5 0 0 1-1.5 1.5H15M9 20H5.5A1.5 1.5 0 0 1 4 18.5V15' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "refresh")
            return "<path d='M19.2 12a7.2 7.2 0 1 1-2.1-5.1L19 8.8M19 4.8v4h-4' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "copy")
            return "<rect x='9' y='9' width='10.5' height='10.5' rx='2' stroke='" + c + "' stroke-width='" + sw + "'/><path d='M15 9V5.5a1 1 0 0 0-1-1H5.5a1 1 0 0 0-1 1V14a1 1 0 0 0 1 1H9' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "fixes")
            return "<path d='M12 3l7 3v5c0 4.8-3 8.4-7 10-4-1.6-7-5.2-7-10V6l7-3z' stroke='" + c + "' stroke-width='" + sw + "'/><path d='M9 12.2l2 2.1 4.2-4.4' stroke='" + c + "' stroke-width='" + sw + "'/>"
        if (n === "globe")
            return "<circle cx='12' cy='12' r='8.5' stroke='" + c + "' stroke-width='" + sw + "'/><path d='M3.8 12h16.4M12 3.5c3.5 3.6 3.5 13.4 0 17M12 3.5c-3.5 3.6-3.5 13.4 0 17' stroke='" + c + "' stroke-width='" + sw + "'/>"
        return "<circle cx='12' cy='12' r='8.5' stroke='" + c + "' stroke-width='" + sw + "'/><path d='M12 11.2V16' stroke='" + c + "' stroke-width='" + sw + "'/><circle cx='12' cy='8' r='0.95' fill='" + c + "'/>"
    }

    Image {
        anchors.fill: parent
        smooth: true
        fillMode: Image.PreserveAspectFit
        // Supersample: rasterize at 96px so downscaling to small sizes keeps AA crisp.
        sourceSize: Qt.size(96, 96)
        source: {
            const c = icon.cssRgb(icon.strokeColor)
            // Small sizes get an effective stroke <1px (1.65 * size / 24), which
            // anti-aliases into invisibility. Floor the effective stroke at ~1.6px.
            const sw = Math.max(icon.strokeWidth, 1.6 * 24 / Math.max(8, icon.size))
            const svg = "<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' fill='none' stroke-linecap='round' stroke-linejoin='round'>"
                + icon.iconBody(icon.name, c, sw) + "</svg>"
            return Qt.url("data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg))
        }
    }
}
