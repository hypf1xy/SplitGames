import QtQuick
import QtQuick.Window

Item {
    id: art
    property bool darkMode: true
    property bool active: true

    readonly property int rasW: Math.min(1920, Math.max(960, Math.ceil(Screen.width * Screen.devicePixelRatio * 0.75)))
    readonly property int rasH: Math.min(1080, Math.max(540, Math.ceil(Screen.height * Screen.devicePixelRatio * 0.75)))

    Image {
        anchors.fill: parent
        fillMode: Image.PreserveAspectCrop
        asynchronous: true
        smooth: true
        mipmap: false
        sourceSize: Qt.size(art.rasW, art.rasH)
        source: {
            if (!art.active) return ""
            const svg = "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 1920 1080' preserveAspectRatio='xMidYMid slice'>"
                + "<defs>"
                + "<radialGradient id='gR' cx='97%' cy='48%' r='42%'>"
                + "<stop offset='0%' stop-color='rgb(138,100,76)' stop-opacity='0.62'/>"
                + "<stop offset='48%' stop-color='rgb(66,48,38)' stop-opacity='0.34'/>"
                + "<stop offset='100%' stop-color='rgb(18,17,19)' stop-opacity='0'/>"
                + "</radialGradient>"
                + "<radialGradient id='gB' cx='44%' cy='102%' r='46%'>"
                + "<stop offset='0%' stop-color='rgb(142,104,80)' stop-opacity='0.52'/>"
                + "<stop offset='52%' stop-color='rgb(58,43,35)' stop-opacity='0.26'/>"
                + "<stop offset='100%' stop-color='rgb(18,17,19)' stop-opacity='0'/>"
                + "</radialGradient>"
                + "<linearGradient id='h1' x1='0%' y1='0%' x2='100%' y2='0%'>"
                + "<stop offset='0%' stop-color='rgb(235,195,166)' stop-opacity='0'/>"
                + "<stop offset='45%' stop-color='rgb(235,195,166)' stop-opacity='0.14'/>"
                + "<stop offset='100%' stop-color='rgb(235,195,166)' stop-opacity='0.20'/>"
                + "</linearGradient>"
                + "<linearGradient id='h2' x1='0%' y1='0%' x2='100%' y2='0%'>"
                + "<stop offset='0%' stop-color='rgb(235,195,166)' stop-opacity='0'/>"
                + "<stop offset='40%' stop-color='rgb(235,195,166)' stop-opacity='0.22'/>"
                + "<stop offset='100%' stop-color='rgb(235,195,166)' stop-opacity='0.18'/>"
                + "</linearGradient>"
                + "<linearGradient id='v1' x1='0%' y1='0%' x2='0%' y2='100%'>"
                + "<stop offset='0%' stop-color='rgb(235,195,166)' stop-opacity='0'/>"
                + "<stop offset='38%' stop-color='rgb(235,195,166)' stop-opacity='0.18'/>"
                + "<stop offset='78%' stop-color='rgb(235,195,166)' stop-opacity='0.20'/>"
                + "<stop offset='100%' stop-color='rgb(235,195,166)' stop-opacity='0'/>"
                + "</linearGradient>"
                + "<linearGradient id='v2' x1='0%' y1='0%' x2='0%' y2='100%'>"
                + "<stop offset='0%' stop-color='rgb(235,195,166)' stop-opacity='0'/>"
                + "<stop offset='32%' stop-color='rgb(235,195,166)' stop-opacity='0.28'/>"
                + "<stop offset='72%' stop-color='rgb(235,195,166)' stop-opacity='0.22'/>"
                + "<stop offset='100%' stop-color='rgb(235,195,166)' stop-opacity='0'/>"
                + "</linearGradient>"
                + "<linearGradient id='diag' x1='0%' y1='100%' x2='100%' y2='0%'>"
                + "<stop offset='0%' stop-color='rgb(235,195,166)' stop-opacity='0.34'/>"
                + "<stop offset='58%' stop-color='rgb(235,195,166)' stop-opacity='0.30'/>"
                + "<stop offset='100%' stop-color='rgb(235,195,166)' stop-opacity='0.06'/>"
                + "</linearGradient>"
                + "</defs>"
                + "<rect width='1920' height='1080' fill='rgb(18,17,19)'/>"
                + "<rect width='1920' height='1080' fill='url(#gR)'/>"
                + "<rect width='1920' height='1080' fill='url(#gB)'/>"
                + "<line x1='1040' y1='340' x2='1920' y2='340' stroke='url(#h1)' stroke-width='1.1'/>"
                + "<line x1='760' y1='696' x2='1920' y2='696' stroke='url(#h2)' stroke-width='1.2'/>"
                + "<line x1='1300' y1='120' x2='1300' y2='1080' stroke='url(#v1)' stroke-width='1.1'/>"
                + "<line x1='1594' y1='60' x2='1594' y2='1080' stroke='url(#v2)' stroke-width='1.2'/>"
                + "<line x1='1184' y1='1080' x2='1920' y2='384' stroke='url(#diag)' stroke-width='1.35'/>"
                + "</svg>"
            return Qt.url("data:image/svg+xml;utf8," + encodeURIComponent(svg))
        }
        opacity: art.darkMode ? 0.94 : 0.14
    }
}
