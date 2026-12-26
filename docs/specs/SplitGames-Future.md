# Yeni Nesil Yerel Split-Screen Oyun Platformu — Lisans-Güvenli 2027 AI Geliştirme Spesifikasyonu

> **Lisans Politikası:** `GPL-3.0-or-later` (SPDX) · **Doğrulama Tarihi:** 26 Aralık 2026  
> **AI Ajanı İçin Öncelik:** Bu belgeyi baştan sona oku. Kod üretmeden önce **Bölüm 1 (Lisans ve AI Uyum Kuralları)** ile **Bölüm 2 (Doğrulanmış Bağımlılık Lisans Matrisi)** maddeleri **değiştirilemez zorunlu kısıtlardır (hard constraints)**.

---

## 1. AI Kodlama Ajanı İçin Zorunlu Lisans ve Uyum Kuralları

Bu proje **`GPL-3.0-or-later`** lisansı altında geliştirilecektir. Önceki sürümler `MIT` altında yayınlandıysa o eski tag'ler MIT olarak kalır; yeni tüm kod ve dosyalar `GPL-3.0-or-later` başlığı taşır.

1. **Dosya Başına SPDX Başlığı (REUSE 3.3 Uyumlu):** Oluşturulan her kaynak dosyaya şu başlığı ekle (`.toml`/`.json` gibi yorum desteklemeyen dosyaları `REUSE.toml` ile etiketle):
   ```text
   // SPDX-FileCopyrightText: 2026 <PROJE_SAHIBI_AD_VEYA_RUMUZ>
   // SPDX-License-Identifier: GPL-3.0-or-later
   ```
2. **Atıfsız Kopyalama Yasak ("Copyleft Laundering" Yok):**
   - Üçüncü taraf projelerden (özellikle `jitskrol/big-picture-coop` [`GPL-3.0-or-later`], `hypf1xy/SplitGames` [`MIT`], `gbe_fork` [`LGPL-3.0`] veya Nucleus Co-op) doğrudan kod parçası veya dosya alırsan **orijinal telif sahibini ve kaynak depoyu** dosya başında + `THIRD_PARTY_NOTICES.md` içinde açıkça belirt.
   - Hiçbir zaman başka bir projenin lisans başlığını silme veya kendi telif satırınla değiştirme.
   - **Proje gelecekte `MIT` / `Apache-2.0` / kapalı kaynağa çevrilecekse:** Hiçbir GPL/LGPL depodan (`big-picture-coop` dahil) kod kopyalama veya prompt bağlamına ekleme — 2026 Mart Chardet olayı nedeniyle FSF ve SFC, AI ile yeniden yazmayı "clean-room" olarak kabul etmemektedir.
3. **Sadece İzin Verilen Bağımlılıklar:** `Cargo.toml`'a yeni bir crate eklemeden önce lisansını kontrol et ve `deny.toml` listesine uy. **`GPL-2.0-only`** veya **ticari/belirsiz lisanslı** hiçbir kütüphaneyi statik veya dinamik olarak **bağlama (link etme)**.
4. **Dış İkili (Binary) ve Emülatör Sınırı:**
   - `fuse-overlayfs` (`GPL-2.0-only`) ve `pasta`/`passt` (`GPL-2.0-or-later AND BSD-3-Clause`) yalnızca `std::process::Command` ile dış sistem aracı olarak çalıştırılır; **kaynak kodları projeye gömülmez veya bağlanmaz**.
   - `Detanup01/gbe_fork` (`LGPL-3.0`), `EOS`, `Galaxy`, `Plutonium` ve `.nc` oyun handler'ları **asla repoda paketlenmez ve bağlanmaz**. İhtiyaç halinde çalışma zamanında sabit SHA-256 doğrulamasıyla `~/.local/share/<uygulama>/` altına indirilir.
   - Oyunlara ait telifli dosya, kayıt dosyası veya üçüncü taraf kapak görselleri repoya eklenmez; yalnızca kendi oluşturduğumuz 5 parçalı Steam artwork seti eklenir.
5. **Eski MIT Katkılarını Koruma:** Eski `MIT` tabanlı dosyalardan taşınan modüller için `LICENSES/MIT.txt` dosyasını repoda koru ve `THIRD_PARTY_NOTICES.md` içinde listele.
6. **Otomatik CI Denetimi:** Her PR ve build aşamasında `cargo deny check licenses advisories`, `reuse lint`, `cargo clippy -D warnings`, `qmllint` ve `cargo audit --deny unsound` çalışmalıdır.

---

## 2. Doğrulanmış Bağımlılık Lisans Matrisi (Aralık 2026)

Tüm SPDX etiketleri canlı paket kayıtlarından doğrulanmıştır:

| Bileşen | Sürüm / Hedef | Doğrulanmış SPDX Lisansı | Kullanım Şekli | `GPL-3.0-or-later` Uyumu |
| :--- | :--- | :--- | :--- | :---: |
| **`CXX-Qt`** | `0.10.0` | `MIT OR Apache-2.0` | Rust crate (derleme bağımlılığı) | ✅ Tam uyumlu |
| **`Qt 6` Çekirdek** | `6.12.1 LTS` | `LGPL-3.0-only` | Dinamik kütüphane (`QtQuick.Controls.Basic`) | ✅ Tam uyumlu |
| **`Qt 6` GPLv3 Ek Modüller** | `6.12.1 LTS` | `GPL-3.0-only` *(Virtual Keyboard, Wayland Compositor, Qml Compiler, Quick 3D)* | İsteğe bağlı dinamik modül | ✅ **GPL-3.0 altında ücretsiz** *(ticari/MIT'e kapalı!)* |
| **`Slint`** *(opsiyonel alternatif)* | `1.19.x` | `GPL-3.0-only` / `Royalty-free-2.0` / Ticari | Rust crate | ✅ Tam uyumlu |
| **`rquickjs` / `rquickjs-sys`** | `>= 0.15.0` | `MIT` | Süreç-dışı `coop-js-worker` | ✅ Tam uyumlu |
| **`iroh`** | `1.7.x` | `MIT OR Apache-2.0` | Rust crate (PQ-QUIC P2P) | ✅ Tam uyumlu |
| **`PipeWire` / `libpipewire`** | `1.6.12+` | `MIT` *(bazı modüller `LGPL-2.1-or-later`)* | Native graf API (PulseAudio soketi yok) | ✅ Tam uyumlu |
| **`libei` / `libevdev`** | `1.6.0` / `1.14.0` | `MIT` | Dinamik kütüphane | ✅ Tam uyumlu |
| **`gamescope`** | `3.17.4+` | `BSD-2-Clause`, `BSD-3-Clause`, `LicenseRef-Reshade` | Dış süreç (`Command`) | ✅ Tam uyumlu |
| **`bubblewrap` (`bwrap`)** | `>= 0.12.0` (`0.13.1`) | `LGPL-2.1-or-later` | Dış süreç (`Command`, setuid'siz) | ✅ Tam uyumlu |
| **`fuse-overlayfs`** | `1.18+` | `GPL-2.0-only` *(Arch paketi)* | **Yalnız dış süreç (`Command`)** — bağlama yasak! | ✅ Süreç sınırı korunduğunda uyumlu |
| **`passt` / `pasta`** | `20261204+` | `GPL-2.0-or-later AND BSD-3-Clause` | **Yalnız dış süreç (`Command`)** | ✅ Tam uyumlu |
| **`GStreamer`** | `1.28.10+` | `LGPL-2.1-or-later` | Dış/dinamik multimedya hattı | ✅ Tam uyumlu |
| **`gbe_fork` (Goldberg)** | `release-2026_09_27` | `LGPL-3.0` | **Paketleme yok** — SHA-256 ile indir | ✅ Değiştirilmeden indirilir |
| **`SplitGames` fikirleri** | `5a28547` | `MIT` | Atıflı uyarlama (`LICENSES/MIT.txt`) | ✅ Tam uyumlu |
| **`big-picture-coop` fikirleri** | `983becf` | `GPL-3.0-or-later` | Atıflı uyarlama (kopyalanırsa kaynak belirt) | ✅ Tam uyumlu |

> **Özel Not (`AGPL-3.0-or-later` seçilirse):** Eğer projeye ayrı bir merkezi/barındırılan web veya relay sunucusu eklenecekse tüm proje veya o sunucu crate'i `AGPL-3.0-or-later` yapılabilir; `AGPL-3.0` Bölüm 13 `GPL-3.0` kodla birleştirilmeye izin verir.

---

## 3. Hazır Otomatik Lisans Denetim Dosyaları

### 3.1. `deny.toml` (`cargo-deny >= 0.22.3`)

```toml
# SPDX-FileCopyrightText: 2026 <PROJE_SAHIBI>
# SPDX-License-Identifier: GPL-3.0-or-later

[advisories]
version = 2
vulnerability = "deny"
unmaintained = "warn"
yanked = "deny"
unsound = "deny"
# rquickjs-sys < 0.15.0 (RUSTSEC-2026-0709) mutlaka reddedilmeli

[licenses]
version = 2
confidence-threshold = 0.9
allow = [
    "MIT",
    "MIT-0",
    "Apache-2.0",
    "Apache-2.0 WITH LLVM-exception",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "ISC",
    "Zlib",
    "0BSD",
    "Unlicense",
    "CC0-1.0",
    "MPL-2.0",
    "BSL-1.0",
    "Unicode-3.0",
    "LGPL-2.1-or-later",
    "LGPL-3.0-only",
    "LGPL-3.0-or-later",
    "GPL-3.0-only",
    "GPL-3.0-or-later",
]
# GPL-2.0-only ve AGPL/ticari crate'ler bilinçli olarak allow listesinde YOKTUR.

[bans]
multiple-versions = "warn"
wildcards = "deny"

[sources]
unknown-registry = "deny"
unknown-git = "deny"
allow-registry = ["https://github.com/rust-lang/crates.io-index"]
```

### 3.2. `REUSE.toml` (`REUSE 3.3` / `reuse >= 6.3.0`)

```toml
version = 1

[[annotations]]
path = ["assets/**", "handlers-overlays/**", "Cargo.lock", "*.json", "*.toml"]
precedence = "aggregate"
SPDX-FileCopyrightText = "2026 <PROJE_SAHIBI>"
SPDX-License-Identifier = "GPL-3.0-or-later"

[[annotations]]
path = "docs/**"
precedence = "aggregate"
SPDX-FileCopyrightText = "2026 <PROJE_SAHIBI>"
SPDX-License-Identifier = "CC-BY-SA-4.0"
```

---

## 4. Birleştirilmiş Özellik ve Mimari Kapsamı (Öncelikli)

### 4.1. Temel Tasarım İlkeleri
- **Sıfır-`sudo` Varsayılanı:** Yerel split-screen ve sanal LAN (`pasta` + userspace L2/UDP switch) root şifresi gerektirmez.
- **Tek Çekirdek, Çoklu Arayüz:** Aynı Rust IPC daemon (`Unix Socket JSON-RPC / CBOR`) üzerinden:
  1. Masaüstü GUI (`CXX-Qt 0.10.0` + `Qt 6.12.1 LTS` QML — `QtQuick.Controls.Basic`)
  2. 10-foot Game Mode / Big Picture tam ekran UI (tamamen kontrolcüyle yönetilebilir)
  3. Terminal UI (`ratatui`)
  4. CLI (`clap`, `--json`) ve opsiyonel **Decky Loader** eklentisi.
- **Dil Desteği:** İlk günden tam **Türkçe (`TR`)** ve **İngilizce (`EN`)** arayüz + tema desteği.
- **Mevcut Güçlü Temeller Korunur:** `fuse-overlayfs` yedeği, oyuncu başı ses ayrıştırma, `Select + Start (2s)` çıkış kombinasyonu, KWin/Hyprland/niri döşeme, UTF-8/UTF-16LE/BE güvenli metin/INI yamayıcı, yedekleme/tarif paylaşımı, `Native`/`umu-launcher`/`lutris` runtime esnekliği.

### 4.2. Zorunlu Güvenlik Kapıları (Aralık 2026 CVE Kuralları)
1. **JS Sandbox (`RUSTSEC-2026-0709`):** `rquickjs-sys >= 0.15.0` **zorunlu** ve **asla** daemon/GUI sürecinde çalışmaz. Ağsız, `exec` yetkisiz, bellek/süre sınırlı ayrı **`coop-js-worker`** ikilisinde çalışır; dosya yazmadan önce yalnızca deterministik JSON **İşlem Planı (IR)** üretir.
2. **Container & D-Bus (`CVE-2026-87766`, `CVE-2026-93676`):** `bwrap >= 0.12.0` (salt unprivileged user-ns, setuid yok — Arch `0.13.1`+) ve `xdg-dbus-proxy >= 0.1.8` zorunlu sürüm kontrolü.
3. **Host `$HOME` İzolasyonu:** `bubblewrap` + **Landlock LSM** (Linux 7.4 composable namespace/cap kontrolleri) + `seccomp-bpf` (`PR_SET_NO_NEW_PRIVS`) ile `~/.ssh`, tarayıcı profilleri, ana Steam token'ları ve diğer oyuncuların kayıtları gizlenir.
4. **PipeWire Ses Güvenliği (`CVE-2026-133004`):** Kısıtsız PulseAudio uyumluluk soketini oyunlara açma; **native PipeWire `1.6.12+`** istemci graf izolasyonu kullan.
5. **Depolama Yarış Durumu (`CVE-2026-64600` — RefluXFS):** XFS reflink CoW yalnızca yamalı çekirdekte (`>= 7.1` veya backport doğrulanmışsa) açılır; aksi halde Btrfs/kernel `overlayfs`/`fuse-overlayfs` kullanılır.
6. **Flatpak Sınırı (`CVE-2026-133842`, `CVE-2026-133845`):** Flatpak hedefi **`>= 1.18.6`**.
7. **DLL Onay Kapısı:** Handler ile gelen her `.dll`/`.exe`/`.so`, ilk çalıştırmada ve **SHA-256** her değiştiğinde kaynak/yazar/diff gösterilerek açık kullanıcı onayından geçer (isteğe bağlı ClamAV/YARA tarama).
8. **Tedarik Zinciri:** **SLSA v1.2** (Build + Source Track) + **Sigstore Cosign `v3.1+`** anahtarsız OIDC imzalama + `SHA256SUMS` + tekrarlanabilir derleme.

### 4.3. Çekirdek Modüller Özeti
- **`coop-handler` + `coop-js-worker`:** Nucleus `.nc`/`.js`/`.zip` çalıştırma + orijinal dosyaya dokunmayan JSON Schema doğrulamalı `overlay.toml` (oyun ipucu, otomatik HUD ölçeği ayarı, Steam başlatma seçenekleri, yazılabilir `copy[]` listesi, yedekli ve geri alınabilir **`registry` / Unity `PlayerPrefs` `unity_float`** yamayıcı, otomatik `WINEDLLOVERRIDES` türetme). `coop inspect <oyun> [--json]` trafik ışığı uyumluluk raporu ve yan etkisiz `coop play <oyun> --dry-run --json`. Opsiyonel çevrimdışı taslak AI handler dönüştürücü (onaysız çalışmaz).
- **`coop-storage`:** Kademeli izolasyon → (1) Yamalı Btrfs/XFS `reflink` veya rootless kernel `overlayfs` *(opsiyonel `composefs` + `fs-verity`)* → (2) `fuse-overlayfs` → (3) Zero-FUSE linked copy. `zstd` artımlı save snapshot + *"kayıtlar Steam Cloud'a gitmez"* uyarısı + opsiyonel Syncthing/WebDAV/S3 sync.
- **`coop-display`:** Otomatik oturum algılama *(sessiz KWin fallback yasak!)*: SteamOS/Bazzite Game Mode (`nested kwin_wayland` veya Smithay + `gamescope 3.17.4+`), masaüstü Wayland (KWin/Hyprland/niri IPC), GNOME/X11 (`Xephyr` + X11 key repeat kapat/geri aç). Steam Machine (2026: 16 GB DDR5 + 8 GB VRAM, FSR 4.1) dinamik çözünürlük bütçesi, `oom_score_adj` + `systemd` `MemoryHigh` scope, `PROTON_ENABLE_WAYLAND=1` varsayılan kapalı (yalnız oyun bazlı onaylı profiller), harici FPS sınırı, paylaşımlı DXVK/VKD3D shader cache, 2 monitör şablonları (`1+1`, `1+2`, `2+2`) + 3P sürükle-bırak editör.
- **`coop-input`:** Creator-verified `evdev`/`uhid` broker + `SDL3` + **varsayılan açık sanal pad (`vpad`)** (Steam Controller 2026, DualSense `hidraw`-önce sırası, Xbox/Victrix, hotplug slot koruma, titreşim, gyro, pil uyarısı). **`L3+R3 (0.4 sn)`** → **Türkçe Q** destekli bağımsız oyuncu-içi OSK (+ Game Mode'da Steam OSK köprüsü); **`Select+Start (2.0 sn)` / `Ctrl+Q`** → güvenli çıkış; **`Ctrl+Tab` / fare odağı** → `libei 1.6.0` tek KBM paylaşımı + *"klavye sende"* rozeti; **`Guide + D-Pad Sağ`** → hızlı oyuncu overlay'i.
- **`coop-audio`:** Native `PipeWire 1.6.12+` oyuncu başı çıkış (TV / Bluetooth LDAC + SpanDSP PLC), `audio.layout`, per-player ses/mute/ducking, ONNX/Silero VAD gürültü filtresi.
- **`coop-net`:** 3 durumlu ağ politikası — `lan-only` *(varsayılan)* / `offline` / `internet`. **`pasta`** rootless netns + userspace L2/UDP switch (`0 sudo`; legacy `split-netexec` yalnız opt-in). Ev dışı arkadaş için **`iroh 1.7.x`** (post-quantum `X25519MLKEM768` + QUIC) QR kodlu P2P tünel.
- **`coop-stream`:** DMA-BUF zero-copy → **GStreamer `1.28.10+`** (`webrtcsink` + VA/NVENC/Vulkan Video AV1/HEVC, HDR10 `waylandsink`), **Wolf `v2026.12`** ve **MoonlightWeb** tarayıcı/mobil uzak oyuncu akışı.
- **`coop-emu`:** Sabit SHA-256 doğrulamalı, sürüm kilitli ve rollback destekli `gbe_fork` (SDK 1.63+, Steam Input fix, `release-2026_09_27`) / EOS / Galaxy / Plutonium yöneticisi.
- **`coop-core` & Yaşam Döngüsü:** Steam/Heroic/Lutris/Steam Proton/`compatibilitytools.d` otomatik keşfi, 5 parçalı Steam artwork (`portrait 600x900`, `wide 920x430`, `hero 1920x620`, **kasıtlı boş şeffaf `steam-logo.png`**, `icon-256.png`), Dolphin çift tıklanabilir kurulum sihirbazı, Steam kapatıp kısayol+artwork temizleyen ve `--all` verilmedikçe kayıt/handler silmeyen kaldırıcı, **`coop doctor --bundle`** (PII temizlenmiş ZIP/JSON, gerçek LAN broadcast testi, her hatada sonraki somut adım).
- **Paketleme:** **Ubuntu 22.04 LTS tabanlı AppImage (glibc 2.35+, static runtime, no `libfuse2`)**, **Flatpak (`>= 1.18.6`)**, AUR `PKGBUILD`, Fedora COPR, Nix Flake.

---

## 5. Önerilen Proje Dizin Yapısı

```text
coop-platform/
├── Cargo.toml                  # [workspace.package] license = "GPL-3.0-or-later"
├── LICENSE                     # GNU GPL v3.0 tam metni
├── LICENSES/                   # MIT.txt, Apache-2.0.txt, GPL-3.0-or-later.txt, CC-BY-SA-4.0.txt
├── REUSE.toml                  # REUSE 3.3 kuralları
├── deny.toml                   # cargo-deny lisans & RUSTSEC kapısı
├── THIRD_PARTY_NOTICES.md      # Tüm harici araçlar, eski MIT katkıları ve atıflar
├── CONTRIBUTING.md             # GPL-3.0-or-later / DCO katkı şartları
├── crates/
│   ├── coop-core/              # Keşif (Steam/Heroic/Lutris/Proton), 5-parça artwork, TR/EN i18n
│   ├── coop-handler/           # overlay.toml, UTF-8/16 INI/XML, yedekli Registry/unity_float, IR
│   ├── coop-js-worker/         # Süreç-dışı rquickjs-sys >= 0.15.0 (ağsız, exec'siz)
│   ├── coop-security/          # SHA-256 DLL onay/diff, bwrap>=0.12, Landlock, seccomp-bpf
│   ├── coop-storage/           # Reflink/kernel-overlayfs/composefs/fuse-overlayfs/linked-copy + zstd
│   ├── coop-display/           # Gamescope 3.17+, nested GameMode, KWin/Hypr/niri, Xephyr, VRAM bütçe
│   ├── coop-input/             # evdev/uhid broker, vpad, libei 1.6, OSK (TR-Q), chords
│   ├── coop-audio/             # PipeWire 1.6.12+ native graph router
│   ├── coop-net/               # pasta netns, L2/UDP switch, 3-durum politika, iroh 1.7 PQ-QUIC
│   ├── coop-stream/            # DMA-BUF, GStreamer 1.28+, VA/NVENC/Vulkan Video, Wolf/Web
│   ├── coop-emu/               # SHA-256 doğrulamalı gbe_fork/EOS/Galaxy/Plutonium yöneticisi
│   ├── coop-daemon/            # Rootless Unix socket IPC + systemd MemoryHigh scope
│   ├── coop-cli/               # inspect, play --dry-run --json, doctor --bundle
│   ├── coop-tui/               # ratatui TUI
│   └── coop-gui/               # CXX-Qt 0.10 + Qt 6.12.1 QML Desktop & 10-ft Gamepad UI
├── handlers-overlays/          # Doğrulanmış overlay.toml dosyaları (DST, Valheim, Windrose, L4D2...)
├── assets/steam/               # 5 parçalı Steam artwork + boş steam-logo.png
└── packaging/                  # AppImage (22.04 base), Flatpak (>=1.18.6), AUR, COPR, Nix, Decky
```

---

## 6. Uygulama Yol Haritası ve Kabul Ölçütleri

| Faz | Zaman | Kapsam |
| :--- | :---: | :--- |
| **Faz 1 — Lisans, Çekirdek & Tak-ve-Oyna** | **2027 Q1** | `GPL-3.0-or-later` + `REUSE.toml` + `deny.toml` + CI kapısı; Steam/Heroic/Lutris/Proton keşfi; varsayılan `vpad`; 5-parça artwork; çift tıkla kurulum/sihirbaz + `--all` korumalı kaldırıcı; Ubuntu 22.04 LTS AppImage; SHA-256 `gbe_fork` yöneticisi; TR/EN UI. |
| **Faz 2 — Deck, TV & Ergonomi** | **2027 Q2** | Game Mode nested `kwin_wayland` + `gamescope 3.17.4+`; `Xephyr` fallback (key repeat restore); TR-Q OSK (`L3+R3`); `libei 1.6` `Ctrl+Tab`; Steam Machine 8 GB VRAM bütçesi; PipeWire `1.6.12` native ses; `systemd` `MemoryHigh`; `coop doctor --bundle`; 2 monitör şablonları. |
| **Faz 3 — Güvenli Handler & Rootless Ağ** | **2027 Q3** | `bwrap >= 0.12` + Landlock + `seccomp`; `play --dry-run --json`; SHA-256 DLL onay/diff; yedekli `registry`/`unity_float`; `overlay.toml` + HUD ölçeği; 3 durumlu ağ + `pasta` netns; `CVE-2026-64600` kontrollü reflink/`composefs`; SLSA v1.2 + Cosign v3.1 CI; Qt Bridges GA değerlendirmesi. |
| **Faz 4 — Nucleus & Hibrit Uzaktan Oyun** | **2027 Q4** | Süreç-dışı `coop-js-worker` (`rquickjs-sys >= 0.15.0`); `inspect` + uyumluluk veritabanı; `iroh 1.7+` QR P2P LAN; GStreamer `1.28+` `webrtcsink` + Wolf/MoonlightWeb; Flatpak `>= 1.18.6` & Decky Loader; taslak AI handler dönüştürücü. |

### Zorunlu Kabul Ölçütleri (Her Sürüm İçin)
- `cargo deny check licenses advisories` ve `reuse lint` hatasız geçer.
- Varsayılan tüm modlarda **`0 sudo`** komutu.
- Gerçek oyun kurulumuna asla yazılmaz; çökme sonrası mount/pad/panel/key-repeat otomatik geri döner.
- Yamalı Btrfs/XFS reflink ile 70 GB oyun izolasyonu **`< 1 sn`**, boşta GUI RAM **`< 80 MB`**, **glibc 2.35+** tüm dağıtımlarda tek AppImage.
- `coop doctor --verify-sandbox` testi `~/.ssh`, `$HOME` kökü, diğer oyuncu kayıtları, PulseAudio soketleri ve `coop-js-worker` ağ/exec erişiminin tamamen kapalı olduğunu kanıtlar.
- Steam Deck/Machine Game Mode, KDE Wayland ve en az bir KDE dışı ortamda klavyesiz tam akışla (*kur → seç → kol ata → oyna → çık*) test edilir; her hata mesajı kullanıcıya sonraki somut adımı bildirir.