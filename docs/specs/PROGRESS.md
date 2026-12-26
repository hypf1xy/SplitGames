<!--
SPDX-FileCopyrightText: 2026 SplitGames Contributors
SPDX-License-Identifier: GPL-3.0-or-later
-->

# SplitGames İlerleme Özeti

- **Tamamlanan (Faz 0 / P0-02 ilk adım):** `GPL-3.0-or-later` lisans geçişi (`LICENSE`, `LICENSES/GPL-3.0-or-later.txt`, `LICENSES/MIT.txt`, `Cargo.toml` + `publish = false`, `crates/*/Cargo.toml`, `packaging/aur/PKGBUILD`), `REUSE.toml`, `THIRD_PARTY_NOTICES.md`, `deny.toml` (`ksni 0.3.9` kaynaklı 3 `unmaintained` istisnasıyla) ve `.github/workflows/ci.yml` (`cargo deny` + `reuse lint` + mükerrer `scripts/check.sh` düzeltmesi) eklendi.
- **Tamamlanan (Faz 0 / P0-01, P0-06, check.sh & REUSE):** `scripts/check.sh` içindeki `cleanup()` exit-code 1 hatası düzeltildi (`if [ -n "$smoke" ]; then rm -rf "$smoke"; fi`), `docs/adr/0001-handler-v2-spec.md` (`P0-01`) ve `SECURITY.md` Handler v2 Tehdit Modeli (`P0-06`: `CVE-2026-147383`, `CVE-2026-156164`, `CVE-2026-156168`, `GHSA-2j42-fv92-333f`, `RUSTSEC-2026-0620`, `RUSTSEC-2026-0543`, `gbe_fork#654`, `CVE-2026-52791`, `CVE-2026-77478`) hazırlandı; `REUSE.toml`'a `docs/specs/SplitGames-Handler-Rework.md` için `precedence = "override"` eklendi.
- **Tamamlanan (Faz 0 / P0-03 — Bölüm 2.1 Bulguları #1–#9):**
  - `handler.rs`: `apply_handler_layered` (`generated_dir` config katmanı ayrımı), `prune_stale_upper_copies` (SHA-256 ile eski gölgeleyen kopya temizliği, kullanıcı değişikliğini korur), çoklu kök (`game|windata|home|prefix`), `{players}` + `render_vars_strict` (`E_TEMPLATE_INVALID` + Levenshtein öneri), bilinmeyen alan/yama tipi/eksik `copy_files` kaynağı (`optional: true` hariç) sert hata, `check_no_overlay_handler_conflict` ve `post_hooks` hata aktarımı + 6 yeni yeniden üretim testi.
  - `config.rs`, `run/mod.rs`, `stop.rs`: `ignore_handler` / `--ignore-handler`, `gen-<i>` katmanı, `.fix.json` + `.json` katmanlı `pre`/`post` çalıştırma, `players`/`home`/`prefix`/`generated_dir` bağlamı ve `post` hata uyarısı.
  - `split-scan` (`fixes.rs`, `lib.rs`): `FixRecipeImporter` (`ManifestImporter` uygulaması) + test (#7; tam `split-handler-spec` birleştirmesi Faz 1).
  - `crates/split-gui/src/bridge.rs`: `ALLOWED_SETTINGS`'e `ignore_handler`, `write_recipe_handler_layer` (`<slug>.fix.json` yazıp `<slug>.json`'u korur) + test (#9).
- **Tamamlanan (Faz 0 / P0-04 — `split-doctor` v2 Preflight Gate):**
  - `data/known-issues.toml`: `gamescope 3.16.30` (`#2439`) ve `gamescope 3.17.0` (`#2540`, `#2610`, `#2611`) kuralları (`3.17.2/3.17.4+` önerisiyle, SPDX `GPL-3.0-or-later`).
  - `crates/split-core/src/run/doctor.rs`: `fuse-overlayfs < 1.18` (`CVE-2026-52791`, `CVE-2026-77478`) ve `bwrap < 0.12.0` (`CVE-2026-87766`, CVSS 8.8) uyarıları, `umu_version`/`fuse_overlayfs_version`/`vram_total_mb`/`vram_used_mb`/`known_issues`/`warnings` alanları, `parse_known_issues_toml` + `match_known_issues` (`include_str!` + opsiyonel `base/known-issues.toml`), `validate_umu_launch_env` / `resolve_umu_gameid_and_store` (`GAMEID`=`umu-default` ve `STORE`=`"none"` yasak, `PROTONPATH` doğrulaması), FAT32/exFAT `statfs` + unprivileged overlayfs uyarısı, `detect_gpu_vram_mb` / `estimate_vram_warning` (`min_vram_mb × players`) + 4 yeni birim testi.
  - `crates/split-core/src/run/mod.rs`: `wineboot -u` (prefix init ve runtime init) ve slot başlatma öncesinde `resolve_umu_gameid_and_store` + `validate_umu_launch_env` zorunlu hâle getirildi (`umu-default` fallback kaldırıldı).
- **Tamamlanan (Faz 0 / P0-05 — `std::mem::DropGuard`):**
  - `crates/split-core/src/run/mod.rs`: `pfx` oluşturma, `gen_dir` oluşturma, `ovl_ldir` ve `fuse-overlayfs` mount kurulumları `std::mem::DropGuard` + `DropGuard::dismiss(...)` ile sarıldı (`remove_non_symlink_dir` + `rollback_fuse_mount`) + birim testi.
  - `crates/split-core/src/ns/mount.rs`: `slot_path`, `fuse_child` polling ve `intermediate` mount kurulumları `std::mem::DropGuard` + `DropGuard::dismiss(...)` ile sarıldı + birim testi.
  - `crates/split-core/src/ns/outer.rs`: `RemoteNamespace::spawn` içindeki elle yazılmış `ChildGuard` yerine `std::mem::DropGuard` + `DropGuard::dismiss(...)` kullanıldı.
  - `crates/split-core/src/wrap.rs`: `netns` `env_fp` geçici dosyası `exec` başarısızlığında temizlenecek şekilde `std::mem::DropGuard` ile sarıldı.
- **Doğrulama (P0-04 + P0-05):** `scripts/check.sh --no-gui` (`clippy --all-targets -- -D warnings`, `split-core --lib` 187 test, diğer non-GUI workspace testleri ve `shellcheck`, exit 0), `reuse lint` (`191/191` uyumlu) ve `cargo deny check licenses advisories bans sources` (`advisories ok, bans ok, licenses ok, sources ok`) geçti. (`split-gui` derleme/test/`qmllint` kontrolleri `--no-gui` nedeniyle çalıştırılmadı; `P0-04`/`P0-05` `split-gui` dosyasına dokunmadı.)
- **Sıradaki Adım:** Faz 0 tamamlandı (`P0-01..P0-06`). Sıradaki faz: **Faz 1 / P1-01** (`split-handler-spec` crate'i: `recipe.toml` v2, `plan.lock`, `recipe.lock`, `schemars` JSON Schema üretici ve drift testi).
- **Bekleyen Not:** `let_underscore_drop_guard` lint'i `rustc 1.101.0` sonrası eklenecek (şu an `1.100.1`).
