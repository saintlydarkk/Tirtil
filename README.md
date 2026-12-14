# Tırtıl

Şifreli mesajlaşma, TeraCopy tarzı dosya aktarımı ve (sonraki sürümlerde) sesli/görüntülü iletişim.
Windows · Mac · Linux · SteamOS · Android. Arayüz 1990–2000 tarzı, tema destekli.

## Sürüm planı
| Sürüm | İçerik |
|---|---|
| v1   | LAN'da mesaj, TeraCopy tarzı aktarım, temalar, arkadaşlar, durumlar, ağ paneli, geliştirici ayarları |
| v1.5 | 1'e 1 sesli görüşme (Opus + WebRTC AEC3 + DeepFilterNet3 / Android'de RNNoise) |
| v2   | İnternet (Oracle relay, yedek VENTUNO Q, hafif mod Pi Zero WH) |
| v3   | Grup sesli görüşme |
| v4   | Webcam, donanım taraması, codec seçimi (AV1 / H.264 / VP9) |
| v5   | Ekran paylaşımı |

## Klasör yapısı
```
Tirtil/
├─ Cargo.toml            workspace
├─ ayarlar.ornek.toml    örnek ayar dosyası (kopyalayıp ayarlar.toml yap)
├─ temalar/              tema dosyaları (TOML)
└─ crates/
   ├─ tirtil-core        kimlik, profil, cihaz zinciri
   ├─ tirtil-contacts    arkadaşlar, engelleme, durumlar
   ├─ tirtil-net         iroh, LAN keşfi, relay listesi
   ├─ tirtil-netinfo     ağ paneli ölçümleri
   ├─ tirtil-files       aktarım kuyruğu
   ├─ tirtil-store       şifreli veritabanı
   ├─ tirtil-settings    katmanlı ayarlar
   ├─ tirtil-crypto      (v2+)
   ├─ tirtil-voice       (v1.5)
   ├─ tirtil-ui          Slint arayüzü — çalıştırılabilir program
   └─ tirtil-relay       sunucu (v2)
```

## Ayarlar nasıl çalışır
1. **Varsayılanlar** koddadır.
2. **`ayarlar.toml`** varsayılanların üstüne yazar — elle düzenleyebilirsin.
3. **Geliştirici ayarları** (`[gelistirici]` bölümü) en üsttedir; uygulamada sürüm numarasına 7 kez tıklayınca açılır.

Bozulan bir ayar uygulamayı çökertmez: hatalı satır uyarı verir ve varsayılan kullanılır.
Şifreleme ve kimlik doğrulama hiçbir ayarla kapatılamaz.

## Kurulum
[Releases](https://github.com/saintlydarkk/Tirtil/releases) sayfasından işletim sistemine uygun dosyayı indir:

| Sistem | Dosya | Not |
|---|---|---|
| Windows | `Tirtil-Windows-x64-Kurulum.exe` | SmartScreen uyarısında **Ek bilgi → Yine de çalıştır** |
| Mac (Apple Silicon) | `Tirtil-Mac-AppleSilicon.dmg` | Tırtıl'ı Uygulamalar'a sürükle; ilk açılışta **sağ tık → Aç** |
| Linux / Steam Deck | `Tirtil-Linux-x64.tar.gz` | Aç, içindeki `tirtil` dosyasını çalıştır |

İlk açılışta ev ağı izni istenir; izin vermezsen cihazlar birbirini göremez.

Ayarlar ve cihaz kimliği şu klasörde durur:
Windows `%APPDATA%\Tirtil` · Mac `~/Library/Application Support/Tirtil` · Linux `~/.local/share/Tirtil`

## Kaynaktan derleme
```
cp ayarlar.ornek.toml ayarlar.toml   # bulunulan klasörde ayarlar.toml varsa o kullanılır
cargo run -p tirtil-ui
```
Ağdaki bir Tırtıl'a test mesajı (önce o cihazda *Arkadaşlar ve cihazlar → Yeni cihaz eşleştir → Kodu göster*):
`cargo run -p tirtil-net --example test_mesaji -- 482917 "Merhaba"`

Eşleşmiş kişiler `kisiler.toml` dosyasında durur (ayar dosyasıyla aynı klasörde).

## Yeni sürüm yayınlamak
GitHub'da **Releases → Draft a new release** → yeni etiket (ör. `v0.1.1`) → **Publish release**.
GitHub Actions üç kurulum dosyasını üretip o sürümün sayfasına ekler (15–25 dk).
