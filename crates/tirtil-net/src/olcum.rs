//! Ağ testi: eşleşmiş bir cihazla gecikme ve hız ölçümü (`tirtil/olcum/1`).
//!
//! Güvenlik sınırları (karşılayan taraf uygular, istemciye güvenmez):
//! - Sadece eşleşmiş ve engellenmemiş cihazlar.
//! - Aynı cihazdan aynı anda tek test; bir test bitince 2 sn beklemeden yenisi kabul edilmez.
//! - Gecikme: en fazla 50 ölçüm, her biri 16 bayt.
//! - Hız: en fazla 10 sn ve en fazla 2 GB; aşan akış kesilir.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::{Dugum, EndpointId, Olay};

pub const OLCUM_ALPN: &[u8] = b"tirtil/olcum/1";
const EN_FAZLA_GECIKME: u8 = 50;
const EN_UZUN_HIZ: Duration = Duration::from_secs(10);
const EN_FAZLA_BAYT: u64 = 2 * 1024 * 1024 * 1024;
const BEKLEME: Duration = Duration::from_secs(2);
const TAMPON: usize = 64 * 1024;
const OLCUM_ZAMAN_ASIMI: Duration = Duration::from_secs(2);

#[derive(Debug, Serialize, Deserialize)]
enum Istek {
    Gecikme { sayi: u8 },
    /// İstemci gönderir, karşılayan sayar.
    Yukleme { sure_ms: u32 },
    /// Karşılayan gönderir, istemci sayar.
    Indirme { sure_ms: u32 },
}

#[derive(Debug, Serialize, Deserialize)]
enum Yanit {
    Tamam,
    Red(String),
    /// Yüklemede karşılayanın saydığı.
    Sayim { bayt: u64, sure_us: u64 },
}

/// Gecikme testinin sonucu. `None`: 2 sn içinde yanıt gelmedi.
#[derive(Debug, Clone, Default)]
pub struct GecikmeSonucu {
    pub olcumler: Vec<Option<Duration>>,
}

impl GecikmeSonucu {
    fn gelenler(&self) -> Vec<f64> {
        self.olcumler.iter().flatten().map(|d| d.as_secs_f64() * 1000.0).collect()
    }
    /// En düşük / ortalama / en yüksek (ms).
    pub fn ozet(&self) -> Option<(f64, f64, f64)> {
        let g = self.gelenler();
        if g.is_empty() {
            return None;
        }
        let min = g.iter().copied().fold(f64::MAX, f64::min);
        let max = g.iter().copied().fold(0.0, f64::max);
        Some((min, g.iter().sum::<f64>() / g.len() as f64, max))
    }
    /// Ardışık ölçümler arasındaki ortalama fark (ms).
    pub fn dalgalanma(&self) -> f64 {
        let g = self.gelenler();
        if g.len() < 2 {
            return 0.0;
        }
        g.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (g.len() - 1) as f64
    }
    pub fn kayip(&self) -> usize {
        self.olcumler.iter().filter(|o| o.is_none()).count()
    }
}

/// Hız testinin yönü (bu cihaza göre).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HizYonu {
    Gonderme,
    Alma,
}

#[derive(Debug, Clone, Copy)]
pub struct HizSonucu {
    pub bayt: u64,
    pub sure: Duration,
}

impl HizSonucu {
    /// Bayt / saniye.
    pub fn hiz(&self) -> f64 {
        let s = self.sure.as_secs_f64();
        if s <= 0.0 {
            0.0
        } else {
            self.bayt as f64 / s
        }
    }
}

/// Karşılayan tarafın test kayıtları (cihaz başına: sürüyor mu, en son ne zaman bitti).
#[derive(Default)]
pub(crate) struct OlcumDurumu {
    kayit: std::sync::Mutex<HashMap<EndpointId, (bool, Instant)>>,
}

async fn yaz<T: Serialize>(w: &mut iroh::endpoint::SendStream, t: &T) -> Result<()> {
    let v = postcard::to_stdvec(t)?;
    w.write_all(&(v.len() as u16).to_le_bytes()).await?;
    w.write_all(&v).await?;
    Ok(())
}

async fn oku<T: for<'a> Deserialize<'a>>(r: &mut iroh::endpoint::RecvStream) -> Result<T> {
    let mut u = [0u8; 2];
    r.read_exact(&mut u).await.context("bağlantı kesildi")?;
    let mut v = vec![0u8; u16::from_le_bytes(u) as usize];
    r.read_exact(&mut v).await.context("bağlantı kesildi")?;
    postcard::from_bytes(&v).context("bozuk yanıt")
}

impl Dugum {
    async fn olcum_baglan(&self, hedef: EndpointId) -> Result<iroh::endpoint::Connection> {
        anyhow::ensure!(self.izinli_mi(&hedef), "bu cihazla eşleşilmemiş");
        tokio::time::timeout(crate::BAGLANTI_ZAMAN_ASIMI, self.ic.endpoint.connect(hedef, OLCUM_ALPN))
            .await
            .context("cihaz zamanında yanıt vermedi")?
            .context("cihaza bağlanılamadı")
    }

    /// Eşleşmiş bir cihaza `sayi` kez (en fazla 50) küçük paket gönderip geri gelme süresini ölçer.
    pub async fn gecikme_testi(&self, hedef: EndpointId, sayi: u8) -> Result<GecikmeSonucu> {
        let sayi = sayi.clamp(1, EN_FAZLA_GECIKME);
        let b = self.olcum_baglan(hedef).await?;
        let (mut w, mut r) = b.open_bi().await?;
        yaz(&mut w, &Istek::Gecikme { sayi }).await?;
        if let Yanit::Red(s) = oku::<Yanit>(&mut r).await? {
            anyhow::bail!(s);
        }
        let mut sonuc = GecikmeSonucu::default();
        let mut tampon = [0u8; 16];
        for i in 0..sayi {
            let mut p = [0u8; 16];
            p[0] = i;
            let bas = Instant::now();
            w.write_all(&p).await?;
            let olcum = match tokio::time::timeout(OLCUM_ZAMAN_ASIMI, r.read_exact(&mut tampon)).await {
                Ok(Ok(())) if tampon[0] == i => Some(bas.elapsed()),
                Ok(Ok(())) => None,
                Ok(Err(e)) => return Err(e.into()),
                // Yanıt gelmedi: akış artık sırasız, testi burada bitir.
                Err(_) => {
                    sonuc.olcumler.push(None);
                    break;
                }
            };
            sonuc.olcumler.push(olcum);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let _ = w.finish();
        b.close(0u32.into(), b"tamam");
        Ok(sonuc)
    }

    /// Eşleşmiş bir cihazla `sure` boyunca (en fazla 10 sn) veri gönderip / alıp hızı ölçer.
    pub async fn hiz_testi(&self, hedef: EndpointId, yon: HizYonu, sure: Duration) -> Result<HizSonucu> {
        let sure = sure.min(EN_UZUN_HIZ);
        let sure_ms = sure.as_millis() as u32;
        let b = self.olcum_baglan(hedef).await?;
        let (mut w, mut r) = b.open_bi().await?;
        let istek = match yon {
            HizYonu::Gonderme => Istek::Yukleme { sure_ms },
            HizYonu::Alma => Istek::Indirme { sure_ms },
        };
        yaz(&mut w, &istek).await?;
        if let Yanit::Red(s) = oku::<Yanit>(&mut r).await? {
            anyhow::bail!(s);
        }
        let sonuc = match yon {
            HizYonu::Gonderme => {
                let veri = vec![0xA5u8; TAMPON];
                let bas = Instant::now();
                while bas.elapsed() < sure {
                    w.write_all(&veri).await?;
                }
                w.finish()?;
                match tokio::time::timeout(Duration::from_secs(10), oku::<Yanit>(&mut r)).await.context("sonuç gelmedi")?? {
                    Yanit::Sayim { bayt, sure_us } => HizSonucu { bayt, sure: Duration::from_micros(sure_us) },
                    _ => anyhow::bail!("beklenmeyen yanıt"),
                }
            }
            HizYonu::Alma => {
                let mut tampon = vec![0u8; TAMPON];
                let mut bayt = 0u64;
                let mut bas = None;
                let bitis = Instant::now() + sure + Duration::from_secs(5);
                loop {
                    let kalan = bitis.saturating_duration_since(Instant::now());
                    match tokio::time::timeout(kalan, r.read(&mut tampon)).await {
                        Ok(Ok(Some(n))) => {
                            bas.get_or_insert_with(Instant::now);
                            bayt += n as u64;
                        }
                        Ok(Ok(None)) => break,
                        Ok(Err(e)) => return Err(e.into()),
                        Err(_) => break,
                    }
                }
                HizSonucu { bayt, sure: bas.map(|b| b.elapsed()).unwrap_or_default() }
            }
        };
        let _ = w.finish();
        b.close(0u32.into(), b"tamam");
        Ok(sonuc)
    }

    /// Karşılayan taraf.
    pub(crate) async fn olcum_karsila(&self, b: iroh::endpoint::Connection) {
        let kimden = b.remote_id();
        if !self.izinli_mi(&kimden) {
            b.close(crate::KAPAT_ESLESMEMIS.into(), b"eslesmemis");
            self.olay(Olay::EslesmemisReddedildi { id: kimden }).await;
            return;
        }
        // Aynı anda tek test, aralarında bekleme.
        let red = {
            let mut k = self.ic.olcum.kayit.lock().expect("kilit");
            match k.get(&kimden) {
                Some((true, _)) => Some("Bu cihazla zaten bir test sürüyor"),
                Some((false, son)) if son.elapsed() < BEKLEME => Some("Çok sık test: biraz bekle"),
                _ => {
                    k.insert(kimden, (true, Instant::now()));
                    None
                }
            }
        };
        let sonuc = async {
            let (mut w, mut r) = b.accept_bi().await?;
            let istek: Istek = oku(&mut r).await?;
            if let Some(s) = red {
                yaz(&mut w, &Yanit::Red(s.into())).await?;
                let _ = w.finish();
                let _ = tokio::time::timeout(Duration::from_secs(2), b.closed()).await;
                return Ok(());
            }
            yaz(&mut w, &Yanit::Tamam).await?;
            match istek {
                Istek::Gecikme { sayi } => {
                    let mut p = [0u8; 16];
                    for _ in 0..sayi.min(EN_FAZLA_GECIKME) {
                        match tokio::time::timeout(Duration::from_secs(5), r.read_exact(&mut p)).await {
                            Ok(Ok(())) => w.write_all(&p).await?,
                            _ => break,
                        }
                    }
                }
                Istek::Yukleme { sure_ms } => {
                    let sinir = Duration::from_millis(sure_ms as u64).min(EN_UZUN_HIZ) + Duration::from_secs(2);
                    let mut tampon = vec![0u8; TAMPON];
                    let mut bayt = 0u64;
                    let mut bas = None;
                    let bitis = Instant::now() + sinir;
                    loop {
                        let kalan = bitis.saturating_duration_since(Instant::now());
                        match tokio::time::timeout(kalan, r.read(&mut tampon)).await {
                            Ok(Ok(Some(n))) => {
                                bas.get_or_insert_with(Instant::now);
                                bayt += n as u64;
                                if bayt > EN_FAZLA_BAYT {
                                    break;
                                }
                            }
                            _ => break,
                        }
                    }
                    let sure_us = bas.map(|b| b.elapsed().as_micros() as u64).unwrap_or(0);
                    yaz(&mut w, &Yanit::Sayim { bayt, sure_us }).await?;
                }
                Istek::Indirme { sure_ms } => {
                    let sure = Duration::from_millis(sure_ms as u64).min(EN_UZUN_HIZ);
                    let veri = vec![0x5Au8; TAMPON];
                    let bas = Instant::now();
                    let mut bayt = 0u64;
                    while bas.elapsed() < sure && bayt < EN_FAZLA_BAYT {
                        w.write_all(&veri).await?;
                        bayt += TAMPON as u64;
                    }
                }
            }
            let _ = w.finish();
            let _ = tokio::time::timeout(Duration::from_secs(5), b.closed()).await;
            anyhow::Ok(())
        }
        .await;
        if red.is_none() {
            self.ic.olcum.kayit.lock().expect("kilit").insert(kimden, (false, Instant::now()));
        }
        if let Err(e) = sonuc {
            self.olay(Olay::Hata(format!("ağ testi: {e:#}"))).await;
        }
    }

    /// Şu an açık mesaj bağlantısı olan cihazlar.
    pub async fn acik_baglantilar(&self) -> Vec<EndpointId> {
        self.ic
            .baglantilar
            .lock()
            .await
            .iter()
            .filter(|(_, b)| b.close_reason().is_none())
            .map(|(id, _)| *id)
            .collect()
    }

    /// Bu cihazın dinlediği yerel adresler.
    pub fn yerel_soketler(&self) -> Vec<std::net::SocketAddr> {
        self.ic.endpoint.bound_sockets()
    }
}

#[cfg(test)]
mod testler {
    use super::*;
    use crate::testler_ortak::eslesmis_cift;

    #[tokio::test(flavor = "multi_thread")]
    async fn gecikme_ve_hiz_olculur() {
        let (a, b, _ra, _rb) = eslesmis_cift().await;
        let g = a.gecikme_testi(b.id(), 10).await.unwrap();
        assert_eq!(g.olcumler.len(), 10);
        assert_eq!(g.kayip(), 0);
        let (min, ort, max) = g.ozet().unwrap();
        assert!(min <= ort && ort <= max);
        tokio::time::sleep(BEKLEME).await;
        let h = a.hiz_testi(b.id(), HizYonu::Gonderme, Duration::from_millis(500)).await.unwrap();
        assert!(h.bayt > 0 && h.hiz() > 0.0, "{h:?}");
        tokio::time::sleep(BEKLEME).await;
        let h = a.hiz_testi(b.id(), HizYonu::Alma, Duration::from_millis(500)).await.unwrap();
        assert!(h.bayt > 0 && h.hiz() > 0.0, "{h:?}");
        a.kapat().await;
        b.kapat().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn cok_sik_test_ve_eslesmemis_reddedilir() {
        let (a, b, _ra, _rb) = eslesmis_cift().await;
        a.gecikme_testi(b.id(), 2).await.unwrap();
        let e = a.gecikme_testi(b.id(), 2).await.unwrap_err();
        assert!(e.to_string().contains("sık"), "{e}");
        // B, A'yı eşleşmeden çıkarınca test reddedilir.
        b.izin(a.id(), false);
        tokio::time::sleep(BEKLEME).await;
        assert!(a.gecikme_testi(b.id(), 2).await.is_err());
        // A tarafında da izin yoksa hiç bağlanmaz.
        a.izin(b.id(), false);
        assert!(a.gecikme_testi(b.id(), 2).await.unwrap_err().to_string().contains("eşleşilmemiş"));
        a.kapat().await;
        b.kapat().await;
    }
}
