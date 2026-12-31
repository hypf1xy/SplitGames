# SplitGames Handler v2 — Birleşik Mimari RFC, Resmi Sözleşmeler ve TODO

> **Proje:** `https://github.com/hypf1xy/SplitGames` (GPL-3.0-or-later)
> **Önerilen Konum:** `docs/architecture/HANDLER-V2-RFC.md`
> **Belge Türü:** Tek kaynak mimari spesifikasyon + kanonik sözleşmeler + uygulama yol haritası (`v2.0.0-draft`)
> **Hedef Ekosistem Bazı (26 Aralık 2026):** `Rust 1.101.0` · `Wasmtime 52.0.1` · `WASI 0.3.0` *(çift profilli)* · `schemars 1.2.3` · `landlock 0.4.8` (Linux 7.2 / ABI v10) · `seccompiler 0.5.0` · `goblin 0.10.x` · `oxc_parser 0.164.0` · `rmcp 3.17.0` (`MCP 2026-07-28`) · `ed25519-dalek 3.0.0` + `curve25519-dalek >= 5.1.0` · `umu-launcher 1.4.4` · `gamescope 3.17.0` (`3.17.2` testing) · `fuse-overlayfs >= 1.18`
> **İsimlendirme Kuralı:** `README.md` / `install.sh` içinde doğrulanan mevcut araçlar (`split-recipe`, `split-handler`, `split-handler.py`, `split-emu-cfg`, `split-modpack`, `split-doctor`, `split-netexec`, `split-lan-relay`, `split-net-setup`, `split-net-diag`, `split-remote`, `split-audio`, `split-pad`, `split-chord`, `split-tile`, `split-scan`, `split-backup`, `split-run`, `split-stop`, `split-gui-rs`, `split-tui`, `split-backdrop`) doğrudan adlarıyla; yeni önerilen crate/binary'ler *(yeni crate)* olarak işaretlenmiştir.

---

## İçindekiler

1. [Tek Cümlelik Vizyon ve Temel İlkeler](#1-tek-cümlelik-vizyon-ve-temel-ilkeler)
2. [Mevcut Durum, İnceleme Bulguları ve Rakip Karşılaştırması](#2-mevcut-durum-inceleme-bulguları-ve-rakip-karşılaştırması)
3. [Birleşik Mimari: 12 Temel Sütun](#3-birleşik-mimari-12-temel-sütun)
4. [Örnek Minimal Delta `recipe.toml` (`splitgames.recipe/v2`)](#4-örnek-minimal-delta-recipetoml-splitgamesrecipev2)
5. [Mevcut SplitGames Araçları ve Yeni Crate Haritası](#5-mevcut-splitgames-araçları-ve-yeni-crate-haritası)
6. [Resmi Sözleşmeler (Source of Truth)](#6-resmi-sözleşmeler-source-of-truth)
   - [6.0 Sürümleme, Fail-Closed ve Artifact Ayrımı](#60-sürümleme-fail-closed-ve-artifact-ayrımı)
   - [6.1 `recipe.toml` v2 Şema Sözleşmesi (`splitgames.recipe/v2`)](#61-recipetoml-v2-şema-sözleşmesi-splitgamesrecipev2)
   - [6.2 Derlenmiş Çalışma Planı Sözleşmesi (`plan.lock`)](#62-derlenmiş-çalışma-planı-sözleşmesi-planlock)
   - [6.3 Mixin Birleştirme, Capability Tavanı ve Tier 0–3 Matrisi](#63-mixin-birleştirme-capability-tavanı-ve-tier-03-matrisi)
   - [6.4 Orkestratör DAG, Lobi Durum Makinesi ve `session-events.jsonl`](#64-orkestratör-dag-lobi-durum-makinesi-ve-session-eventsjsonl)
   - [6.5 Compositor, Input (`hidraw`) ve PipeWire Audio Backend Trait Sözleşmesi](#65-compositor-input-hidraw-ve-pipewire-audio-backend-trait-sözleşmesi)
   - [6.6 Wasm Eklenti Sözleşmesi (`wit/handler.wit`) ve Güvenlik Sınırları](#66-wasm-eklenti-sözleşmesi-withandlerwit-ve-güvenlik-sınırları)
   - [6.7 `.sgh` Paket Yapısı, `recipe.lock` ve İmzalama / Güven Politikası](#67-sgh-paket-yapısı-recipelock-ve-imzalama--güven-politikası)
   - [6.8 Tek-Kopya Mod IPC Sözleşmesi (`single-copy-mod`)](#68-tek-kopya-mod-ipc-sözleşmesi-single-copy-mod)
   - [6.9 `split-mcp` Araç Sözleşmesi (`MCP 2026-07-28` / `rmcp 3.17.0`)](#69-split-mcp-araç-sözleşmesi-mcp-2026-07-28--rmcp-3170)
   - [6.10 Headless QA (`qa/smoke.toml`), Doğrulama Makbuzu ve `known-issues.toml`](#610-headless-qa-qasmoketoml-doğrulama-makbuzu-ve-known-issuestoml)
   - [6.11 CLI Çıkış Kodları ve `--json` Hata Zarfı](#611-cli-çıkış-kodları-ve---json-hata-zarfı)
   - [6.12 Hukuki, Lisans, Temiz-Oda ve Katkı Politikası](#612-hukuki-lisans-temiz-oda-ve-katkı-politikası)
7. [Uygulama Planı (TODO — Faz 0 → Faz 5)](#7-uygulama-planı-todo--faz-0--faz-5)
8. [İlk Hafta Sprinti ve v2.0 Yayın Kapısı (Release Gate)](#8-İlk-hafta-sprinti-ve-v20-yayın-kapısı-release-gate)
9. [Başarı Ölçütleri (Hedef) ve Bilinen Upstream Riskleri](#9-başarı-ölçütleri-hedef-ve-bilinen-upstream-riskleri)
10. [Referanslar ve Tasarım Karar Kaydı (ADR Özeti)](#10-referanslar-ve-tasarım-karar-kaydı-adr-özeti)

---

## 1. Tek Cümlelik Vizyon ve Temel İlkeler

> **Handler, "şu dosyaları körlemesine değiştir" diyen bir yama betiği değildir; oyunun _neye ihtiyaç duyduğunu_ beyan eden, motor tarafından deterministik bir `plan.lock` çıktısına derlenen, 6 katmanlı yalıtımla çalışan, kendini problarla kanıtlayan ve her adımı tek komutla geri alınabilir bir sözleşmedir.**

**5 Değişmez Mühendislik İlkesi:**
1. **Doğrulama olmadan otomasyon yok:** Sıra her zaman `Temel Onarım → Plan Derleyicisi → Doğrulama Probları → Öğretme Modu → İçe Aktarma → Wasm & AI`.
2. **Sıfır sessiz hata:** Bilinmeyen alan, eksik `{placeholder}`, başarısız yama, uyumsuz `build_id` veya `no_overlay` çakışması asla yutulmaz.
3. **Orijinal oyun dizinine sıfır yazma:** Oturum öncesi ve sonrası SHA-256 / `mtime` değişmezliği CI testiyle garanti edilir.
4. **Sıfır-güven varsayılan:** Hiçbir handler varsayılan olarak host kabuğu çalıştırmaz, ikili `.dll`/`.exe` gömmez ve ilan edilmemiş izin kullanmaz.
5. **Karmaşıklık disiplini:** Ortalama bir oyun tarifi **≤ 35 satır** delta TOML olmalıdır; tekrarlayan her kalıp bir `archetype:`/`trait:` mixin'ine ayrıştırılır.

---

## 2. Mevcut Durum, İnceleme Bulguları ve Rakip Karşılaştırması

SplitGames hâlihazırda güçlü bir temele sahiptir: **Rust + CXX-Qt** çekirdeği (`QtQuick.Controls.Basic`, Ubuntu 26.04 / glibc 2.43 AppImage, CachyOS / KDE Plasma 6.8.4 Wayland / Qt 6.12.1 üzerinde testli), **KWin / Hyprland / niri** çoklu compositor desteği, `gamescope` + `bubblewrap` + `fuse-overlayfs` izolasyonu, opsiyonel `netns` Virtual LAN (`split-netexec`, `split-lan-relay`), `split-remote` (PipeWire + VA-API), 23 multicall symlink ve AI-destekli geliştirme yapısı (`AGENTS.md`, `CLAUDE.md`, `.agents/`, `.claude/`).

### 2.1. Faz 0'da Doğrulanacak Kod İnceleme Bulguları

*(Kaynak: `claude_v2` statik kod okuması; çalıştırılıp yeniden üretilmemiştir — Faz 0'ın ilk görevi her biri için yeniden üretme testi yazmaktır.)*

| # | Tespit Edilen Kusur | Etkisi | Hedef Çözüm |
| :-: | :--- | :--- | :--- |
| 1 | Yamalanan config dosyası kalıcı kayıt katmanına (`gamesaves/<slug>`) kopyalanıp sonraki açılışlarda yenilenmiyor | Oyun güncellenince eski config yeniyi gölgeliyor | 6 katmanlı VFS: üretilen config katmanı + sahipli anahtar 3-yönlü birleştirme |
| 2 | `text` yamaları her açılışta önceden yamalanmış dosyaya yeniden uygulanıyor | `1920 → {iw}` gibi değişimler ekran düzeni değişince bozuluyor | Kaynaktan deterministik yeniden derleme (`plan.lock`) + AST yamaları |
| 3 | Yamalar yalnızca oyun klasörü kökünü hedefleyebiliyor | `windata` / `AppData` / `Documents` / `XDG_DATA_HOME` ayarları yamalanamıyor | Çoklu kök: `root = "game" \| "windata" \| "home" \| "prefix"` |
| 4 | `no_overlay` açıkken handler sessizce atlanıyor | Kullanıcı handler'ın çalışmadığını fark etmiyor | Açık hata veya `--ignore-handler` onayıyla uyarı |
| 5 | Bilinmeyen yama tipi, eksik kopya kaynağı ve bilinmeyen `{değişken}` sessizce geçiliyor | Hata ayıklama körleşiyor | `deny_unknown_fields` + `E_TEMPLATE_INVALID` + Levenshtein öneri |
| 6 | Handler bağlamında `{players}` eksik | Argümanlarda çalışan değişken yamalarda kullanılamıyor | Ortak şablon bağlamı: `{tile.w}`, `{tile.h}`, `{seat}`, `{players}`, `{ip}`, `{opt.<id>}` |
| 7 | Handler JSON, `FixRecipe` ve `GameManifest` ayrık modeller; `ManifestImporter` uygulaması yok | Şemalar zamanla birbirinden sapıyor | Tek kanonik `split-handler-spec` + gerçek `ManifestImporter` (`split-import`) |
| 8 | İzin verilen hook'lar doğrudan host üzerinde çalışıyor | Tek bir onay tüm sandbox sınırını deliyor | Capability-kısıtlı `split-wasm-host` (OS sandbox + yakıt/bellek limiti) |
| 9 | Fix uygulamak `handlers/<slug>.json` dosyasını yeniden yazıyor (yedek alarak) | Elle yapılan ayarlar ve hook'lar aktif dosyadan düşüyor | Değişmez kaynak tarif + türetilen `plan.lock` + `rollback` |

### 2.2. Rakip Karşılaştırması (Aralık 2026)

| Boyut | Nucleus Co-op `v2.4.2` (Win) | PartyDeck `v0.8.7-f` (Linux) | Janus Split Screen (Linux) | Big Picture Co-Op (SteamOS) | SplitGames v2 (Hedef) |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **Handler Formatı** | İmperatif ES5 JS (`Jint 2.11.58`, `Game.*`) | Deklaratif `.pd2` / `handler.json` (v3) | Tek dosyalı JS (`Game.*` + `Game.play(ctx)`) | `splitscreen.me` handler uyumlu + Linux yamaları | **Deklaratif `recipe.toml` v2 + Opsiyonel Wasm Component** |
| **Güvenlik / Sandbox** | Yok (admin / Defender istisnası; `nucleus` şifreli zip) | Orta (`bwrap` izolasyonu, imzasız paket) | Yok (*"full access to your computer"*) | Sınırlı / erken sürüm | **Sıfır-Güven** (WIT capability + `bwrap` + `Landlock` + `seccompiler`) |
| **Compositor** | Win32 pencere | KWin 6.0+ (SteamOS 3.8.1+) | KDE Plasma Wayland | Wayland / X11 (Deck Big Picture) | **KWin + Hyprland + niri + `gamescope` Headless** |
| **Katman / Geri Alma** | Kopya / symlink | Overlay klasörü | İzole profil | Handler kopyası | **6 Katman + `plan.lock` (`plan\|diff\|apply\|rollback`)** |
| **Ağ / Kimlik** | `ForceBindIP` / `127.0.0.1` | Goldberg LAN (UDP `47584`) | Goldberg `invites` / `goldbergDisableLan` | LAN / Goldberg | **`[needs]` Sağlayıcı Merdiveni + `netns` Virtual LAN + `split-lan-relay`** |
| **Doğrulama / QA** | Dış testbench (`ProtoController5` 16 Hub handler hatası) | Manuel / GUI | Web inceleme + yorum | Manuel QA | **Çalışma Anı Probları + Doğrulama Makbuzu + `--matrix` CI** |
| **Handler Üretimi** | Elle + Process Explorer | Elle / GUI | Elle / AI | Nucleus uyarlama | **"Bana Öğret" Overlay Diff + `split-probe` + `split-mcp`** |
| **Canlı Oturum / Uzak** | Statik | Statik | **Drop-in / Drop-out reflow** | Statik | **Reaktif DAG + `hot_respawn_slot` + Yerel/`split-remote` Hibrit** |

### 2.3. Rakiplerin 5 Yapısal Kusuru
1. **Ya çok katı ya çok tehlikeli:** Düz JSON karmaşık oyunlarda tıkanırken kısıtsız JS tam yetkili kod çalıştırır.
2. **Sessiz yazım hataları ve eski motor:** `Jint 2.11.58` yalnızca ES5 kabul eder ve geçersiz alanları sessizce yok sayar.
3. **Kopyala-yapıştır cehennemi:** Motor/emülatör kuralları yüzlerce handler'da tekrarlanır; tek upstream değişimi toplu kırılma yaratır.
4. **Kör `sleep()` orkestrasyonu:** Sabit gecikmeler yavaş diskte çöker, hızlı NVMe'de boş yere bekletir.
5. **Tedarik zinciri riski:** Paket içine ikili `.dll`/`.exe` gömmek kritik risk taşır (`Detanup01/gbe_fork#654` — korsan oyunlarda trojanlı `gbe_fork` build uyarısı).

---

## 3. Birleşik Mimari: 12 Temel Sütun

1. **Çift Katmanlı Motor (`recipe.toml` v2 + Capability-Kısıtlı Wasm):** Oyunların ~%85–90'ı sıfır-kod deklaratif `recipe.toml` ile; kalan karmaşık vakalar ayrı bir OS-izole süreçte (`split-wasm-host` *(yeni crate)*) çalışan imzalı `.wasm` bileşenleriyle yürütülür.
2. **Derleyici Modeli (`plan.lock`) ve 6 Katmanlı VFS:** Handler doğrudan dosyaya yazmaz; deterministik `plan.lock` çıktısına derlenir (`plan`, `diff`, `apply`, `rollback`). Katmanlar:
   - **Katman 0 (`ro`):** Orijinal oyun kurulumu *(değişmez; hash/mtime invariant)*.
   - **Katman 1 (`ro`):** İçerik-adresli runtime/emülatör cache'i (`recipe.lock` üzerinden indirilen `gbe_fork`, `ColdClientLoader`, `BepInEx`).
   - **Katman 2 (`ro`):** `split-modpack` ve içerik hash'li handler varlıkları.
   - **Katman 3 (`ro`, her açılışta sıfırdan):** `plan.lock` tarafından üretilen config katmanı *(oyunun kendisi de aynı dosyayı yazıyorsa yalnızca handler'ın **sahip olduğu anahtarlar** 3-yönlü birleştirmeyle uygulanır)*.
   - **Katman 4 (`rw`, kalıcı):** Oyuncuya ait kayıt katmanı (oturum öncesi/sonrası **BLAKE3 diff** ve `.tar.zst` `split-backup` yedeği). Config dosyaları buraya kopyalanıp gölgelenmez.
   - **Katman 5 (`tmpfs`, geçici):** Shader cache, scratch, loglar ve oturum soketleri.
   - *Backend önceliği:* unprivileged kernel `overlayfs` → Btrfs/ZFS CoW reflink → **`fuse-overlayfs >= 1.18`** (`CVE-2026-52791` ve `CVE-2026-77478` yamalı).
3. **Mekanizma Değil İhtiyaç (`[needs]`) + Sağlayıcı Merdiveni:** Handler `netns: true` yerine `lan_discovery = { proto = "udp", ports = [47584] }` beyan eder. Motor en az ayrıcalıklı çalışan sağlayıcıyı seçer: `native-lan` → `gbe-fork-regular` → `gbe-fork-experimental` → `cold-client-loader` → `eos-nemirtingas` → `gog-galaxy` → `dedicated-sidecar` → `split-netns` (`split-netexec` + `split-lan-relay`). Yeni bir protokol geldiğinde yüzlerce handler değil tek sağlayıcı güncellenir.
4. **Composable Motor Arketipleri (Mixin / Trait Kalıtımı):** `extends = ["engine:unreal5@2", "net:gbe-coldclient@2026", "input:xinput-isolated@1", "runtime:proton-umu@1"]`. Oyun tarifi yalnızca farkı (delta) yazar; capability tavanını aşan mixin reddedilir ve efektif `Tier 0–3` otomatik `max(...)` olarak hesaplanır.
5. **Çoklu Kök, Çoklu Format AST ve Güvenli AOB `.sigpatch`:** `root = "game" | "windata" | "home" | "prefix"`. Formatlar: `ini` (kodlama/CRLF koruyan), `xml` (XXE/DTD kapalı), `json` (RFC 6901 JSON Pointer), `toml`, `yaml`, `vdf` (Valve KeyValues), `cfg` (Source), `registry` (Wine `user.reg`). İkili yamalar sabit offset yerine wildcard'lı AOB imzası (`expected_matches = 1` + `target_sha256`/`blake3`) kullanır; uyuşmazlıkta dosyaya dokunmadan durur (`E_AOB_MISMATCH`).
6. **Kendini Doğrulayan Problar ve Doğrulama Makbuzu:** Her handler `[[verify]]` probları taşır (`window_mapped`, `pad_events = "own_only"`, `game_dir_untouched`, `peers_discovered`). Sonuç; oyun `build_id`, Proton, `gamescope`, compositor, GPU ve insan-onaylı kontrolleri içeren bir **doğrulama makbuzuna** dönüşür.
7. **Reaktif Yaşam Döngüsü DAG'ı, `StaggeredBoot`, Lobi ve `hot_respawn_slot`:** Sabit `sleep()` yerine `gamescope -R` (`--ready-fd`), `window_mapped`, `port_listening`, `log_match`, `file_exists` sinyalleri kullanılır. GPU çekişmesine karşı `sequential-until-ready` kuyruğu, isteğe bağlı lobi durum makinesi, Drop-in/Drop-out (`DynamicReflow`), `split-remote` hibrit koltuklar ve çöken tek koltuğu yeniden başlatan `hot_respawn_slot` desteklenir.
8. **"Bana Öğret" Modu, `split-probe` ve Otomatik Çözüm Arayıcı:**
   - **Bana Öğret:** Temiz overlay'de oyun açılır → kullanıcı ayarı değiştirip çıkar → ikinci turla gürültü (zaman damgası vb.) elenir → `[[config]]` ve gerekiyorsa `user.reg` farkı otomatik üretilir.
   - **`split-probe`:** `split-scan` (`goblin` PE/ELF statik tarama) + `strace`/`fanotify` (opsiyonel eBPF) + `WINEDEBUG=+file,+sync,+winsock` ile save/config/mutex/port/SDK/anti-tamper tespiti ve güven skorlu taslak `recipe.toml`.
   - **Auto-Solver:** Atılabilir katmanda sınırlı deneme bütçesiyle `ntsync`/`fsync`, WOW64, XInput modu, ağ sağlayıcısı ve başlatma politikasını deneyip probları geçen **en küçük** farkı önerir.
9. **Güvenli Çapraz Ekosistem Aktarımı (`split-import`):** `oxc_parser 0.164.0` ile **hiçbir JS kodunu çalıştırmadan** yerel Nucleus `.js`/`.nc`, PartyDeck `.pd2` (v3) ve Janus `.js` dosyalarını taslak `recipe.toml` + `MIGRATION_NOTES.md` çıktısına çevirir (`ManifestImporter` uygulaması).
10. **Offline `--matrix` Dry-Run ve `split-mcp`:** Oyunu açmadan `[2p, 3p, 4p] × [1080p, 1440p, 4K, ultrawide, dual-monitor] × [kwin, hyprland, niri]` matrisi simüle edilir. `split-mcp` *(yeni crate)* (`rmcp 3.17.0`) `AGENTS.md` / `.claude/` / `.agents/` ajanlarına aynı doğrulama ve headless QA döngüsünü açar (`cranebeaker/coop-anything` deseni).
11. **Donanım Farkında Orkestrasyon, Ses ve Uzak Oyun:** Otomatik `gamescope` ölçekleme (`fsr`, `nis`, `sgsr`), `--prefer-vk-device` çoklu-GPU, `cgroups v2` adil `cpu.weight`/`io.weight`, opsiyonel kullanıcı-sağlamalı `lsfg-vk 2.1.0` (LSFG 4.0 + HDR) / `MAKO 5.9.0` toggle'ı *(shader/`Lossless.dll` dağıtılmaz!)*, `split-audio` (`tv_balanced` / `per_seat_headset` / `p1_music` + mikrofon izolasyonu), `split-pad` `hidraw` maskeleme ve birinci sınıf `[remote_play]` (`split-remote` / PipeWire + VA-API).
12. **Sıfır-Güven Tedarik Zinciri ve Görsel Güven Kartı:** `.sgh` paketlerinde yasaklı ikili/script reddi, `recipe.lock` (`SHA-256` + `extract_only`), `ed25519-dalek 3.0.0` `verify_strict()` (`curve25519-dalek >= 5.1.0`), Faz 5'te federatif GitHub registry + offline Sigstore doğrulaması, `split-gui-rs` içinde renkli `Tier 0–3` rozeti, **güncellemede izin farkı (permission diff)**, QR kaynak doğrulama kartı ve görsel Recipe Builder.

---

## 4. Örnek Minimal Delta `recipe.toml` (`splitgames.recipe/v2`)

```toml
schema = "splitgames.recipe/v2"
extends = ["engine:unity-mono@1", "net:gbe-fork-invites@2026", "input:xinput-isolated@1", "runtime:proton-umu@1"]

[meta]
slug = "lethal-company"
name = "Lethal Company"
version = "2.0.0"
min_players = 2
max_players = 4
authors = ["community"]

[match]
steam_appid = 1966720
exe_names = ["Lethal Company.exe"]
tested_build_ids = ["16204910"]

[needs]
distinct_identity = true
lan_discovery = { protocol = "udp", ports = [47584] }
input_without_focus = true

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES", "$WINDATA"]
network = "virtual_lan_only"
allow_wasm_plugin = false

[launch]
exe = "Lethal Company.exe"
umu_gameid = "1966720"
umu_store = "steam"
args = ["-screen-fullscreen", "0", "-screen-width", "{tile.w}", "-screen-height", "{tile.h}"]
ready_when = { all_of = ["gamescope_ready_fd", { window_mapped = { timeout_ms = 25000 } }] }

[vfs]
strategy = "auto"
layers = [{ kind = "modpack", id = "lc-split-ui-scale", optional_flag = "ui_scale" }]
persistent_paths = ["$WINDATA/LocalLow/ZeekerssRBLX/Lethal Company"]

[[options]]
id = "ui_scale"
type = "bool"
default = true
label = "Küçük ekran için büyük UI ölçeği"

[[verify]]
after_sec = 45
window_visible = true
game_dir_untouched = true
pad_events = "own_only"
```

---

## 5. Mevcut SplitGames Araçları ve Yeni Crate Haritası

| Bileşen | Durum | Yeni Mimari Rolü |
| :--- | :---: | :--- |
| `split-handler-spec` *(yeni crate)* | Yeni | `recipe.toml` v2, mixin çözümleme, `[needs]` şeması, `capabilities`, `recipe.lock`, `plan.lock` modelleri, `schemars 1.x` JSON Schema 2020-12 üretici, Levenshtein öneriler |
| `split-orchestrator` *(yeni crate)* | Yeni | Async DAG durum makinesi, `StaggeredBoot`, `DynamicReflow`, `hot_respawn_slot`, lobi orkestrasyonu, `session-events.jsonl` |
| `split-sandbox` *(yeni crate)* | Yeni | 6 katmanlı VFS yöneticisi, `bwrap` + `landlock 0.4.8` + `seccompiler 0.5.0` profilleyici, backend seçici (`kernel_overlayfs` → `reflink` → `fuse-overlayfs >= 1.18`) |
| `split-trust` *(yeni crate)* | Yeni | `.sgh` (`tar.zst`) paketleyici/açıcı (zip-bomb/traversal/symlink reddi), yasaklı ikili denetimi, `recipe.lock` önbelleği, `ed25519-dalek 3.0.0` `verify_strict()` (+ Faz 5 offline Sigstore) |
| `split-wasm-host` *(yeni binary/crate)* | Yeni | `wasm-hooks` feature-gated ayrı OS-izole süreç; `wasmtime >= 52.0.1`, yakıt/bellek limiti, `wit/handler.wit` |
| `split-import` *(yeni crate/symlink)* | Yeni | `ManifestImporter` uygulaması; `oxc_parser 0.164.0` ile sıfır-çalıştırmalı Nucleus / PartyDeck `.pd2` / Janus dönüştürücü |
| `split-probe` *(yeni crate/symlink)* | Yeni | Statik `split-scan` v2 (`goblin 0.10.x`) + sandbox trace (`strace`/`fanotify`/`WINEDEBUG`) + "Bana Öğret" overlay diff + Auto-Solver |
| `split-mcp` *(yeni crate/symlink)* | Yeni | `rmcp 3.17.0` (`default-features = false`), `stdio` MCP `2026-07-28` sunucusu |
| `split-recipe` / `split-handler` | Mevcut | `validate`, `schema`, `plan`, `diff`, `apply`, `rollback`, `check --matrix`, `migrate`, `doctor`, `install` CLI yüzeyi |
| `split-handler.py` | Mevcut | Legacy salt-okuma uyumluluk köprüsü + `stderr` deprecation uyarısı (v3/v5'te kaldırma adayı) |
| `split-doctor` | Mevcut | Preflight gate (`GAMEID`/`STORE`, Proton yolu, `/dev/ntsync`, FS reflink, RAM/VRAM), `fuse-overlayfs >= 1.18`, Landlock ABI, `known-issues.toml`, `--diff-last-update` |
| `split-emu-cfg` | Mevcut | Sağlayıcı merdivenine bağlı `gbe_fork`, `ColdClientLoader`, `eos_nemirtingas`, `gog_galaxy` config ve deterministik `steam_id`/`hwid_mode` üretici |
| `split-modpack` | Mevcut | Salt-okunur `Katman 2` mod paketi yöneticisi + `single-copy-mod` IPC |
| `split-netexec` / `split-lan-relay` | Mevcut | `virtual_lan` `netns` izolasyonu (`10.200.0.x`, benzersiz MAC/hostname) ve çoklu-PC LAN köprüleme |
| `split-remote` | Mevcut | `hybrid-remote` koltukları için `gamescope --backend headless` + `libei` + PipeWire/VA-API akışı |
| `split-tile` / `split-pad` / `split-chord` / `split-audio` | Mevcut | Compositor (`kwin`/`hyprland`/`niri`/`gamescope-headless`), `evdev`+`hidraw` izolasyonu, Drop-in/out & L3+R3 OSK kısayolları, PipeWire ses profilleri |
| `split-backup` / `split-scan` | Mevcut | BLAKE3 save diff + `.tar.zst` yedekleme; PE/ELF/SDK/anti-cheat parmak izi |
| `split-gui-rs` / `split-tui` | Mevcut | `[[options]]` otomatik widget, `Tier 0–3` rozeti, izin farkı ekranı, QR doğrulama kartı, `--gamepad` Big Picture navigasyonu, görsel Recipe Builder |
| `AGENTS.md` / `CLAUDE.md` / `.agents/` / `.claude/` | Mevcut | `split-mcp`, `recipe.toml` v2, güvenlik/feature-flag kuralları ve zorunlu doğrulama kapıları |

---

## 6. Resmi Sözleşmeler (Source of Truth)

### 6.0. Sürümleme, Fail-Closed ve Artifact Ayrımı

1. **SemVer:** Her sözleşme bağımsız sürümlenir (`splitgames.recipe/v2`, `splitgames.plan/v1`, `splitgames.lock/v1`, `splitgames:handler@2.0.0`, `mod-ipc v1`, `qa v1`, `compat v1`). `MAJOR` kırıcılıklarda `split-handler migrate` zorunludur.
2. **Fail-Closed & Sıfır Sessiz Alan:** `recipe.toml`, `capabilities`, `recipe.lock`, `trust-policy.json`, `compat-report.jsonl` şemalarının tamamında `additionalProperties: false` / `#[serde(deny_unknown_fields)]` zorunludur.
3. **Tek Doğruluk Kaynağı:** Kanonik şemalar Rust tiplerinden `schemars = "1"` (`1.2.3`) ile üretilir; `schemas/*.schema.json`, `wit/handler.wit` ve `schemas/mcp-tools.snapshot.json` üzerinde CI drift testi koşar.
4. **Dört Dosya Rolünün Kesin Ayrımı:**

| Dosya | Konum | Amaç |
| :--- | :--- | :--- |
| **`recipe.toml`** | Repo / `.sgh` | İnsan tarafından yazılan bildirimsel kaynak tarif |
| **`recipe.lock`** | Repo / `.sgh` | *Tedarik zinciri kilidi:* dış emülatör/mod/wasm URL + SHA-256 + `extract_only` + lisans |
| **`plan.lock`** | Yerel oturum dizini | *Çalışma anı derleme planı:* tarif + mixin + oyun build + makine + oyuncu sayısı → kesin mount/env/config/izin planı |
| **`session-events.jsonl`** & **`receipt.json`** | Yerel log / opt-in | Olay akışı (NDJSON) ve `[[verify]]` doğrulama makbuzu (`compat-report.jsonl`) |

---

### 6.1. `recipe.toml` v2 Şema Sözleşmesi (`splitgames.recipe/v2`)

| Bölüm / Alan | Tip | Zorunlu | Varsayılan | Sözleşme / Kısıt |
| :--- | :--- | :---: | :--- | :--- |
| `schema` | `const` | Evet | — | `"splitgames.recipe/v2"` |
| `extends` | `list<string>` | Hayır | `[]` | `<ns>:<id>@<major>` (döngü yasak) |
| `meta.slug` | `string` | Evet | — | `^[a-z0-9][a-z0-9-]{1,62}$` |
| `meta.name` / `version` | `string` / `semver` | Evet | — | `name` 1–120 kr; `MAJOR.MINOR.PATCH` |
| `meta.mode` | `enum` | Hayır | `"multi-instance"` | `"multi-instance" \| "single-copy-mod" \| "hybrid-remote"` |
| `meta.min_players` / `max_players` | `u8` | Evet | — | `1 <= min <= max <= 16` |
| `match.steam_appid` / `store` | `u32` / `enum` | Hayır | `null` | `"steam" \| "epic" \| "gog" \| "itch" \| "local"` |
| `match.exe_names` | `list<string>` | Hayır | `[]` | Statik `split-scan` eşleşmesi |
| `match.tested_build_ids` / `exe_sha256` | `list<string>` | Hayır | `[]` | Güncelleme kırılma koruması |
| `needs.*` | `object` | Hayır | `{}` | `distinct_identity`, `lan_discovery { protocol, ports[] }`, `input_without_focus`, `single_instance_lock` (`"none"\|"separate_prefix"\|"bypass"`) |
| `capabilities.fs_read` | `list<alias>` | Evet | `["$GAMEDIR"]` | Yalnızca tanımlı alias'lar (`$GAMEDIR`, `$MODS`, `$RUNTIME`) |
| `capabilities.fs_write` | `list<alias>` | Evet | `["$SAVES"]` | `$GAMEDIR` yazılamaz; izinli: `$SAVES`, `$WINDATA`, `$HOME`, `$PREFIX`, `$TMP` |
| `capabilities.network` | `enum` | Evet | `"none"` | `"none" \| "loopback" \| "lan" \| "virtual_lan_only" \| "internet"` |
| `capabilities.allowed_ports` | `list<{proto,port}>` | Hayır | `[]` | `tcp\|udp`, `1..=65535` |
| `capabilities.hide_unassigned_hidraw` | `bool` | Hayır | `true` | Koltuğa atanmamış `evdev` + `hidraw` gizleme |
| `capabilities.allow_wasm_plugin` | `bool` | Hayır | `false` | `true` ise `plugin.wasm` + `recipe.lock` hash zorunlu |
| `capabilities.allow_unsandboxed_helper` | `bool` | Hayır | `false` | Legacy istisna; Hub `"Verified"` rozeti **verilmez** |
| `launch.exe` | `rel-path` | Evet | — | `$GAMEDIR` içi göreli yol (`..`, mutlak yol yasak) |
| `launch.umu_gameid` / `umu_store` | `string` | Koşullu | — | `runner == "umu"` için **zorunlu** (`umu-default`/`"none"` engeli) |
| `launch.runner` | `enum` | Hayır | `"umu"` | `"umu" \| "native-linux" \| "emulator"` |
| `launch.ntsync` | `enum` | Hayır | `"auto"` | `"auto" \| "require" \| "off"` |
| `launch.min_vram_mb` | `u32` | Hayır | `0` | Preflight RAM/VRAM bütçe tahmini |
| `launch.args` | `list<string>` | Hayır | `[]` | Şablonlar: `{tile.w}`, `{tile.h}`, `{seat}`, `{players}`, `{ip}`, `{opt.<id>}` |
| `launch.ready_when` | `dag-expr` | Evet | — | Boş olamaz; sabit `sleep` yerine olay düğümü |
| `vfs.strategy` | `enum` | Hayır | `"auto"` | `"auto" \| "kernel_overlayfs" \| "reflink" \| "fuse_overlayfs"` |
| `vfs.layers` / `persistent_paths` | `list` | Hayır | `[]` | `Katman 2` modpack + `Katman 4` kalıcı kayıt yolları |
| `config[]` | `list<config-op>` | Hayır | `[]` | `root` (`game\|windata\|home\|prefix`), `file`, `format` (`ini\|xml\|json\|toml\|yaml\|vdf\|cfg\|registry`), `merge` (`owned_keys_3way\|replace`), `set` / `ops` |
| `patches[]` | `list<aob-op>` | Hayır | `[]` | `kind = "aob"`, `file`, `pattern`, `replace_at`, `replace_bytes`, `expected_matches = 1`, `target_sha256`, `on_mismatch` (`warn\|skip\|abort`) |
| `network.strategy` | `list<enum>` | Hayır | `["native-lan"]` | Sağlayıcı merdiveni (`native-lan`, `gbe-fork-regular`, `gbe-fork-experimental`, `cold-client-loader`, `eos-nemirtingas`, `gog-galaxy`, `dedicated-sidecar`, `split-netns`, `relay`, `hybrid-online`) |
| `network.identity` | `object` | Hayır | `{}` | `steam_id` (`profile_deterministic\|random_per_session`), `hwid_mode` (`host\|virtual_per_seat`) |
| `lifecycle.*` | `object` | Hayır | `{}` | `boot_policy` (`parallel\|sequential_until_ready\|stagger_ms`), `stagger_ms`, `drop_in`, `drop_out`, `on_resize` (`none\|restart_seat\|notify_bridge\|wasm_hook`), `restart_policy` (`never\|prompt\|hot_respawn_slot`), `lobby` (opsiyonel durum makinesi) |
| `performance.*` | `object` | Hayır | `{}` | `cgroups_weight`, `default_upscaler` (`none\|fsr\|nis\|sgsr\|integer`), `sharpness`, `render_scale_default`, `allow_frame_gen` *(default `false`)* |
| `audio.profile` | `enum` | Hayır | `"tv_balanced"` | `"tv_balanced" \| "p1_music_only" \| "per_seat_headset" \| "p1_only"` |
| `input_routing.*` | `object` | Hayır | `{}` | `exit_chord`, `rumble_scale`, `pad_identity` (`xinput\|sony_xinput\|dualsense\|kbm_proxy`) |
| `remote_play.*` | `object` | Hayır | `{}` | `supported`, `default_max_bitrate_mbps`, `preferred_input` |
| `options[]` | `list<option>` | Hayır | `[]` | `id`, `type` (`bool\|enum\|int\|string`), `default`, `label` (≤48 kr), `choices`/`min`/`max`/`pattern` |
| `verify[]` | `list<probe>` | Hayır | `[]` | `after_sec`, `window_visible`, `game_dir_untouched`, `pad_events`, `peers_discovered`, `expected_ports_udp/tcp`, `min_nonzero_frame_variance` |

**Değişmezler:** `root` + `file` kanonikleştirildiğinde alias kökü dışına çıkamaz (`/etc`, `~/.ssh`, mutlak `/home/*` reddi). Bilinmeyen `{placeholder}` → `E_TEMPLATE_INVALID`. `allow_wasm_plugin = false` ise `.sgh` paketinde `.wasm` bulunamaz.

---

### 6.2. Derlenmiş Çalışma Planı Sözleşmesi (`plan.lock`)

```text
recipe.toml + mixins + match(build_id/PE) + makine(kernel/GPU/VFS/ntsync) + oyuncu sayısı
  ──► split-handler plan ──► plan.lock (kanonik JSON)
```

* **`split-handler plan <slug> --players N`:** Hiçbir dosyayı değiştirmeden tam etki planını üretir (her koltuk için: `bwrap`/`gamescope`/`netns` argümanları, seçilen VFS backend'i, `config[]` 3-yönlü anahtar diff'i, çözülmüş `network.strategy` sağlayıcısı, `computed_tier`).
* **`split-handler diff <plan_a> <plan_b>`:** İki makine veya oyun güncellemesi öncesi/sonrası arasındaki farkı gösterir (*"bende çalışıyor"* yerine karşılaştırılabilir plan!).
* **`split-handler apply` / `rollback`:** `std::mem::DropGuard` (Rust 1.100+, `.dismiss()`) ve `let_underscore_drop_guard` lint'i (Rust 1.101) korumasıyla ya hep ya hiç uygular veya atomik geri alır.
* **Karma Save+Config Dosya Kuralı:** Bir oyun hem kullanıcı ayarını hem kaydını aynı dosyada tutuyorsa `owned_keys_3way` yalnızca `last_applied_hash` kaydı olan handler anahtarlarını günceller; kullanıcının ses/tuş ataması veya kayıt ilerlemesi ezilmez ve işlem öncesi `split-backup` `.tar.zst` anlık görüntüsü alınır.

---

### 6.3. Mixin Birleştirme, Capability Tavanı ve Tier 0–3 Matrisi

**Birleştirme Kuralları (`extends = [M1, M2, ...]` → oyun `recipe.toml`):**

| Alan Türü | Kural |
| :--- | :--- |
| **Skalerler** | Last-write-wins (oyun dosyası en son uygulanır). |
| **Sıralı diziler** (`launch.args`, `vfs.layers`) | Uç uca ekleme (`concat`); `$REPLACE` ile sıfırlanabilir. |
| **Kümeler** (`persistent_paths`, `tested_build_ids`, `allowed_ports`) | Birleşim (`union`) + tekilleştirme. |
| **Haritalar** (`config.set`, `env`, `options`) | Derin birleştirme (deep-merge). |
| **Döngü koruması** | `A → B → A` derleme hatası (`E_MIXIN_CONFLICT`, `22`). |
| **Çift yönlü güvenlik kilidi** | **(1)** Mixin toplamı `recipe.toml`'un ilan ettiği `[capabilities]` tavanını aşarsa → `E_CAPABILITY_ESCALATION` (`21`). **(2)** Etkin Tier her zaman `max(mixin_tiers, recipe_tier)` hesaplanır; oyun manifest'i yetkiyi sessizce gizleyemez. |

**Capability Tier ve Güven Kartı:**

| Tier | Ad | İzinler / Kernel Zorlaması | GUI Rozeti |
| :-: | :--- | :--- | :-: |
| **0** | Pure Declarative | `Katman 0` salt-okunur + beyan edilen config + `none`/`loopback`/`lan` (`--unshare-net` veya `AccessNet`) | 🟢 Yeşil |
| **1** | Wasm Hook | Tier 0 + `split-wasm-host` içinde imzalı, yakıt/bellek sınırlı `plugin.wasm` | 🟡 Sarı |
| **2** | Overlay DLL / Mod | Tier 1 + `recipe.lock` SHA-256 doğrulamalı dış emülatör/mod (`gbe_fork`, `ColdClientLoader`, `BepInEx`) | 🟠 Turuncu |
| **3** | NetNS / Privileged Helper | Tier 2 + `split-netexec` / `split-lan-relay` (`10.200.0.0/24` sanal LAN) veya `network = "internet"` (açık onay) | 🔴 Kırmızı |
| **Legacy** | Unsandboxed Helper | `allow_unsandboxed_helper = true` — Hub `"Verified"` rozeti **verilmez** | ⛔ Kırmızı Kilit |

*`landlock = "0.4.8"` stratejisi:* `CompatLevel::HardRequirement` → `ABI::V1`; `CompatLevel::BestEffort` → `ABI::V6`–`V10` (Linux 7.2: TCP v4+, UDP v10+).

---

### 6.4. Orkestratör DAG, Lobi Durum Makinesi ve `session-events.jsonl`

```text
Planned → Preflight → OverlayMount → AtomicPatch → StaggeredBoot → ProbeReady
       → SeatBind → ConnectMesh → Active ⇄ DynamicReflow → Stopping → Stopped
                                     ↘ Crashed → (HotRespawn | RestartPrompt | Failed)
                                     ↘ (herhangi bir hata / SIGINT) → TeardownRollback (idempotent)
```

* **Sabit `sleep()` yasağı:** `ready_when` yaprakları: `"gamescope_ready_fd"`, `{ window_mapped = { timeout_ms } }`, `{ port_listening = { proto, port, timeout_ms } }`, `{ log_match = { pattern, timeout_ms } }`, `{ file_exists = { alias, rel_path, timeout_ms } }`. Birleştiriciler: `{ all_of = [...] }`, `{ any_of = [...] }`. Varsayılan zaman aşımı `30_000 ms`, üst sınır `180_000 ms`.
* **Lobi Orkestrasyonu (opsiyonel):** `P1 host aç → "lobi hazır" logu/portu bekle → P2..P4 127.0.0.1/<virtual_ip>:port bağlan → peers_discovered doğrula`. Öncelik sırası: CLI arg → konsol komutu → config → (son çare) sanal girdi makrosu. *(Çevrimiçi anti-cheat'li oyunlarda makro/hook yasaktır.)*
* **Canlı olaylar:** `seat_joined(seat, is_remote)`, `seat_left(seat)`, `layout_changed(tiles[])`, `seat_crashed(seat, exit_code)`.

```json
{"ts_ms":1798300000123,"session_id":"sess-01jh9...","seat":1,"from":"staggered_boot","to":"probe_ready","reason":"window_mapped","error":null}
```

---

### 6.5. Compositor, Input (`hidraw`) ve PipeWire Audio Backend Trait Sözleşmesi

Handler'lar pencere yöneticisi, `evdev`/`hidraw` yolu veya PipeWire düğüm adı **bilmez**; yeni Wayland protokolleri (`xdg-session-management-v1`, `xx-zones-v1`, `ext-transient-seat-v1`) eklendiğinde handler dosyaları değişmez:

```rust
// SPDX-License-Identifier: GPL-3.0-or-later

pub struct TileRect { pub x: i32, pub y: i32, pub width: u32, pub height: u32 }

pub trait CompositorBackend: Send + Sync {
    fn name(&self) -> &'static str; // kwin | hyprland | niri | gamescope-headless | xx-zones
    fn supports_dynamic_reflow(&self) -> bool;
    fn place_seat(&self, seat: u8, window_id: &str, rect: TileRect, borderless: bool) -> Result<(), BackendError>;
    fn release_seat(&self, seat: u8) -> Result<(), BackendError>;
}

pub trait InputBackend: Send + Sync {
    /// Koltuğa atanmamış tüm evdev ve hidraw düğümlerini gizler (DualShock/DualSense çakışmasını keser).
    fn isolate_seat(&self, seat: u8, assigned_devices: &[DeviceId]) -> Result<MountRules, BackendError>;
    fn release_seat(&self, seat: u8) -> Result<(), BackendError>;
}

pub enum AudioPolicy { TvBalanced, PrimarySeatMusicOnly, PerSeatHeadset, PrimaryOnly }

pub trait AudioBackend: Send + Sync {
    fn configure_seat(&self, seat: u8, policy: AudioPolicy, sink_target: Option<&str>) -> Result<SeatAudioEnv, BackendError>;
    fn release_seat(&self, seat: u8) -> Result<(), BackendError>;
}
```

---

### 6.6. Wasm Eklenti Sözleşmesi (`wit/handler.wit`) ve Güvenlik Sınırları

> **Tasarım Kuralı (*LiquidWasm*, arXiv:2612.13498, 8 Aralık 2026):** Component sınırlarında politika/capability reddi asla ham `result<T, string>` olarak döndürülmez; hatalı yeniden deneme ve sessiz kusurları önlemek için **tipli `variant` hata enum'ları** zorunludur.
> **Çift Profilli Çalıştırma:** `wasmtime-wasi 52.0.1` içinde `p3` modülü hâlâ *"experimental, unstable and incomplete"* olarak işaretlendiğinden, `split-wasm-host` Faz 4'te kararlı `wasm32-wasip2` (host-driven poll) profilini varsayılan, `WASI 0.3.0` (`wasm32-wasip3`) native `async func` / `stream<T>` / `future<T>` profilini ise `experimental-wasip3` feature bayrağı altında sunar.

```wit
package splitgames:handler@2.0.0;

interface types {
    enum log-level { trace, debug, info, warn, error }

    enum capability-kind {
        fs-read,
        fs-write,
        patch-ast,
        patch-aob,
        net-virtual-lan,
        net-internet,
        window-ipc,
        ui-prompt,
    }

    /// Politika reddini genel I/O hatalarından kesin ayıran tipli hata.
    variant host-error {
        policy-denied(capability-kind),
        quota-exceeded,
        not-found(string),
        invalid-argument(string),
        timeout,
        io-error(string),
        other(option<string>),
    }

    variant handler-error {
        unsupported-build(string),
        config-invalid(string),
        dependency-missing(string),
        runtime-failed(string),
        cancelled,
        other(option<string>),
    }

    record tile-rect { x: s32, y: s32, width: u32, height: u32 }

    record seat-context {
        session-id: string,
        seat: u8,
        total-seats: u8,
        player-name: string,
        steam-id: u64,
        virtual-ip: option<string>,
        hostname: string,
        tile: tile-rect,
        is-remote: bool,
        build-id: option<string>,
        options: list<tuple<string, string>>,
    }

    record launch-patch {
        extra-args: list<string>,
        extra-env: list<tuple<string, string>>,
    }

    enum resize-action { none, relaunch-seat, ipc-notified }
}

interface host-log {
    use types.{log-level};
    emit: func(level: log-level, message: string);
}

interface host-fs-and-patch {
    use types.{host-error};

    /// İzin verilen alias kökleri: "gamedir", "saves", "windata", "config", "mod_overlay", "tmp"
    read-bytes: func(alias: string, rel-path: string) -> result<list<u8>, host-error>;
    write-bytes: func(alias: string, rel-path: string, data: list<u8>) -> result<_, host-error>;
    exists: func(alias: string, rel-path: string) -> result<bool, host-error>;
    patch-ini: func(alias: string, rel-path: string, section: string, key: string, value: string) -> result<_, host-error>;
    patch-json-pointer: func(alias: string, rel-path: string, pointer: string, value-json: string) -> result<_, host-error>;
    apply-aob: func(alias: string, rel-path: string, pattern: string, offset: u32, bytes-hex: string, expected: u32) -> result<u32, host-error>;
}

interface host-events {
    use types.{host-error};
    wait-window-mapped: async func(seat: u8, timeout-ms: u32) -> result<_, host-error>;
    wait-port: async func(seat: u8, protocol: string, port: u16, timeout-ms: u32) -> result<_, host-error>;
    wait-log-match: async func(seat: u8, pattern: string, timeout-ms: u32) -> result<string, host-error>;
    subscribe-seat-logs: func(seat: u8) -> result<stream<string>, host-error>;
}

interface host-net {
    use types.{host-error};
    peer-ips: func() -> result<list<tuple<u8, string>>, host-error>;
}

interface host-ui {
    use types.{host-error};
    prompt-user: func(key: string, label: string, default-val: string) -> result<string, host-error>;
}

world game-handler {
    import host-log;
    import host-fs-and-patch;
    import host-events;
    import host-net;
    import host-ui;

    export before-launch: func(ctx: seat-context) -> result<launch-patch, handler-error>;
    export on-ready: async func(ctx: seat-context) -> result<_, handler-error>;
    export on-seat-resized: async func(ctx: seat-context, tile: tile-rect) -> result<resize-action, handler-error>;
    export on-teardown: func(ctx: seat-context) -> result<_, handler-error>;
}
```

**Host Çalışma ve Güvenlik Garantileri (`split-wasm-host`):**
* **Asgari sürüm:** `wasmtime >= 52.0.1` (`CVE-2026-147383` CVSS 9.8, `CVE-2026-156164`, `CVE-2026-156168` ve 22 Aralık 2026 GC root yamaları).
* **Savunma derinliği:** `split-wasm-host` ayrı alt süreçte **`bwrap` + `landlock 0.4.8` + `seccompiler 0.5.0`** altında çalışır; `wasi:filesystem`, `wasi:sockets`, `wasi:http` importları varsayılan olarak **reddedilir**.
* **Kaynak sınırları:** Varsayılan `64 MiB` lineer bellek (`StoreLimits`); CPU fuel/epoch kesmesi (`before-launch <= 5 s`, `on-ready <= 60 s`, `on-seat-resized <= 3 s`, `on-teardown <= 5 s`).
* **Yol güvenliği:** `rel-path` içinde `..`, mutlak yol (`/`) veya alias dışına çıkan symlink her zaman `host-error::policy-denied` / `invalid-argument` döndürür ve audit log'a düşer. Varsayılan olarak yalnızca imzalı `.wasm` çalıştırılır.

---

### 6.7. `.sgh` Paket Yapısı, `recipe.lock` ve İmzalama / Güven Politikası

```text
<slug>-<version>.sgh  (deterministik tar.zst, max açılmış boyut 64 MiB)
├── recipe.toml            # Zorunlu: splitgames.recipe/v2
├── recipe.lock            # Dış bağımlılık varsa zorunlu (URL + SHA-256 + extract_only)
├── schema.lock            # Zorunlu: şema ve mixin hash kilidi
├── patches/               # Opsiyonel: şablon config'ler ve .sigpatch
├── components/plugin.wasm # Opsiyonel: yalnızca allow_wasm_plugin = true ise
├── qa/smoke.toml          # Önerilen: otomatik headless QA sözleşmesi
├── README.md              # Zorunlu: oyuncu yönergesi
├── manifest.sig           # Faz 2: Ed25519 imza zarfı (author_signed | hub_verified)
└── bundle.sigstore.json   # Faz 5: Sigstore Bundle v0.3 (GitHub OIDC registry için)
```

* **Arşiv güvenliği:** Mutlak yol, `..` path traversal, symlink kaçışı ve decompression bomb (>64 MiB) reddedilir.
* **Yasaklı uzantılar:** `.dll`, `.exe`, `.so`, `.bat`, `.sh`, `.ps1` (`E_FORBIDDEN_BINARY`, `31`).

```toml
schema = "splitgames.lock/v1"
generated_at = "2026-12-26T16:00:00Z"

[[artifacts]]
id = "gbe-fork-release"
role = "steam-emu" # steam-emu | cold-client | eos-emu | gog-emu | mod-loader | coop-mod | xdelta-patch
version = "release-2026_09_27"
url = "https://github.com/Detanup01/gbe_fork/releases/download/<tag>/<file>"
sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
size_bytes = 12345678
extract_only = ["steam_api64.dll", "steam_api.dll"]
license = "LGPL-3.0-or-later"
target_layer = "emulator"
```

* **İmza Doğrulama (İki Aşamalı Güvenli Yol):**
  * **Faz 2 (Varsayılan, hemen hazır):** `ed25519-dalek = "3.0.0"` üzerinde **daima `verify_strict()`** (küçük-dereceli anahtar reddi) + **`curve25519-dalek >= "5.1.0"`** (`RUSTSEC-2026-0620` AVX-512 arithmetic bug düzeltmesi); isteğe bağlı `minisign` fallback. `trust_tier`: `"unsigned" | "author_signed" | "hub_verified"`.
  * **Faz 5 (Federatif Registry):** `application/vnd.dev.sigstore.bundle.v0.3+json` için yalnızca yapısal ayrıştırma yapan `sigstore-bundle` **yetersizdir**; kriptografik doğrulamada Ekim 2026 Trail of Bits denetimi ve `GHSA-2j42-fv92-333f` düzeltmeleri doğrulanmış **`sigstore-verify >= 0.17.0`** veya sıfır-ağ/offline `no_std` çalışan **`trustbase-sigstore` (`tinysig`)** *(çağıran tarafından verilen `not_after` üst sınırıyla)* kullanılır. **Asla `crates.io`'daki Mayıs 2026 `sigstore-verify 0.8.0` sürümü kullanılmaz!** Beklenen kimlik (`oidc_issuer` + `san_regex`) `trust-policy.json` ile kilitlenir.
  * **`payload_sha256` bağlaması (P3-04):** `bundle.sigstore.json`, `.sgh` içindeki `manifest.sig`/`bundle.sigstore.json` hariç, domain-prefix (`splitgames.sgh.payload/v1\0`) + uzunluk önlü (path, `SHA-256(data)`) canonical digest'inin SHA-256'sı olan `compute_payload_sha256` (`sgh.rs`) üzerine imzalanır — tam arşiv baytları değil. Bu, bundle'ın arşiv içinde bulunmasından doğan döngüselliği kaldırır ve `archive_sha256` (arşiv baytları) / `payload_sha256` / `bundle_sha256` (bundle baytları) ayrımını korur. Doğrulama `sigstore-verify` digest API'si ile yapılır.
  * **cosign public-good beklentisi (P3-04):** İmzacı `cosign sign-blob` ile GitHub Actions OIDC keyless imzalama yapar; beklenen profil tam doğrulamadır — Fulcio sertifika zinciri + SCT + Rekor transparency log (`require_transparency_log`/`require_sct` zorunlu; `skip_*_unsafe` asla kullanılmaz), issuer `https://token.actions.githubusercontent.com` exact kilitli ve `san_regex` doğrulanmış SAN üzerinde tam-string (`\A(?:…)\z`) eşleşme ile kontrol edilir. `tuf` kapalıdır; trusted root embedded public-good veya çağıran tarafından sağlanan (TUF ile out-of-band doğrulanmış) JSON'dır, doğrulama yolunda asla ağdan fetch edilmez.
  * **Anti-rollback sınırı (P3-04):** Tek bir `index.json` anlık görüntüsünün parse'ı anti-rollback koruması **değildir**: `generated_at` monotonluğu ve sürüm pinleme çağıranın sorumluluğundadır (sabit/pinlenmiş `index.json` + `trust-policy.json` + `archive_sha256`/`payload_sha256` pinleri). `verify_registry_entry`, digest eşleşmesini ve kriptografik doğrulamayı kontrol eder; daha eski bir index'i reddetmek için çağıran `generated_at`'i geçmişte kaydettiği son değerle karşılaştırmalıdır.

---

### 6.8. Tek-Kopya Mod IPC Sözleşmesi (`single-copy-mod`)

Taşıma: `$XDG_RUNTIME_DIR/splitgames/<session_id>.sock` (`0600` izinli Unix Domain Socket), UTF-8 NDJSON (satır başına ≤ `64 KiB`).

| Yön | `type` | Zorunlu Alanlar | Açıklama |
| :--- | :--- | :--- | :--- |
| Mod → Host | `hello` | `v`, `mod_id`, `mod_version`, `max_seats` | Protokol el sıkışması |
| Host → Mod | `assign_seat` | `v`, `seat`, `profile_id`, `display_name`, `input_backend`, `hud_region` | Koltuk ve ekran bölgesi atama |
| Mod → Host | `seat_state` | `v`, `seat`, `state` (`booting\|active\|error`) | Yaşam döngüsü bildirimi |
| Host → Mod | `reflow` | `v`, `regions[]` | Drop-in/out sonrası yeni ızgara |
| Host → Mod | `shutdown` | `v`, `reason`, `timeout_ms` | Temiz kapanış çağrısı |

---

### 6.9. `split-mcp` Araç Sözleşmesi (`MCP 2026-07-28` / `rmcp 3.17.0`)

```toml
rmcp = { version = "3.17.0", default-features = false, features = ["server", "macros", "schemars", "transport-io"] }
```

* `chrono` default özelliği **`RUSTSEC-2026-0543`** (*unmaintained*) nedeniyle kapalı tutulur.
* Taşıma: varsayılan yerel `stdio`; maksimum mesaj boyutu `1 MiB`; uzak `$ref` URL'leri ağdan otomatik çekilmez (SSRF koruması); ileride HTTP açılırsa `Host`/`Origin` kontrolü zorunludur.
* Tüm araçlar JSON Schema 2020-12 `inputSchema` / `outputSchema` (`SEP-2106` uyumlu), `structuredContent` ve açık `annotations` (`destructiveHint: false` dâhil) döner. CI'da `tools/list` çıktısı `schemas/mcp-tools.snapshot.json` ile karşılaştırılır.

| Araç | `readOnly` | `destructive` | `idempotent` | Temel Girdi | Temel Çıktı (`structuredContent`) |
| :--- | :---: | :---: | :---: | :--- | :--- |
| `splitgames_validate_recipe` | `true` | `false` | `true` | `{ path }` | `{ valid, schema_version, computed_tier, errors[], warnings[], effective_capabilities }` |
| `splitgames_plan_and_diff` | `true` | `false` | `true` | `{ path, players, compare_plan? }` | `{ plan_lock, ini_diffs[], sample_bwrap_args[], plan_delta? }` |
| `splitgames_dry_run_matrix` | `true` | `false` | `true` | `{ path, players[], resolutions[], compositors[] }` | `{ passed, cases[], failed_cases[] }` |
| `splitgames_inspect_binary` | `true` | `false` | `true` | `{ exe_path }` | `{ format, imports[], engine_guess, anticheat_flags[], recommended_mixins[] }` |
| `splitgames_probe_game` | `false` | `false` | `false` | `{ game_dir, duration_sec }` | `{ engine_guess, confidence, sdks[], save_paths[], mutexes[], ports[], draft_recipe_toml }` |
| `splitgames_launch_headless_smoke` | `false` | `false` | `false` | `{ path, seats, timeout_sec }` | `{ run_id, status, child_exit_code, reached_state, elapsed_ms, failed_stage, screenshots[] }` |
| `splitgames_diff_game_update` | `true` | `false` | `true` | `{ recipe_path, game_dir }` | `{ build_changed, aob_mismatches[], missing_paths[], suggested_patch? }` |
| `splitgames_diff_logs` | `true` | `false` | `true` | `{ run_a, run_b }` | `{ added_errors[], missing_events[], summary }` |
| `splitgames_capture_tile_screenshot` | `true` | `false` | `true` | `{ run_id, seat }` | `{ width, height, sha256, mime_type, artifact_path }` |

---

### 6.10. Headless QA (`qa/smoke.toml`), Doğrulama Makbuzu ve `known-issues.toml`

```toml
# qa/smoke.toml
schema = "1.0"
seats = 2
backend = "gamescope-headless"
timeout_sec = 90
exit_code_sentinel = true # gamescope 3.17.0 Issue #2540 (always exit 0) & exit-139 segfault koruması

[assertions]
all_windows_mapped = true
no_crash_exit = true
original_game_dir_untouched = true
expected_ports_udp = [47584]
min_nonzero_frame_variance = 0.01 # Siyah/donmuş kare tespiti
```

**`compat-report.jsonl` (Varsayılan KAPALI, opt-in, `additionalProperties: false`, SIFIR kişisel veri):**

```json
{
  "schema": "1.0",
  "recipe_slug": "lethal-company",
  "recipe_version": "2.0.0",
  "game_build_sha256": "e3b0c44298fc1c14...",
  "proton": "GE-Proton11-18",
  "gamescope": "3.17.2",
  "kernel": "7.3.x",
  "gpu_vendor": "amd",
  "compositor": "kwin-wayland",
  "probes": {"window_visible": "pass", "pad_own_only": "pass", "game_dir_untouched": "pass", "lobby_join": "human_confirmed"},
  "outcome": "pass",
  "failure_stage": null
}
```
*Yasak alanlar:* `hostname`, kullanıcı adı, mutlak ev dizini yolu, IP adresi, SteamID64, seri no, cihaz UUID.

```toml
# known-issues.toml (split-doctor kural dosyası)
schema = "1.0"

[[issue]]
id = "gamescope-3.16.30-no-window"
match_gamescope = "=3.16.30"
severity = "warn"
message = "Gamescope 3.16.30 sürümünde pencere haritalanmama regresyonu biliniyor (#2439)."
suggested_action = "--backend wayland kullanın veya 3.16.29 / 3.17.x sürümüne geçin."

[[issue]]
id = "gamescope-3.17.0-headless-exit"
match_gamescope = "=3.17.0"
severity = "warn"
message = "Gamescope 3.17.0 --backend headless alt süreç çıkış kodunu iletmez (#2540) ve çıkışta 139 verebilir."
suggested_action = "exit_code_sentinel = true açık tutulur; 3.17.2+ sürümüne yükseltin."
```

---

### 6.11. CLI Çıkış Kodları ve `--json` Hata Zarfı

`--json` verildiğinde `stdout`'a yalnızca tek JSON zarfı yazılır (loglar `stderr`'a gider):

```json
{
  "schema": "splitgames.cli-error/v1",
  "code": "E_CAPABILITY_ESCALATION",
  "exit_code": 21,
  "stage": "resolve_mixins",
  "message": "Mixin 'net:gbe-coldclient@2026' requires 'virtual_lan_only', but recipe allows 'none'.",
  "suggestion": "Set capabilities.network = \"virtual_lan_only\" in recipe.toml."
}
```

| Kod | Sembol | Anlamı |
| :-: | :--- | :--- |
| `0` | `OK` | Başarılı |
| `10` | `E_SCHEMA_INVALID` | Şema hatası veya bilinmeyen alan |
| `11` | `E_BUILD_MISMATCH` | Oyun `build_id` / SHA-256 uyuşmadı (strict mod) |
| `12` | `E_TEMPLATE_INVALID` | Bilinmeyen `{placeholder}` veya geçersiz kök alias'ı |
| `13` | `E_AOB_MISMATCH` | `.sigpatch` AOB deseni `0` veya `>1` kez eşleşti |
| `14` | `E_PLAN_DRIFT` | `plan.lock` ile güncel sistem/tarif uyumsuz |
| `20` | `E_CAPABILITY_DENIED` | Sandbox / Wasm / Landlock izin ihlali |
| `21` | `E_CAPABILITY_ESCALATION` | Mixin, recipe izin üst sınırını aştı |
| `22` | `E_MIXIN_CONFLICT` | Döngü veya uyumsuz mixin sürümü |
| `30` | `E_SIGNATURE_INVALID` | `.sgh` Ed25519 / Sigstore / SHA-256 doğrulama hatası |
| `31` | `E_FORBIDDEN_BINARY` | `.sgh` içinde yasaklı `.dll`/`.exe`/`.so`/script |
| `40` | `E_VFS_FAILED` | OverlayFS / reflink / `fuse-overlayfs` hatası |
| `41` | `E_NETNS_FAILED` | `split-netexec` / sanal LAN namespace hatası |
| `50` | `E_READY_TIMEOUT` | DAG `ready_when` zaman aşımı |
| `51` | `E_PROBE_FAILED` | `[[verify]]` probu başarısız |
| `60` | `E_DEPENDENCY_MISSING` | Eksik veya güvensiz sürümde sistem aracı (`fuse-overlayfs < 1.18` vb.) |

`splitgames verify-registry` (P3-04) bu kodları uygular: `index.json`/`trust-policy.json` parse hataları → `10` (`E_SCHEMA_INVALID`), Sigstore/digest hataları → `30` (`E_SIGNATURE_INVALID`), yasaklı ikili → `31` (`E_FORBIDDEN_BINARY`); `--json` modunda stdout'a tek `splitgames.cli-error/v1` zarfı yazılır. Eksik argüman/`--trust-policy` eksikliği kullanım hatası olarak `1` döner.

---

### 6.12. Hukuki, Lisans, Temiz-Oda ve Katkı Politikası

| Alan | Sözleşme |
| :--- | :--- |
| **Proje Lisansı** | Ana depo ve resmi bildirimsel tarifler **GPL-3.0-or-later**. Tüm yeni kaynak/şema dosyalarında `SPDX-FileCopyrightText` ve `SPDX-License-Identifier: GPL-3.0-or-later` başlıkları (REUSE uyumu). |
| **DCO 1.1 & AI Beyanı** | Her PR commit'i `git commit -s` (`Signed-off-by:`). AI destekli PR'lar insan incelemesinden/testinden geçmeli ve PR açıklamasında açıkça beyan edilmelidir. |
| **GPL-3.0 İzolasyonu (`split-import`)** | Nucleus Co-op handler'ları ana depoya/resmi registry'ye **kopyalanmaz**. `split-import` yalnızca kullanıcının yerel dosyalarını dönüştürür; resmi registry sadece temiz-oda GPL-3.0-or-later tariflerini kabul eder. |
| **Üçüncü Taraf İkililer & Shader'lar** | Oyun dosyaları, tescilli DLL'ler ve `Lossless.dll` asla paketlenmez. Açık kaynak emülatörler (`gbe_fork` vb.) yalnızca `recipe.lock` üzerinden resmi URL + SHA-256 + `extract_only` ile kullanıcının cihazına indirilir. |
| **Anti-Cheat Yasağı** | Çevrimiçi anti-cheat mekanizmalarını atlatan handler/yama resmi registry'de **kesinlikle yasaktır**. |
| **Yayın SBOM** | Her yayın arşivine `CycloneDX`/`SPDX` SBOM + doğrulama imzası eklenir. |

---

## 7. Uygulama Planı (TODO — Faz 0 → Faz 5)

### Faz 0 — Temel Onarım, Tedarik Zinciri Hijyeni ve Preflight Gate (`P0`)

- [ ] **[P0-01] `docs/adr/0001-handler-v2-spec.md` ADR:** `recipe.toml` seçimi (KDL v2 ve JSON yerine), 6 katmanlı VFS, çift profilli Wasm ve `Tier 0–3` kararlarını kaydet.
- [ ] **[P0-02] Cargo tedarik zinciri & CI güvenlik kapısı:** `.cargo/config.toml` → `global-min-publish-age = "24 hours"`, `Cargo.toml` → `[lints.cargo] unused_dependencies = "warn"` + `let_underscore_drop_guard` (Rust `1.101.0`). `.github/workflows/ci.yml`'e `cargo audit`, `cargo deny`, `clippy --all-targets -- -D warnings` ekle.
- [ ] **[P0-03] Bölüm 2.1'deki 9 inceleme bulgusunu yeniden üretim testleriyle doğrula ve onar:**
  - *"İki kez uygula"* ve *"oyun config güncellendi"* testlerini yaz (Bulgu #1, #2).
  - Üretilen config'i `gamesaves/<slug>` kayıt katmanından ayır (Katman 3 vs Katman 4).
  - Çoklu kök (`root = "game" | "windata" | "home" | "prefix"`) ve `{players}` değişkenini ekle (Bulgu #3, #6).
  - `no_overlay` çakışmasını, bilinmeyen yama tipini, eksik kopya kaynağını ve bilinmeyen `{placeholder}`'ı sert hata/uyarı yap (Bulgu #4, #5).
- [ ] **[P0-04] `split-doctor` v2 Preflight Gate:**
  - `fuse-overlayfs < 1.18` uyarısı (`CVE-2026-52791` + **`CVE-2026-77478`**) + kernel unprivileged `overlayfs` / Btrfs-ZFS reflink tespiti.
  - `umu-launcher 1.4.4+`: `GAMEID` (`umu-default` yasak), `STORE` (`"none"` yasak) ve `PROTONPATH` doğrulaması olmadan `umu-run` çağrılmasın.
  - `/dev/ntsync` algılama (`auto` → `ntsync` / `fsync`), FS hardlink/reflink testi (FAT32/exFAT uyarısı), `min_vram_mb × oyuncu` tahmini ve `known-issues.toml` entegrasyonu.
- [ ] **[P0-05] Atomik rollback (`std::mem::DropGuard`):** Mount, `netns` ve geçici dizin kurulumlarını `.dismiss()` destekli `DropGuard` ile sar.
- [ ] **[P0-06] `SECURITY.md` Handler Threat Model:** `CVE-2026-147383`, `GHSA-2j42-fv92-333f`, `RUSTSEC-2026-0620`, `RUSTSEC-2026-0543` ve `gbe_fork#654` azaltım kurallarını belge.
- **Kabul Kriteri:** `cargo audit`/`deny`/`clippy` yeşil; *"iki kez uygula"* ve *"güncellenen config gölgelenmiyor"* testleri geçiyor; eksik `GAMEID` ile `umu-run` çağrılamıyor; hatalı başlatmada asılı mount/`netns` kalmıyor.

---

### Faz 1 — `recipe.toml` v2 Çekirdeği, `plan.lock` Derleyicisi ve Mixin'ler (`P0/P1`)

- [ ] **[P1-01] `split-handler-spec` *(yeni crate)*:** `serde` + `toml` + `schemars = "1"` (`1.2.3`) ile `splitgames.recipe/v2`, `plan.lock`, `recipe.lock`, `[needs]`, `capabilities`, `deny_unknown_fields`, Levenshtein hata önerileri ve CI şema drift testi (`schemas/recipe-v2.schema.json`).
- [ ] **[P1-02] `split-handler plan | diff | apply | rollback`:** Değişmez kaynak tarif + türetilen `plan.lock` + `owned_keys_3way` birleştirme + `split-backup` `.tar.zst` anlık görüntüsü (Bulgu #7 ve #9 kapanışı).
- [ ] **[P1-03] Mixin / Trait çözümleyici (`extends`):** Bölüm 6.3 merge/döngü/`E_CAPABILITY_ESCALATION`/`max(tier)` kuralları. İlk arketipler: `engine:unreal4`, `engine:unreal5`, `engine:unity-mono`, `engine:unity-il2cpp`, `engine:source`, `native:linux-sdl`, `engine:godot4`, `game:minecraft-java` + yardımcılar: `net:gbe-fork-invites`, `net:gbe-coldclient`, `net:eos-nemirtingas`, `input:xinput-isolated`, `runtime:proton-umu`.
- [ ] **[P1-04] `[needs]` Sağlayıcı Merdiveni & `split-emu-cfg`:** `native-lan` → `gbe-fork-regular` → `gbe-fork-experimental` → `cold-client-loader` → `eos-nemirtingas` → `gog-galaxy` → `dedicated-sidecar` → `split-netns` (`split-netexec` + `split-lan-relay`). Deterministik `steam_id` ve `virtual_per_seat` HWID.
- [ ] **[P1-05] Çoklu Format AST + Güvenli AOB `.sigpatch`:** `ini` (kodlama/CRLF koruyan), `xml` (XXE/DTD kapalı), `json` (RFC 6901), `toml`, `yaml`, `vdf`, `cfg`, `registry` (`user.reg`) + AOB wildcard (`expected_matches = 1`, `target_sha256`).
- [ ] **[P1-06] `split-recipe check --matrix` + BuildID koruması:** `[2p, 3p, 4p] × [1080p, 1440p, 4K, ultrawide, dual-monitor] × [kwin, hyprland, niri]` simülasyonu + `match.tested_build_ids` / `exe_sha256` ve `split-doctor --diff-last-update`.
- [ ] **[P1-07] Dinamik `[[options]]` UI + `split-handler migrate`:** Ortak şemadan `split-gui-rs` (`--gamepad`), `split-tui` ve CLI `--opt k=v`; `split-handler.py` için deprecation uyarısı.
- **Kabul Kriteri:** Mevcut `recipes/` içinden en az 3 oyun ≤35 satırlık delta `recipe.toml` ile matrix kontrolünden ve `plan → apply → rollback` döngüsünden geçer; orijinal oyun dizini SHA-256 değişmez.

---

### Faz 2 — Doğrulama Probları, Reaktif DAG, Sandbox ve `.sgh` İmzalama (`P0/P1`)

- [ ] **[P1-08] `[[verify]]` Probları & Doğrulama Makbuzu (`receipt.json`):** `window_visible`, `game_dir_untouched`, `pad_events = "own_only"`, `peers_discovered`, `min_nonzero_frame_variance` + insan-onaylı `lobby_join` adımı.
- [ ] **[P1-09] `split-orchestrator` *(yeni crate)* — DAG, `StaggeredBoot`, `DynamicReflow`:** `gamescope -R`, KWin/Hyprland/niri `window_mapped`, `port_listening`, `log_match`, `file_exists`; `sequential-until-ready` GPU kuyruğu; `hot_respawn_slot`; `session-events.jsonl`; `gamescope 3.17.0` watchdog (`#2610`/`#2611` fallback, native Wayland `--expose-wayland` `#2589`).
- [ ] **[P1-10] Backend Trait'leri (`split-tile`, `split-pad`, `split-audio`):** `hidraw` maskeleme (DualShock/DualSense çakışması kesme); PipeWire `tv_balanced` / `p1_music_only` / `per_seat_headset` + mikrofon izolasyonu; yeni Wayland protokolleri (`xdg-session-management-v1`, `xx-zones-v1`, `ext-transient-seat-v1`) için soyut kancalar.
- [ ] **[P0-07] `split-sandbox` *(yeni crate)*:** 6 katmanlı VFS + `bwrap` + `landlock 0.4.8` (Hard V1, BestEffort V6–V10, `AccessNet` TCP v4+/UDP v10+) + `seccompiler 0.5.0` allow-list BPF.
- [ ] **[P0-08] `split-trust` *(yeni crate)*:** `.sgh` (`tar.zst`, ≤64 MiB, traversal/symlink reddi), yasaklı ikili kontrolü (`E_FORBIDDEN_BINARY`), `recipe.lock` önbelleği, **`ed25519-dalek = "3.0.0"` `verify_strict()` + `curve25519-dalek >= "5.1.0"`** (`RUSTSEC-2026-0620`).
- [ ] **[P1-11] `split-gui-rs` Güven Kartı, İzin Farkı ve QR Kod:** `Tier 0–3` rozeti, güncellemede **yalnızca izin farkını (permission diff)** soran ekran ve Big Picture QR doğrulama kartı.
- **Kabul Kriteri:** İzinsiz `/etc`/`~/.ssh`/port erişimi `EACCES`/`EPERM` ile engellenir; 1 bayt bozulmuş `.sgh` reddedilir; 1P → 2P → 3P → 2P geçişlerinde çalışan koltuklar yeniden başlatılmaz; 10 oyunda otomatik doğrulama makbuzu üretilir.

---

### Faz 3 — "Bana Öğret" Modu, Auto-Solver ve `split-import` (`P2`)

- [ ] **[P2-01] `split-probe` "Bana Öğret" Modu:** Temiz overlay'de oyun açılır → kullanıcı ayarı değiştirip çıkar → 2. turla gürültü elenir → `[[config]]` (ve opsiyonel `user.reg`) blokları üretilir.
- [ ] **[P2-02] Otomatik Çözüm Arayıcı (Auto-Solver):** Atılabilir katmanda sınırlı deneme/süre bütçesiyle (`ntsync`/`fsync`, WOW64, XInput modu, ağ sağlayıcı, başlatma gecikmesi) probları geçen **en küçük** farkı önerir.
- [ ] **[P2-03] `split-import` *(yeni crate/symlink)*:** `ManifestImporter` uygulaması; **`oxc_parser = "0.164.0"`** ile **sıfır JS çalıştırma**:
  - PartyDeck `.pd2` (`handler.json` v3) → kayıpsız `recipe.toml`
  - Nucleus `.js`/`.nc` (yalnızca yerel kullanıcı dosyası — **GPL-3.0 repoya kopyalanmaz!**) → `recipe.toml` + `MIGRATION_NOTES.md` (`# TODO(wasm-hook)`)
  - Janus `.js` → `goldbergInvites`, `unityUiScale`, `resizeGame` eşlemesi.
- **Kabul Kriteri:** Yeni bir kullanıcı basit bir oyunu kod yazmadan "Bana Öğret" ile ekleyebilir; 20 Nucleus + 10 PartyDeck + 5 Janus handler'ı tek satır JS çalıştırılmadan taslağa dönüşür.

---

### Faz 4 — `split-wasm-host`, Lobi Orkestrasyonu ve Hibrit Uzak Oyun (`P2/P3`)

- [ ] **[P2-04] `split-wasm-host` *(feature-gated ayrı binary)*:** `wit/handler.wit` (Bölüm 6.6, LiquidWasm tipli `variant` hatalar), `wasmtime >= 52.0.1` (`MSRV 1.98.0`), kararlı `wasm32-wasip2` varsayılan + `experimental-wasip3` feature bayrağı, `bwrap`+`landlock`+`seccompiler` OS sandbox'ı, fuel/epoch ve `64 MiB` bellek tavanı, yalnızca imzalı `.wasm` varsayılanı.
- [ ] **[P2-05] Lobi Orkestrasyonu State Machine:** `P1 host aç → log/port bekle → P2..P4 bağlan → peers_discovered doğrula` (anti-cheat'li oyunlarda kapalı).
- [ ] **[P2-06] `hybrid-remote` (`split-remote`) & `single-copy-mod` IPC:** 2 yerel + N uzak (`gamescope --backend headless` + `libei` + PipeWire/VA-API) koltuk ve `$XDG_RUNTIME_DIR/splitgames/<session_id>.sock` (`0600`, `64 KiB` NDJSON).
- **Kabul Kriteri:** Sonsuz döngüye giren / `1 GB` bellek veya `$HOME/.ssh` isteyen `.wasm` testi < 500 ms içinde `policy-denied` / trap ile kesilir; en az 1 karmaşık oyun host hook'u olmadan çalışır; 2 yerel + 1 uzak koltuk aynı oturumda çalışır.

---

### Faz 5 — `split-probe` Tam Trace, `split-mcp`, Headless QA CI, Registry ve Performans (`P3`)

- [ ] **[P3-01] `split-probe` Kara Kutu Trace:** `goblin 0.10.x` PE/ELF statik tarama + `strace`/`fanotify` (opsiyonel eBPF) + `WINEDEBUG=+file,+sync,+winsock` → save/config/mutex/port/SDK/anti-tamper tespiti ve güven skorlu taslak `recipe.toml`.
- [ ] **[P3-02] `split-mcp` *(yeni crate/symlink)*:** `rmcp = "3.17.0"` (`default-features = false`, `chrono` kapalı — `RUSTSEC-2026-0543`), `1 MiB` sınır, `stdio`, Bölüm 6.9'daki 9 araç + `schemas/mcp-tools.snapshot.json` drift testi; `AGENTS.md`/`CLAUDE.md`/`.agents/` güncellemesi.
- [ ] **[P3-03] GitHub Actions Headless QA Pipeline:** `recipes/**` PR'larında şema + drift + capability tavanı + DLL yasağı + `--matrix` + `qa/smoke.toml` (`gamescope --backend headless` + **`exit_code_sentinel = true`** — `#2540` koruması!).
- [ ] **[P3-04] Federatif İmzalı Registry (`SplitGames-Handlers`):** Statik `index.json` + GitHub OIDC keyless Sigstore Bundle v0.3 (**`sigstore-verify >= 0.17.0`** veya offline **`trustbase-sigstore` (`tinysig`)** + `trust-policy.json`; Ekim 2026 Trail of Bits ve `GHSA-2j42-fv92-333f` düzeltmeleri doğrulanarak).
- [ ] **[P3-05] Performans, Görsel Stüdyo & Opt-in Feed:** `gamescope` `fsr`/`nis`/`sgsr` + `--prefer-vk-device` + opsiyonel kullanıcı-sağlamalı `lsfg-vk 2.1.0` (LSFG 4.0)/`MAKO 5.9.0` toggle'ı *(shader dağıtılmaz)*; `cgroups v2` `cpu.weight`/`io.weight`; `split-gui-rs` görsel Recipe Builder; opt-in sıfır-PII `compat-report.jsonl` başarı rozeti.
- [ ] **[P3-06] Paketleme Sürekliliği:** `install.sh` (multicall symlink listesine `split-import`, `split-probe`, `split-mcp`), `packaging/aur/PKGBUILD` ve Ubuntu 26.04 AppImage (`split-wasm-host` opsiyonel yardımcı binary) güncellemesi.

---

## 8. İlk Hafta Sprinti ve v2.0 Yayın Kapısı (Release Gate)

### İlk Hafta (En Yüksek Etki — Hemen Başlanabilir)
1. [ ] `Cargo.toml`/`.cargo/config.toml` cooldown + lint + `cargo audit`/`deny` + `split-doctor` (`fuse-overlayfs >= 1.18`, `GAMEID`/`STORE`, `/dev/ntsync`, `known-issues.toml`).
2. [ ] Bulgu #1 ve #2'yi yeniden üreten *"iki kez uygula"* ve *"güncellenen config gölgelenmiyor"* testlerini yaz + Katman 3/4 ayrımını ve `root = game | windata | home | prefix` desteğini aç.
3. [ ] Sessiz atlamaları hata/uyarıya çevir (`no_overlay`, bilinmeyen alan/yama/`{placeholder}`, `{players}`).
4. [ ] `split-handler-spec` (`schemars 1.x`, `deny_unknown_fields`) + ilk 3 mixin (`unreal5`, `unity-mono`, `net:gbe-coldclient`) + 3 örnek `recipe.toml`.
5. [ ] `split-handler plan` ve `split-recipe check --matrix` ilk sürümleri + `--json` çıkış kodu zarfı (Bölüm 6.11).

### v2.0 Yayınlanabilir Kontrol Listesi (Release Gate)
- [ ] Tüm mevcut `recipes/` dosyaları `splitgames.recipe/v2` şemasına taşındı ve `split-handler validate` + `--matrix` testlerinden 0 hatayla geçti.
- [ ] Orijinal oyun dizinine sıfır yazma garantisi otomatik SHA-256 / `mtime` testiyle kanıtlandı.
- [ ] `umu-run` çağrıları `GAMEID`, `STORE` ve geçerli `PROTONPATH` olmadan çalışmıyor.
- [ ] `.sgh` paketleri varsayılan olarak Ed25519 `verify_strict()` (ve Faz 5'te Sigstore kimlik politikası) olmadan kurulmuyor.
- [ ] `cargo audit`, `cargo deny check` ve `clippy --all-targets -- -D warnings` yeşil.
- [ ] En az 3 gerçek oyunda gerçek donanım üzerinde 2+ koltuk boot + ses/`hidraw` izolasyonu + `[[verify]]` probları + temiz `rollback`/teardown doğrulandı.

---

## 9. Başarı Ölçütleri (Hedef) ve Bilinen Upstream Riskleri

*(Hedef değerler ölçülmüş sonuç değil, tasarım KPI'larıdır.)*
* Basit bir oyun için "Bana Öğret" veya delta mixin ile handler yazma süresi: **< 15 dakika** (≤ 35 satır TOML).
* Oyun güncellemesi sonrası kırılmanın tespiti: **açılıştan önce / ilk çalıştırmada** (`match.tested_build_ids` + AOB `expected_matches = 1` + `[[verify]]`).
* İndirilen hiçbir handler açık kullanıcı onayı olmadan host komutu çalıştıramaz.
* Her "destekleniyor" rozeti makine + (gerekiyorsa) insan onaylı bir **doğrulama makbuzuna** dayanır.

**İzlenen Upstream Riskleri (Aralık 2026):**
* `gamescope 3.17.0`: `#2540` (`--backend headless` her zaman `0` döner → sentinel dosya), `#2521` (fare/cursor grab regresyonu), `#2589` (`--expose-wayland` gereksinimi), `#2610`/`#2611` (nested Wine/`umu-launcher 1.4.4` hang), temiz çıkışta `139` segfault; `3.16.30`: `#2439` (`--backend wayland`).
* `wasmtime-wasi::p3`: `52.0.1`'de hâlâ deneysel → kararlı `wasip2` varsayılanı + `experimental-wasip3` feature bayrağı.
* `sigstore-rust`: Ekim 2026 Trail of Bits denetimi (14 bulgu) & `GHSA-2j42-fv92-333f` → Faz 5'e ertelendi, en az `sigstore-verify >= 0.17.0` veya offline `trustbase-sigstore`.
* `lsfg-vk 2.1.0` / `MAKO 5.9.0`: Tescilli `Lossless.dll` ve lisans hassasiyeti → asla paketlenmez, yalnızca opsiyonel kullanıcı toggle'ı.

---

## 10. Referanslar ve Tasarım Karar Kaydı (ADR Özeti)

* **Tasarım Karar Özeti:** `recipe.toml` (KDL v2/JSON yerine native `serde`+`schemars`) · `6 katmanlı VFS` (üretilen config gölgeleme hatasını kapatır) · `recipe.lock` ≠ `plan.lock` · `ed25519-dalek 3.0.0` + `curve25519-dalek >= 5.1.0` (Faz 2) → `sigstore-verify >= 0.17.0` / `trustbase-sigstore` (Faz 5) · `wasmtime >= 52.0.1` ayrı OS-sandbox'ta çift profilli (`wasip2` + `experimental-wasip3`) · `0 → 1 → 2 → 3 → 4 → 5` yürütme sırası.
* **Doğrulanmış Teknik Kaynaklar (26 Aralık 2026):** `hypf1xy/SplitGames` · `Rust 1.100.0` / `1.101.0` (`DropGuard`, `let_underscore_drop_guard`, `global-min-publish-age`, `unused_dependencies`) · `WASI 0.3.0` (11 Haziran 2026) & `Wasmtime 52.0.1` (`CVE-2026-147383` / `RUSTSEC-2026-0634`, `CVE-2026-156164`, `CVE-2026-156168`) · *LiquidWasm* (`arXiv:2612.13498`, 8 Aralık 2026) · `MCP 2026-07-28` (`SEP-2106`) & `rmcp 3.17.0` (`RUSTSEC-2026-0543`) · `schemars 1.2.3` · `landlock 0.4.8` (Linux 7.2 / ABI v10) · `seccompiler 0.5.0` · `goblin 0.10.x` · `oxc_parser 0.164.0` · `fuse-overlayfs >= 1.18` (`CVE-2026-52791`, `CVE-2026-77478`) · `ed25519-dalek 3.0.0` & `curve25519-dalek >= 5.1.0` (`RUSTSEC-2026-0620`) · `sigstore-rust` Trail of Bits denetimi (Ekim 2026) & `GHSA-2j42-fv92-333f` (`sigstore-verify v0.17.0`) & `trustbase-sigstore` (`tinysig`) · `umu-launcher 1.4.4` · `gamescope 3.17.0`/`3.17.2` (`#2439`, `#2521`, `#2540`, `#2589`, `#2610`, `#2611`) · `lsfg-vk 2.1.0` & `MAKO 5.9.0` · `wayland-protocols` (`xdg-session-management-v1`, `xx-zones-v1`, `ext-transient-seat-v1`) · `Nucleus Co-op v2.4.2` & `nucleuscoop-handler-testbench` · `PartyDeck v0.8.7-f` · `janus-split-screen.org` · `jitskrol/big-picture-coop` · `Detanup01/gbe_fork#654` · `cranebeaker/coop-anything`.
