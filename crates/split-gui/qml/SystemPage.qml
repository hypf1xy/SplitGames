pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic as Basic
import QtQuick.Layouts
import io.splitgames.ui

Item {
    id: sysPage
    required property var backend
    required property var rootWin

    readonly property int gridCols: width >= 920 ? 3 : (width >= 580 ? 2 : 1)
    readonly property var sys: {
        try {
            const v = JSON.parse(sysPage.backend.sysJson || "{}")
            return (v && typeof v === "object") ? v : {}
        } catch (e) { return {} }
    }

    function compCard(lbl, val, isOpt, tip) {
        return {
            label: lbl,
            text: val ? I18n.tr("Ready", "Hazır") : (isOpt ? I18n.tr("Optional", "İsteğe bağlı") : I18n.tr("Missing", "Eksik")),
            dot: val ? Theme.ok : (isOpt ? Theme.warn : Theme.danger),
            tip: tip
        }
    }

    readonly property var netCards: [
        { label: "split-net.service", text: String(sys.net || "…"), dot: sys.net === "active" ? Theme.ok : Theme.danger, tip: I18n.tr("System daemon managing isolated virtual LAN namespaces.", "İzole sanal LAN (netns) ağlarını yöneten sistem servisi.") },
        { label: "split-lan-relay.service", text: String(sys.relay || "…"), dot: sys.relay === "active" ? Theme.ok : Theme.danger, tip: I18n.tr("Broadcast relay enabling LAN game discovery.", "İzole oyuncular arası LAN keşfini sağlayan röle.") },
        { label: "br-split multicast_snooping", text: String(sys.snooping || "…"), dot: String(sys.snooping) === "0" ? Theme.ok : Theme.warn, tip: I18n.tr("Must be 0 so multicast LAN discovery packets pass cleanly.", "LAN keşif paketlerinin düşmemesi için 0 olmalıdır.") },
        { label: I18n.tr("Available RAM", "Kullanılabilir RAM"), text: String(sys.ram_detail || "…"), dot: (sys.ram_avail || 0) >= 6 ? Theme.ok : ((sys.ram_avail || 0) >= 3.5 ? Theme.warn : Theme.danger), tip: I18n.tr("Free memory available for launching multiple players.", "Aynı anda birden fazla oyun için kullanılabilir bellek.") }
    ]

    readonly property var coreCards: [
        compCard("Goldberg / nucleus", !!sys.gb, false, I18n.tr("Windows Steam LAN emulator DLLs.", "Windows Steam LAN emülatör DLL dosyaları.")),
        compCard("Goldberg releaselinux", !!sys.lin, false, I18n.tr("Native Linux Steam LAN emulator libraries.", "Yerel Linux Goldberg LAN kütüphaneleri.")),
        compCard("umu-run", !!sys.umu, false, I18n.tr("Unified launcher for Proton/Wine games.", "Proton/Wine başlatıcı araç.")),
        compCard("gamescope", !!sys.gs, false, I18n.tr("Per-player micro-compositor.", "Oyuncu başına mikro-kompozitör.")),
        compCard("fuse-overlayfs", !!sys.fuse, false, I18n.tr("Copy-on-write layer protecting original game files.", "Orijinal oyun dosyalarını koruyan katman.")),
        compCard("bubblewrap (bwrap)", !!sys.bwrap, false, I18n.tr("Sandboxing tool isolating /tmp, D-Bus, and devices.", "/tmp, D-Bus ve cihaz izolasyon aracı.")),
        compCard("PipeWire / pactl", !!sys.pactl, false, I18n.tr("Per-player audio routing utility.", "Oyuncu ses kanalı yönlendirme aracı.")),
        compCard("/dev/uinput", !!sys.uinput, false, I18n.tr("Kernel device required for virtual gamepads.", "Sanal kontrolcüler için çekirdek cihazı.")),
        compCard("UserNS / AppArmor", !!sys.userns_ok, false, I18n.tr("Required kernel permission for rootless sandboxes.", "İzole ortamlar için gerekli çekirdek izni."))
    ]

    readonly property var optCards: [
        compCard("Rootless Net (pasta)", !!sys.pasta, true, I18n.tr("Optional rootless networking backend.", "İsteğe bağlı rootless ağ altyapısı.")),
        compCard("Multi-KBM (gs-evdev)", !!sys.gs_evdev, true, I18n.tr("Optional --evdev gamescope for multi keyboard/mouse.", "Ayrı klavye/fare için isteğe bağlı gamescope sürümü.")),
        compCard("Sunshine / Apollo", !!sys.sunshine, true, I18n.tr("Optional remote play streaming server.", "İsteğe bağlı uzaktan oynama sunucusu.")),
        { label: I18n.tr("Active Split Mounts", "Aktif Split Bağlantısı"), text: String(sys.mounts ?? 0), dot: Theme.textMuted, tip: I18n.tr("Currently mounted overlay directories.", "Şu an bağlı olan overlay klasör sayısı.") },
        { label: I18n.tr("Monitors", "Monitörler"), text: String(sys.mons || "-"), dot: Theme.textMuted, tip: I18n.tr("Detected display resolutions.", "Algılanan monitör çözünürlükleri.") }
    ]

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Rectangle {
            Layout.fillWidth: true; Layout.preferredHeight: 62; color: "transparent"
            RowLayout {
                anchors.fill: parent; anchors.leftMargin: 24; anchors.rightMargin: 24; spacing: 10
                Text { text: I18n.t("nav.system"); color: Theme.text; font.pixelSize: Theme.fontXl; font.weight: Font.DemiBold }
                Item { Layout.fillWidth: true }
                SgButton { iconName: "refresh"; text: I18n.t("common.refresh"); onClicked: sysPage.backend.refreshAll() }
            }
            Rectangle { anchors.bottom: parent.bottom; anchors.left: parent.left; anchors.right: parent.right; height: 1; color: Theme.border }
        }

        Basic.ScrollView {
            id: systempageScroll1
            Layout.fillWidth: true; Layout.fillHeight: true
            contentWidth: availableWidth; clip: true
            Basic.ScrollBar.vertical.policy: Basic.ScrollBar.AsNeeded; Basic.ScrollBar.horizontal.policy: Basic.ScrollBar.AlwaysOff
                Binding { target: systempageScroll1.contentItem; property: "boundsBehavior"; value: Flickable.StopAtBounds; when: systempageScroll1.contentItem !== null && systempageScroll1.contentItem.hasOwnProperty("boundsBehavior") }

            Item {
                width: parent.width
                implicitHeight: sysCol.implicitHeight + 52

                ColumnLayout {
                    id: sysCol
                    width: Math.min(960, Math.max(300, parent.width - 48))
                    x: Math.max(24, Math.round((parent.width - width) / 2))
                    y: 22
                    spacing: 22

                    Repeater {
                        model: [
                            { title: I18n.tr("Network & Services", "Ağ ve Servisler"), items: sysPage.netCards },
                            { title: I18n.tr("Core Components", "Çekirdek Bileşenler"), items: sysPage.coreCards },
                            { title: I18n.tr("Optional & Displays", "İsteğe Bağlı ve Ekranlar"), items: sysPage.optCards }
                        ]
                        delegate: ColumnLayout {
                            id: grp
                            required property var modelData
                            Layout.fillWidth: true; spacing: 8
                            Text { text: grp.modelData.title.toUpperCase(); color: Theme.textSubtle; font.pixelSize: Theme.fontXs; font.weight: Font.DemiBold; font.letterSpacing: 0.7 }
                            GridLayout {
                                Layout.fillWidth: true; columns: sysPage.gridCols; columnSpacing: 10; rowSpacing: 10
                                Repeater {
                                    model: grp.modelData.items
                                    delegate: Rectangle {
                                        id: card
                                        required property var modelData
                                        Layout.fillWidth: true; Layout.preferredHeight: 62
                                        radius: Theme.radiusMd; color: Qt.rgba(Theme.surface.r, Theme.surface.g, Theme.surface.b, Theme.isDark ? 0.76 : 0.88); border.width: 1; border.color: Theme.border
                                        ColumnLayout {
                                            anchors.fill: parent; anchors.leftMargin: 14; anchors.rightMargin: 14; anchors.topMargin: 10; anchors.bottomMargin: 10; spacing: 4
                                            Text { Layout.fillWidth: true; text: card.modelData.label; color: Theme.textMuted; font.pixelSize: Theme.fontXs; elide: Text.ElideRight }
                                            RowLayout {
                                                Layout.fillWidth: true; spacing: 7
                                                Rectangle { Layout.preferredWidth: 8; Layout.preferredHeight: 8; radius: 4; color: card.modelData.dot }
                                                Text { Layout.fillWidth: true; text: card.modelData.text; color: Theme.text; font.pixelSize: Theme.fontMd; font.weight: Font.Medium; elide: Text.ElideRight }
                                            }
                                        }
                                        MouseArea { id: cMa; anchors.fill: parent; hoverEnabled: true; acceptedButtons: Qt.NoButton }
                                        SgToolTip { anchorTarget: card; visible: cMa.containsMouse && card.modelData.tip.length > 0; text: card.modelData.tip }
                                    }
                                }
                            }
                        }
                    }

                    SgSection {
                        title: I18n.tr("Maintenance", "Bakım")
                        subtitle: I18n.tr("For safety, the GUI never runs sudo silently. Privileged commands are copy-only.", "Güvenlik nedeniyle arayüz sessizce sudo çalıştırmaz. Yetkili komutlar yalnızca kopyalanır.")
                        Flow {
                            Layout.fillWidth: true; spacing: 8
                            SgButton { text: "split-doctor"; onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("split-doctor", ["split-doctor"]) } }
                            SgButton { variant: "danger"; iconName: "stop"; text: I18n.tr("Stop All Sessions", "Tümünü Durdur"); onClicked: stopAllConfirm.open() }
                            SgButton { iconName: "folder"; text: I18n.tr("Data Folder", "Veri Klasörü"); onClicked: sysPage.backend.openFolder("base") }
                            SgButton { iconName: "folder"; text: I18n.tr("Log Folder", "Kayıt Klasörü"); onClicked: sysPage.backend.openFolder("run") }
                            SgButton { text: I18n.tr("Check Deps", "Bağımlılıklar"); onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Check Deps", ["split-deps", "--check"]) } }
                            SgButton { text: I18n.tr("Check Remote", "Remote"); onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Check Remote", ["split-remote", "--check"]) } }
                            SgButton { text: I18n.tr("Restore Panels", "Panelleri Geri Getir"); onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Restore Panels", ["split-tile", "--restore-panels"]) } }
                            SgButton { text: I18n.tr("Unload Script", "Betiği Kaldır"); onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Unload Script", ["split-tile", "--unload"]) } }
                            SgButton { text: I18n.tr("Cleanup Audio", "Sesleri Temizle"); onClicked: { sysPage.rootWin.openGuiLog(); sysPage.backend.runToolAction("Cleanup Audio", ["split-audio", "--cleanup"]) } }
                            SgButton { iconName: "copy"; text: "split-tui"; onClicked: sysPage.backend.copyText("split-tui", I18n.tr("Copied: split-tui", "Kopyalandı: split-tui")) }
                            SgButton { iconName: "copy"; text: "split-upgrade --net"; onClicked: sysPage.backend.copyText("split-upgrade --net", I18n.tr("Copied: split-upgrade --net", "Kopyalandı: split-upgrade --net")) }
                        }
                    }

                    SgSection {
                        title: I18n.tr("Relay Counters", "Relay Sayaçları")
                        Rectangle {
                            Layout.fillWidth: true
                            implicitHeight: Math.max(42, relayLbl.implicitHeight + 20)
                            radius: Theme.radiusMd; color: Theme.bg; border.width: 1; border.color: Theme.border
                            Text {
                                id: relayLbl
                                anchors.fill: parent; anchors.margins: 10
                                text: sysPage.backend.relayStats
                                color: Theme.text; font.family: Theme.monoFamily; font.pixelSize: Theme.fontXs; wrapMode: Text.WordWrap
                            }
                        }
                        Flow {
                            Layout.fillWidth: true; spacing: 8
                            SgButton { iconName: "refresh"; text: I18n.tr("Refresh Stats", "Sayaçları Yenile"); onClicked: sysPage.backend.refreshRelayStats() }
                            SgButton { iconName: "copy"; text: I18n.tr("Copy SIGUSR1 Command", "SIGUSR1 Komutu Kopyala"); onClicked: sysPage.backend.copyText("sudo systemctl kill -s SIGUSR1 split-lan-relay.service && sleep 0.3 && journalctl -u split-lan-relay.service -n 5 --no-pager", I18n.tr("Copied: SIGUSR1 command", "Kopyalandı: SIGUSR1 komutu")) }
                        }
                    }
                }
            }
        }
    }

    Basic.Dialog {
        id: stopAllConfirm
        modal: true
        anchors.centerIn: parent
        implicitWidth: 420
        width: Math.min(420, sysPage.width - 40)
        standardButtons: Basic.Dialog.Ok | Basic.Dialog.Cancel
        title: I18n.tr("Stop All Sessions?", "Tüm Oturumları Durdur?")
        onAccepted: { sysPage.rootWin.openGuiLog(); sysPage.backend.stopAll(false) }
        contentItem: ColumnLayout {
            spacing: 8
            Text { Layout.fillWidth: true; text: I18n.tr("Stop all running sessions?", "Tüm çalışan oturumlar durdurulsun mu?"); color: Theme.text; font.pixelSize: Theme.fontSm; wrapMode: Text.WordWrap }
        }
        background: Rectangle { color: Theme.elevated; border.width: 1; border.color: Theme.borderStrong; radius: Theme.radiusLg }
    }
}
