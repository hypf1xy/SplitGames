pragma Singleton
import QtQuick

QtObject {
    id: i18n
    property string lang: "en"

    function setLang(code) {
        lang = (String(code || "").toLowerCase() === "tr") ? "tr" : "en"
    }
    function tr(en, trStr) { return lang === "tr" ? trStr : en }
    function t(key) {
        const d = lang === "tr" ? trStrings : enStrings
        if (Object.prototype.hasOwnProperty.call(d, key)) return d[key]
        if (Object.prototype.hasOwnProperty.call(enStrings, key)) return enStrings[key]
        return key
    }
    function tf(key, vars) {
        let s = t(key)
        if (!vars || typeof vars !== "object") return s
        // Single pass: only own properties, null/undefined become "".
        return s.replace(/\{([^{}]+)\}/g, function(m, k) {
            if (!Object.prototype.hasOwnProperty.call(vars, k)) return m
            const v = vars[k]
            return (v === null || v === undefined) ? "" : String(v)
        })
    }
    function helpBody(key) {
        const d = lang === "tr" ? trHelp : enHelp
        if (Object.prototype.hasOwnProperty.call(d, key)) return d[key]
        if (Object.prototype.hasOwnProperty.call(enHelp, key)) return enHelp[key]
        return ""
    }
    function formatPadHint(b) {
        if (!b) return t("lib.pad_nav_hint")
        const parts = [tr("D-Pad/Stick Move", "D-Pad/Çubuk Gezin")]
        const pDec = String(b.gpPlayersDec || "")
        const pInc = String(b.gpPlayersInc || "")
        if (pDec && pDec !== "None" && pInc && pInc !== "None") {
            parts.push(pDec + "/" + pInc + " " + tr("Players", "Oyuncu"))
        } else {
            if (pDec && pDec !== "None") parts.push(pDec + " " + tr("Players -", "Oyuncu -"))
            if (pInc && pInc !== "None") parts.push(pInc + " " + tr("Players +", "Oyuncu +"))
        }
        const prevP = String(b.gpPrevPage || "")
        const nextP = String(b.gpNextPage || "")
        if (prevP && prevP !== "None" && nextP && nextP !== "None") {
            parts.push(prevP + "/" + nextP + " " + tr("Tabs", "Sekme"))
        } else {
            if (prevP && prevP !== "None") parts.push(prevP + " " + tr("Prev Tab", "Önceki"))
            if (nextP && nextP !== "None") parts.push(nextP + " " + tr("Next Tab", "Sonraki"))
        }
        const lay = String(b.gpLayout || "")
        if (lay && lay !== "None") parts.push(lay + " " + tr("Layout", "Düzen"))
        const sw = String(b.gpSwap || "")
        if (sw && sw !== "None") parts.push(sw + " " + tr("Swap", "Değiştir"))
        const ok = String(b.gpConfirm || "")
        if (ok && ok !== "None") parts.push(ok + " " + tr("Launch", "Başlat"))
        const opt = String(b.gpOptions || "")
        if (opt && opt !== "None") parts.push(opt + " " + tr("Edit", "Düzenle"))
        const fs = String(b.gpFullscreen || "")
        if (fs && fs !== "None") parts.push(fs + " " + tr("Big Picture", "Büyük Resim"))
        return tr("Gamepad:", "Oyun Kumanda:") + " " + parts.join(" · ")
    }

    readonly property var enStrings: ({
        "nav.library": "Library", "nav.players": "Controllers & Profiles", "nav.manage": "Add & Manage",
        "nav.system": "System & Maintenance", "nav.settings": "Settings", "nav.editor": "Game Settings",
        "nav.fixes": "Fixes", "nav.logs": "Logs", "nav.language": "Language",
        "common.save": "Save", "common.cancel": "Cancel", "common.ok": "OK", "common.yes": "Yes", "common.no": "No",
        "common.reload": "Reload", "common.refresh": "Refresh", "common.browse": "Browse…", "common.apply": "Apply",
        "common.clear": "Clear", "common.copy": "Copy", "common.close": "Close", "common.delete": "Delete",
        "common.remove": "Remove", "common.open": "Open", "common.reset": "Reset", "common.on": "On", "common.off": "Off",
        "common.auto": "Auto", "common.default": "Default", "common.none": "None", "common.ready": "Ready",
        "common.running": "Running", "common.warning": "Warning", "common.error": "Error",
        "common.more_options": "More options", "common.less_options": "Hide options",
        "common.search_games": "Search games…", "common.scan_folder": "Scan Folder",
        "lib.title": "Library", "lib.empty": "No games added yet. Click Scan Folder or Add & Manage.",
        "lib.layout": "Layout", "lib.layout_hint": "Click player tiles to swap controller slots.",
        "lib.network": "Network", "lib.network_userspace": "Userspace", "lib.network_netns": "Netns LAN", "lib.network_host": "Host",
        "lib.save_mode": "Save", "lib.save_isolate": "Isolate", "lib.save_shared": "Shared",
        "lib.fps_limit": "FPS Limit", "lib.fps_unlimited": "Unlimited", "lib.gamescope": "Gamescope",
        "lib.split_mode": "Split 2P", "lib.side_by_side": "Side by Side", "lib.top_bottom": "Top / Bottom",
        "lib.force_split": "Force single monitor", "lib.debug_env": "Debug logging",
        "lib.launch": "Launch", "lib.stop": "Stop", "lib.swap": "Swap", "lib.game_settings": "Game settings",
        "lib.saves": "Saves", "lib.overlay": "Overlay", "lib.select_game": "Select a game",
        "lib.sc_launch": "Ctrl+L Launch", "lib.sc_stop": "Ctrl+K Stop", "lib.sc_swap": "Ctrl+T Swap",
        "lib.no_pads": "No controller detected", "lib.keyboard": "Keyboard",
        "lib.pad_nav_hint": "Gamepad: D-Pad/Stick Move · LT/RT Players · LB/RB Tabs · X Layout · Y Swap · A Launch · Start Edit · Select Big Picture",
        "lib.pad_nav_paused": "Gamepad navigation paused while running, testing, or unfocused.",
        "win.big_picture": "Big Picture",
        "win.normal_mode": "Normal",
        "win.mode_tip": "Toggle Big Picture (fullscreen) / Normal window mode (F11 / Select)",
        "bp.sleep_title": "Sleep Mode",
        "bp.sleep_starting": "Starting game session… UI paused to save resources.",
        "bp.sleep_running": "Game session is running. UI is paused and will wake automatically when it closes.",
        "bp.wake_btn": "Wake UI",
        "bp.exit_title": "Exit SplitGames?",
        "bp.exit_body": "Close SplitGames completely?",
        "bp.exit_body_tasks": "{count} background task(s) are still running. Exit SplitGames anyway?",
        "bp.exit_hint": "A / Enter: Confirm  ·  B / O / Esc: Cancel",
        "dlg.unsaved_title": "Unsaved Changes", "dlg.unsaved_body": "Discard unsaved changes and leave this page?",
        "dlg.quit_title": "Tasks Running", "dlg.quit_body": "{count} background task(s) are still running. Quit anyway?",
        "dlg.tray_hint": "Minimized to tray. Right-click the tray icon and choose Quit to exit.",
        "recopts.title": "Recipe Options",
        "recopts.subtitle": "Custom recipe parameters saved in plans/<slug>/options.json.",
        "recopts.reset_tip": "Reset recipe options to their default values.",
        "recopts.pad_tip": "Toggle gamepad focus for Recipe Options (D-Pad/Stick navigate & adjust, B exits).",
        "theme.obsidian": "Obsidian Peach", "theme.slate": "Nordic Slate", "theme.moss": "Mineral Moss",
        "theme.paper": "Warm Paper (Light)", "theme.system": "Follow System",
        "trust.tier_legacy": "Legacy (unsandboxed)", "trust.tier_n": "Tier {n}",
        "trust.trust_unsigned": "Unsigned", "trust.trust_author_signed": "Author-signed", "trust.trust_hub_verified": "Hub-verified",
        "trust.permissions": "Permissions ({count})", "trust.no_permissions": "No sandbox permissions",
        "trust.qr_verify": "Verify source", "trust.qr_copied": "Verification link copied",
        "trust.pending_warning": "Permission changes need approval before launch.",
        "trust.review": "Review changes", "trust.update_title": "Permission changes",
        "trust.update_body": "This game's recipe changed its permissions or capability tier. Review the diff and approve before launching.",
        "trust.approve": "Approve", "trust.cancel": "Cancel",
        "trust.tier_raise": "Capability tier raised: {before} → {after}",
        "trust.diff_summary": "+{added} added, −{removed} removed",
        "perms.fs_read": "Read files", "perms.fs_write": "Write files", "perms.network_mode": "Network mode",
        "perms.network_strategy": "Network strategy", "perms.port": "Open port", "perms.vfs_layer": "VFS layer",
        "perms.vfs_persistent": "Persistent path", "perms.capability": "Capability", "perms.patch": "Config patch",
        "perms.config": "Config write"
    })

    readonly property var trStrings: ({
        "nav.library": "Kütüphane", "nav.players": "Kontrolcüler ve Profiller", "nav.manage": "Ekle ve Yönet",
        "nav.system": "Sistem ve Bakım", "nav.settings": "Ayarlar", "nav.editor": "Oyun Ayarları",
        "nav.fixes": "Düzeltmeler", "nav.logs": "Kayıtlar", "nav.language": "Dil",
        "common.save": "Kaydet", "common.cancel": "İptal", "common.ok": "Tamam", "common.yes": "Evet", "common.no": "Hayır",
        "common.reload": "Yeniden Yükle", "common.refresh": "Yenile", "common.browse": "Gözat…", "common.apply": "Uygula",
        "common.clear": "Temizle", "common.copy": "Kopyala", "common.close": "Kapat", "common.delete": "Sil",
        "common.remove": "Kaldır", "common.open": "Aç", "common.reset": "Sıfırla", "common.on": "Açık", "common.off": "Kapalı",
        "common.auto": "Otomatik", "common.default": "Varsayılan", "common.none": "Yok", "common.ready": "Hazır",
        "common.running": "Çalışıyor", "common.warning": "Uyarı", "common.error": "Hata",
        "common.more_options": "Daha fazla ayar", "common.less_options": "Ayarları gizle",
        "common.search_games": "Oyun ara…", "common.scan_folder": "Klasör Tara",
        "lib.title": "Kütüphane", "lib.empty": "Henüz oyun yok. Klasör Tara veya Ekle ve Yönet'e tıklayın.",
        "lib.layout": "Düzen", "lib.layout_hint": "Kontrolcü yuvalarını değiştirmek için oyuncu kutularına tıklayın.",
        "lib.network": "Ağ", "lib.network_userspace": "Userspace", "lib.network_netns": "Netns LAN", "lib.network_host": "Host",
        "lib.save_mode": "Kayıt", "lib.save_isolate": "İzole", "lib.save_shared": "Paylaşımlı",
        "lib.fps_limit": "FPS Sınırı", "lib.fps_unlimited": "Sınırsız", "lib.gamescope": "Gamescope",
        "lib.split_mode": "2P Bölme", "lib.side_by_side": "Yan Yana", "lib.top_bottom": "Üst / Alt",
        "lib.force_split": "Tek monitöre zorla", "lib.debug_env": "Hata ayıklama günlüğü",
        "lib.launch": "Başlat", "lib.stop": "Durdur", "lib.swap": "Değiştir", "lib.game_settings": "Oyun ayarları",
        "lib.saves": "Kayıtlar", "lib.overlay": "Katman", "lib.select_game": "Bir oyun seçin",
        "lib.sc_launch": "Ctrl+L Başlat", "lib.sc_stop": "Ctrl+K Durdur", "lib.sc_swap": "Ctrl+T Değiştir",
        "lib.no_pads": "Kontrolcü algılanmadı", "lib.keyboard": "Klavye",
        "lib.pad_nav_hint": "Oyun Kumanda: D-Pad/Çubuk Gezin · LT/RT Oyuncu · LB/RB Sekme · X Düzen · Y Değiştir · A Başlat · Start Düzenle · Select Büyük Resim",
        "lib.pad_nav_paused": "Oyun çalışırken, test açıkken veya pencere odakta değilken gamepad gezinmesi duraklatıldı.",
        "win.big_picture": "Big Picture",
        "win.normal_mode": "Normal",
        "win.mode_tip": "Big Picture (Tam Ekran) / Normal pencere modunu değiştir (F11 / Select)",
        "bp.sleep_title": "Uyku Modu",
        "bp.sleep_starting": "Oyun oturumu başlatılıyor… Kaynak tasarrufu için arayüz duraklatıldı.",
        "bp.sleep_running": "Oyun çalışıyor. Arayüz uyku modunda; oyun kapandığında otomatik uyanacaktır.",
        "bp.wake_btn": "Arayüzü Uyandır",
        "bp.exit_title": "SplitGames Kapatılsın mı?",
        "bp.exit_body": "SplitGames tamamen kapatılsın mı?",
        "bp.exit_body_tasks": "{count} arka plan görevi hâlâ çalışıyor. Yine de kapatılsın mı?",
        "bp.exit_hint": "A / Enter: Onayla  ·  B / O / Esc: İptal",
        "dlg.unsaved_title": "Kaydedilmemiş Değişiklikler", "dlg.unsaved_body": "Kaydedilmemiş değişiklikler silinip çıkılsın mı?",
        "dlg.quit_title": "Görevler Çalışıyor", "dlg.quit_body": "{count} arka plan görevi hâlâ çalışıyor. Yine de çıkılsın mı?",
        "dlg.tray_hint": "Sistem tepsisine küçültüldü. Çıkmak için tepsi ikonuna sağ tıklayıp Çıkış'ı seçin.",
        "recopts.title": "Tarif Seçenekleri",
        "recopts.subtitle": "Özel tarif parametreleri plans/<slug>/options.json içine kaydedilir.",
        "recopts.reset_tip": "Tarif seçeneklerini varsayılan değerlere sıfırla.",
        "recopts.pad_tip": "Tarif Seçenekleri için gamepad odağını aç/kapat (Yön tuşları ile gezin/değiştir, B çıkar).",
        "theme.obsidian": "Obsidian Peach", "theme.slate": "Nordic Slate", "theme.moss": "Mineral Moss",
        "theme.paper": "Warm Paper (Açık)", "theme.system": "Sistemi Takip Et",
        "trust.tier_legacy": "Eski (izolesiz)", "trust.tier_n": "Seviye {n}",
        "trust.trust_unsigned": "İmzasız", "trust.trust_author_signed": "Yazar imzalı", "trust.trust_hub_verified": "Hub doğrulamalı",
        "trust.permissions": "İzinler ({count})", "trust.no_permissions": "İzolasyon izni yok",
        "trust.qr_verify": "Kaynak doğrulama", "trust.qr_copied": "Doğrulama bağlantısı kopyalandı",
        "trust.pending_warning": "Başlatmadan önce izin değişiklikleri onaylanmalı.",
        "trust.review": "Değişiklikleri incele", "trust.update_title": "İzin değişiklikleri",
        "trust.update_body": "Bu oyunun tarifi izinlerini veya yetenek seviyesini değiştirdi. Farkı inceleyip başlatmadan önce onaylayın.",
        "trust.approve": "Onayla", "trust.cancel": "İptal",
        "trust.tier_raise": "Yetenek seviyesi yükseltildi: {before} → {after}",
        "trust.diff_summary": "+{added} eklendi, −{removed} kaldırıldı",
        "perms.fs_read": "Dosya okuma", "perms.fs_write": "Dosya yazma", "perms.network_mode": "Ağ modu",
        "perms.network_strategy": "Ağ stratejisi", "perms.port": "Açık port", "perms.vfs_layer": "VFS katmanı",
        "perms.vfs_persistent": "Kalıcı yol", "perms.capability": "Yetenek", "perms.patch": "Yapılandırma yaması",
        "perms.config": "Yapılandırma yazma"
    })

    readonly property var enHelp: ({
        "vertical_2p": "Splits 2-player games side by side (left/right). Turn off for top/bottom split.",
        "single_monitor_split": "Forces split-screen on one display even when multiple monitors are connected.",
        "force_16_9": "Locks each player window to 16:9 inside its slot to avoid stretched HUDs.",
        "render_res": "Internal resolution the game renders at before gamescope scales it.",
        "scaler": "Gamescope scaler: fit keeps aspect, stretch fills, integer gives crisp pixels.",
        "stretch_wide": "Stretches ultrawide sub-panels to fill the full screen height.",
        "lowres_600p": "Raises windows shorter than 540p to 600p so small HUDs stay readable.",
        "fps_limit": "Per-instance FPS cap (0 = unlimited). Helps balance GPU load.",
        "mangohud_af": "Anisotropic filtering override via MangoHud (0 = default, 16 = max).",
        "vkbasalt": "Enables vkBasalt post-processing sharpening if installed.",
        "grab_cursor": "Confines the mouse cursor inside each player window when focused.",
        "pause_between_starts": "Delay in seconds between launching P1–P4 to avoid race conditions.",
        "layout_mode": "3-player layout: auto picks best fit, 3x1 columns, 1x3 stacked rows.",
        "divider_px": "Pixel gap drawn between split-screen windows.",
        "border_color": "Divider/backdrop hex color in #RRGGBB format.",
        "player_monitors": "Comma-separated monitor indices per player (e.g. 0, 1).",
        "audio_sinks": "Per-player audio output (e.g. left, right or null, null).",
        "audio_master": "Base PipeWire/PulseAudio sink used for channel splitting.",
        "hide_panels": "Temporarily hides KDE Plasma panels while split-screen runs.",
        "cpu_affinity": "Splits CPU cores evenly across player instances (auto).",
        "nice": "Process priority offset (0 = normal, higher = lower priority).",
        "exit_chord": "Hold Start + Select on a controller to stop the active session.",
        "exit_chord_sec": "Hold duration in seconds for Start + Select emergency stop.",
        "native": "Enable for native Linux executables or AppImages instead of Proton.",
        "arch": "Target binary architecture (x64, x86, ARM64) for emulator DLLs.",
        "proton": "Wine/Proton runner used to launch Windows games via umu-run.",
        "seed_prefix": "Optional template Wine prefix cloned cleanly per player.",
        "wow64": "Sets PROTON_USE_WOW64=1 so 32-bit Windows games use modern WOW64.",
        "sony_xinput": "Maps DualShock/DualSense controllers through XInput inside Proton.",
        "hidraw": "Raw controller HID access: auto detects best, false blocks raw hijack.",
        "allow_steam_input": "Leaves Steam virtual controllers visible instead of filtering them.",
        "steam_appid": "Numeric Steam AppID for Goldberg emulator and artwork lookup.",
        "goldberg_mode": "Steam LAN emulator mode: none, dll, or steamclient injection.",
        "goldberg_variant": "Experimental has newer Steam APIs; regular is lighter/older.",
        "goldberg_win_dir": "Custom folder with Windows Goldberg emulator DLLs.",
        "goldberg_linux_dir": "Custom folder with Linux Goldberg shared libraries.",
        "gse_app_path": "Optional custom steam_settings path for Goldberg.",
        "coldclient_overlay_stub": "Enables ForceInjectGameOverlayRenderer=1 for overlay-checking games.",
        "eos_mode": "Enables Epic Online Services LAN emulator DLL when set to dll.",
        "galaxy_mode": "Enables GOG Galaxy LAN emulator DLL when set to dll.",
        "steam_runtime": "Steam Linux Runtime container wrapping the game.",
        "umu_gameid": "Optional UMU database GameID for Protonfixes.",
        "proton_verb": "Optional umu-run / winetricks verb.",
        "netns": "Places each player in an isolated virtual LAN namespace.",
        "net_backend": "Network backend: auto, netns daemon, rootless pasta, or none.",
        "wm_backend": "Window tiling backend: auto, kwin, hyprland, or niri.",
        "black_backdrop": "Draws a solid black layer-shell curtain behind split windows.",
        "wait_for_window_sec": "Waits up to N seconds for P1's window before launching P2.",
        "gptokeyb_profile": "Optional gptokeyb mapping for keyboard-only games.",
        "isolate_tmp": "Private /tmp per player inside bubblewrap.",
        "isolate_dbus": "Blocks host D-Bus so instances cannot collide on single-instance locks.",
        "expose_wayland": "Exposes host Wayland socket into sandbox (for native Wayland games).",
        "isolate_dev": "Minimal /dev mount to prevent cross-player device collisions.",
        "no_overlay": "Skips fuse-overlayfs and runs directly on game files.",
        "rw_gameroot": "When overlay is off, allows writing directly to the original folder.",
        "allow_handler_hooks": "Lets recipe/handler scripts patch config files before launch.",
        "no_register": "Skips creating a desktop launcher shortcut.",
        "use_gamescope": "Runs each player inside gamescope for clean borders and scaling.",
        "hide_on_launch": "Minimizes SplitGames to tray (or sleeps the UI in Big Picture mode) once a game starts.",
        "minimize_on_close": "Close button hides SplitGames to tray instead of quitting.",
        "log_open": "Opens the bottom log drawer on startup.",
        "pad_nav": "Enables D-pad, left-stick, and shoulder-button navigation in the UI (also forced by --gamepad).",
        "warn_unsaved_nav": "Prompts before switching pages with unsaved edits.",
        "prune_backups_keep": "Number of older backups retained when pruning.",
        "recipe_index_url": "HTTPS URL for a community JSON recipe index.",
        "emergency_shortcut": "Global Wayland/KDE hotkey written to split-stop.desktop (works in-game; Ctrl+K only stops while SplitGames is focused).",
        "ui_theme": "Color palette used by every control. Follow System tracks Plasma light/dark.",
        "ui_lang": "Switches all labels and tooltips immediately between English and Turkish.",
        "debug_env": "Sets SPLIT_DEBUG=1 to log detailed launch diagnostics."
    })

    readonly property var trHelp: ({
        "vertical_2p": "2 oyunculu oyunları yan yana (sağ/sol) böler. Üst/alt bölme için kapatın.",
        "single_monitor_split": "Birden fazla monitör olsa bile tek ekranda bölmeye zorlar.",
        "force_16_9": "Arayüz esnemesini önlemek için her oyuncuyu 16:9 oranına kilitler.",
        "render_res": "Gamescope ölçeklemeden önce oyunun render alacağı iç çözünürlük.",
        "scaler": "Gamescope ölçekleme: fit oranı korur, stretch doldurur, integer keskin piksel verir.",
        "stretch_wide": "Geniş alt panelleri ekran yüksekliğini dolduracak şekilde esnetir.",
        "lowres_600p": "540p altındaki küçük pencereleri içte 600p render ederek okunaklı tutar.",
        "fps_limit": "Oyuncu başına FPS sınırı (0 = sınırsız). GPU yükünü dengeler.",
        "mangohud_af": "MangoHud anizotropik filtreleme (0 = varsayılan, 16 = en yüksek).",
        "vkbasalt": "Kuruluysa vkBasalt keskinleştirme filtresini açar.",
        "grab_cursor": "Odaktayken fare imlecini oyuncu penceresi içinde kilitler.",
        "pause_between_starts": "Çakışmaları önlemek için P1–P4 açılışları arası bekleme (sn).",
        "layout_mode": "3 oyunculu düzen: auto en uygununu seçer; 3x1 = 3 sütun yan yana (dikey bölünme), 1x3 = 3 satır üst üste (yatay bölünme).",
        "divider_px": "Bölünmüş pencereler arasındaki piksel boşluğu.",
        "border_color": "#RRGGBB biçiminde ayırıcı / arka plan rengi.",
        "player_monitors": "Her oyuncu için virgülle ayrılmış monitör sırası (ör. 0, 1).",
        "audio_sinks": "Oyuncu başına ses çıkışı (ör. left, right veya null, null).",
        "audio_master": "Kanalların ayrıldığı ana PipeWire/PulseAudio çıkışı.",
        "hide_panels": "Bölünmüş ekran açıkken KDE Plasma panellerini gizler.",
        "cpu_affinity": "CPU çekirdeklerini oyuncular arasında eşit paylaştırır (auto).",
        "nice": "İşlem önceliği (0 = normal, yüksek = daha düşük öncelik).",
        "exit_chord": "Oturumu durdurmak için kontrolcüde Start + Select basılı tutmayı açar.",
        "exit_chord_sec": "Acil durdurma için Start + Select basılı tutma süresi (sn).",
        "native": "Proton yerine yerel Linux oyunu / AppImage için açın.",
        "arch": "Emülatör DLL seçimi için hedef mimari (x64, x86, ARM64).",
        "proton": "Windows oyunlarını umu-run ile açacak Wine/Proton sürümü.",
        "seed_prefix": "Her oyuncu için kopyalanacak isteğe bağlı şablon Wine prefix.",
        "wow64": "32-bit Windows oyunları için modern PROTON_USE_WOW64=1 açar.",
        "sony_xinput": "DualShock/DualSense kollarını Proton içinde XInput ile eşler.",
        "hidraw": "Ham kontrolcü HID erişimi: auto en uygununu seçer, false çakışmayı önler.",
        "allow_steam_input": "Steam sanal kollarını filtrelemeden oyunlara görünür bırakır.",
        "steam_appid": "Goldberg emülatörü ve kapak resmi aramada kullanılan Steam AppID.",
        "goldberg_mode": "Steam LAN emülatörü: yok, dll veya steamclient enjeksiyonu.",
        "goldberg_variant": "Experimental yeni API'ler içerir; regular daha hafif/eskidir.",
        "goldberg_win_dir": "Windows Goldberg DLL klasörü.",
        "goldberg_linux_dir": "Linux Goldberg kütüphane klasörü.",
        "gse_app_path": "Goldberg için isteğe bağlı özel steam_settings yolu.",
        "coldclient_overlay_stub": "Overlay arayan oyunlar için ForceInjectGameOverlayRenderer=1 açar.",
        "eos_mode": "dll seçildiğinde Epic Online Services LAN emülatörünü açar.",
        "galaxy_mode": "dll seçildiğinde GOG Galaxy LAN emülatörünü açar.",
        "steam_runtime": "Oyunu saran Steam Linux Runtime konteyneri.",
        "umu_gameid": "Protonfixes için isteğe bağlı UMU GameID.",
        "proton_verb": "İsteğe bağlı umu-run / winetricks komutu.",
        "netns": "Her oyuncuyu ayrı sanal LAN ağ alanına alır.",
        "net_backend": "Ağ altyapısı: auto, netns servisi, rootless pasta veya yok.",
        "wm_backend": "Pencere döşeme altyapısı: auto, kwin, hyprland veya niri.",
        "black_backdrop": "Pencerelerin arkasına düz siyah perde çizer.",
        "wait_for_window_sec": "P2 açılmadan önce P1 penceresi için bekleme süresi (sn).",
        "gptokeyb_profile": "Klavye odaklı oyunlar için isteğe bağlı gptokeyb profili.",
        "isolate_tmp": "Bubblewrap içinde her oyuncuya özel /tmp verir.",
        "isolate_dbus": "Tek-örnek çakışmalarını önlemek için ana sistem D-Bus erişimini keser.",
        "expose_wayland": "Ana sistem Wayland soketini konteynere açar.",
        "isolate_dev": "Cihaz çakışmalarını önlemek için sadeleştirilmiş /dev bağlar.",
        "no_overlay": "fuse-overlayfs katmanını atlayıp doğrudan oyun dosyalarını kullanır.",
        "rw_gameroot": "Katman kapalıyken orijinal oyun klasörüne yazmaya izin verir.",
        "allow_handler_hooks": "Başlatmadan önce handler betiklerinin ayar yamamasına izin verir.",
        "no_register": "Masaüstü başlatıcı kısayolu oluşturmayı atlar.",
        "use_gamescope": "Temiz kenarlık ve ölçekleme için her örneği gamescope içinde açar.",
        "hide_on_launch": "Oyun başlayınca Normal modda tepsiye gizler, Big Picture modunda arayüzü uyku moduna alır.",
        "minimize_on_close": "Kapat düğmesi çıkmak yerine tepsiye küçültür.",
        "log_open": "Açılışta alt kayıt çekmecesini otomatik açar.",
        "pad_nav": "Arayüzde D-pad, sol analog çubuk ve LB/RB/LT/RT kontrolcü gezinmesini açar (--gamepad bayrağıyla da zorlanır).",
        "warn_unsaved_nav": "Kaydedilmemiş değişiklikle sayfa değişirken uyarır.",
        "prune_backups_keep": "Yedek temizlemede korunacak eski yedek sayısı.",
        "recipe_index_url": "Topluluk JSON tarif listesi HTTPS adresi.",
        "emergency_shortcut": "split-stop.desktop içindeki global KDE/Wayland acil durdurma kısayolu (oyun içinde çalışır; Ctrl+K yalnız SplitGames odaktayken çalışır).",
        "ui_theme": "Tüm kontrollerin renk paleti. Sistemi Takip Et Plasma temasını izler.",
        "ui_lang": "Tüm etiketleri ve ipuçlarını yeniden başlatmadan EN / TR değiştirir.",
        "debug_env": "Ayrıntılı tanı kaydı için SPLIT_DEBUG=1 geçirir."
    })
}
