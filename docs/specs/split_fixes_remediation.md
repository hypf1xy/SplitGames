# SplitGames — v3.5.2 Düzeltme Doğrulama Sonrası AI Remediation Planı (`v3`)

**Hedef Depo:** `https://github.com/hypf1xy/SplitGames` (`main` dalı, `v3.5.2`, commit `ba56ff3`, Rust Edition 2024 + CXX-Qt 0.10 / QML)
**Kapsam:** `split-fixes-v2.md` içindeki 93 maddenin (`SG-01` – `SG-93`) canlı kaynak kod üzerinden denetlenmesi sonucunda tespit edilen **yeni regresyonlar**, **kısmi kalan güvenlik/izolasyon açıkları** ve **eksik bırakılan düzeltmeler**.

## 0. AI Coding Agent İçin Zorunlu Kurallar (2027 Guardrails)

Bu belgeyi uygulayan ajan, **tek bir satır düzenlemeden önce** aşağıdaki kurallara koşulsuz uymak zorundadır:

1. **Tek Seviye / Atomik İlerleme:** `P0` → `P1` → `P2` → `P3` sırasını takip et. Önceki seviyenin testleri yeşil olmadan sonraki seviyeye geçme.

2. **Önce Oku, Sonra Yaz:** Satır numaraları `ba56ff3` referanslıdır. Değişiklik yapmadan önce ilgili fonksiyonun tamamını ve çağıran tüm noktaları oku.

3. **Asla `let _ =` veya Tip Çarpıtmasıyla Hata Yutma:**

   * `std::panic::catch_unwind` bir `Result<T, E>` döndüren closure üzerinde çağrıldığında sonuç `Result<Result<T, E>, Box<dyn Any + Send>>` olur. Düzleştirme yapmadan (`and_then`) asla `if let Err` kullanma!

   * Timeout, `sync_all`, `remove_dir_all`, `set_read_timeout`, `child.kill()` gibi kritik çağrıların dönüş değerini sessizce `let _ =` ile atma; en azından yapılandırılmış uyarı logla veya hatayı yukarı taşı.

4. **Özel `Future` Yazarken State Machine Kuralı:**

   * Elle `impl Future` yazmak yerine mümkünse `tokio::time::sleep` veya `tokio::sync::oneshot` kullan.

   * Elle `Future` yazmak zorunluysa mutlaka **`done: Arc<AtomicBool>`** (veya `Mutex<Option<PollState>>`) + `waker` güncellemesi koy; aksi halde ikinci `poll` çağrısında sonsuz `Poll::Pending` deadlock oluşur.

5. **Ön Koşul / Normalizasyon Sırası Kuralı:**

   * `\` → `/` normalizasyonu **her zaman** `starts_with('/')`, `..`, NUL ve `Path::components()` kontrollerinden **önce** yapılmalıdır.

   * Dizin çakışma kontrolleri **her zaman çift yönlü** olmalıdır: `a.starts_with(&b) || b.starts_with(&a)`.

   * `Path::starts_with("foo")` dizin bileşeni eşleşmesi yapar; `gpg-agent.ssh` gibi dosya adı öneklerini **yakalamaz**. Önek kontrollerini dosya adı (`file_name().to_str()`) üzerinden string `starts_with` ile yap.

6. **Süreç / Soket / TOCTOU Kuralı:**

   * Linux'ta Unix domain socket izinleri `bind()` sırasında uygulanır. `umask` kullanıyorsan `bind()` **öncesinde** set edip `bind()` **sonrasında** geri yükle; daha iyisi `dirfd` + `O_NOFOLLOW | O_DIRECTORY` içinde oluştur ve `fchmod` uygula. Çok iş parçacıklı süreçte `umask` değiştirmek global yarış riski taşır; mümkünse `0o700` izinli özel üst dizin kullan.

   * `symlink_metadata` sonrası `fs::read_to_string` / `fs::remove_dir_all` yapma. `openat(..., O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK)` + `fstat` veya `unlinkat` kullan.

7. **QML / UI State Kuralı:**

   * Onay diyaloglarında tutulan geçici hedef (`pendingFixSlug` vb.) **iptal, red, başarı, hata ve `onClosed`** yollarının hepsinde sıfırlanmalıdır.

   * `Number(String(v || ""))` boş string için `0` üretir! İsteğe bağlı sayısal alanlarda önce `trim()`, sonra `s === ""` kontrolü yapıp `null` dön.

   * Ham JSON düzenleme (`jsonDirty`) dahil **hiçbir kaydetme yolu** güvenlik onay diyaloglarını bypass edemez.

   * Koşulsuz çift `Repeater` yerine `Loader { active: ... }` veya tek dinamik layout kullan.

8. **Her Grup Sonrası Zorunlu Doğrulama:**

   ```
   cargo check --workspace
   cargo test -p <etkilenen-crate>
   cargo clippy -p <etkilenen-crate> --all-targets -- -D warnings
   
   
   ```

   Ayrıca değiştirilen QML dosyalarında `qmllint` (varsa) çalıştır ve her madde için en az **1 regresyon testi** ekle.

## Özet Tablo

| Öncelik | Sayı | Kapsam | 
| ----- | ----- | ----- | 
| **P0 — Kritik Regresyon / Deadlock** | 3 | `SG-48` (`sleep_async` deadlock), `SG-79` (`catch_unwind` hata yutma), `SG-82` (yanlış oyuna fix uygulama) | 
| **P1 — Yüksek (Bypass / Güvenlik / Veri Kaybı)** | 7 | `SG-70` (`EditorPage` onay bypass), `SG-51` (`open_path` kök aşımı), `SG-06` (`SYS_clone3`), `SG-04` (`\\` bypass), `SG-10/11` (soket filtreleri), `SG-19` (tek yönlü overlap), `SG-30` (`umask` sırası) | 
| **P2 — Orta (Yarış, Rollback, IPC, UI Sızıntısı)** | 19 | `SG-03`, `SG-12`, `SG-13`, `SG-18`, `SG-20`, `SG-21`, `SG-22`, `SG-31`, `SG-32`, `SG-33`, `SG-39`, `SG-41`, `SG-44`, `SG-45`, `SG-46`, `SG-49`, `SG-50`, `SG-60`, `SG-87` | 
| **P3 — Düşük / Tutarlılık / QML Cila** | 15 | `SG-17`, `SG-55`, `SG-56`, `SG-59`, `SG-62`, `SG-63`, `SG-64`, `SG-65`, `SG-67`, `SG-78`, `SG-80/81`, `SG-84/85`, `SG-86`, `SG-88/90/91`, `SG-93` | 

## P0 — Kritik Regresyonlar (İlk Önce Bunları Çöz)

$$

$$

 R-01 | `SG-48` — `crates/split-wasm-host/src/host.rs:246–312` (`sleep_async` Deadlock + `apply_aob` Sınır Açığı)

* **Ne oldu?**

  1. `sleep_async` içinde `dur.is_zero()` değilse ilk `poll` sırasında bir thread spawn ediliyor, `*guard = true` set ediliyor ve `Poll::Pending` döndürülüyor. Thread uyuyup `waker.wake_by_ref()` çağırdığında ikinci `poll` çalışıyor; ancak **tamamlanma flag'i (`done`) olmadığı için** sonsuza kadar `Poll::Pending` dönüp görevi kilitliyor.

  2. `apply_aob` içinde `offset != 0 && expected == 0` olduğunda `matches` boş olsa dahi `pos = offset as usize` ile doğrudan yazım yapılabiliyor.

* **Nasıl düzeltilir?**

  1. `sleep_async` fonksiyonunu `tokio::time::sleep(dur).await` ile değiştir. Eğer crate içinde Tokio timer yoksa, `Arc<(AtomicBool, Mutex<Option<Waker>>)>` tabanlı bir durum kullan:

     * İlk poll'da `spawn_started` ile thread'i başlat.

     * Thread bitince `done.store(true, Ordering::Release)` yapıp kayıtlı `waker`'ı uyandır.

     * Her poll'da önce `if done.load(Ordering::Acquire) { return Poll::Ready(()); }` kontrol et; henüz bitmediyse güncel `cx.waker().clone()` değerini sakla (waker taşınmasına karşı).

  2. `apply_aob` içinde `expected == 0` olduğunda yalnızca açık bir "ham offset yazma" semantiği gerekiyorsa izin ver; aksi halde `matches.is_empty()` ise açık hata döndür.

* **Regresyon Testi:**

  * `sleep_async(Duration::from_millis(20))` gerçek async executor üzerinde timeout içinde `Ready(())` döndürmeli.

  * `apply_aob` boş `matches` ile çağrıldığında offset `0`'a veya beklenmeyen offset'e yazmadan hata döndürmeli.

$$

$$

 R-02 | `SG-79` — `crates/split-orchestrator/src/rollback.rs:108–124` (`catch_unwind` İç İçe `Result` Hatası)

* **Ne oldu?**
  `step.action()` zaten `Result<(), String>` döndürüyor. `std::panic::catch_unwind(...).map_err(|_| "rollback step panicked".to_string())` ifadesi **`Result<Result<(), String>, String>`** döndürüyor. Ardından gelen `if let Err(err) = res` **yalnızca panikleri** yakalıyor; normal `Ok(Err(e))` rollback hataları sessizce kayboluyor ve `errors` vektörüne / `into_drop_guard()` loguna hiç yazılmıyor.

* **Nasıl düzeltilir?**

  ```
  let res: Result<(), String> = match std::panic::catch_unwind(
      std::panic::AssertUnwindSafe(|| (step.action)())
  ) {
      Ok(Ok(())) => Ok(()),
      Ok(Err(err)) => Err(err),
      Err(_) => Err("rollback step panicked".to_string()),
  };
  if let Err(err) = res {
      // errors.push(...) ve log
  }
  
  
  ```

* **Regresyon Testi:**

  * `Err("boom".into())` döndüren bir rollback adımının `registry.rollback()` sonucunda ve `errors()` listesinde `"boom"` olarak göründüğünü doğrula.

  * Panik atan bir adımın sonraki rollback adımlarını durdurmadığını ve `"panicked"` hatası kaydettiğini doğrula.

$$

$$

 R-03 | `SG-82` — `crates/split-gui/qml/FixesPage.qml:118–165` (`pendingFixSlug` Sızıntısı → Yanlış Oyuna Fix Uygulama)

* **Ne oldu?**
  Kullanıcı Oyun A için onay gerektiren bir fix'e tıklayıp (`pendingFixSlug = "oyun-a"`) diyaloğu iptal ettiğinde `pendingFixSlug` temizlenmiyor. Kullanıcı ardından Oyun B'ye geçip onay gerektirmeyen bir fix'e tıkladığında `requestApply` doğrudan `fx.doApply(fid, vid, true)` çağırıyor ve `(confirmed && fx.pendingFixSlug)` koşulu true kalıp **Oyun B'nin fix'ini Oyun A'ya uygulayabiliyor**.

* **Nasıl düzeltilir?**

  1. `doApply(fid, vid, targetSlug)` imzasına dönüştür veya `confirmed` parametresini açıkça `"onay diyaloğu kabul edildi"` anlamında ayır; onaysız çağrılarda `pendingFixSlug` **asla** okunmasın (doğrudan `fx.slug` kullanılsın).

  2. `confirmDlg.onRejected`, `confirmDlg.onClosed` ve `doApply` çıkışında (`finally` / dönüş öncesi) `fx.pendingFixSlug = ""` ve `fx.pendingFixLabel = ""` sıfırla.

  3. `fx.backend` ve `fx.rootWin` için null guard ekle.

* **Regresyon Testi / Doğrulama:**

  * Senaryo: Oyun A onay aç → İptal → Oyun B onaysız fix tıkla → çağrılan slug'ın kesinlikle `"oyun-b"` olduğunu doğrula.

## P1 — Yüksek Öncelikli Güvenlik / Bypass Düzeltmeleri

$$

$$

 R-04 | `SG-70` — `crates/split-gui/qml/EditorPage.qml:67–71, 264` (`jsonDirty` Onay Bypass & Log Sırası)

* **Sorun:**

  1. `saveConfirmDlg` koşulu `!jsonDirty && (cbRwRoot.checked || cbHooks.checked)`. Kullanıcı ham JSON modunda (`jsonDirty === true`) `rw_gameroot: true` veya `allow_handler_hooks: true` yazıp kaydederse onay diyaloğu tamamen atlanıyor.

  2. `export_recipe` içinde `rootWin.openGuiLog()` yol doğrulamasından **önce** (satır 68) çağrılıyor.

* **Nasıl düzeltilir?**

  1. Kaydetmeden önce hem UI checkbox değerlerini hem `jsonDirty === true` ise parse edilen JSON nesnesindeki `rw_gameroot` / `allow_handler_hooks` alanlarını kontrol et; herhangi biri `true` ise `saveConfirmDlg`'yi aç.

  2. `export_recipe` içinde `rootWin.openGuiLog()` çağrısını yol doğrulamasından sonraya taşı.

* **Doğrulama:** Ham JSON içinde `"rw_gameroot": true` ile kaydetmeye çalışıldığında onay diyaloğunun açıldığını test et.

$$

$$

 R-05 | `SG-51` — `crates/split-gui/src/bridge.rs:1709–1724, 3278–3319` (`open_path` Kök Kısıtlaması Aşımı)

* **Sorun:**

  1. `is_openable_path` izinli kökler (`split_root` ve oyun `gameroot` dizinleri) dışındaki **herhangi bir** `.json`, `.ini`, `.txt`, `.log`, `.png`, `.jpg`, `.jpeg`, `.webp`, `.svg` uzantılı dosyaya `true` dönüyor.

  2. `remove_old_wallpapers` içinde `dir_fd` açıldıktan sonra `fs::read_dir(dir)` aynı dizini yol üzerinden tekrar açıyor (küçük TOCTOU penceresi).

* **Nasıl düzeltilir?**

  1. `is_openable_path` fonksiyonunu **allowlist kök zorunlu** yap: dosya yalnızca `split_root`, bilinen oyun `gameroot` dizinleri veya uygulamanın açıkça yönettiği alt dizinler altındaysa (`canon.starts_with(&allowed_root)`) ve uzantı izinliyse `true` dön.

  2. `remove_old_wallpapers` içinde `dir_fd` üzerinden `libc::fdopendir` / `readdir` (veya `openat` + `unlinkat`) kullanarak ikinci yol bazlı açılışı kaldır.

* **Regresyon Testi:** `/tmp/random.txt` veya `~/.config/other-app/secret.json` gibi izinli kök dışındaki dosyaların `is_openable_path` tarafından reddedildiğini doğrula.

$$

$$

 R-06 | `SG-06` — `crates/split-sandbox/src/seccomp.rs:229–255` (`SYS_clone3` Eksikliği)

* **Sorun:** `SYS_clone3` varsayılan allowlist'ten çıkarılmış ama `DANGEROUS_EXTRA` listesinde yer almıyor. Çağıran kod `extra_allowed_syscalls` ile `SYS_clone3` geçerse filtresiz olarak açılabilir.

* **Nasıl düzeltilir:** `DANGEROUS_EXTRA` listesine `SYS_clone3` (ve platforma göre tanımlıysa `clone3` numarası) ekle.

* **Regresyon Testi:** `extra_allowed_syscalls: vec![libc::SYS_clone3]` ile `build_seccomp_filter` çağrısının `Err` döndürdüğünü doğrula.

$$

$$

 R-07 | `SG-04` — `crates/split-core/src/run/args.rs:3–41` (`find_exe_case` Normalizasyon Sırası)

* **Sorun:** `rel_exe.starts_with('/')` kontrolü `rel_exe.replace('\\', "/")` **öncesinde** yapılıyor. `\\etc\\passwd` gibi bir girdi başlangıç kontrolünü geçip normalizasyon sonrası `//etc/passwd` olabilir.

* **Nasıl düzeltilir:**

  1. İlk olarak `if rel_exe.is_empty() || rel_exe.contains('\0') { return String::new(); }`.

  2. Hemen ardından `let norm = rel_exe.replace('\\', "/");`.

  3. `if norm.starts_with('/') || norm.split('/').any(|p| p == "..") { return String::new(); }`.

  4. Döngü sonunda `cur.starts_with(root)` kontrolünü koru; mümkünse `root` ve bulunan dosyayı canonicalize ederek kapsama doğrula.

* **Regresyon Testi:** `\\etc\\passwd`, `\foo\bar.exe`, `a\..\..\b.exe` girdilerinin tamamının `""` döndürdüğünü test et.

$$

$$

 R-08 | `SG-10` & `SG-11` — `crates/split-core/src/sandbox.rs:184–195, 256–264` & `crates/split-sandbox/src/bwrap.rs:350–355`

* **Sorun:**

  1. `Path::starts_with("gpg-agent")` yalnızca `gpg-agent/...` dizinini engeller; `runtime_dir` altındaki `gpg-agent.ssh`, `gpg-agent.extra` gibi düz soket adlarını **yakalamaz**.

  2. `maybe_ro_bind_pv` içinde ve `bwrap.rs` satır 350–355'teki `allowed_runtime_sockets` içinde `wayland-*`, `hyprland`, `niri`, `sway` kompozitör soketi engeli **eksik**.

  3. `ssh-agent`, `keyring`, `p11-kit`, `gcr` soket adları da kontrol edilmiyor.

* **Nasıl düzeltilir:**

  * Tek bir ortak yardımcı fonksiyon (`is_blocked_runtime_entry(rel: &Path) -> bool`) yaz ve **hem** `allowed_runtime_sockets` **hem** `maybe_ro_bind_pv` **hem** `bwrap.rs` içinde onu çağır.

  * İlk bileşeni (`first = rel.components().next()`) string olarak alıp şunu kontrol et:

    * `first == "bus" || first == "systemd" || first == "at-spi" || first == "gnupg" || first == "keyring" || first == "p11-kit" || first == "gcr"`

    * `first.starts_with("gpg-agent") || first.starts_with("ssh-agent") || first.starts_with("wayland") || first.starts_with("hyprland") || first.starts_with("niri") || first.starts_with("sway")`

* **Regresyon Testi:** `gpg-agent.ssh`, `gpg-agent.extra`, `wayland-0`, `wayland-1`, `hyprland`, `niri.sock`, `ssh-agent.sock` yollarının tüm giriş noktalarında reddedildiğini doğrula.

$$

$$

 R-09 | `SG-19` — `crates/split-sandbox/src/bwrap.rs:305–315` (Tek Yönlü `$GAMEDIR` Çakışma Kontrolü)

* **Sorun:** `overlay.upper_rw` ve `overlay.work_dir` için yalnızca `norm_up.starts_with(&norm_g)` kontrol ediliyor. `upper_rw` veya `work_dir` `$GAMEDIR`'in **üst dizini** olursa (`norm_g.starts_with(&norm_up)`) kontrolü geçiyor.

* **Nasıl düzeltilir:** `if norm_up.starts_with(&norm_g) || norm_g.starts_with(&norm_up)` şeklinde **çift yönlü** kontrol et.

* **Regresyon Testi:** `upper_rw = /games`, `game_dir = /games/mygame` durumunun reddedildiğini test et.

$$

$$

 R-10 | `SG-30` — `crates/split-net/src/bin/split-lan-relay.rs:380–459` (`umask` `bind()` Öncesi Geri Alınıyor)

* **Sorun:** `libc::umask(0o077)` `libc::socket()` sonrasında fakat `libc::bind()` **öncesinde** eski haline getiriliyor. Linux'ta Unix domain socket izinleri `bind()` sırasında uygulandığı için `bind()` ile `fchmod(fd, 0o600)` arasında kısa bir exposure penceresi kalıyor.

* **Nasıl düzeltilir:** `0o700` izinli doğrulanmış üst dizin içinde çalış; `umask` kullanılacaksa `bind()` **öncesinde** kurup `bind()` **sonrasında** geri yükle ve ek olarak `fchmod(fd, 0o600)` uygula (süreç geneli `umask` yarışını önlemek için özel mutex veya `0o700` üst dizin birincil koruma olsun).

## P2 — Orta Öncelikli Düzeltmeler

$$

$$

 R-11 | `SG-03` — `crates/split-core/src/handler.rs:1470–1477`

* **Sorun:** Allowlist binary bazlı değil dizin bazlı (`/usr/bin`, `/usr/local/bin`, `/bin`, `/sbin`, `/usr/sbin`).

* **Düzeltme:** En azından tehlikeli kabuk/yorumlayıcı binary'lerini (`sh`, `bash`, `dash`, `zsh`, `python*`, `perl`, `ruby`, `env`, `awk`, `xargs`, `find`) varsayılan hook çalıştırıcı olarak reddet veya açık per-binary allowlist kullan.

$$

$$

 R-12 | `SG-12` — `crates/split-core/src/sandbox.rs:353–357`

* **Sorun:** `dest_s.starts_with("/tmp")` dizin bileşeni yerine string prefix kullandığı için `/tmpfs-...` gibi yolları da gereksiz reddediyor.

* **Düzeltme:** `Path::new(&dest_s).starts_with("/tmp") || Path::new(&dest_s).starts_with(&rt_dir)` kullan (normalize edilmiş `Path` üzerinden).

$$

$$

 R-13 | `SG-13`, `SG-20`, `SG-21` — `crates/split-core/src/sandbox.rs` & `crates/split-sandbox/src/bwrap.rs`

* **Sorun:** Input/hidraw düğümü atandığında `--dev-bind / /` kullanılıyor. Bu yüzden (a) symlinked `~/.ssh` gibi hassas dizinlerin gerçek hedef yolu sandbox içinde erişilebilir kalıyor, (b) sonradan takılan (**hotplug**) `/dev/hidraw*` düğümleri maskelenmeden görünür olabiliyor.

* **Düzeltme:**

  * Uzun vadede `--ro-bind / /` + minimal `--dev /dev` + yalnızca atanan `/dev/input/event*` / `/dev/hidraw*` / `/dev/dri/*` düğümlerini `--dev-bind` ile içeri al.

  * Geçici olarak `~/.ssh` gibi dizinler symlink ise `fs::canonicalize` ile gerçek hedefi de `--tmpfs` / `--ro-bind /dev/null` ile maskele.

$$

$$

 R-14 | `SG-18` — `crates/split-sandbox/src/bwrap.rs:156–193, 536–547`

* **Sorun:** `probe_bwrap` sonrası `Command::new(&probe.path)` hâlâ yol üzerinden yeniden açılıyor ve üst dizinin yazılabilirlik/sahiplik kontrolü yok.

* **Düzeltme:** Üst dizin `fstat` ile root sahipli ve grup/dünya yazılabilir olmayan (`(mode & 0o022) == 0`) bir dizin olduğunu doğrula. Mümkünse fd'yi `O_RDONLY | O_NOFOLLOW | O_CLOEXEC` ile açıp `dev`/`ino` değerlerini kaydet ve yeniden açmadan önce karşılaştır.

$$

$$

 R-15 | `SG-22` — `crates/split-sandbox/src/landlock_profile.rs`

* **Sorun:** `CompatLevel::HardRequirement && profile.restrict_network && !handles_net` durumunda `port_rules` boşsa hata dönülmeden ağ kısıtlaması atlanıyor.

* **Düzeltme:** `!profile.port_rules.is_empty()` şartını kaldır; `restrict_network: true` ise (tüm portları kapatmak istiyor olsa bile) ABI V1'de `HardRequirement` altında açık `SandboxError::Landlock` döndür.

$$

$$

 R-16 | `SG-31`, `SG-32`, `SG-33` — `crates/split-core/src/stop.rs`

* **Sorun:**

  * `<slug>.lock` ve `all.lock` bağımsız dosyalar olduğundan `stop_game(Some("oyun"))` ve `stop_game(None)` eşzamanlı çalışabilir.

  * `kill_sig_checked` `pidfd_open`/`pidfd_send_signal` yerine `/proc/{pid}/stat` + `kill()` kullanıyor ve `expected_start` `None` olduğunda kontrolü atlıyor.

  * `safe_prune_tmp_dir` içinde `remove_dir_all` hataları `let _ =` ile yutuluyor.

* **Düzeltme:**

  * Global stop (`stop_game(None)`) için `all.lock` üzerine exclusive kilit, per-slug stop için `all.lock` üzerine **shared** kilit + `<slug>.lock` üzerine **exclusive** kilit al (standart okuyucu/yazıcı kilit hiyerarşisi).

  * Linux'ta mümkün olduğunda `pidfd_open(pid, 0)` + `proc_starttime` doğrulaması + `pidfd_send_signal` kullan; `expected_start` `None` ise çağıranın açıkça `force` belirtmesini iste.

  * `remove_dir_all` hatalarını en azından uyarı olarak logla.

$$

$$

 R-17 | `SG-39` & `SG-41` — `crates/split-core/src/audio.rs` & `remove.rs`

* **Sorun:**

  * `cleanup_sinks` dosyayı okurken `Flock` almıyor ve kısmi `unload-module` başarısında başarıyla kaldırılan ID'leri dosyadan düşmüyor.

  * `remove.rs`'te ilk `SELECT` sorgusu `BEGIN` öncesinde çalışıyor.

* **Düzeltme:**

  * `cleanup_sinks` başında `record_module` ile aynı exclusive `Flock`'u al; sadece başarısız kalan ID'leri atomik olarak dosyada bırak.

  * `remove.rs`'te `SELECT` ve `DELETE` sorgularını aynı `BEGIN` ... `COMMIT` transaction'ı içine al.

$$

$$

 R-18 | `SG-44` — `crates/split-orchestrator/src/gamescope.rs`

* **Sorun:** `needs_sentinel == true && sentinel_path.is_none()` durumunda `Err` döndürmek yerine uyarı verip sentinel'i atlıyor; ayrıca bitişik kısa flag'ler (`-W1920`, `-R3`) ve uzun eşdeğerler (`--nested-width`, `--output-width`) denetlenmiyor.

* **Düzeltme:**

  * `needs_sentinel && cfg.sentinel_path.is_none()` ise açık `Err(...)` döndür.

  * Yasaklı kısa flag kontrolünde hem tam eşleşmeyi (`a == "-W"`) hem bitişik öneki (`a.starts_with("-W") && a.len() > 2`) ve uzun eşdeğerleri yakala.

$$

$$

 R-19 | `SG-45` — `crates/split-orchestrator/src/ipc.rs:248–356`

* **Sorun:**

  * `encode_line` `\n` dahil `bytes.len() + 1 > MAX_LINE_BYTES` kontrol ederken `recv` `\n` hariç sayıyor (1 byte uyumsuzluk).

  * `UnixListener::bind(&path)` öncesinde `dirfd`/`O_NOFOLLOW` yok; `path.exists()` TOCTOU'ya açık.

  * `from_stream` içinde `set_read_timeout` / `set_write_timeout` dönüş değerleri `let _ =` ile yok sayılıyor.

* **Düzeltme:**

  * Hem `encode_line` hem `recv`/`decode_line` tarafında `\n` dahil toplam satır uzunluğunu `<= MAX_LINE_BYTES` olarak hizala.

  * Timeout dönüş hatalarını `?` ile yukarı taşı.

  * Socket yolunu `0o700` üst dizin içinde `O_NOFOLLOW` kontrolüyle yönet ve `unlink` işlemini `dirfd` + `unlinkat` ile yap.

$$

$$

 R-20 | `SG-46` — `crates/split-orchestrator/src/orchestrator.rs`

* **Sorun:**

  * `drain_boot_set_only` `set.abort_all()` çağırmıyor (iptalde spawn edilen görevlerin bitmesini bekliyor).

  * `remove_seat` ve `hot_respawn_slot` eski koltuğu kaldırıp durdurduktan sonra hata oluşursa geri alma yapmıyor.

  * `stop_graceful` içinde `CaptureBackend::stop_capture` çağrılmıyor.

* **Düzeltme:**

  * Abort/hata yollarında `set.abort_all()` çağırıp görevleri drenaj et.

  * `stop_graceful` içinde `rollback.rollback()` öncesinde aktif capture varsa `stop_capture` çağır (idempotent olmalı).

  * `hot_respawn_slot` için yeni koltuğu önce doğrulayıp hazır hale getirmeyi veya başarısızlıkta koltuğu `Crashed` / temiz durumuna alıp `SessionEventLog`'a kaydetmeyi garantile.

$$

$$

 R-21 | `SG-49` & `SG-65` — `crates/split-tui/src/main.rs:87, 354–386, 460, 466`

* **Sorun:** `split-tile` ve `split-stop` çağrıları hâlâ UI thread'inde senkron çalışıyor; raw modda `eprintln!` çağrıları (satır 87, 460, 466) kalmış; `child.kill()` / `child.wait()` dönüşleri sessizce atılıyor.

* **Düzeltme:** Tüm harici komutları timeout'lu arka plan thread/task içine taşı, `eprintln!` yerine `self.msg` durum çubuğuna yaz.

$$

$$

 R-22 | `SG-50` & `SG-64` — `crates/split-cli/src/main.rs:51–144`

* **Sorun:** `read_file`, duplicate/unknown flag ve eksik `--trust-policy` hataları `--json` modunda da `splitgames.cli-error/v1` JSON zarfı yerine `eprintln!` + `return 1` döndürüyor.

* **Düzeltme:** Tüm erken çıkış yollarını `verify_registry_fail(json_mode, code, msg)` üzerinden geçirerek `--json` verildiğinde her zaman geçerli `splitgames.cli-error/v1` çıktısı üret.

$$

$$

 R-23 | `SG-60` — `crates/split-net-shim/src/broker.rs` & `mode.rs`

* **Sorun:**

  * Aynı UID'li kayıtsız (unregistered) bağlantılar 5 sn'lik pencerede 32 worker slotunun tamamını tüketebilir.

  * `sun_path` uzunluk sınırı `mode.rs`'de `107`, `broker.rs`'de `104` (tutarsız).

* **Düzeltme:**

  * Worker havuzunda kayıtlı bağlantılar için ayrılmış kota veya kayıtsız bağlantılar için ayrı üst sınır (örn. en fazla 8 eşzamanlı kayıtsız bağlantı) uygula.

  * `MAX_SUN_PATH` sabitini tek yerde tanımla ve her iki dosyada aynı sabiti kullan.

$$

$$

 R-24 | `SG-87` — `crates/split-gui/qml/RecipeOptionsSection.qml:180, 297` & `PerformanceBuilder.qml:37–39, 68`

* **Sorun:**

  * `RecipeOptionsSection.qml` içinde iki ayrı `Repeater` koşulsuz `model: secRoot.optionsModel` bağlıyor (bellek/CPU israfı).

  * `PerformanceBuilder.qml` içindeki `numOrNull` boş string `""` için `Number("") === 0` döndürüyor.

  * `tfSharpness` / `tfScale` regex'i aralık (0–20 / 1–4) kontrolü yapmıyor.

* **Düzeltme:**

  1. `RecipeOptionsSection.qml`'de iki `Repeater`'ı `Loader { active: !secRoot.compact }` / `Loader { active: secRoot.compact }` içine al.

  2. `PerformanceBuilder.qml`'de:

     ```
     const numOrNull = (v) => {
         const s = String(v ?? "").trim();
         if (s === "") return null;
         const n = Number(s);
         return Number.isFinite(n) ? n : null;
     };
     
     
     ```

  3. `tfSharpness` ve `tfScale` için `DoubleValidator` + aralık sınırları ekle.

## P3 — Düşük Öncelik, Tutarlılık ve QML Cila

* $$
  
  $$

   **R-25 | `SG-17` (`crates/split-core/src/run/env.rs`):** `resolve_proton` şu an `home_dir()` dışındaki sistem Proton kurulumlarını (`/usr/share/steam/compatibilitytools.d`) reddediyor. Gerekliyse açık sistem allowlist'i ekle.

* $$
  
  $$

   **R-26 | `SG-55` (`crates/split-core/src/run/session.rs`):** `slug = Some(s)` dalına `valid_slug(s)` kontrolü ekle; `fs::read_to_string` yerine `O_NOFOLLOW` ile açılmış fd'den oku.

* $$
  
  $$

   **R-27 | `SG-56` (`crates/split-core/src/tile.rs:86–91`):** `parse_window_pid` yalnızca `"pid:"` öneki olan değerleri PID saysın (`hyprland_selector` ile tutarlı hale getir).

* $$
  
  $$

   **R-28 | `SG-59` (`crates/split-net/src/pasta_sync.rs:76`):** `parse_bwrap_info_pid` üst sınırını `u32::MAX` yerine `i32::MAX as u64` yap.

* $$
  
  $$

   **R-29 | `SG-62` (`crates/split-trust/src/registry.rs:144–155`):** `u.username()` yanına `u.password().is_some()` kontrolü ekle.

* $$
  
  $$

   **R-30 | `SG-63` (`crates/split-wasm-host/src/aliases.rs:55–92`):** `AliasError` hata metinlerinden gerçek host yolunu (`.display()`) kaldır; yalnızca takma ad (`alias`) veya genel neden döndür.

* $$
  
  $$

   **R-31 | `SG-67` (`crates/split-mcp/src/tools.rs:377–423, 539–547`):** `diff_game_update` içinde `ErrorKind::NotFound` dışındaki hataları `missing_paths` yerine ayrı `errors` listesinde raporla; `run_id` için `.`, `\` ve karakter kümesi/uzunluk doğrulaması ekle.

* $$
  
  $$

   **R-32 | `SG-78` (`crates/split-orchestrator/src/rollback.rs`):** Rollback step closure'ı içinden aynı registry'ye erişim olursa `exec_lock` deadlock olur; doc comment ile re-entrancy yasağını açıkça belirt veya `try_lock` + queued step deseni kullan.

* $$
  
  $$

   **R-33 | `SG-80` & `SG-81` (`crates/split-orchestrator/src/state.rs`):**

  * Satır 76'daki eski `"reachable from any state"` doc comment'ini güncelle.

  * `pub fn record()` görünürlüğünü `pub(crate)` yap veya `from.can_transition_to(to)` doğrulamasından geçir.

  * `session-events.jsonl` için disk boyut sınırı / rotasyon ekle ve `parent.ancestors()` symlink kontrolünü `create_dir_all` öncesine çek.

* $$
  
  $$

   **R-34 | `SG-84` & `SG-85` (`error.rs`, `lobby.rs`):**

  * `error.rs` içinde kalan 6 varyanta (`ProbeFailed`, `Overlay`, `Mesh`, `InvalidConfig`, `Io`, `Interrupted`) anlamlı `suggestion` metinleri ekle.

  * `lobby.rs` içinde `seat != host_seat` kontrolünü koda ekle ve `discovered_peers` dönüş tipini `BTreeSet<u8>` (veya deduplicate edilmiş `Vec<u8>`) yap.

* $$
  
  $$

   **R-35 | `SG-86` (`TrustUpdateDialog.qml`, `TrustCard.qml`):** `TrustUpdateDialog.onOpened` içinde `approveError = ""` sıfırla; `parent` null guard ve `Layout.preferredHeight`'e `16px` dikey `ListView` margin payı ekle.

* $$
  
  $$

   **R-36 | `SG-88` (`LayoutPreview.qml`, `PadsPage.qml`):** `LayoutPreview.qml` erken `return` öncesinde `ctx.restore()` çağır ve `Number.isFinite` kullan; `PadsPage.qml`'de OK butonunu `sidInput.acceptableInput` ile bağla.

* $$
  
  $$

   **R-37 | `SG-90` (`components/SgCheck.qml:21–22`):** `checked && visualFocus` durumunda `border.color`'ı dolgu rengi (`Theme.accent`) yerine kontrastlı bir renge (`Theme.text` veya `SgSwitch` ile aynı token) bağla.

* $$
  
  $$

   **R-38 | `SG-91` (`components/SgComboBox.qml:85`, `components/SgQrCode.qml`):**

  * `SgComboBox.qml`: `mapToGlobal` ekran koordinatını `Window.window.height` ile değil, `Window.window.y + Window.window.height` (veya `mapToItem(overlay, ...)`) ile kıyasla.

  * `SgQrCode.qml`: `Number.isFinite(m.size)` + `m.rows.length === m.size` kontrolü ve `clip: true` ekle.

* $$
  
  $$

   **R-39 | `SG-93` (`components/SgSpinBox.qml`, `components/SgTextField.qml`):**

  * Mümkünse focus halkası/tooltip için `control.activeFocus` yerine `control.visualFocus` kullan (klavye vs fare odağını tutarlı kılmak için).

  * `SgTextField.qml` kök `T.TextField`'a `clip: true` ekle.

  * *(Not: `SgButton.qml`'de `Text.width` ve `SgIcon.qml`'de `rgba()` atlamaları Qt/QtSvg kısıtı nedeniyle kasıtlı belgelenmiş; yalnızca gerekirse `stroke-opacity`/`fill-opacity` ile alpha desteği eklenebilir.)*

## Ek Bölüm: İkinci Denetim Listesinden Eklenen Maddeler (`B01` – `B16` & `V1` – `V3`)

> **Önemli Ön Koşul (v3.5.0 → v3.5.2):** Aşağıdaki maddeler `v3.5.0` üzerinde çıkarılmıştır. Her birini düzenlemeden **önce canlı `main` dalında doğrula**; zaten düzeltilmişse değiştirme ve raporla. Mevcut güvenlik kontrollerini (symlink, yol, izin) zayıflatma.

### Çakışma Notları (Yukarıdaki Maddelerle İlişkili)

* **`B03` (`split-lan-relay.rs` soket izni)** → **`R-10` (`SG-30`)** ile birlikte ele alınmalıdır. `open_status_listener` `0o600`/`0o660` + `umask` zamanlaması düzeltilirken normal kullanıcının bağlanabilmesi için systemd servisindeki grup/izin modeli de tek seferde çözülmelidir.

* **`B08` (`remove.rs` Lutris DB `DELETE` / transaction)** → **`R-17` (`SG-41`)** ile çakışıyor. `v3.5.2` içinde transaction ve `COMMIT`/`ROLLBACK` eklenmiş; yalnızca `SELECT`'in `BEGIN` içine alınması kalmış.

### Kritik

#### \[ \] `B01` — AUR ve AppImage Kurulumunda GUI Komutları Bulamıyor

* **Yer:** `crates/split-core/src/paths.rs` (`bin_dir`), `status.rs` (`build_launch_cmd`, `get_pads` ve diğer `bin_dir` kullanımları), `crates/split-gui/src/bridge.rs` (`launch_selected`, `stop_selected`, `stop_all`, `run_tool_action`, pad işlemleri, `split-emu-cfg` çağrıları)

* **Sorun:** `bin_dir()` her zaman `$HOME/.local/bin` döndürüyor. AUR paketi `/usr/bin` altına, AppImage araçları kendi `usr/bin` klasörüne kuruyor; `~/.local/bin` boşsa başlatma/durdurma `"failed to start"` veriyor ve kontrolcü listesi boş geliyor.

* **Nasıl düzeltilir?** Mevcut `sysutil::resolve_tool` (`SPLIT_BIN_DIR`, çalışan dosyanın yanı, `~/.local/bin`, `PATH`) fonksiyonunu dışa aç ve tüm `bin_dir().join(...)` çağrılarında kullan. `get_pads` içindeki `is_file` erken dönüşünü de buna göre güncelle.

* **Regresyon Testi:** `~/.local/bin` boşken ve araçlar çalışan binary'nin yanındayken `build_launch_cmd` o yolu döndürmeli.

### Yüksek

#### \[ \] `B02` — Dışarıya Yazılan Kalıcı Kayıtlarda Sabit `~/.local/bin` Yolu

* **Yer:** `crates/split-core/src/register.rs`, `steam_shortcut.rs`, `remote.rs` (`make_remote_app_entry`)

* **Sorun:** Lutris, Steam, `.desktop` ve Sunshine kayıtları sabit `~/.local/bin/...` yolunu yazıyor.

* **Nasıl düzeltilir?** `B01` ile aynı çözümleyiciyi kullan. AppImage içinde çalışırken geçici bağlama yolunu (`/tmp/.mount_...`) **kalıcı** kayda asla yazma; `$APPIMAGE` yolu ile `--cli` çağrısını kullan.

#### \[ \] `B03` — Relay Durum Soketine Normal Kullanıcı Bağlanamıyor *(bkz. `R-10` / `SG-30`)*

* **Yer:** `crates/split-net/src/bin/split-lan-relay.rs` (`open_status_listener`), `system/etc/systemd/system/split-lan-relay.service`

* **Sorun:** Servis `root` çalışıyor ve `Group=` tanımlı değil; soket `0660`/`0600` izinle `root:root` kalıyor.

* **Nasıl düzeltilir?** Özel bir grup tanımla (örn. `splitgames`) ve soket grubunu buna ver; grup değiştirme için systemd yetki kısıtlarını güncelle. Veri herkese açık olabilecekse alternatif olarak salt-okunur durum soketi için `0666` değerlendir.

#### \[ \] `B04` — `split-remove`, Durdurma Başarısız Olsa da Siliyor

* **Yer:** `crates/split-core/src/remove.rs` (`cli_main`)

* **Sorun:** `stop` hata döndürürse (ör. başlatma kilidi meşgulse) yalnızca uyarı yazılıp silmeye devam ediliyor; çalışmakta/açılmakta olan oyunun prefix'i silinebilir.

* **Nasıl düzeltilir?** `stop` sıfır olmayan kod döndürdüğünde silme işlemini iptal et. Silme süresince oyunun kilidini (`{slug}.lock`) tut.

#### \[ \] `B05` — `mold` Zorunlu Ama Bağımlılıklarda Yok

* **Yer:** `.cargo/config.toml`, `packaging/aur/PKGBUILD` (`makedepends`), `install.sh`, `README.md`

* **Sorun:** `mold` kurulu değilse `x86_64` bağlama aşaması başarısız oluyor; `PKGBUILD` ise `lld` istiyor.

* **Nasıl düzeltilir?** Ya `.cargo/config.toml` içindeki zorunlu `mold` ayarını kaldır (veya `lld` ile hizala) ya da `mold`'u tüm kurulum/paket bağımlılıklarına ekle.

### Orta

#### \[ \] `B06` — `split-stop` İlgisiz Süreçleri Öldürebilir

* **Yer:** `crates/split-core/src/stop.rs` (`find_pids`)

* **Sorun:** Komut satırında oyunun `tmp` yolu geçen tüm süreçler hedef alınıyor (ör. o dizindeki bir dosyayı açan editör); muafiyet listesi sınırlı.

* **Nasıl düzeltilir?** Yalnızca yol eşleşmesine güvenme; oturum ortam değişkeni (`SPLIT_SESSION_ID` vb.) veya doğrulanmış süreç soyu (`ppid` / cgroup / scope) ile eşleştir.

#### \[ \] `B07` — Handler Zip'i Doğrudan Hedefe Açılıyor

* **Yer:** `crates/split-core/src/handler.rs` (`--import-zip`)

* **Sorun:** Açma sırasında hata olursa yarım dosyalar hedefte kalıyor ve eski içerikle karışıyor.

* **Nasıl düzeltilir?** Zip'i aynı dosya sisteminde geçici bir staging klasörüne aç, doğrula, ardından atomik yeniden adlandırma (`rename`) ile hedefe taşı; hata halinde staging klasörünü temizle.

#### \[ \] `B08` — Lutris Veritabanı Silme Hataları Yutuluyor *(bkz. `R-17` / `SG-41`)*

* **Yer:** `crates/split-core/src/remove.rs`

* **Durum Notu:** `v3.5.2` içinde `BEGIN` / `COMMIT` / `ROLLBACK` eklenmiş; `SELECT` sorgusunu da `BEGIN` içine alıp `DELETE` sonuçlarının kesin kontrol edildiğini ve hata varsa `removed` raporlanmadığını doğrula.

#### \[ \] `B09` — İndirilen Arşivlerde SHA-256 İsteğe Bağlı

* **Yer:** `crates/split-core/src/deps.rs` (`--install-archive`)

* **Sorun:** Oyuna yüklenecek DLL'ler bütünlük kontrolü olmadan kurulabiliyor.

* **Nasıl düzeltilir?** URL kaynaklarından indirilen arşivlerde SHA-256 özetini zorunlu kıl veya kullanıcının açık `--insecure` onayı vermesini şart koş.

#### \[ \] `B10` — Lutris Yoksa Masaüstü Kısayolu da Oluşmuyor

* **Yer:** `crates/split-core/src/register.rs` (`register_game`)

* **Sorun:** `pga.db` yoksa `.desktop` dosyası yazılmadan hata dönüyor.

* **Nasıl düzeltilir?** Önce bilinçli bir tasarım kararı olup olmadığını kontrol et. Değilse Lutris kaydı opsiyonel olsun, `.desktop` kaydı bağımsız oluşturulsun ve Lutris eksikliği uyarı olarak raporlansın.

#### \[ \] `B11` — Sürüm Arşivinde İki Program Eksik

* **Yer:** `.github/workflows/release.yml`

* **Sorun:** `split-mcp` ve `split-wasm-host` sürüm arşivinde derlenmiyor; `install.sh` ve `PKGBUILD` ise bunları kapsıyor.

* **Nasıl düzeltilir?** `release.yml` derleme ve paketleme adımlarına `split-mcp` ve `split-wasm-host` ikililerini ekle.

### Düşük

* \[ \] **`B12` (`Cargo.toml`):** `rust-version` tanımla (kod `DropGuard` kullandığı için uygun MSRV veya kararlı alternatif kullan; eski derleyicilerde anlaşılmaz hata vermesin).

* \[ \] **`B13` (`crates/split-core/src/remote.rs`):** IPv6 önizleme URL'sini köşeli parantez (`http://[::1]:port`) içinde biçimlendir.

* \[ \] **`B14` (`packaging/aur/PKGBUILD` `pkgver()`):** Boru hattındaki `||` yedeği `git describe` hatasını yakalamaz; `set -o pipefail` veya açık `if` bloğu ile etiket yoksa fallback sürüm üret.

* \[ \] **`B15` (`README.md`):** `"10 crate"` ifadesini gerçek workspace crate sayısıyla (`18 crate` veya canlı sayı) güncelle.

* \[ \] **`B16` (`crates/split-core/src/wrap.rs` — netns yolu):** `exec()` sonrasında `DropGuard` çalışmaz; `sudo -n` veya netns girişi başarısız olursa ortam değişkenlerini içeren `env-*.json` (`0600`) sonraki `split-stop`'a kadar kalıyor. Hata yollarında ve `exec` öncesi temizliği garanti et.

### Doğrulanması Gerekenler (Önce Kontrol Et, Hata Varsa Düzelt)

* \[ \] **`V1` (`crates/split-trust/src/registry.rs` — `verify_registry_entry`):** Kayıttaki `slug` / `version` alanlarının arşivin içindeki manifest kimliğiyle eşleştirilip eşleştirilmediğini doğrula.

* \[ \] **`V2` (`crates/split-core/src/sysutil.rs` — `run_with_timeout` & `crates/split-gui/src/runner.rs`):** Alt süreç boruyu (`stdout`/`stderr`) açık bırakırsa okuma thread'inin süresiz takılıp takılmadığını doğrula; gerekirse bounded read + timeout uygula.

* \[ \] **`V3` (`crates/split-core/src/audio.rs` — `cleanup_sinks`):** Ses sunucusu (PipeWire/PulseAudio) yeniden başlatıldığında `audio-{slug}.modules` içindeki kayıtlı modül numaralarının başka bir modüle ait olup olmadığını kontrol et (modül adı/açıklaması eşleşmesi doğrula).

### Ek Son Doğrulama Komutları

```
cargo test --workspace --locked
cargo clippy --workspace --all-targets

```


---

## Ek Bölüm 2: `split-fixes.md` Doğrulaması Sonucu Hâlâ Açık Kalanlar

`split-fixes.md` içindeki diğer maddeler (`BUG-01`–`BUG-03`, ChatGPT `SG-02`, `SG-06`, `SG-11`, `SG-13`, `SG-15`, `SG-17`, `SG-19`) `v3.5.2` (`ba56ff3`) içinde **düzeltilmiş** olduğundan bu listeye eklenmedi. Yalnızca canlı kodda **hâlâ açık olduğu doğrulanan** maddeler aşağıdadır:

#### [ ] `W-01` (`split-fixes.md` / `SG-01`) — `crates/split-wasm-host/src/cli.rs`: `self_sandbox` Varsayılanı Hâlâ `false`
- **Durum:** `LandlockStrategy::HardRequirement` düzeltilmiş; ancak `let mut self_sandbox = false;` nedeniyle `--self-sandbox` verilmeden çalıştırıldığında OS sandbox hâlâ **devre dışı** kalıyor.
- **Nasıl düzeltilir?** Release binary'sinde sandbox'ı varsayılan ve zorunlu (`true`) yap; kurulum/hazırlık başarısız olduğunda fail-closed çık.

#### [ ] `W-02` (`split-fixes.md` / `SG-14`) — `crates/split-wasm-host/src/host.rs`: Stub/Bağlanmamış WIT Host API'leri
- **Durum:**
  - `wait_window_mapped` ve `wait_log_match`: Gerçek backend olmadığı için `InvalidArgument` döndürüyor.
  - `subscribe_seat_logs`: Her çağrıda `PolicyDenied(CapabilityKind::WindowIpc)` döndürüyor.
  - `prompt_user`: `allow_ui_prompt` açıksa UI göstermeden doğrudan `default_val` döndürüyor.
- **Nasıl düzeltilir?** Desteklenmeyen capability'leri policy katmanında kapalı tut (`false`) ve gerçek backend (`WindowProbe`, log stream, UI prompt adaptörü) bağlanana kadar `CapabilityDenied` ile erken reddet; `prompt_user` sessizce `default_val` dönmemeli.

#### [ ] `W-03` (`split-fixes.md` / `SG-12` notu) — `crates/split-wasm-host/src/host.rs`: Epoch Thread Temizliği Panic-Safe Değil
- **Durum:** `run_hook` erken `?` dönüşlerini inner closure ile yakalayıp `stop.store(true)` + `epoch_thread.join()` yapıyor; ancak bu bir `impl Drop` guard olmadığı için panic/unwind durumunda thread sızabilir.
- **Nasıl düzeltilir?** Küçük bir `struct EpochGuard` (`Drop` içinde `stop.store(true)` + `if let Some(h) = self.handle.take() { let _ = h.join(); }`) kullan.