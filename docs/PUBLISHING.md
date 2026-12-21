# SplitGames Yayınlama ve Duyurma Rehberi

Son güncelleme: 2026-12-21

> Bu dosya, yeni sürüm çıkarma (teknik) ve projeyi insanlara ulaştırma (dağıtım / duyuru) adımlarını tek yerde tutmak için hazırlanmıştır.

## 1. Yeni Sürüm Çıkarma (Teknik — GitHub Releases)

GitHub Actions (`.github/workflows/release.yml`) tag push'unda AppImage, `.tar.gz` ve `SHA256SUMS` dosyalarını otomatik üretip yayınlar (~2 dakika, sıcak cache ile).

1. `Cargo.toml` içindeki `[workspace.package]` → `version` değerini güncelle (ör. `"3.3.1"`). Arayüzdeki sürüm etiketi (`Qt.application.version`) `CARGO_PKG_VERSION` üzerinden otomatik güncellenir.
2. İstersen `README.md` içindeki sürüm örneklerini yeni tag ile güncelle.
3. Değişiklikleri commit'leyip `main` dalına gönder:
   ```bash
   git add Cargo.toml Cargo.lock README.md
   git commit -m "chore(release): prepare v3.3.1"
   git push origin main
   ```
4. Annotated tag oluştur ve pushla (`release.yml` otomatik tetiklenir):
   ```bash
   git tag -a v3.3.1 -m "SplitGames v3.3.1"
   git push origin v3.3.1
   ```
5. Release sayfasındaki notları düzenlemek istersen GitHub web arayüzünden **Releases → Edit** veya `gh release edit v3.3.1 --notes-file ...` kullan.

### İsteğe bağlı: Immutable Releases
- **Settings → Releases → Enable release immutability** (Ekim 2025'ten beri genel kullanımda).
- Açıldığında yayınlanan release tag'leri ve asset'leri değiştirilemez/silinemez; GitHub otomatik **Sigstore attestation** (`gh release verify <tag>`) ekler.
- Dikkat: Yanlış tag atarsan silip yeniden atamazsın, yeni yama sürümü (`v3.3.2`) çıkarırsın. Açarsan `release.yml` içinde `draft: true` kullanıp taslağı kontrol ederek yayınlamak en güvenli akıştır.

### Cache bakımı
- `release.yml` cache'i yalnızca `main` dalından kaydedilir (`save-if: ${{ github.ref == 'refs/heads/main' }}`).
- GitHub Actions 7 günden uzun erişilmeyen cache'i siler; sürüm öncesi hızlandırmak istersen `gh workflow run release.yml --ref main` çalıştırabilirsin.

---

## 2. Dağıtım: AUR (`splitgames-git`)

`packaging/aur/PKGBUILD` depoda hazır. (SplitGames `gamescope`, `bubblewrap`, `fuse-overlayfs` ve `/dev/input` kullandığı için Flatpak sandbox'ıyla çakışır; **AppImage + tarball + AUR** en doğru dağıtımdır.)

1. **AUR hesabı (2026 kuralı):** `aur.archlinux.org`'dan kayıt ol. Spam önlemi nedeniyle yeni hesaplar manuel onaylanıyor — onay için **`accountsupport@archlinux.org`** adresine e-posta gönder.
2. Hesap onaylanınca SSH public key'ini AUR profiline ekle.
3. `packaging/aur/PKGBUILD` üzerinde yerel test ve doğrulama yap:
   ```bash
   cd ~/splitgames/packaging/aur
   makepkg -si
   namcap PKGBUILD
   namcap *.pkg.tar.*
   makepkg --printsrcinfo > .SRCINFO
   ```
4. AUR deposuna gönder:
   ```bash
   git clone ssh://aur@aur.archlinux.org/splitgames-git.git
   cp PKGBUILD .SRCINFO splitgames-git/
   cd splitgames-git
   git add PKGBUILD .SRCINFO
   git commit -m "Initial upload: splitgames-git"
   git push -u origin master
   ```
5. **`-git` kuralı:** Yalnızca `PKGBUILD` derleme/bağımlılık adımları değiştiğinde güncelleme pushla; her yeni commit/tag için boş `pkgver` bump'ı gönderme. (İleride derleme bekletmeyen `splitgames-bin` paketi ayrıca eklenebilir.)

---

## 3. GitHub Vitrin (5 dakika)

- **Settings → General → Social preview:** `docs/split-gui.png` gibi net bir ekran görüntüsü yükle (link paylaşılınca kart olarak görünür).
- **About** açıklaması: Tek cümlelik net özet.
- **Topics:** `rust`, `linux-gaming`, `split-screen`, `gamescope`, `wayland`, `qt6`, `cxx-qt`, `qml` (UI değişirse güncelle).

---

## 4. Topluluklarda Duyurma (2026 kurallarına dikkat!)

### En büyük çarpan: Kısa demo videosu
- 30–60 saniyelik bir ekran kaydı (tek PC'de 2 oyuncunun aynı anda BO2, Dead Island 2 veya Minecraft çalıştırması) uzun açıklamalardan çok daha etkilidir.

### Reddit
- **`r/linux_gaming`** (Kasım 2026 kuralları):
  - **Yapay zekâya yazdırılmış (LLM-generated) tanıtım gönderileri yasaktır.** Paylaşım metnini **mutlaka kendi cümlelerinle** yaz.
  - Büyük ölçüde AI destekli kod içeren projelerde **açık bildirim (AI disclosure)** (README'de mevcut) ve **en az 2 aylık geliştirme geçmişi** şartı vardır. Depo 2 ayı doldurmadan paylaşma.
  - Sadece link bırakma; açıklama ve ekran görüntüsü/video ekle.
- **`r/localmultiplayergames`:**
  - Doğrudan hedef kitle. Geliştiricisi olduğunu açıkça belirt, aynı projeyi 2 haftada birden sık paylaşma.
  - Şeffaflık için README'deki AI notundan ve gerçek donanım testlerinden dürüstçe bahset.
- **`r/cachyos`, `r/kde`, `r/SteamDeck`:**
  - Kısa, samimi bir tanıtım + ekran görüntüsü / video + AppImage indirme linki.

### Haber / blog
- **GamingOnLinux:** `contact@gamingonlinux.com` adresine kısa bir e-posta:
  - SplitGames'in ne yaptığı (tek PC'de 1–4 kişi split-screen, tek oyun kurulumu)
  - GitHub linki, AppImage ve tarball bilgisi, MIT lisansı
  - Gerçek oyun ekran görüntüleri / video
  - AI destekli geliştirme ve gerçek donanım doğrulaması hakkında kısa şeffaf not

---

## Kontrol Listesi
- [ ] `v3.3.0` (veya güncel sürüm) GitHub Release sayfası doğrulandı
- [ ] Social preview görseli ve About/Topics ayarlandı
- [ ] 30–60 sn canlı split-screen demo videosu çekildi
- [ ] AUR hesabı açılıp onaylandı ve `splitgames-git` yüklendi
- [ ] 2 aylık geliştirme geçmişi dolunca `r/linux_gaming`'de kendi cümlelerinle paylaşıldı
- [ ] `r/localmultiplayergames` / `r/cachyos` / `r/kde` paylaşımı yapıldı
- [ ] GamingOnLinux'a e-posta gönderildi
