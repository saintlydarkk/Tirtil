//! tirtil-net — iroh bağlantıları, ev ağında (LAN) cihaz bulma ve cihaz eşleştirme.
//!
//! v1 kapsamı:
//! - Relay kapalı: trafik internete çıkmaz, sadece yerel ağda doğrudan bağlantı.
//! - mDNS ile aynı ağdaki Tırtıl cihazları kendiliğinden bulunur (adlarıyla birlikte).
//! - Sadece eşleşmiş (ve engellenmemiş) cihazlardan mesaj kabul edilir. Eşleşmemiş bir cihaz
//!   yalnızca eşleştirme protokolüyle konuşabilir; o da sadece kod açıkken işe yarar.
//! - Mesajlar QUIC tek yönlü akışlarla gider; bağlantı (gelen ya da giden) açık tutulur ve
//!   iki yönde de yeniden kullanılır.
//! - Bağlantılar QUIC/TLS ile uçtan uca şifrelidir; karşı tarafın kimliği açık anahtarıdır.

pub mod dosya;
pub mod eslesme;
pub mod olcum;
pub mod yayin;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use iroh::address_lookup::UserData;
use iroh::{endpoint::presets, Endpoint, EndpointAddr, RelayMode};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use n0_future::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, Mutex};

use eslesme::{Cerceve, Oturum, ESLESME_ALPN};

/// Arayüzün iroh'u doğrudan bilmesine gerek kalmasın diye dışarı açılan tipler.
pub use dosya::{AktarimSonucu, DosyaBilgi, DosyaSonucu, Yon, DOSYA_ALPN};
pub use yayin::{yerel_ip, YAYIN_PORTU};
pub use olcum::{GecikmeSonucu, HizSonucu, HizYonu, OLCUM_ALPN};
pub use eslesme::{kod_uret, RedSebebi, EN_FAZLA_DENEME, KOD_SURESI};
pub use tirtil_files::{topla, Kaynak};
pub use iroh::{EndpointId, SecretKey};
pub use tirtil_contacts::Durum;

/// Tırtıl mesaj protokolünün kimliği. Sürüm değişirse sonundaki numara artar.
/// 2: paketler (metin + durum), sadece eşleşmiş cihazlar.
pub const ALPN: &[u8] = b"tirtil/mesaj/2";

/// Tek bir paketin izin verilen en büyük boyutu (bayt).
/// Dosyalar bu yoldan değil, ayrı aktarım hattından gider.
pub const EN_BUYUK_MESAJ: usize = 64 * 1024;

/// Bir cihaza bağlanmak için en fazla bu kadar beklenir.
const BAGLANTI_ZAMAN_ASIMI: std::time::Duration = std::time::Duration::from_secs(10);

/// mDNS'te Tırtıl cihazlarını diğer iroh uygulamalarından ayıran servis adı.
const MDNS_SERVIS_ADI: &str = "tirtil";

/// mDNS'te yayınlanan adın en uzun hali (karakter).
const EN_UZUN_AD: usize = 60;

/// Bağlantıyı "eşleşmemiş cihaz" diye kapatma kodu.
const KAPAT_ESLESMEMIS: u32 = 403;

fn simdi_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Ağda giden bir metin mesajı.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mesaj {
    pub gonderen_adi: String,
    pub metin: String,
    /// Unix zamanı (milisaniye).
    pub zaman_ms: u64,
}

impl Mesaj {
    pub fn yeni(gonderen_adi: impl Into<String>, metin: impl Into<String>) -> Self {
        Self { gonderen_adi: gonderen_adi.into(), metin: metin.into(), zaman_ms: simdi_ms() }
    }
}

/// Eşleşmiş cihazlar arasında giden paketler.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Paket {
    Metin(Mesaj),
    /// Gönderenin durumu ve adı (bağlanınca ve durum değişince gider).
    Durum { durum: Durum, ad: String },
}

/// Ağ katmanından arayüze giden olaylar.
#[derive(Debug, Clone)]
pub enum Olay {
    /// Ev ağında bir Tırtıl cihazı bulundu (ya da bilgisi güncellendi). `ad`: kendine verdiği ad.
    CihazBulundu { id: EndpointId, ad: Option<String> },
    /// Bir cihaz bir süredir görünmüyor.
    CihazKayboldu { id: EndpointId },
    /// Eşleşmiş bir cihazdan mesaj geldi.
    MesajGeldi { kimden: EndpointId, mesaj: Mesaj },
    /// Eşleşmiş bir cihaz durumunu bildirdi.
    DurumGeldi { kimden: EndpointId, durum: Durum, ad: String },
    /// Eşleşmemiş (ya da engelli) bir cihaz mesaj göndermeye çalıştı ve reddedildi.
    EslesmemisReddedildi { id: EndpointId },
    /// Eşleşme tamamlandı. `gosteren`: bu cihaz kodu gösteren taraftı.
    Eslesti { id: EndpointId, ad: String, gosteren: bool },
    /// (Kodu gösteren taraf) Biri yanlış kod denedi.
    YanlisKodDenendi { kalan: u8 },
    /// (Kodu gösteren taraf) Çok fazla yanlış deneme: kod iptal edildi.
    KodIptal,
    /// (Kodu giren taraf) Eşleşme olmadı.
    EslesmeOlmadi { hedef: EndpointId, sebep: String },
    /// Eşleşmiş bir cihaz dosya göndermek istiyor: `Dugum::aktarim_yanitla` ile yanıtlanmalı
    /// ("Benim cihazım" olanlardan gelenler sorulmadan kabul edilir, bu olay gelmez).
    AktarimTeklifi { aktarim: u64, kimden: EndpointId, dosyalar: Vec<DosyaBilgi> },
    /// Bir aktarım başladı (ya da koptuktan sonra yeniden başladı).
    AktarimBasladi { aktarim: u64, yon: Yon, karsi: EndpointId, dosyalar: Vec<DosyaBilgi> },
    /// Şimdiye kadar aktarılan toplam bayt ve üzerinde çalışılan dosya.
    AktarimIlerleme { aktarim: u64, aktarilan: u64, dosya: u32 },
    /// Bir dosya bitti (tamam / atlandı / hatalı).
    DosyaBitti { aktarim: u64, indeks: u32, sonuc: DosyaSonucu },
    /// Aktarım bitti.
    AktarimBitti { aktarim: u64, sonuc: AktarimSonucu },
    /// Bir hata oldu (arayüzde durum çubuğunda gösterilebilir).
    Hata(String),
}

struct Ic {
    endpoint: Endpoint,
    baglantilar: Mutex<HashMap<EndpointId, iroh::endpoint::Connection>>,
    /// Mesaj kabul edilen cihazlar.
    izinli: RwLock<HashSet<EndpointId>>,
    /// Eşleşme isteği bile kabul edilmeyen cihazlar.
    engelli: RwLock<HashSet<EndpointId>>,
    /// Bu cihaz kod gösteriyorsa açık oturum.
    oturum: std::sync::Mutex<Option<Oturum>>,
    ad: RwLock<String>,
    olaylar: mpsc::Sender<Olay>,
    lan_kesfi: bool,
    /// mDNS dinleme görevi (görünürlük değişince yeniden kurulur).
    mdns_gorevi: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// Dosya aktarımlarının durumu.
    aktarim: dosya::AktarimDurumu,
    /// İkinci bulma yolunun (UDP duyuru) durumu.
    yayin: yayin::YayinDurumu,
    /// Duyurulardan ve elle eklemeden öğrenilen adresler (mDNS'ten bağımsız).
    bellek: iroh::address_lookup::MemoryLookup,
    /// Ağ testlerinin karşılayan taraftaki kayıtları.
    olcum: olcum::OlcumDurumu,
    /// Düğümün çalıştığı tokio ortamı: arayüz iş parçacığından çağrılan işler de burada koşar.
    calisma: tokio::runtime::Handle,
}

/// Bu cihazın ağdaki düğümü.
#[derive(Clone)]
pub struct Dugum {
    ic: Arc<Ic>,
}

impl Dugum {
    /// Düğümü başlatır.
    ///
    /// - `gizli_anahtar`: cihazın kalıcı kimliği. `None` verilirse yeni bir tane üretilir.
    /// - `lan_kesfi`: ev ağında mDNS ile cihaz bulma açık mı.
    /// - `gorunur`: ev ağında kendini duyursun mu (Görünmez durumda kapalı).
    /// - `ad`: diğer cihazlarda görünecek ad.
    /// - `olaylar`: gelen mesajlar, bulunan cihazlar, eşleşmeler bu kanala gönderilir.
    ///
    /// Bir tokio çalışma ortamının içinden çağrılmalıdır.
    pub async fn baslat(
        gizli_anahtar: Option<SecretKey>,
        lan_kesfi: bool,
        gorunur: bool,
        ad: String,
        olaylar: mpsc::Sender<Olay>,
    ) -> Result<Self> {
        let anahtar = gizli_anahtar.unwrap_or_else(SecretKey::generate);
        let endpoint = Endpoint::builder(presets::Minimal)
            .secret_key(anahtar)
            .relay_mode(RelayMode::Disabled)
            .alpns(vec![ALPN.to_vec(), ESLESME_ALPN.to_vec(), DOSYA_ALPN.to_vec(), OLCUM_ALPN.to_vec()])
            .bind()
            .await
            .context("ağ soketi açılamadı")?;

        let dugum = Self {
            ic: Arc::new(Ic {
                endpoint,
                baglantilar: Mutex::default(),
                izinli: RwLock::default(),
                engelli: RwLock::default(),
                oturum: std::sync::Mutex::default(),
                ad: RwLock::new(String::new()),
                olaylar,
                lan_kesfi,
                mdns_gorevi: Mutex::default(),
                aktarim: dosya::AktarimDurumu::default(),
                yayin: yayin::YayinDurumu::default(),
                bellek: iroh::address_lookup::MemoryLookup::new(),
                olcum: olcum::OlcumDurumu::default(),
                calisma: tokio::runtime::Handle::current(),
            }),
        };
        dugum.yeniden_deneme_ayarla(3);
        dugum.indirme_klasoru_ayarla(std::env::temp_dir().join("tirtil-gelen"));
        dugum.ad_ayarla(&ad);
        if lan_kesfi {
            dugum.mdns_kur(gorunur).await?;
            dugum.yayin_baslat(gorunur);
        } else if let Ok(arama) = dugum.ic.endpoint.address_lookup() {
            arama.add(dugum.ic.bellek.clone());
        }
        dugum.gelenleri_dinle();
        Ok(dugum)
    }

    /// Bu cihazın kimliği (açık anahtarı).
    pub fn id(&self) -> EndpointId {
        self.ic.endpoint.id()
    }

    /// Bu cihazın gizli anahtarı — kalıcı olarak saklanması için.
    pub fn gizli_anahtar(&self) -> &SecretKey {
        self.ic.endpoint.secret_key()
    }

    /// Bu cihaza doğrudan bağlanmak için gereken adres (yerel IP:port'lar).
    pub fn yerel_adres(&self) -> EndpointAddr {
        let mut adres = EndpointAddr::new(self.ic.endpoint.id());
        for soket in self.ic.endpoint.bound_sockets() {
            adres = adres.with_ip_addr(soket);
        }
        adres
    }

    /// Diğer cihazlarda görünecek adı değiştirir (mDNS'te de yayınlanır).
    pub fn ad_ayarla(&self, ad: &str) {
        let ad: String = ad.trim().chars().take(EN_UZUN_AD).collect();
        *self.ic.ad.write().expect("kilit") = ad.clone();
        let veri: Option<UserData> = format!("ad={ad}").parse().ok();
        self.ic.endpoint.set_user_data_for_address_lookup(veri);
    }

    pub fn ad(&self) -> String {
        self.ic.ad.read().expect("kilit").clone()
    }

    /// Mesaj kabul edilecek cihazların listesini baştan kurar (program açılırken).
    pub fn izinleri_ayarla(&self, idler: impl IntoIterator<Item = EndpointId>) {
        *self.ic.izinli.write().expect("kilit") = idler.into_iter().collect();
    }

    /// Bir cihazdan mesaj kabul edilsin mi.
    pub fn izin(&self, id: EndpointId, izinli: bool) {
        let mut tablo = self.ic.izinli.write().expect("kilit");
        if izinli {
            tablo.insert(id);
        } else {
            tablo.remove(&id);
        }
    }

    pub fn izinli_mi(&self, id: &EndpointId) -> bool {
        self.ic.izinli.read().expect("kilit").contains(id)
    }

    /// Cihazı engeller (mesaj ve eşleşme isteği kabul edilmez) ya da engeli kaldırır.
    pub async fn engelle(&self, id: EndpointId, engelli: bool) {
        if engelli {
            self.ic.engelli.write().expect("kilit").insert(id);
            self.izin(id, false);
            if let Some(b) = self.ic.baglantilar.lock().await.remove(&id) {
                b.close(KAPAT_ESLESMEMIS.into(), b"engelli");
            }
        } else {
            self.ic.engelli.write().expect("kilit").remove(&id);
        }
    }

    /// Eşleşmeyi kaldırır: artık mesaj kabul edilmez, açık bağlantı kapatılır.
    pub async fn eslesmeyi_kaldir(&self, id: EndpointId) {
        self.izin(id, false);
        if let Some(b) = self.ic.baglantilar.lock().await.remove(&id) {
            b.close(KAPAT_ESLESMEMIS.into(), b"eslesme kaldirildi");
        }
    }

    /// Ev ağında kendini duyurmayı açar/kapatır (Görünmez durum). Cihaz bulma sürer.
    pub async fn gorunurluk(&self, gorunur: bool) -> Result<()> {
        self.ic.yayin.gorunur.store(gorunur, std::sync::atomic::Ordering::Relaxed);
        if self.ic.lan_kesfi {
            self.mdns_kur(gorunur).await?;
        }
        Ok(())
    }

    /// Eşleşmiş bir cihaza mesaj gönderir.
    pub async fn gonder(&self, hedef: impl Into<EndpointAddr>, mesaj: &Mesaj) -> Result<()> {
        self.gonder_paket(hedef, &Paket::Metin(mesaj.clone())).await
    }

    /// Eşleşmiş bir cihaza paket gönderir. Bağlantı varsa yeniden kullanır, kopmuşsa bir kez yeniden kurar.
    pub async fn gonder_paket(&self, hedef: impl Into<EndpointAddr>, paket: &Paket) -> Result<()> {
        let hedef = hedef.into();
        anyhow::ensure!(self.izinli_mi(&hedef.id), "bu cihazla eşleşilmemiş");
        let veri = postcard::to_stdvec(paket).context("paket kodlanamadı")?;
        anyhow::ensure!(veri.len() <= EN_BUYUK_MESAJ, "mesaj çok büyük");

        let baglanti = self.baglanti_al(hedef.clone()).await?;
        if Self::akisa_yaz(&baglanti, &veri).await.is_ok() {
            return Ok(());
        }
        // Bağlantı kopmuş olabilir: önbellekten çıkar ve bir kez daha dene.
        self.ic.baglantilar.lock().await.remove(&hedef.id);
        let baglanti = self.baglanti_al(hedef).await?;
        Self::akisa_yaz(&baglanti, &veri).await.context("karşı cihaz kabul etmedi (eşleşmeyi kaldırmış olabilir)")
    }

    /// Bu cihazı eşleşmeye açar ve gösterilecek 6 haneli kodu döndürür (2 dk geçerli).
    pub fn eslesmeye_ac(&self) -> String {
        let kod = kod_uret();
        *self.ic.oturum.lock().expect("kilit") = Some(Oturum::yeni(kod.clone()));
        kod
    }

    /// Açık eşleşme kodunu iptal eder.
    pub fn eslesmeyi_kapat(&self) {
        *self.ic.oturum.lock().expect("kilit") = None;
    }

    /// Karşı cihazda gösterilen kodu girerek eşleşir. Başarılıysa karşı tarafın adını döndürür.
    /// Sonuç ayrıca olay olarak da gönderilir (`Eslesti` ya da `EslesmeOlmadi`).
    pub async fn eslesme_baslat(&self, hedef: impl Into<EndpointAddr>, kod: &str) -> Result<String, String> {
        let hedef = hedef.into();
        let hedef_id = hedef.id;
        let sonuc = tokio::time::timeout(eslesme::KONUSMA_SURESI, self.eslesme_konus(hedef, kod)).await;
        let sonuc = match sonuc {
            Ok(Ok(ad)) => Ok(ad),
            Ok(Err(Hata::Red(r))) => Err(r.to_string()),
            Ok(Err(Hata::Ag(e))) => Err(format!("Bağlantı sorunu: {e:#}")),
            Err(_) => Err("Karşı cihaz zamanında yanıt vermedi".to_string()),
        };
        let olay = match &sonuc {
            Ok(ad) => {
                self.izin(hedef_id, true);
                Olay::Eslesti { id: hedef_id, ad: ad.clone(), gosteren: false }
            }
            Err(sebep) => Olay::EslesmeOlmadi { hedef: hedef_id, sebep: sebep.clone() },
        };
        let _ = self.ic.olaylar.send(olay).await;
        sonuc
    }

    async fn eslesme_konus(&self, hedef: EndpointAddr, kod: &str) -> Result<String, Hata> {
        let a_id = *hedef.id.as_bytes();
        let b_id = *self.id().as_bytes();
        let baglanti = tokio::time::timeout(BAGLANTI_ZAMAN_ASIMI, self.ic.endpoint.connect(hedef, ESLESME_ALPN))
            .await
            .map_err(|_| Hata::Ag(anyhow::anyhow!("cihaza ulaşılamadı")))?
            .map_err(|e| Hata::Ag(e.into()))?;
        let (mut yaz, mut oku) = baglanti.open_bi().await.map_err(|e| Hata::Ag(e.into()))?;

        let (pake, giden) = eslesme::pake_baslat(false, kod, &a_id, &b_id);
        eslesme::yaz(&mut yaz, &Cerceve::Baslat { pake: giden, ad: self.ad() }).await?;
        let gelen = match eslesme::oku(&mut oku).await? {
            Cerceve::Pake { pake } => pake,
            Cerceve::Red(r) => return Err(Hata::Red(r)),
            _ => return Err(Hata::Ag(anyhow::anyhow!("beklenmeyen yanıt"))),
        };
        let anahtar = pake.finish(&gelen).map_err(|_| Hata::Ag(anyhow::anyhow!("anahtar kurulamadı")))?;
        eslesme::yaz(&mut yaz, &Cerceve::OnayB { etiket: eslesme::etiket(&anahtar, "b") }).await?;
        let sonuc = match eslesme::oku(&mut oku).await? {
            Cerceve::Tamam { etiket, ad } => {
                if !eslesme::esit(&etiket, &eslesme::etiket(&anahtar, "a")) {
                    return Err(Hata::Ag(anyhow::anyhow!("karşı cihaz doğrulanamadı")));
                }
                Ok(ad)
            }
            Cerceve::Red(r) => Err(Hata::Red(r)),
            _ => Err(Hata::Ag(anyhow::anyhow!("beklenmeyen yanıt"))),
        };
        let _ = yaz.finish();
        baglanti.close(0u32.into(), b"tamam");
        sonuc
    }

    /// Düğümü düzgünce kapatır.
    pub async fn kapat(&self) {
        if let Some(g) = self.ic.mdns_gorevi.lock().await.take() {
            g.abort();
        }
        self.ic.endpoint.close().await;
    }

    async fn mdns_kur(&self, gorunur: bool) -> Result<()> {
        let mut gorev = self.ic.mdns_gorevi.lock().await;
        if let Some(g) = gorev.take() {
            g.abort();
        }
        let arama = self.ic.endpoint.address_lookup().context("adres arama servisi yok")?;
        arama.clear();
        arama.add(self.ic.bellek.clone());
        let mdns = MdnsAddressLookup::builder()
            .service_name(MDNS_SERVIS_ADI)
            .advertise(gorunur)
            .build(self.id())
            .context("mDNS başlatılamadı")?;
        arama.add(mdns.clone());
        let kendi_id = self.id();
        let olaylar = self.ic.olaylar.clone();
        *gorev = Some(tokio::spawn(async move {
            let mut akis = mdns.subscribe().await;
            while let Some(olay) = akis.next().await {
                let giden = match olay {
                    DiscoveryEvent::Discovered { endpoint_info, .. } => {
                        let id = endpoint_info.endpoint_id;
                        if id == kendi_id {
                            continue;
                        }
                        let ad = endpoint_info
                            .data
                            .user_data()
                            .and_then(|u| u.to_string().strip_prefix("ad=").map(str::to_string))
                            .filter(|a| !a.is_empty());
                        Olay::CihazBulundu { id, ad }
                    }
                    DiscoveryEvent::Expired { endpoint_id } => Olay::CihazKayboldu { id: endpoint_id },
                    _ => continue,
                };
                if olaylar.send(giden).await.is_err() {
                    break;
                }
            }
        }));
        Ok(())
    }

    async fn baglanti_al(&self, hedef: EndpointAddr) -> Result<iroh::endpoint::Connection> {
        // Kilit sadece tabloya bakarken tutulur; bağlanırken bırakılır.
        // Böylece ulaşılamayan bir cihaz, diğer cihazlara giden mesajları bekletmez.
        if let Some(b) = self.ic.baglantilar.lock().await.get(&hedef.id) {
            if b.close_reason().is_none() {
                return Ok(b.clone());
            }
        }
        let id = hedef.id;
        let b = tokio::time::timeout(BAGLANTI_ZAMAN_ASIMI, self.ic.endpoint.connect(hedef, ALPN))
            .await
            .context("cihaz zamanında yanıt vermedi")?
            .context("cihaza bağlanılamadı")?;
        self.ic.baglantilar.lock().await.insert(id, b.clone());
        // Karşı taraf bu bağlantı üzerinden de yazabilir: onu da dinle.
        self.paketleri_dinle(b.clone());
        Ok(b)
    }

    async fn akisa_yaz(baglanti: &iroh::endpoint::Connection, veri: &[u8]) -> Result<()> {
        let mut akis = baglanti.open_uni().await.context("akış açılamadı")?;
        akis.write_all(veri).await.context("yazılamadı")?;
        akis.finish().context("akış kapatılamadı")?;
        Ok(())
    }

    fn gelenleri_dinle(&self) {
        let dugum = self.clone();
        tokio::spawn(async move {
            while let Some(gelen) = dugum.ic.endpoint.accept().await {
                let dugum = dugum.clone();
                tokio::spawn(async move {
                    let baglanti = match gelen.await {
                        Ok(b) => b,
                        Err(e) => {
                            dugum.olay(Olay::Hata(format!("gelen bağlantı: {e}"))).await;
                            return;
                        }
                    };
                    let kimden = baglanti.remote_id();
                    if baglanti.alpn() == ESLESME_ALPN {
                        dugum.eslesme_karsila(baglanti).await;
                        return;
                    }
                    if baglanti.alpn() == DOSYA_ALPN {
                        dugum.dosya_karsila(baglanti).await;
                        return;
                    }
                    if baglanti.alpn() == OLCUM_ALPN {
                        dugum.olcum_karsila(baglanti).await;
                        return;
                    }
                    if !dugum.izinli_mi(&kimden) {
                        baglanti.close(KAPAT_ESLESMEMIS.into(), b"eslesmemis");
                        dugum.olay(Olay::EslesmemisReddedildi { id: kimden }).await;
                        return;
                    }
                    // Gelen bağlantıyı da önbelleğe al: cevaplar aynı yoldan gitsin.
                    dugum.ic.baglantilar.lock().await.insert(kimden, baglanti.clone());
                    dugum.paketleri_dinle(baglanti);
                });
            }
        });
    }

    /// Bir bağlantı üzerinden gelen her akış bir pakettir.
    fn paketleri_dinle(&self, baglanti: iroh::endpoint::Connection) {
        let dugum = self.clone();
        tokio::spawn(async move {
            let kimden = baglanti.remote_id();
            while let Ok(mut akis) = baglanti.accept_uni().await {
                // Eşleşme bu arada kaldırıldıysa artık kabul etme.
                if !dugum.izinli_mi(&kimden) {
                    baglanti.close(KAPAT_ESLESMEMIS.into(), b"eslesmemis");
                    dugum.olay(Olay::EslesmemisReddedildi { id: kimden }).await;
                    return;
                }
                let veri = match akis.read_to_end(EN_BUYUK_MESAJ).await {
                    Ok(v) => v,
                    Err(e) => {
                        dugum.olay(Olay::Hata(format!("okuma: {e}"))).await;
                        continue;
                    }
                };
                let olay = match postcard::from_bytes::<Paket>(&veri) {
                    Ok(Paket::Metin(mesaj)) => Olay::MesajGeldi { kimden, mesaj },
                    Ok(Paket::Durum { durum, ad }) => Olay::DurumGeldi { kimden, durum, ad },
                    Err(e) => Olay::Hata(format!("bozuk paket: {e}")),
                };
                if dugum.ic.olaylar.send(olay).await.is_err() {
                    return;
                }
            }
        });
    }

    /// Kodu gösteren taraf: gelen eşleşme isteğini karşılar.
    async fn eslesme_karsila(&self, baglanti: iroh::endpoint::Connection) {
        let kimden = baglanti.remote_id();
        let is = async {
            let (mut yaz, mut oku) = baglanti.accept_bi().await?;
            let (gelen, karsi_ad) = match eslesme::oku(&mut oku).await? {
                Cerceve::Baslat { pake, ad } => (pake, ad),
                _ => anyhow::bail!("beklenmeyen çerçeve"),
            };
            if self.ic.engelli.read().expect("kilit").contains(&kimden) {
                eslesme::yaz(&mut yaz, &Cerceve::Red(RedSebebi::Engelli)).await?;
                kapanisi_bekle(&mut yaz, &baglanti).await;
                return Ok(None);
            }
            let kod = {
                let oturum = self.ic.oturum.lock().expect("kilit");
                match oturum.as_ref() {
                    Some(o) if o.gecerli() => Some(o.kod.clone()),
                    _ => None,
                }
            };
            let Some(kod) = kod else {
                eslesme::yaz(&mut yaz, &Cerceve::Red(RedSebebi::KodAcikDegil)).await?;
                kapanisi_bekle(&mut yaz, &baglanti).await;
                return Ok(None);
            };
            let (pake, giden) = eslesme::pake_baslat(true, &kod, self.id().as_bytes(), kimden.as_bytes());
            eslesme::yaz(&mut yaz, &Cerceve::Pake { pake: giden }).await?;
            let etiket_b = match eslesme::oku(&mut oku).await? {
                Cerceve::OnayB { etiket } => etiket,
                _ => anyhow::bail!("beklenmeyen çerçeve"),
            };
            let anahtar = pake.finish(&gelen).ok();
            let dogru = anahtar.as_ref().is_some_and(|k| eslesme::esit(&etiket_b, &eslesme::etiket(k, "b")));
            if !dogru {
                let red = {
                    let mut oturum = self.ic.oturum.lock().expect("kilit");
                    match oturum.as_mut() {
                        Some(o) if o.kod == kod => {
                            o.yanlis += 1;
                            let kalan = EN_FAZLA_DENEME.saturating_sub(o.yanlis);
                            if kalan == 0 {
                                *oturum = None;
                                RedSebebi::KodIptal
                            } else {
                                RedSebebi::YanlisKod { kalan }
                            }
                        }
                        _ => RedSebebi::KodAcikDegil,
                    }
                };
                eslesme::yaz(&mut yaz, &Cerceve::Red(red.clone())).await?;
                kapanisi_bekle(&mut yaz, &baglanti).await;
                let olay = match red {
                    RedSebebi::KodIptal => Some(Olay::KodIptal),
                    RedSebebi::YanlisKod { kalan } => Some(Olay::YanlisKodDenendi { kalan }),
                    _ => None,
                };
                if let Some(o) = olay {
                    self.olay(o).await;
                }
                return Ok(None);
            }
            let anahtar = anahtar.expect("doğruysa anahtar var");
            // Kod tek kullanımlık: başarıdan sonra kapanır.
            *self.ic.oturum.lock().expect("kilit") = None;
            self.izin(kimden, true);
            eslesme::yaz(&mut yaz, &Cerceve::Tamam { etiket: eslesme::etiket(&anahtar, "a"), ad: self.ad() }).await?;
            kapanisi_bekle(&mut yaz, &baglanti).await;
            Ok(Some(karsi_ad))
        };
        match tokio::time::timeout(eslesme::KONUSMA_SURESI, is).await {
            Ok(Ok(Some(ad))) => {
                let ad: String = ad.trim().chars().take(EN_UZUN_AD).collect();
                self.olay(Olay::Eslesti { id: kimden, ad, gosteren: true }).await;
            }
            Ok(Ok(None)) => {}
            Ok(Err(e)) => self.olay(Olay::Hata(format!("eşleşme: {e:#}"))).await,
            Err(_) => self.olay(Olay::Hata("eşleşme zaman aşımına uğradı".into())).await,
        }
    }

    async fn olay(&self, o: Olay) {
        let _ = self.ic.olaylar.send(o).await;
    }
}

#[cfg(test)]
pub(crate) mod testler_ortak {
    use super::*;
    use std::time::Duration;

    pub fn adres(d: &Dugum) -> EndpointAddr {
        let mut adres = EndpointAddr::new(d.id());
        for s in d.ic.endpoint.bound_sockets() {
            if s.is_ipv4() {
                adres = adres.with_ip_addr(std::net::SocketAddr::new(std::net::Ipv4Addr::LOCALHOST.into(), s.port()));
            }
        }
        adres
    }

    /// Birbirini tanıyan (izinli) iki düğüm; adresleri birbirine öğretilmiş.
    pub async fn eslesmis_cift() -> (Dugum, Dugum, mpsc::Receiver<Olay>, mpsc::Receiver<Olay>) {
        let (tx_a, rx_a) = mpsc::channel(1024);
        let (tx_b, rx_b) = mpsc::channel(1024);
        let a = Dugum::baslat(None, false, true, "A".into(), tx_a).await.unwrap();
        let b = Dugum::baslat(None, false, true, "B".into(), tx_b).await.unwrap();
        a.izin(b.id(), true);
        b.izin(a.id(), true);
        // Adresleri öğret: bir mesaj gidip gelsin.
        a.gonder(adres(&b), &Mesaj::yeni("A", "selam")).await.unwrap();
        b.gonder(adres(&a), &Mesaj::yeni("B", "selam")).await.unwrap();
        (a, b, rx_a, rx_b)
    }

    pub async fn olay_bekle(rx: &mut mpsc::Receiver<Olay>, kosul: impl Fn(&Olay) -> bool) -> Olay {
        loop {
            let olay = tokio::time::timeout(Duration::from_secs(30), rx.recv())
                .await
                .expect("zaman aşımı")
                .expect("kanal kapandı");
            if kosul(&olay) {
                return olay;
            }
        }
    }
}

/// Son çerçeveyi gönderdikten sonra karşı taraf okuyup bağlantıyı kapatana kadar bekler
/// (en fazla 3 sn). Hemen kapatırsak son çerçeve karşıya ulaşmadan kaybolabilir.
async fn kapanisi_bekle(yaz: &mut iroh::endpoint::SendStream, baglanti: &iroh::endpoint::Connection) {
    let _ = yaz.finish();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(3), baglanti.closed()).await;
}

/// Eşleştirme konuşmasındaki hata türleri.
enum Hata {
    Red(RedSebebi),
    Ag(anyhow::Error),
}

impl From<anyhow::Error> for Hata {
    fn from(e: anyhow::Error) -> Self {
        Hata::Ag(e)
    }
}

#[cfg(test)]
mod testler {
    use super::*;
    use std::net::{Ipv4Addr, SocketAddr};
    use std::time::Duration;

    /// Testte 0.0.0.0'a bağlı soketleri 127.0.0.1 adresine çevirir.
    fn yerel_test_adresi(d: &Dugum) -> EndpointAddr {
        let mut adres = EndpointAddr::new(d.id());
        for s in d.ic.endpoint.bound_sockets() {
            if s.is_ipv4() {
                adres = adres.with_ip_addr(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), s.port()));
            }
        }
        adres
    }

    async fn mesaj_bekle(rx: &mut mpsc::Receiver<Olay>) -> (EndpointId, Mesaj) {
        loop {
            let olay = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .expect("zaman aşımı")
                .expect("kanal kapandı");
            if let Olay::MesajGeldi { kimden, mesaj } = olay {
                return (kimden, mesaj);
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn iki_cihaz_arasinda_mesaj_gider() {
        let (tx_a, _rx_a) = mpsc::channel(16);
        let (tx_b, mut rx_b) = mpsc::channel(16);
        let a = Dugum::baslat(None, false, true, "A".into(), tx_a).await.unwrap();
        let b = Dugum::baslat(None, false, true, "B".into(), tx_b).await.unwrap();
        a.izin(b.id(), true);
        b.izin(a.id(), true);

        let hedef = yerel_test_adresi(&b);
        a.gonder(hedef.clone(), &Mesaj::yeni("A", "merhaba")).await.unwrap();
        let (kimden, m) = mesaj_bekle(&mut rx_b).await;
        assert_eq!(kimden, a.id());
        assert_eq!(m.metin, "merhaba");
        assert_eq!(m.gonderen_adi, "A");

        // İkinci mesaj aynı bağlantıyı kullanır.
        a.gonder(hedef, &Mesaj::yeni("A", "ikinci")).await.unwrap();
        let (_, m2) = mesaj_bekle(&mut rx_b).await;
        assert_eq!(m2.metin, "ikinci");

        a.kapat().await;
        b.kapat().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cok_buyuk_mesaj_reddedilir() {
        let (tx, _rx) = mpsc::channel(4);
        let a = Dugum::baslat(None, false, true, "A".into(), tx).await.unwrap();
        a.izin(a.id(), true);
        let buyuk = Mesaj::yeni("A", "x".repeat(EN_BUYUK_MESAJ + 1));
        assert!(a.gonder(EndpointAddr::new(a.id()), &buyuk).await.is_err());
        a.kapat().await;
    }

    #[test]
    fn paket_kodlama_gidis_donus() {
        let p = Paket::Metin(Mesaj::yeni("Faruk", "Türkçe karakterler: ğüşıöç"));
        let v = postcard::to_stdvec(&p).unwrap();
        assert_eq!(postcard::from_bytes::<Paket>(&v).unwrap(), p);
        let d = Paket::Durum { durum: Durum::Mesgul, ad: "PC".into() };
        let v = postcard::to_stdvec(&d).unwrap();
        assert_eq!(postcard::from_bytes::<Paket>(&v).unwrap(), d);
    }

    async fn olay_bekle(rx: &mut mpsc::Receiver<Olay>, kosul: impl Fn(&Olay) -> bool) -> Olay {
        loop {
            let olay = tokio::time::timeout(Duration::from_secs(10), rx.recv())
                .await
                .expect("zaman aşımı")
                .expect("kanal kapandı");
            if kosul(&olay) {
                return olay;
            }
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn eslesmemis_cihazin_mesaji_reddedilir() {
        let (tx_a, _rx_a) = mpsc::channel(16);
        let (tx_b, mut rx_b) = mpsc::channel(16);
        let a = Dugum::baslat(None, false, true, "A".into(), tx_a).await.unwrap();
        let b = Dugum::baslat(None, false, true, "B".into(), tx_b).await.unwrap();
        // A, B'yi izinli sanıyor ama B, A'yı tanımıyor.
        a.izin(b.id(), true);
        let sonuc = a.gonder(yerel_test_adresi(&b), &Mesaj::yeni("A", "selam")).await;
        let olay = olay_bekle(&mut rx_b, |o| {
            matches!(o, Olay::EslesmemisReddedildi { .. } | Olay::MesajGeldi { .. })
        })
        .await;
        assert!(matches!(olay, Olay::EslesmemisReddedildi { id } if id == a.id()), "{olay:?}");
        // Gönderen taraf da hata görür ya da en azından mesaj teslim edilmez.
        let _ = sonuc;
        // İzinli olmayan cihaza gönderim baştan reddedilir.
        assert!(b.gonder(yerel_test_adresi(&a), &Mesaj::yeni("B", "x")).await.is_err());
        a.kapat().await;
        b.kapat().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn dogru_kodla_eslesir_sonra_mesajlasir() {
        let (tx_a, mut rx_a) = mpsc::channel(32);
        let (tx_b, mut rx_b) = mpsc::channel(32);
        let a = Dugum::baslat(None, false, true, "Masaüstü".into(), tx_a).await.unwrap();
        let b = Dugum::baslat(None, false, true, "Dizüstü".into(), tx_b).await.unwrap();
        let kod = a.eslesmeye_ac();
        let ad = b.eslesme_baslat(yerel_test_adresi(&a), &kod).await.unwrap();
        assert_eq!(ad, "Masaüstü");
        let olay = olay_bekle(&mut rx_a, |o| matches!(o, Olay::Eslesti { .. })).await;
        assert!(matches!(olay, Olay::Eslesti { id, ref ad, gosteren: true } if id == b.id() && ad == "Dizüstü"));
        assert!(a.izinli_mi(&b.id()) && b.izinli_mi(&a.id()));
        // Kod tek kullanımlık.
        assert!(b.eslesme_baslat(yerel_test_adresi(&a), &kod).await.is_err());

        b.gonder(yerel_test_adresi(&a), &Mesaj::yeni("Dizüstü", "eşleştik")).await.unwrap();
        let olay = olay_bekle(&mut rx_a, |o| matches!(o, Olay::MesajGeldi { .. })).await;
        assert!(matches!(olay, Olay::MesajGeldi { ref mesaj, .. } if mesaj.metin == "eşleştik"));
        // A, B'nin açtığı bağlantıdan cevap verebilir.
        a.gonder(yerel_test_adresi(&b), &Mesaj::yeni("Masaüstü", "cevap")).await.unwrap();
        let olay = olay_bekle(&mut rx_b, |o| matches!(o, Olay::MesajGeldi { .. })).await;
        assert!(matches!(olay, Olay::MesajGeldi { ref mesaj, .. } if mesaj.metin == "cevap"));
        a.kapat().await;
        b.kapat().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn uc_yanlis_kod_kodu_iptal_eder() {
        let (tx_a, mut rx_a) = mpsc::channel(32);
        let (tx_b, _rx_b) = mpsc::channel(32);
        let a = Dugum::baslat(None, false, true, "A".into(), tx_a).await.unwrap();
        let b = Dugum::baslat(None, false, true, "B".into(), tx_b).await.unwrap();
        let kod = a.eslesmeye_ac();
        let yanlis = if kod == "000000" { "000001" } else { "000000" };
        let hedef = yerel_test_adresi(&a);
        let e1 = b.eslesme_baslat(hedef.clone(), yanlis).await.unwrap_err();
        assert!(e1.contains("2 deneme"), "{e1}");
        let e2 = b.eslesme_baslat(hedef.clone(), yanlis).await.unwrap_err();
        assert!(e2.contains("1 deneme"), "{e2}");
        let e3 = b.eslesme_baslat(hedef.clone(), yanlis).await.unwrap_err();
        assert!(e3.contains("iptal"), "{e3}");
        olay_bekle(&mut rx_a, |o| matches!(o, Olay::KodIptal)).await;
        // Artık doğru kod da işe yaramaz.
        let e4 = b.eslesme_baslat(hedef, &kod).await.unwrap_err();
        assert!(e4.contains("açık bir eşleştirme kodu yok"), "{e4}");
        assert!(!a.izinli_mi(&b.id()));
        a.kapat().await;
        b.kapat().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn kod_acik_degilken_eslesilemez_ve_engelli_reddedilir() {
        let (tx_a, _rx_a) = mpsc::channel(32);
        let (tx_b, _rx_b) = mpsc::channel(32);
        let a = Dugum::baslat(None, false, true, "A".into(), tx_a).await.unwrap();
        let b = Dugum::baslat(None, false, true, "B".into(), tx_b).await.unwrap();
        let e = b.eslesme_baslat(yerel_test_adresi(&a), "123456").await.unwrap_err();
        assert!(e.contains("açık bir eşleştirme kodu yok"), "{e}");
        let kod = a.eslesmeye_ac();
        a.engelle(b.id(), true).await;
        let e = b.eslesme_baslat(yerel_test_adresi(&a), &kod).await.unwrap_err();
        assert!(e.contains("eşleşilemiyor"), "{e}");
        a.kapat().await;
        b.kapat().await;
    }
}
