# Devir Dokümanı (yeni sohbet için)

Tarih: 2026-12-31. Durum: çalışma ağacı temiz; her iki repo push'landı.

## Repo durumu (doğrulandı)

| Repo | HEAD | Durum |
|---|---|---|
| `hypf1xy/SplitGames` (`main`) | `dd6a025` | push'landı, temiz |
| `hypf1xy/SplitGames-Handlers` (`main`) | `2b04200` | push'landı, temiz |

Versiyon: `Cargo.toml` `[workspace.package]` = **3.4.15**. Son tag ana repo `v3.4.9`,
handlers `v0.1.0`. Tag **oluşturulmadı** (release/sıgn workflow tetikleneceği için açık
tag adı onayı bekleniyor).

## Tamamlanan (bu oturumda)

- **P3-05 çekirdek**: `PerformanceSpec` (cgroups v2 cpu/io ayrı ağırlıklar,
  `prefer_vk_device`, opt-in attested lsfg-vk 2.1.0 / MAKO 5.9.0 toggle),
  fail-closed `validate_performance`, `compat_success_badge`
  (yalnızca `Pass`/`HumanConfirmed`), `split-core/src/performance.rs`
  (gamescope `fsr`/`nis`/`sgsr` capability kontrolü, `systemd-run --user --scope`
  ağırlık üreticisi), `handler_plan` entegrasyonu.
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

1. **P3-05 GUI Recipe Builder** (`split-gui-rs` görsel builder) — çekirdek
   hazır, GUI ertelendi. Ayrı turda, `split-gui` kuralları (`Theme`/`I18n`/`Sg*`)
   ile yapılmalı.
2. **Tag/release**: ana repo `v3.4.15` tag'i `release.yml`'i tetikler;
   handlers tag'i `sign.yml`'de OIDC imza + release yayını yapar. Açık tag adı
   onayı gerekir.
3. **Gerçek donanım testi** (`docs/HARDWARE_TEST_PLAN.md`): 2–4 oyuncu,
   controller/hidraw, ses izolasyonu, native + Proton, tile/chord/stop.
   Ajan başlatmamalı; kullanıcı gözlemi gerekir. Offscreen smoke bunu kanıtlamaz.
4. **Doküman senkronu**: `docs/specs/PROGRESS.md` hâlâ "Sıradaki Adım: P3-05"
   diyor — güncellenmeli. `BLUEPRINT_STATUS.md` / `ROADMAP.md` release öncesi
   senkron listesi.

## Sınırlar (AGENTS.md)

- `sudo`, `install.sh --with-net`, `systemctl` ajan tarafından yapılmaz.
- `legacy-python` ve `v1.0.0..v2.0.1` tag'leri dokunulmaz.
- `Cargo.lock` güvenlik yamaları geri alınmaz (`zbus >= 5.19.2` / `>= 6.10.0`,
  `zvariant >= 5.15.2`); `cargo deny`/`cargo audit` başarısızsa onay olmadan
  "tamam" denmez.
- Her Rust davranışı değişikliği için test + inner-loop clippy/test; handoff
  öncesi `scripts/check.sh`.

## Yeni sohbet başlangıç istemi

> `AGENTS.md` ve `docs/HANDOFF.md`'yi oku. Repo durumu temiz, HEAD `dd6a025`
> (ana repo) ve `2b04200` (handlers). Önce `git status --short` ve
> `git log -n 3 --oneline` ile doğrula. Sonra kalanlardan birini seç:
> (a) P3-05 GUI Recipe Builder, (b) `PROGRESS.md` senkronu, (c) tag/release
> (açık tag adı onayı ile). Gerçek donanım testi için yalnızca plan ver,
> oyun başlatma. Commit/push/tag için açık onay al.
