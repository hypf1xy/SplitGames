pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls as Controls
import QtQuick.Layouts

Item {
    id: sysPage
    required property var backend
    required property var pal
    required property var rootWin

    readonly property var sys: {
        try { return JSON.parse(sysPage.backend.sysJson || "{}") }
        catch (e) { return {} }
    }

    readonly property var cardsModel: {
        const s = sys
        const okCol = "#4ade80", warnCol = "#fbbf24", badCol = "#f87171", neutralCol = "#f2f5fb"
        const comp = (lbl, val, isOpt) => ({
            label: lbl,
            text: val ? "OK" : (isOpt ? "Optional" : "Missing"),
            color: val ? okCol : (isOpt ? warnCol : badCol)
        })
        return [
            { label: "split-net.service", text: String(s.net || "..."), color: s.net === "active" ? okCol : badCol },
            { label: "split-lan-relay.service", text: String(s.relay || "..."), color: s.relay === "active" ? okCol : badCol },
            { label: "br-split multicast_snooping", text: String(s.snooping || "..."), color: String(s.snooping) === "0" ? okCol : warnCol },
            { label: "Available RAM", text: String(s.ram_detail || "..."), color: (s.ram_avail || 0) >= 6 ? okCol : ((s.ram_avail || 0) >= 3.5 ? warnCol : badCol) },
            comp("Goldberg / nucleus", !!s.gb, false),
            comp("Goldberg releaselinux", !!s.lin, false),
            comp("umu-run", !!s.umu, false),
            comp("gamescope (/usr/bin)", !!s.gs, false),
            comp("fuse-overlayfs", !!s.fuse, false),
            comp("bubblewrap (bwrap)", !!s.bwrap, false),
            comp("Audio Routing (pactl)", !!s.pactl, false),
            comp("Virtual Pad (/dev/uinput)", !!s.uinput, false),
            comp("Rootless Net (pasta)", !!s.pasta, true),
            comp("Multi-KBM (gs-evdev)", !!s.gs_evdev, true),
            comp("UserNS / AppArmor", !!s.userns_ok, false),
            comp("Sunshine / Apollo", !!s.sunshine, true),
            { label: "Active Split Mounts", text: String(s.mounts ?? 0), color: neutralCol },
            { label: "Monitor Resolution", text: String(s.mons || "-"), color: neutralCol }
        ]
    }

    Controls.ScrollView {
        anchors.fill: parent
        contentWidth: availableWidth
        clip: true

        ColumnLayout {
            width: parent.width - 36
            x: 18
            y: 16
            spacing: 12

            Text { text: "System, Network & Maintenance"; color: "#f2f4fa"; font.pixelSize: 17; font.bold: true }

            GridLayout {
                Layout.fillWidth: true
                columns: 3
                columnSpacing: 10
                rowSpacing: 10

                Repeater {
                    model: sysPage.cardsModel
                    delegate: Rectangle {
                        id: sysCard
                        required property var modelData
                        Layout.fillWidth: true
                        Layout.preferredHeight: 68
                        radius: 10
                        color: sysPage.pal.card
                        border.width: 1
                        border.color: sysPage.pal.border

                        ColumnLayout {
                            anchors.fill: parent
                            anchors.margins: 10
                            spacing: 3
                            Text { text: sysCard.modelData.label; color: sysPage.pal.sub; font.pixelSize: 11; elide: Text.ElideRight; Layout.fillWidth: true }
                            Text { text: sysCard.modelData.text; color: sysCard.modelData.color; font.pixelSize: 15; font.bold: true; elide: Text.ElideRight; Layout.fillWidth: true }
                        }
                    }
                }
            }

            Text { text: "MAINTENANCE"; color: sysPage.pal.sub; font.pixelSize: 11; font.bold: true; Layout.topMargin: 4 }

            RowLayout {
                Layout.fillWidth: true; spacing: 8
                Controls.Button { text: "Health Check & Update Context"; onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("split-update", ["split-update"]) } }
                Controls.Button { text: "Refresh Shortcuts (--sync)"; onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("split-update --sync", ["split-update", "--sync"]) } }
                Controls.Button { text: "Stop & Clean All Sessions"; onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.stopAll(false) } }
                Item { Layout.fillWidth: true }
            }

            RowLayout {
                Layout.fillWidth: true; spacing: 8
                Controls.Button { text: "Split-Screen Folder"; onClicked: sysPage.backend.openFolder("base") }
                Controls.Button { text: "Log Folder"; onClicked: sysPage.backend.openFolder("run") }
                Controls.Button { text: "Context File"; onClicked: sysPage.backend.openFolder("context") }
                Controls.Button { text: "Copy Sudo Check Command"; onClicked: sysPage.backend.copyText("split-update --sudo", "Copied: split-update --sudo") }
                Item { Layout.fillWidth: true }
            }

            RowLayout {
                Layout.fillWidth: true; spacing: 8
                Controls.Button { text: "Check Only"; onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Check Only", ["split-update", "--no-context"]) } }
                Controls.Button { text: "Full Context"; onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Full Context", ["split-update", "--full"]) } }
                Controls.Button { text: "Check Deps"; onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Check Deps", ["split-deps", "--check"]) } }
                Controls.Button { text: "Check Remote"; onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Check Remote", ["split-remote", "--check"]) } }
                Controls.Button {
                    text: "Sync Selected"
                    enabled: sysPage.backend.selectedSlug.length > 0
                    onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Sync " + sysPage.backend.selectedSlug, ["split-update", sysPage.backend.selectedSlug]) }
                }
                Item { Layout.fillWidth: true }
            }

            RowLayout {
                Layout.fillWidth: true; spacing: 8
                Controls.Button { text: "Restore Panels"; onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Restore Panels", ["split-tile", "--restore-panels"]) } }
                Controls.Button { text: "Unload Script"; onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Unload Script", ["split-tile", "--unload"]) } }
                Controls.Button { text: "Cleanup Audio"; onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Cleanup Audio", ["split-audio", "--cleanup"]) } }
                Controls.Button { text: "Copy TUI Cmd"; onClicked: sysPage.backend.copyText("split-tui", "Copied: split-tui") }
                Controls.Button { text: "Copy --net Cmd"; onClicked: sysPage.backend.copyText("split-upgrade --net", "Copied: split-upgrade --net") }
                Item { Layout.fillWidth: true }
            }

            Text {
                Layout.fillWidth: true
                text: "Note: For safety, the GUI never runs sudo silently. Run split-net restart or split-update --sudo in a terminal."
                color: sysPage.pal.sub
                font.pixelSize: 11
                wrapMode: Text.WordWrap
            }

            Text { text: "SPLIT-LAN-RELAY COUNTERS"; color: sysPage.pal.sub; font.pixelSize: 11; font.bold: true; Layout.topMargin: 4 }

            RowLayout {
                Layout.fillWidth: true; spacing: 8
                Rectangle {
                    Layout.fillWidth: true
                    implicitHeight: Math.max(30, relayLbl.implicitHeight + 10)
                    radius: 10
                    color: sysPage.pal.hover
                    border.width: 1
                    border.color: sysPage.pal.border
                    Text {
                        id: relayLbl
                        anchors.fill: parent; anchors.margins: 8
                        text: sysPage.backend.relayStats
                        color: "#93c5fd"
                        font.pixelSize: 11; font.bold: true
                        wrapMode: Text.WordWrap
                    }
                }
                Controls.Button { text: "Refresh Stats"; onClicked: sysPage.backend.refreshRelayStats() }
                Controls.Button {
                    text: "Copy SIGUSR1 Command"
                    onClicked: sysPage.backend.copyText(
                        "sudo systemctl kill -s SIGUSR1 split-lan-relay.service && sleep 0.3 && journalctl -u split-lan-relay.service -n 5 --no-pager",
                        "Copied: SIGUSR1 stats command"
                    )
                }
            }

            Item { Layout.preferredHeight: 16 }
        }
    }
}
