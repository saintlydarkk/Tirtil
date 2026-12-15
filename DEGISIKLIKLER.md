# Tırtıl — Değişiklikler

Her sürümde ne yapıldığı ve ne olduğu burada yazar. En yenisi en üstte.
Geliştirme dalı: `kup-yeni`. Eski tasarım `tasarim-v0.2` dalında olduğu gibi duruyor.
Bu ara sürümler derlenip yayınlanmadı; yalnızca kaynak kodu olarak GitHub'da.

## 0.3.0-a14 — Bildirimler (1. adım)
- Tırtıl arka plandayken (başka pencere öndeyken, küçültülmüşken) ekranın köşesinde Tırtıl temasında bildirim çıkar: siyah ızgaralı zemin, renkli kare taş, noktalı tür başlığı (MESAJ yeşil, DOSYA turuncu, AKTARIM camgöbeği).
- Bildirim gelen durumlar: yeni mesaj, dosya gönderme isteği, gelen dosyaların bitmesi. En fazla 3 bildirim üst üste; tıklayınca Tırtıl öne gelir; × ile kapanır.
- Ayarlar → BİLDİRİMLER: aç/kapa, mesaj, dosya, mesajı bildirimde göster, bildirim sesi, köşe (sağ alt / sağ üst / sol alt / sol üst), ekranda kalma süresi.
- Ses ve görüntülü arama bildirimleri o özelliklerle birlikte gelecek.
- Sıradaki: program kapansa da arka planda çalışma (tepsi simgesi), bilgisayar açılınca başlama.

## 0.3.0-a13 — Linux / SteamOS'ta cihaz bulma
- Ev ağı duyurusu artık genel yayının (255.255.255.255) yanında ağın kendi yayın adresine de (ör. 192.168.1.255) gönderiliyor; bazı Linux / SteamOS ağlarında genel yayın dışarı çıkmıyor.
- Duyuru gönderilemezse hata günlüğe yazılıyor; bulunan her cihaz ve cihazın kendi ev ağı adresi de günlükte.
- "Cihaz bulunamadı" penceresine Linux / SteamOS ipucu eklendi.

## 0.3.0-a12 — Açılış görüntüsü için ikinci düzeltme
- Küp artık iki doku arasında sırayla çiziliyor: arayüz her karede gerçekten yeni bir doku görüyor. Aynı doku verilince bazı sistemlerde (Windows/DirectX) değiştiği anlaşılmıyor, açılış siyah kalıyordu.
- Ekran kartı yolu (Vulkan, yazılım sürücüsüyle) burada ilk kez denendi: açılış baştan sona görüntülü oynuyor, fareyle bölümler açılıyor.

## 0.3.0-a11 — İki hata düzeltmesi
- **Açılışta görüntü gelmemesi (yalnızca ses):** Ekran kartı yolunda küp dokusu her karede aynı nesne olduğu için arayüz değiştiğini anlamıyor ve pencereyi yeniden çizmiyordu; görüntü ancak "TIRTIL" yazısı belirince (başka bir şey değişince) geliyordu. Artık her karede pencere açıkça yeniden çizdiriliyor.
- **Fareyle tıklayınca bölümlerin boş açılması:** Fareyle seçenek tıklanınca bölüm açılıyor ama bölümün kendi denetçisi (Ayarlar, Dosya gönder, Ağ…) kurulmuyordu; gamepad ve klavye doğru yoldan gittiği için onlarla çalışıyordu. Fare tıklaması ve farenin ileri tuşu artık aynı yoldan gidiyor.

## 0.3.0-a10 — Teşhis
- Program her açılışta veri klasörüne `tirtil-gunluk.txt` yazar (Windows: `%APPDATA%\Tirtil\tirtil-gunluk.txt`): sürüm, çizim yolu (ekran kartı / uyumlu), küp çizicisinin kurulması, ilk karenin ekrana verilmesi, açılan bölümler, hatalar.
- `TIRTIL_UYUMLU=1` ile ekran kartı yolu atlanıp uyumlu modda açılır (sorunun ekran kartı yolunda olup olmadığını anlamak için).
- Küp dokusu arayüze verilemezse artık sessizce geçilmiyor, günlüğe hata yazılıyor.

## 0.3.0-a9 — Kare taşlar ve dağılan küp
- Bütün listelerde (Ağ, Dosyalar, Arkadaşlar ve cihazlar) seçili satır kutu yerine soldan sönen LED parıltısıyla belli olur; kenarlıklar kalktı.
- Eylem listelerinde "▶" yerine kare taşlar: seçili ■, diğerleri □.
- Cihaz kartlarının koyu kutu zemini kaldırıldı, ızgaralı zeminin üstünde duruyorlar.
- Bir bölüme girerken küp 36 minik küpe ayrılıp ekrana yayılır ve söner; bölümden çıkarken minik küpler geri toplanıp küpü kurar (0,75 sn).
- Not: dağılma burada yalnızca testlerle doğrulandı, ekran kartında görülmedi.

## 0.3.0-a8 — Gamepad
- Xbox (Series dahil, kablosuz adaptörle de), PlayStation (DualSense / DualShock), Nintendo Switch Pro ve diğer kumandalar.
- Yön tuşları ve sol çubukla gezinme (basılı tutunca tekrar eder); onay ve geri tuşları programın her yerinde çalışır. Start = onay, Select/Back = geri.
- Takılan kumanda otomatik tanınır; ekrandaki tuş simgeleri ona göre değişir: Xbox A/B (yeşil/kırmızı), PlayStation ✕/○, Nintendo A/B.
- Nintendo kumandada onay/geri yerleri doğru eşlenir (A sağda onay, B altta geri).
- Ayarlar → GAMEPAD: aç/kapa, tür (Otomatik / Xbox / PlayStation / Nintendo), analog ölü bölge; bağlı kumandanın adı ayrıntıda görünür.
- Linux derlemesi için `libudev-dev` gerekir (GitHub iş akışına eklendi).
- Not: titreşim henüz yok.

## 0.3.0-a7 — Ayarlarda büyük noktalı değer
- Seçili ayarın değeri, GameCube seçenek ekranındaki "◀ STEREO ▶" gibi büyük noktalı (LED) yazıyla gösterilir; oklara fareyle tıklanabilir.
- Seçili satır kutuyla değil, soldan sönen yeşil bir parıltı ve küçük bir kare taşla belli olur.
- Noktalı yazı tipine `%` ve `+` eklendi.
- Noktalı yazı artık her yerde kullanılabilen ortak bir parça (`NoktaYazi`).

## 0.3.0-a6 — Ayarlar genişledi (yazı tipi, sesler)
- Görünüm → Yazı tipi: Trebuchet MS, Segoe UI, Verdana, Tahoma, Arial, Georgia, Consolas, Comic Sans.
- Açılış → Açılış müziği dosyası: Tırtıl müziği yerine kendi `.wav` dosyan (en fazla 30 sn).
- Menü sesleri: aç/kapa, ses düzeyi, ses paketi (Cam / Yumuşak / Retro).
- Küp dönüşü, menüye giriş, geri dönüş, geçersiz tuş için ayrı ayrı özel `.wav` sesi (◀ ile pakete dönülür).
- Bütün bu ayarlar anında uygulanır; ayar dosyasına ve `ayarlar.ornek.toml`'a eklendi.

## 0.3.0-a5 — Kare kare bölüm ekranları (ilk adım)
- Bölümlerde mor paneller, kenarlıklar ve çerçeveler kaldırıldı; içerik siyah ızgaralı zeminde.
- Bölüm başlıkları noktalı LED yazıyla; her bölümün kendi rengi (Sohbetler yeşil, Dosyalar turuncu, Ağ camgöbeği, Ayarlar sarı-yeşil).
- Türkçe 5×7 noktalı yazı tipi (Ç Ğ İ Ö Ş Ü ve rakamlar dahil).

## 0.3.0-a4 — Fare her yerde, küp ortalanır
- Açılış, ekran kartının ekrana gerçekten bastığı karelerle başlar (ses var görüntü yok sorunu için).
- Bir menüden çıkınca küp tam ortadaki duruşuna döner.
- Küpün içindeki seçeneklere ("Dosya gönder", "Aktarım geçmişi"…) tıklanabilir.
- Ekrandaki A / B simgelerine tıklamak o tuşa basmak demek (bölüm içi pencereler dahil).
- Farenin yan tuşları her yerde: geri tuşu bir adım geri, ileri tuşu en son çıkılan yere yeniden girer.

## 0.3.0-a3 — Açılış animasyonu düzeltmeleri
- Açılış, kareler akıcı akınca başlar; beklerken ekran siyah kalır (menü küpü önceden görünmez).
- İlk 0,7 sn'de kazara tıklama/tuş açılışı geçmez.
- Takılmada (müzik kapalıyken) animasyon atlamaz, kaldığı yerden sürer.
- "TIRTIL" yazısı sönünce menü yazıları belirir; açılış olayları günlüğe yazılır.

## 0.3.0-a2 — Yeni küp
- Küp baştan: tek parça, kapalı (kenar boşluğu yok); her yüzde pahlı kalın cam çerçeve ve gömük panel.
- Işık matcap yöntemiyle (gcintro incelemesinden öğrenilen teknik, kendi ortam tasarımımızla).
- Menü yazıları küpün yüzeyine basılı, küple birlikte döner; sol/sağ yazılar dikey.
- Ana menü siyah zemin, küp tam ortada ve hafifçe süzülür.
- Özgün menü sesleri (dönüş, giriş, geri, geçersiz).
- Fareyle sürükle (eğ / gir) ve yazıya tıkla (git).
- Aynı yöne ikinci kez basmak o menüye girer.
- Yazı tipi: Inter Bold (SIL Open Font License, `crates/tirtil-kup/yazi/`).

## 0.3.0-a1 — Başlangıç
- Eski tasarım `tasarim-v0.2` dalına alındı; yeni çalışma `kup-yeni` dalında.

## Sıradakiler
- Kare kare tasarımın devamı: sohbet ekranı, noktalı değerlerin diğer bölümlere yayılması.
- Minyatür teması (GameCube + 3D Dot Game Heroes), tıklamada küplerin kabarıp zıplaması.
- İp ve mini mod (nefes alan küçük küp, sağ tık menüsü).
- Açılışın video olarak kaydedilip oynatılması seçeneği.
