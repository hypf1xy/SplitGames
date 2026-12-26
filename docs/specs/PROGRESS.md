<!--
SPDX-FileCopyrightText: 2026 SplitGames Contributors
SPDX-License-Identifier: GPL-3.0-or-later
-->

# SplitGames İlerleme Özeti

- **Tamamlanan (Faz 0 / P0-02 ilk adım):** `GPL-3.0-or-later` lisans geçişi (`LICENSE`, `LICENSES/GPL-3.0-or-later.txt`, `LICENSES/MIT.txt`, `Cargo.toml` + `publish = false`, `crates/*/Cargo.toml`, `packaging/aur/PKGBUILD`), `REUSE.toml`, `THIRD_PARTY_NOTICES.md`, `deny.toml` (`ksni 0.3.9` kaynaklı 3 `unmaintained` istisnasıyla) ve `.github/workflows/ci.yml` (`cargo deny` + `reuse lint` + mükerrer `scripts/check.sh` düzeltmesi) eklendi.
- **Doğrulama:** `cargo deny check licenses advisories bans sources` (`advisories ok, bans ok, licenses ok, sources ok`), `reuse lint` (`189/189` uyumlu) ve `cargo audit --deny unsound` geçti.
- **Sıradaki Adım:** Faz 0'dan `P0-01` (`docs/adr/0001-handler-v2-spec.md`) ve `P0-06` (`SECURITY.md` Handler Threat Model) veya `P0-03` (Bölüm 2.1'deki #1/#2/#3/#6 yeniden üretim testleri ve düzeltmeleri).
- **Bekleyen Not:** `let_underscore_drop_guard` lint'i `rustc 1.101.0` sonrası eklenecek (şu an `1.100.1`).
