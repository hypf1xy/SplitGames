<!--
SPDX-FileCopyrightText: 2026 SplitGames Contributors
SPDX-License-Identifier: GPL-3.0-or-later
-->

# SplitGames İlerleme Özeti

- **Tamamlanan (Faz 0 / P0-02 ilk adım):** `GPL-3.0-or-later` lisans geçişi (`LICENSE`, `LICENSES/GPL-3.0-or-later.txt`, `LICENSES/MIT.txt`, `Cargo.toml` + `publish = false`, `crates/*/Cargo.toml`, `packaging/aur/PKGBUILD`), `REUSE.toml`, `THIRD_PARTY_NOTICES.md`, `deny.toml` (`ksni 0.3.9` kaynaklı 3 `unmaintained` istisnasıyla) ve `.github/workflows/ci.yml` (`cargo deny` + `reuse lint` + mükerrer `scripts/check.sh` düzeltmesi) eklendi.
- **Tamamlanan (Faz 0 / P0-01, P0-06, check.sh & REUSE):** `scripts/check.sh` içindeki `cleanup()` exit-code 1 hatası düzeltildi (`if [ -n "$smoke" ]; then rm -rf "$smoke"; fi`), `docs/adr/0001-handler-v2-spec.md` (`P0-01`) ve `SECURITY.md` Handler v2 Tehdit Modeli (`P0-06`: `CVE-2026-147383`, `CVE-2026-156164`, `CVE-2026-156168`, `GHSA-2j42-fv92-333f`, `RUSTSEC-2026-0620`, `RUSTSEC-2026-0543`, `gbe_fork#654`, `CVE-2026-52791`, `CVE-2026-77478`) hazırlandı; `REUSE.toml`'a `docs/specs/SplitGames-Handler-Rework.md` için `precedence = "override"` eklendi.
- **Doğrulama:** `reuse lint` (`190/190` uyumlu), `scripts/check.sh --no-gui` (`clippy`, `split-core --lib` 175 test + çalışma alanı testleri + `shellcheck`, exit 0) geçti; önceki adımda `cargo deny check licenses advisories bans sources` ve `cargo audit --deny unsound` doğrulandı.
- **Sıradaki Adım:** Faz 0'dan `P0-03` (Bölüm 2.1'deki #1/#2/#3/#6 yeniden üretim testleri ve düzeltmeleri), `P0-04` (`split-doctor` v2 preflight gate) ve `P0-05` (`DropGuard`).
- **Bekleyen Not:** `let_underscore_drop_guard` lint'i `rustc 1.101.0` sonrası eklenecek (şu an `1.100.1`).
