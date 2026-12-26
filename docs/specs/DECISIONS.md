# DECISIONS.md — Kesin Öncelikli Kararlar

`SplitGames-Future.md` ve `SplitGames-Handler-Rework.md` çelişirse **bu dosya üstündür**.

1. **Tek Lisans:** `GPL-3.0-or-later` (eski MIT dosyaları için `LICENSES/MIT.txt` korunur). `Handler-Rework.md`'deki `MIT` satırları geçersizdir.
2. **Tek İsimlendirme:** Mevcut `split-*` workspace korunur (`coop-*` oluşturma).
3. **Tek Format:** `recipe.toml` (`splitgames.recipe/v2`) + `recipe.lock` + `plan.lock` + `.sgh`. (`overlay.toml` sadece opsiyonel ince kullanıcı farkı katmanıdır.)
4. **Tek Eklenti Motoru:** JS çalıştırma yok; `oxc_parser` ile statik `split-import` + karmaşık oyunlar için `split-wasm-host` (`wasmtime >= 52.0.1`). `rquickjs-sys` ekleme.
5. **Ağ Varsayılanı (`0 sudo`):** `lan-only` varsayılandır. Öncelik `pasta`; `split-netexec`/`split-lan-relay` opsiyonel legacy mod; `iroh 1.7.x` P2P en son fazda opsiyonel.
6. **Paketleme:** AppImage Ubuntu 24.04/26.04; eski dağıtımlar (`glibc 2.35+`) için Flatpak `>= 1.18.6`.
7. **Güvenlik:** `chrono` yerine `jiff`/`time` kullan. `rmcp` daima `default-features = false`. `Cargo.toml` sürümlerini `crates.io`'dan doğrula (ör. `landlock = "0.4"`).
8. **Çalışma Disiplini:** Tek seferde yalnızca tek fazdan tek görev uygula; stub/sahte güvenlik kodu yazma; her adımdan sonra `cargo test`, `clippy`, `cargo deny check` ve `reuse lint` çalıştır.
9. **Sıra:** Faz 0 (Temel buglar + `split-doctor` + lisans) → Faz 1 (`recipe.toml` v2 + `plan.lock`) → Faz 2 (Sandbox + `[[verify]]` + Game Mode/OSK/`vpad`/5-parça artwork/kaldırıcı) → Faz 3 (Bana Öğret + `split-import`) → Faz 4 (`split-wasm-host` + lobi + `split-remote`) → Faz 5 (`split-probe` + `split-mcp` + Sigstore + `iroh` + Flatpak).
