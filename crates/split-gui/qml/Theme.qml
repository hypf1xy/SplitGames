pragma Singleton
import QtQuick

QtObject {
    id: theme
    property string themeId: "obsidian"

    readonly property var presets: ({
        obsidian: {
            isDark: true, bg: "#111214", surface: "#16171A", elevated: "#1C1E22",
            hover: "#24262C", pressed: "#2C2F36", border: "#2A2D34", borderStrong: "#3C404A",
            accent: "#EBC3A6", accentHover: "#F2D2BA", accentSoft: "#2B231D", accentInk: "#141210",
            text: "#F0F1F4", textMuted: "#969AA6", textSubtle: "#848996",
            ok: "#7BC89C", okSoft: "#1B2922", warn: "#E8BA7D", warnSoft: "#2B241A",
            danger: "#E07B82", dangerSoft: "#2E1C1E", scrim: "#AA0B0C0E"
        },
        slate: {
            isDark: true, bg: "#101216", surface: "#15181E", elevated: "#1B1F27",
            hover: "#232833", pressed: "#2B313E", border: "#292F3B", borderStrong: "#3B4354",
            accent: "#9AB8E0", accentHover: "#B2C9EA", accentSoft: "#1D2634", accentInk: "#101319",
            text: "#EEF1F6", textMuted: "#939BAE", textSubtle: "#818A9E",
            ok: "#7BC89C", okSoft: "#1A2922", warn: "#E6C184", warnSoft: "#2A251B",
            danger: "#E07B82", dangerSoft: "#2E1C1E", scrim: "#AA0A0C10"
        },
        moss: {
            isDark: true, bg: "#101312", surface: "#151917", elevated: "#1B201E",
            hover: "#232926", pressed: "#2B322F", border: "#28302C", borderStrong: "#3A4540",
            accent: "#9AC7B2", accentHover: "#B1D5C4", accentSoft: "#1C2923", accentInk: "#101613",
            text: "#EFF3F1", textMuted: "#92A09A", textSubtle: "#7F8E87",
            ok: "#8ED1A8", okSoft: "#1B2B22", warn: "#E6C184", warnSoft: "#2B251B",
            danger: "#E07B82", dangerSoft: "#2E1C1E", scrim: "#AA0A0D0C"
        },
        paper: {
            isDark: false, bg: "#F5F2EC", surface: "#ECE8DF", elevated: "#FFFFFF",
            hover: "#E3DED4", pressed: "#D8D2C6", border: "#CBC4B7", borderStrong: "#ABA395",
            accent: "#A85E38", accentHover: "#94512F", accentSoft: "#EFE0D6", accentInk: "#FAF7F2",
            text: "#1C1B19", textMuted: "#5B5750", textSubtle: "#6E6A62",
            ok: "#266D49", okSoft: "#DCECE2", warn: "#8B5E16", warnSoft: "#F3E8D4",
            danger: "#A93B43", dangerSoft: "#F4DFE0", scrim: "#661C1B19"
        }
    })

    function resolveKey(id) {
        if (id === "system") return Application.styleHints.colorScheme === Qt.Light ? "paper" : "obsidian"
        if (id === "midnight") return "obsidian"
        if (id === "graphite") return "slate"
        if (id === "emerald") return "moss"
        return Object.prototype.hasOwnProperty.call(presets, id) ? id : "obsidian"
    }

    readonly property var active: presets[resolveKey(themeId)]
    readonly property bool isDark: active.isDark
    readonly property color bg: active.bg
    readonly property color surface: active.surface
    readonly property color elevated: active.elevated
    readonly property color hover: active.hover
    readonly property color pressed: active.pressed
    readonly property color border: active.border
    readonly property color borderStrong: active.borderStrong
    readonly property color accent: active.accent
    readonly property color accentHover: active.accentHover
    readonly property color accentSoft: active.accentSoft
    readonly property color accentInk: active.accentInk
    readonly property color text: active.text
    readonly property color textMuted: active.textMuted
    readonly property color textSubtle: active.textSubtle
    readonly property color ok: active.ok
    readonly property color okSoft: active.okSoft
    readonly property color warn: active.warn
    readonly property color warnSoft: active.warnSoft
    readonly property color danger: active.danger
    readonly property color dangerSoft: active.dangerSoft
    readonly property color scrim: active.scrim

    readonly property int railWidth: 58
    readonly property int footerHeight: 34
    readonly property int radiusSm: 6
    readonly property int radiusMd: 8
    readonly property int radiusLg: 12
    readonly property int animFast: 120
    readonly property int animNormal: 180
    readonly property int tooltipDelay: 380
    readonly property int tooltipTimeout: 9000
    readonly property int fontXs: 11
    readonly property int fontSm: 12
    readonly property int fontMd: 13
    readonly property int fontLg: 16
    readonly property int fontXl: 22
    readonly property string monoFamily: "monospace"
}
