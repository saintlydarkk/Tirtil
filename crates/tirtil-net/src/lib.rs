//! tirtil-net — iroh bağlantıları ve ev ağında (LAN) cihaz bulma.
//!
//! v1 kapsamı:
//! - Relay kapalı: trafik internete çıkmaz, sadece yerel ağda doğrudan bağlantı.
//! - mDNS ile aynı ağdaki Tırtıl cihazları kendiliğinden bulunur.
//! - Mesajlar QUIC tek yönlü akışlarla (uni stream) gider; bağlantı açık tutulur ve
//!   yeniden kullanılır, böylece ikinci mesajdan itibaren gecikme çok düşüktür.
//! - Bağlantılar QUIC/TLS ile uçtan uca şifrelidir; karşı tarafın kimliği açık anahtarıdır.
//!
//! Not: Eşleştirme (sadece onaylı cihazlardan mesaj kabul etme) bir sonraki adımda eklenecek.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use iroh::{endpoint::presets, Endpoint, EndpointAddr, RelayMode};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use n0_future::StreamExt;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, Mutex};

/// Arayüzün iroh'u doğrudan bilmesine gerek kalmasın diye dışarı açılan tipler.
pub use iroh::{EndpointId, SecretKey};

/// Tırtıl mesaj protokolünün kimliği. Sürüm değişirse sonundaki numara artar.
pub const ALPN: &[u8] = b"tirtil/mesaj/1";

/// Tek bir metin mesajının izin verilen en büyük boyutu (bayt).
/// Dosyalar bu yoldan değil, ayrı aktarım hattından gider.
pub const EN_BUYUK_MESAJ: usize = 64 * 1024;

/// Bir cihaza bağlanmak için en fazla bu kadar beklenir.
const BAGLANTI_ZAMAN_ASIMI: std::time::Duration = std::time::Duration::from_secs(10);

/// mDNS'te Tırtıl cihazlarını diğer iroh uygulamalarından ayıran servis adı.
const MDNS_SERVIS_ADI: &str = "tirtil";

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
        let zaman_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        Self { gonderen_adi: gonderen_adi.into(), metin: metin.into(), zaman_ms }
    }
}

/// Ağ katmanından arayüze giden olaylar.
#[derive(Debug, Clone)]
pub enum Olay {
    /// Ev ağında bir Tırtıl cihazı bulundu (ya da bilgisi güncellendi).
    CihazBulundu { id: EndpointId },
    /// Bir cihaz bir süredir görünmüyor.
    CihazKayboldu { id: EndpointId },
    /// Bir mesaj geldi.
    MesajGeldi { kimden: EndpointId, mesaj: Mesaj },
    /// Bir hata oldu (arayüzde durum çubuğunda gösterilebilir).
    Hata(String),
}

/// Bu cihazın ağdaki düğümü.
#[derive(Clone)]
pub struct Dugum {
    endpoint: Endpoint,
    baglantilar: Arc<Mutex<HashMap<EndpointId, iroh::endpoint::Connection>>>,
}

impl Dugum {
    /// Düğümü başlatır.
    ///
    /// - `gizli_anahtar`: cihazın kalıcı kimliği. `None` verilirse yeni bir tane üretilir.
    /// - `lan_kesfi`: ev ağında mDNS ile cihaz bulma açık mı.
    /// - `olaylar`: gelen mesajlar ve bulunan cihazlar bu kanala gönderilir.
    ///
    /// Bir tokio çalışma ortamının içinden çağrılmalıdır.
    pub async fn baslat(
        gizli_anahtar: Option<SecretKey>,
        lan_kesfi: bool,
        olaylar: mpsc::Sender<Olay>,
    ) -> Result<Self> {
        let anahtar = gizli_anahtar.unwrap_or_else(SecretKey::generate);
        let endpoint = Endpoint::builder(presets::Minimal)
            .secret_key(anahtar)
            .relay_mode(RelayMode::Disabled)
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .context("ağ soketi açılamadı")?;

        if lan_kesfi {
            let mdns = MdnsAddressLookup::builder()
                .service_name(MDNS_SERVIS_ADI)
                .build(endpoint.id())
                .context("mDNS başlatılamadı")?;
            endpoint
                .address_lookup()
                .context("adres arama servisi yok")?
                .add(mdns.clone());
            let kendi_id = endpoint.id();
            let olaylar = olaylar.clone();
            tokio::spawn(async move {
                let mut akis = mdns.subscribe().await;
                while let Some(olay) = akis.next().await {
                    let giden = match olay {
                        DiscoveryEvent::Discovered { endpoint_info, .. } => {
                            let id = endpoint_info.endpoint_id;
                            if id == kendi_id {
                                continue;
                            }
                            Olay::CihazBulundu { id }
                        }
                        DiscoveryEvent::Expired { endpoint_id } => {
                            Olay::CihazKayboldu { id: endpoint_id }
                        }
                        _ => continue,
                    };
                    if olaylar.send(giden).await.is_err() {
                        break;
                    }
                }
            });
        }

        let dugum = Self { endpoint, baglantilar: Arc::default() };
        dugum.gelenleri_dinle(olaylar);
        Ok(dugum)
    }

    /// Bu cihazın kimliği (açık anahtarı).
    pub fn id(&self) -> EndpointId {
        self.endpoint.id()
    }

    /// Bu cihazın gizli anahtarı — kalıcı olarak saklanması için.
    pub fn gizli_anahtar(&self) -> &SecretKey {
        self.endpoint.secret_key()
    }

    /// Bu cihaza doğrudan bağlanmak için gereken adres (yerel IP:port'lar).
    pub fn yerel_adres(&self) -> EndpointAddr {
        let mut adres = EndpointAddr::new(self.endpoint.id());
        for soket in self.endpoint.bound_sockets() {
            adres = adres.with_ip_addr(soket);
        }
        adres
    }

    /// Bir cihaza mesaj gönderir. Bağlantı varsa yeniden kullanır, kopmuşsa bir kez yeniden kurar.
    pub async fn gonder(&self, hedef: impl Into<EndpointAddr>, mesaj: &Mesaj) -> Result<()> {
        let hedef = hedef.into();
        let veri = postcard::to_stdvec(mesaj).context("mesaj kodlanamadı")?;
        anyhow::ensure!(veri.len() <= EN_BUYUK_MESAJ, "mesaj çok büyük");

        let baglanti = self.baglanti_al(hedef.clone()).await?;
        if Self::akisa_yaz(&baglanti, &veri).await.is_ok() {
            return Ok(());
        }
        // Bağlantı kopmuş olabilir: önbellekten çıkar ve bir kez daha dene.
        self.baglantilar.lock().await.remove(&hedef.id);
        let baglanti = self.baglanti_al(hedef).await?;
        Self::akisa_yaz(&baglanti, &veri).await
    }

    /// Düğümü düzgünce kapatır.
    pub async fn kapat(&self) {
        self.endpoint.close().await;
    }

    async fn baglanti_al(&self, hedef: EndpointAddr) -> Result<iroh::endpoint::Connection> {
        // Kilit sadece tabloya bakarken tutulur; bağlanırken bırakılır.
        // Böylece ulaşılamayan bir cihaz, diğer cihazlara giden mesajları bekletmez.
        if let Some(b) = self.baglantilar.lock().await.get(&hedef.id) {
            if b.close_reason().is_none() {
                return Ok(b.clone());
            }
        }
        let id = hedef.id;
        let b = tokio::time::timeout(BAGLANTI_ZAMAN_ASIMI, self.endpoint.connect(hedef, ALPN))
            .await
            .context("cihaz zamanında yanıt vermedi")?
            .context("cihaza bağlanılamadı")?;
        self.baglantilar.lock().await.insert(id, b.clone());
        Ok(b)
    }

    async fn akisa_yaz(baglanti: &iroh::endpoint::Connection, veri: &[u8]) -> Result<()> {
        let mut akis = baglanti.open_uni().await.context("akış açılamadı")?;
        akis.write_all(veri).await.context("yazılamadı")?;
        akis.finish().context("akış kapatılamadı")?;
        Ok(())
    }

    fn gelenleri_dinle(&self, olaylar: mpsc::Sender<Olay>) {
        let endpoint = self.endpoint.clone();
        tokio::spawn(async move {
            while let Some(gelen) = endpoint.accept().await {
                let olaylar = olaylar.clone();
                tokio::spawn(async move {
                    let baglanti = match gelen.await {
                        Ok(b) => b,
                        Err(e) => {
                            let _ = olaylar.send(Olay::Hata(format!("gelen bağlantı: {e}"))).await;
                            return;
                        }
                    };
                    let kimden = baglanti.remote_id();
                    // Aynı bağlantı üzerinden gelen her akış bir mesajdır.
                    while let Ok(mut akis) = baglanti.accept_uni().await {
                        let veri = match akis.read_to_end(EN_BUYUK_MESAJ).await {
                            Ok(v) => v,
                            Err(e) => {
                                let _ = olaylar.send(Olay::Hata(format!("okuma: {e}"))).await;
                                continue;
                            }
                        };
                        match postcard::from_bytes::<Mesaj>(&veri) {
                            Ok(mesaj) => {
                                if olaylar.send(Olay::MesajGeldi { kimden, mesaj }).await.is_err() {
                                    return;
                                }
                            }
                            Err(e) => {
                                let _ = olaylar.send(Olay::Hata(format!("bozuk mesaj: {e}"))).await;
                            }
                        }
                    }
                });
            }
        });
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
        for s in d.endpoint.bound_sockets() {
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
        let a = Dugum::baslat(None, false, tx_a).await.unwrap();
        let b = Dugum::baslat(None, false, tx_b).await.unwrap();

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
        let a = Dugum::baslat(None, false, tx).await.unwrap();
        let buyuk = Mesaj::yeni("A", "x".repeat(EN_BUYUK_MESAJ + 1));
        assert!(a.gonder(EndpointAddr::new(a.id()), &buyuk).await.is_err());
        a.kapat().await;
    }

    #[test]
    fn mesaj_kodlama_gidis_donus() {
        let m = Mesaj::yeni("Faruk", "Türkçe karakterler: ğüşıöç");
        let v = postcard::to_stdvec(&m).unwrap();
        assert_eq!(postcard::from_bytes::<Mesaj>(&v).unwrap(), m);
    }
}
