# Devir Dokümanı (yeni sohbet için)

Tarih: 2026-12-31. Durum: ana repo çalışma ağacı temiz; `main` `origin/main` ile aynı (0 commit önde, push yapıldı).

## Repo durumu (doğrulandı)

| Repo | HEAD | Durum |
|---|---|---|
| `hypf1xy/SplitGames` (`main`) | `898ae5a` | push'landı, temiz |
| `hypf1xy/SplitGames-Handlers` (`main`) | `2b04200` (iddia) | yerel checkout olmadığı için doğrulanmadı; ayrı repo'da doğrula |

Versiyon: `Cargo.toml` `[workspace.package]` = **3.4.15**. Yerel `v3.4.15` tag'i eski commit `5a28547`'te bulunuyor — yeni release için önce sürüm yükseltmesi, sonra açık tag adı onayı gerekir (`release.yml`/`sign.yml` tetiklenir).

## Tamamlanan (bu oturumda)

- **P3-05 çekirdek**: `PerformanceSpec` (cgroups v2 cpu/io ayrı ağırlıklar,
  `prefer_vk_device`, opt-in attested lsfg-vk 2.1.0 / MAKO 5.9.0 toggle),
  fail-closed `validate_performance`, `compat_success_badge`
  (yalnızca `Pass`/`HumanConfirmed`), `split-core/src/performance.rs`
  (gamescope `fsr`/`nis`/`sgsr` capability kontrolü, `systemd-run --user --scope`
  ağırlık üreticisi), `handler_plan` entegrasyonu.
- **P3-05 GUI Recipe Builder** (`898ae5a`): `PerformanceBuilder.qml`
  (`Theme`/`I18n`/`Sg*`), `bridge.rs` `loadPerformanceJson`/`savePerformanceJson`
  (`validate_performance` + `resolve_recipe_toml` ön-doğrulama, `O_NOFOLLOW`
  okuma, atomik yazma, dahili tarifler salt okunur), `EditorPage` Display &
  Perf sekmesine eklendi. `split-gui` inner-loop (clippy + 18 test),
  `scripts/check.sh` exit 0, workspace `clippy --all-features` exit 0,
  `git diff --check` geçti.
- **P3-06**: `split-mcp` + `split-wasm-host` standalone (`install.sh`,
  `PKGBUILD`, `build-appimage.sh`); dinamik `scripts/check-packaging-parity.sh`
  (25 multicall link, `check.sh` + CI'ya bağlı).
- **zbus/ksni göçü**: `ksni 0.4.0` (`blocking` + `tokio`), `zbus 6.11.1`
  (zbus 5 / zvariant lock'tan çıktı), `RUSTSEC-2026-0370/0371/0372`
  ignore'ları kaldırıldı, `.cargo/audit.toml` silindi.
- **Handlers**: deterministik `scripts/build_sgh.py` (mtime=@0, uid/gid 0,
  boş uname/gname, ustar, zstd -19 -T1), `sign.yml`'e `.sgh` + `index.json`
  üretimi, REUSE 8/8. `verify-registry` exit 0/10/30/31 doğrulandı.
- **Kapılar**: tam `./scripts/check.sh` (GUI dahil) exit 0; `cargo deny`,
  `cargo audit`, `reuse lint` exit 0.

## Kalan (onay / insan onayı gerektiren)

1. **Tag/release**: `Cargo.toml` sürümü hâlâ `3.4.15` ve `v3.4.15` tag'i
   `5a28547`'te var. Yeni release için önce sürüm yükseltmesi, sonra açık
   tag adı onayı gerekir; `release.yml`/`sign.yml` tetiklenir.
2. **Gerçek donanım testi** (`docs/HARDWARE_TEST_PLAN.md`): 2–4 oyuncu,
   controller/hidraw, ses izolasyonu, native + Proton, tile/chord/stop.
   Ajan başlatmamalı; kullanıcı gözlemi gerekir. Offscreen smoke bunu kanıtlamaz.
3. **Doküman senkronu**: `docs/specs/PROGRESS.md` ve bu dosya `898ae5a` ile
   güncellendi. Release öncesi `BLUEPRINT_STATUS.md` / `ROADMAP.md` senkronu
   listede kalır.

## Sınırlar (AGENTS.md)

- `sudo`, `install.sh --with-net`, `systemctl` ajan tarafından yapılmaz.
- `legacy-python` ve `v1.0.0..v2.0.1` tag'leri dokunulmaz.
- `Cargo.lock` güvenlik yamaları geri alınmaz (`zbus >= 5.19.2` / `>= 6.10.0`,
  `zvariant >= 5.15.2`); `cargo deny`/`cargo audit` başarısızsa onay olmadan
  "tamam" denmez.
- Her Rust davranışı değişikliği için test + inner-loop clippy/test; handoff
  öncesi `scripts/check.sh`.

## Yeni sohbet başlangıç istemi

> `AGENTS.md` ve `docs/HANDOFF.md`'yi oku. Önce `git status --short` ve
> `git log -n 3 --oneline --decorate` ile doğrula: HEAD `898ae5a`
> (`origin/main` ile aynı, temiz), `Cargo.toml` 3.4.15, `v3.4.15` tag'i
> `5a28547`'te. Sonra kalanlardan birini seç: (a) tag/release (önce sürüm
> yükseltmesi, açık tag adı onayı), (b) gerçek donanım testi için yalnızca
> plan (`docs/HARDWARE_TEST_PLAN.md`), (c) release öncesi
> `BLUEPRINT_STATUS.md`/`ROADMAP.md` senkronu. Gerçek donanım testi için
> yalnızca plan ver, oyun başlatma. Commit/push/tag için açık onay al.
