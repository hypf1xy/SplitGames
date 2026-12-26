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
- **Doğrulama:** `scripts/check.sh --no-gui` (`clippy --all-targets -- -D warnings`, `split-core --lib` 181 test, `split-scan` 11 test, diğer workspace testleri ve `shellcheck`, exit 0) ve `reuse lint` (`190/190` uyumlu) geçti. `split-gui` (`bridge.rs`) değişikliği `--no-gui` nedeniyle derlenmedi/test edilmedi; commit öncesi `cargo clippy --locked -p split-gui --all-targets -- -D warnings && cargo test --locked -q -p split-gui` önerilir.
- **Sıradaki Adım:** Faz 0'dan `P0-04` (`split-doctor` v2 preflight gate) ve `P0-05` (`DropGuard` atomik rollback). (Bulgu #8'in tam Wasm sandbox karşılığı Faz 4 `split-wasm-host` kapsamındadır.)
- **Bekleyen Not:** `let_underscore_drop_guard` lint'i `rustc 1.101.0` sonrası eklenecek (şu an `1.100.1`).
