<!--
SPDX-FileCopyrightText: 2026 SplitGames Contributors
SPDX-License-Identifier: GPL-3.0-or-later
-->

# ADR-0001: Handler v2 Spesifikasyonu, 6 Katmanlı VFS, Çift Profilli Wasm ve Capability Tier Matrisi

- **Durum:** Kabul Edildi (Faz 0 / `P0-01`)
- **Tarih:** 2026-12-26
- **Bağlam:** [DECISIONS.md](../specs/DECISIONS.md) · [SplitGames-Handler-Rework.md](../specs/SplitGames-Handler-Rework.md)

## Bağlam ve Problem

Mevcut handler/fix akışı düz JSON şemaları, oyun köküne sıkı bağlı yamalar ve kalıcı kayıt katmanına (`gamesaves/<slug>`) kopyalanıp gölgelenen yapılandırma dosyaları nedeniyle güncelleme kırılmalarına ve sessiz hatalara açıktır. Ayrıca kısıtsız host hook'ları tek bir onayla sandbox sınırlarını aşabilmekte, farklı ekosistem handler'ları (Nucleus JS, PartyDeck `.pd2`, Janus JS) ise güvenli bir ara temsile sahip değildir.

## Kararlar

### 1. Tek Kanonik Tarif Formatı: `recipe.toml` (`splitgames.recipe/v2`)

- **Karar:** KDL v2 veya serbest biçimli JSON yerine `recipe.toml` (`splitgames.recipe/v2`) tek kaynak tarif formatı olarak seçilmiştir.
- **Gerekçe:** Rust ekosisteminde olgun `serde` + `toml` + `schemars = "1"` (JSON Schema 2020-12) entegrasyonu ve `#[serde(deny_unknown_fields)]` ile fail-closed doğrulama sağlar. Ortalama bir oyun tarifi mixin (`extends`) kalıtımıyla `<= 35` satır delta TOML olarak kalır.
- **Artifact Ayrımı:**
  - `recipe.toml`: Bildirimsel kaynak tarif (`overlay.toml` yalnızca opsiyonel ince kullanıcı farkı katmanıdır).
  - `recipe.lock` (`splitgames.lock/v1`): Dış bağımlılıklar (emülatör, mod, `.wasm`) için HTTPS URL + `sha256` + `extract_only` tedarik zinciri kilidi.
  - `plan.lock` (`splitgames.plan/v1`): Tarif + mixin + oyun build'i + sistem durumu + oyuncu sayısından deterministik derlenen çalışma planı (`plan | diff | apply | rollback`).

### 2. 6 Katmanlı VFS Mimarisi

Üretilen yapılandırma dosyalarının oyuncu kayıtlarını ezmesini veya eski sürümlerin yenilerini gölgelemesini önlemek için VFS altı kesin katmana ayrılır:

1. **Katman 0 (`ro`):** Orijinal oyun kurulum dizini (`$GAMEDIR` — sıfır yazma değişmezi).
2. **Katman 1 (`ro`):** `recipe.lock` üzerinden indirilen içerik-adresli runtime/emülatör önbelleği (`gbe_fork`, `ColdClientLoader`, `BepInEx`).
3. **Katman 2 (`ro`):** `split-modpack` ve içerik-hash'li handler varlıkları.
4. **Katman 3 (`ro`, her açılışta sıfırdan):** `plan.lock` tarafından üretilen yapılandırma katmanı. Oyun aynı dosyaya yazıyorsa yalnızca handler'ın sahip olduğu anahtarlar `owned_keys_3way` ile birleştirilir.
5. **Katman 4 (`rw`, kalıcı):** Oyuncuya ait kayıt katmanı (oturum öncesi/sonrası BLAKE3 diff ve `split-backup` `.tar.zst` anlık görüntüsü).
6. **Katman 5 (`tmpfs`, geçici):** Shader önbelleği, geçici dosyalar, loglar ve oturum soketleri.

Backend seçim önceliği: unprivileged kernel `overlayfs` → Btrfs/ZFS CoW reflink → `fuse-overlayfs >= 1.18`.

### 3. JS Çalıştırmasız İçe Aktarım ve Çift Profilli Wasm Eklenti Motoru

- **JS Yasağı:** Çalışma zamanında JS motoru (`rquickjs-sys` vb.) gömülmez. Harici handler aktarımı (`split-import`) `oxc_parser` ile yalnızca statik AST ayrıştırması yapar; tek bir satır JS çalıştırmaz.
- **Wasm Eklentileri (`split-wasm-host`):** Deklaratif `recipe.toml` ile çözülemeyen karmaşık oyunlar için ayrı OS-izole alt süreçte (`bwrap` + `landlock >= 0.4` + `seccompiler >= 0.5`) çalışan `wasmtime >= 52.0.1` barındırıcısı kullanılır (`wit/handler.wit`, LiquidWasm tipli `variant` hata enum'ları).
- **Çift Profil:** Kararlı `wasm32-wasip2` (host-driven poll) varsayılan profildir; `WASI 0.3.0` (`wasm32-wasip3`) native async/stream profili `experimental-wasip3` feature bayrağı altında sunulur. `wasi:filesystem`, `wasi:sockets` ve `wasi:http` importları varsayılan olarak reddedilir.

### 4. `Tier 0–3` Capability Matrisi ve Mixin Tavanı

Her tarif ve mixin bileşeni etkin yetki düzeyine göre sınıflandırılır (`extends` çözümlemesinde efektif Tier daima `max(...)` olarak hesaplanır ve tarifin `[capabilities]` tavanını aşan mixin `E_CAPABILITY_ESCALATION` ile reddedilir):

| Tier | Ad | Kapsam / Zorlama |
| :-: | :--- | :--- |
| **0** | Pure Declarative | Salt-okunur `$GAMEDIR`, beyan edilen config/AST yamaları, `none`/`loopback`/`lan` ağ |
| **1** | Wasm Hook | Tier 0 + `split-wasm-host` içinde imzalı, bellek (`64 MiB`) ve yakıt/epoch sınırlı `plugin.wasm` |
| **2** | Overlay DLL / Mod | Tier 1 + `recipe.lock` SHA-256 doğrulamalı açık kaynak emülatör/mod katmanı |
| **3** | NetNS / Privileged Helper | Tier 2 + `split-netexec` / `split-lan-relay` (`10.200.0.0/24`) veya açık onaylı `internet` |
| **Legacy** | Unsandboxed Helper | `allow_unsandboxed_helper = true` — güven rozeti verilmez |

Varsayılan ağ modu `0 sudo` prensibiyle `lan-only` (`pasta` öncelikli) olarak kalır; `split-netexec`/`split-lan-relay` opsiyonel legacy moddur.

### 5. Lisans ve Workspace Hizalaması

[DECISIONS.md](../specs/DECISIONS.md) uyarınca projenin tek lisansı `GPL-3.0-or-later`'dır (eski `assets/` ve `recipes/` için `LICENSES/MIT.txt` korunur). Mevcut `split-*` workspace adlandırması sürdürülür; `coop-*` ön ekli yeni crate oluşturulmaz.

## Sonuçlar

- **Olumlu:** Yapılandırma gölgelenmesi ortadan kalkar; başarısız başlatmalar `DropGuard` ve `plan.lock rollback` ile atomik geri alınır; yetki yükseltmeleri derleme ve çalışma zamanında engellenir.
- **Maliyet / Risk:** Faz 1–4 boyunca yeni workspace crate'leri (`split-handler-spec`, `split-sandbox`, `split-trust`, `split-orchestrator`, `split-wasm-host`) ve mevcut `split-core`/`split-cli` köprülerinin kademeli entegrasyonu gerekir.
- **Doğrulama:** Şema değişiklikleri `schemars` + CI drift testiyle, tehdit modeli azaltımları ise [SECURITY.md](../../SECURITY.md) ve Faz 0 testleriyle güvence altına alınır.
