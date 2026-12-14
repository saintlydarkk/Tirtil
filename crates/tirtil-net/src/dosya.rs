//! Dosya aktarımı (TeraCopy tarzı): kuyruk, duraklat/devam, kaldığı yerden devam,
//! BLAKE3 doğrulama, okunamayan dosyayı atlayıp sürdürme, kopunca yeniden bağlanma.
//!
//! Konuşma tek bir çift yönlü QUIC akışında sırayla gider (`tirtil/dosya/1`, sadece eşleşmiş cihazlar):
//!
//! ```text
//! G → A  Teklif { id, dosyalar }
//! A → G  Kabul { her dosya için: baştan / şu bayttan / zaten tamam / atla }   ya da   Red
//! her dosya için:
//!   G → A  DosyaBasi { indeks, ofset }  Veri…  Bitti { indeks, özet }    (ya da Atlandi)
//!   A → G  Sonuc { indeks, doğru mu }
//! G → A  Son
//! ```
//! Alıcı veriyi `ad.tirtil-parca` dosyasına yazar, özet tutarsa asıl adına taşır. Bağlantı koparsa
//! gönderen aynı `id` ile yeniden bağlanır; alıcı yarım parçaların boyunu söyler ve aktarım oradan sürer.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tirtil_files::{bos_ad_bul, guvenli_goreli_yol, parca_yolu, Kaynak};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::Notify;

use crate::{Dugum, EndpointId, Olay};

/// Dosya aktarım protokolünün kimliği.
pub const DOSYA_ALPN: &[u8] = b"tirtil/dosya/1";
/// Bir veri parçasının boyutu.
const PARCA: usize = 256 * 1024;
/// Kontrol çerçevesinin en büyük boyutu (dosya listesi dahil).
const EN_BUYUK_KONTROL: usize = 4 * 1024 * 1024;
/// Bir aktarımda en fazla dosya sayısı.
const EN_FAZLA_DOSYA: usize = 100_000;
/// Alıcının "kabul / reddet" demesi için beklenen süre.
pub const YANIT_SURESI: Duration = Duration::from_secs(120);
/// İlerleme olayları en fazla bu sıklıkta gönderilir.
const ILERLEME_ARALIGI: Duration = Duration::from_millis(200);
/// Kullanıcı ya da karşı taraf iptal edince bağlantı bu kodla kapanır (yeniden denenmez).
const KAPAT_IPTAL: u32 = 499;

/// Aktarılacak bir dosyanın karşıya bildirilen bilgisi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DosyaBilgi {
    /// Göreli ad, "/" ile ayrılmış.
    pub ad: String,
    pub boyut: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Yon {
    Giden,
    Gelen,
}

/// Bir dosyanın sonucu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DosyaSonucu {
    /// Aktarıldı ve doğrulandı. Alıcıda kaydedildiği yer.
    Tamam { yol: Option<PathBuf> },
    /// Okunamadı / yazılamadı; aktarım diğer dosyalarla sürdü.
    Atlandi(String),
    /// Doğrulama tutmadı (bir kez yeniden denendi).
    Hatali(String),
}

/// Bütün aktarımın sonucu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AktarimSonucu {
    Tamam,
    Iptal,
    Reddedildi(String),
    Hata(String),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
enum Baslangic {
    Ofset(u64),
    Tamam,
    Atla,
}

#[derive(Debug, Serialize, Deserialize)]
enum Kontrol {
    Teklif { id: u64, dosyalar: Vec<DosyaBilgi> },
    Kabul { baslangic: Vec<Baslangic> },
    Red { sebep: String },
    DosyaBasi { indeks: u32, ofset: u64 },
    Bitti { indeks: u32, ozet: [u8; 32] },
    Atlandi { indeks: u32, sebep: String },
    Sonuc { indeks: u32, dogru: bool },
    Son,
}

enum Cerceve {
    Kontrol(Kontrol),
    Veri(Vec<u8>),
}

async fn kontrol_yaz(w: &mut iroh::endpoint::SendStream, k: &Kontrol) -> Result<()> {
    let veri = postcard::to_stdvec(k).context("çerçeve kodlanamadı")?;
    w.write_all(&[0]).await?;
    w.write_all(&(veri.len() as u32).to_le_bytes()).await?;
    w.write_all(&veri).await?;
    Ok(())
}

async fn veri_yaz(w: &mut iroh::endpoint::SendStream, veri: &[u8]) -> Result<()> {
    w.write_all(&[1]).await?;
    w.write_all(&(veri.len() as u32).to_le_bytes()).await?;
    w.write_all(veri).await?;
    Ok(())
}

async fn cerceve_oku(r: &mut iroh::endpoint::RecvStream) -> Result<Cerceve> {
    let mut bas = [0u8; 5];
    r.read_exact(&mut bas).await.context("bağlantı kesildi")?;
    let uzunluk = u32::from_le_bytes(bas[1..5].try_into().expect("4 bayt")) as usize;
    let sinir = if bas[0] == 0 { EN_BUYUK_KONTROL } else { PARCA };
    anyhow::ensure!(uzunluk <= sinir, "çerçeve çok büyük");
    let mut veri = vec![0u8; uzunluk];
    r.read_exact(&mut veri).await.context("bağlantı kesildi")?;
    match bas[0] {
        0 => Ok(Cerceve::Kontrol(postcard::from_bytes(&veri).context("bozuk çerçeve")?)),
        1 => Ok(Cerceve::Veri(veri)),
        _ => anyhow::bail!("bilinmeyen çerçeve"),
    }
}

async fn kontrol_oku(r: &mut iroh::endpoint::RecvStream) -> Result<Kontrol> {
    match cerceve_oku(r).await? {
        Cerceve::Kontrol(k) => Ok(k),
        Cerceve::Veri(_) => anyhow::bail!("beklenmeyen veri"),
    }
}

/// Duraklatma ve iptal bayrakları (her iki yönde de kullanılır).
#[derive(Default)]
pub(crate) struct Bayraklar {
    duraklat: AtomicBool,
    iptal: AtomicBool,
    uyandir: Notify,
}

impl Bayraklar {
    /// Duraklatılmışsa devam edilene ya da iptal edilene kadar bekler. İptal edildiyse `true`.
    async fn bekle(&self) -> bool {
        loop {
            if self.iptal.load(Ordering::Relaxed) {
                return true;
            }
            if !self.duraklat.load(Ordering::Relaxed) {
                return false;
            }
            let bildirim = self.uyandir.notified();
            if self.iptal.load(Ordering::Relaxed) || !self.duraklat.load(Ordering::Relaxed) {
                continue;
            }
            bildirim.await;
        }
    }

    fn iptal_mi(&self) -> bool {
        self.iptal.load(Ordering::Relaxed)
    }
}

/// Alıcıda yarım kalan aktarımın kaydı (kopunca kaldığı yerden sürmek için).
pub(crate) struct GelenKayit {
    yollar: Vec<Option<PathBuf>>,
    tamam: Vec<bool>,
}

/// Gelen/giden aktarımların ortak durumu.
#[derive(Default)]
pub(crate) struct AktarimDurumu {
    pub kollar: std::sync::Mutex<HashMap<u64, Arc<Bayraklar>>>,
    pub yanitlar: std::sync::Mutex<HashMap<u64, tokio::sync::oneshot::Sender<bool>>>,
    pub gelenler: tokio::sync::Mutex<HashMap<(EndpointId, u64), GelenKayit>>,
    pub indirme: std::sync::RwLock<PathBuf>,
    pub guvenilir: std::sync::RwLock<std::collections::HashSet<EndpointId>>,
    pub yeniden_deneme: std::sync::atomic::AtomicU8,
    /// Test: bu kadar bayt yazıldıktan sonra bağlantıyı "koparır" (kaldığı yerden devam testi). 0 = kapalı.
    #[cfg(test)]
    pub test_kopar: std::sync::atomic::AtomicU64,
}

fn yeni_id() -> u64 {
    let b = iroh::SecretKey::generate().to_bytes();
    u64::from_le_bytes(b[..8].try_into().expect("8 bayt"))
}

fn karsi_iptal_etti(b: &iroh::endpoint::Connection) -> bool {
    matches!(
        b.close_reason(),
        Some(iroh::endpoint::ConnectionError::ApplicationClosed(k)) if k.error_code == KAPAT_IPTAL.into()
    )
}

/// İlerleme olaylarını seyreltir.
struct Ilerleme {
    son: Instant,
}

impl Ilerleme {
    fn yeni() -> Self {
        Self { son: Instant::now() - ILERLEME_ARALIGI }
    }

    fn zamani_geldi(&mut self) -> bool {
        if self.son.elapsed() >= ILERLEME_ARALIGI {
            self.son = Instant::now();
            true
        } else {
            false
        }
    }
}

impl Dugum {
    /// Gelen dosyaların kaydedileceği klasör.
    pub fn indirme_klasoru_ayarla(&self, klasor: PathBuf) {
        *self.ic.aktarim.indirme.write().expect("kilit") = klasor;
    }

    /// Bu cihazlardan gelen dosyalar sormadan kabul edilir ("Benim cihazım").
    pub fn guvenilir(&self, id: EndpointId, guvenilir: bool) {
        let mut t = self.ic.aktarim.guvenilir.write().expect("kilit");
        if guvenilir {
            t.insert(id);
        } else {
            t.remove(&id);
        }
    }

    /// Bağlantı kopunca kaç kez yeniden denensin.
    pub fn yeniden_deneme_ayarla(&self, kez: u8) {
        self.ic.aktarim.yeniden_deneme.store(kez, Ordering::Relaxed);
    }

    /// Eşleşmiş bir cihaza dosyalar gönderir. Aktarımın kimliğini döndürür; ilerleme olay olarak gelir.
    /// Herhangi bir iş parçacığından (arayüzden de) çağrılabilir.
    pub fn dosya_gonder(&self, hedef: EndpointId, kaynaklar: Vec<Kaynak>) -> u64 {
        let id = yeni_id();
        let bay = Arc::new(Bayraklar::default());
        self.ic.aktarim.kollar.lock().expect("kilit").insert(id, bay.clone());
        let dugum = self.clone();
        self.ic.calisma.spawn(async move { dugum.gonderici(hedef, id, kaynaklar, bay).await });
        id
    }

    /// Aktarımı duraklatır ya da sürdürür (gelen ya da giden).
    pub fn aktarim_duraklat(&self, id: u64, duraklat: bool) {
        if let Some(b) = self.ic.aktarim.kollar.lock().expect("kilit").get(&id) {
            b.duraklat.store(duraklat, Ordering::Relaxed);
            b.uyandir.notify_waiters();
        }
    }

    /// Aktarımı iptal eder (gelen ya da giden). Yarım dosyalar alıcıda silinir.
    pub fn aktarim_iptal(&self, id: u64) {
        if let Some(b) = self.ic.aktarim.kollar.lock().expect("kilit").get(&id) {
            b.iptal.store(true, Ordering::Relaxed);
            b.uyandir.notify_waiters();
        }
        // Henüz yanıt bekleyen bir teklif ise reddet.
        self.aktarim_yanitla(id, false);
    }

    /// Gelen aktarım teklifine yanıt verir.
    pub fn aktarim_yanitla(&self, id: u64, kabul: bool) {
        if let Some(t) = self.ic.aktarim.yanitlar.lock().expect("kilit").remove(&id) {
            let _ = t.send(kabul);
        }
    }

    async fn gonderici(&self, hedef: EndpointId, id: u64, kaynaklar: Vec<Kaynak>, bay: Arc<Bayraklar>) {
        let dosyalar: Vec<DosyaBilgi> =
            kaynaklar.iter().map(|k| DosyaBilgi { ad: k.ad.clone(), boyut: k.boyut }).collect();
        self.olay(Olay::AktarimBasladi { aktarim: id, yon: Yon::Giden, karsi: hedef, dosyalar }).await;
        let mut durum: Vec<Option<DosyaSonucu>> = vec![None; kaynaklar.len()];
        let mut deneme = 0u8;
        let sonuc = loop {
            if bay.iptal_mi() {
                break AktarimSonucu::Iptal;
            }
            match self.gonderme_turu(hedef, id, &kaynaklar, &mut durum, &bay).await {
                Ok(s) => break s,
                Err(e) => {
                    deneme += 1;
                    if deneme > self.ic.aktarim.yeniden_deneme.load(Ordering::Relaxed) {
                        break AktarimSonucu::Hata(format!("{e:#}"));
                    }
                    // Bekle, sonra kaldığı yerden yeniden bağlan.
                    let bekleme = Duration::from_secs(2 * deneme as u64);
                    tokio::select! {
                        _ = tokio::time::sleep(bekleme) => {}
                        _ = bay.uyandir.notified() => {}
                    }
                }
            }
        };
        self.ic.aktarim.kollar.lock().expect("kilit").remove(&id);
        self.olay(Olay::AktarimBitti { aktarim: id, sonuc }).await;
    }

    async fn gonderme_turu(
        &self,
        hedef: EndpointId,
        id: u64,
        kaynaklar: &[Kaynak],
        durum: &mut [Option<DosyaSonucu>],
        bay: &Bayraklar,
    ) -> Result<AktarimSonucu> {
        anyhow::ensure!(self.izinli_mi(&hedef), "bu cihazla eşleşilmemiş");
        let baglanti = tokio::time::timeout(crate::BAGLANTI_ZAMAN_ASIMI, self.ic.endpoint.connect(hedef, DOSYA_ALPN))
            .await
            .context("cihaz zamanında yanıt vermedi")?
            .context("cihaza bağlanılamadı")?;
        let sonuc = self.gonderme_konusmasi(&baglanti, id, kaynaklar, durum, bay).await;
        match sonuc {
            Ok(AktarimSonucu::Iptal) => {
                baglanti.close(KAPAT_IPTAL.into(), b"iptal");
                Ok(AktarimSonucu::Iptal)
            }
            Ok(s) => Ok(s),
            Err(_) if karsi_iptal_etti(&baglanti) => Ok(AktarimSonucu::Iptal),
            Err(e) => Err(e),
        }
    }

    async fn gonderme_konusmasi(
        &self,
        baglanti: &iroh::endpoint::Connection,
        id: u64,
        kaynaklar: &[Kaynak],
        durum: &mut [Option<DosyaSonucu>],
        bay: &Bayraklar,
    ) -> Result<AktarimSonucu> {
        let (mut w, mut r) = baglanti.open_bi().await.context("akış açılamadı")?;
        let dosyalar = kaynaklar.iter().map(|k| DosyaBilgi { ad: k.ad.clone(), boyut: k.boyut }).collect();
        kontrol_yaz(&mut w, &Kontrol::Teklif { id, dosyalar }).await?;
        let baslangic = match tokio::time::timeout(YANIT_SURESI + Duration::from_secs(10), kontrol_oku(&mut r)).await {
            Err(_) => return Ok(AktarimSonucu::Reddedildi("Karşı taraf yanıt vermedi".into())),
            Ok(k) => match k? {
                Kontrol::Kabul { baslangic } if baslangic.len() == kaynaklar.len() => baslangic,
                Kontrol::Red { sebep } => return Ok(AktarimSonucu::Reddedildi(sebep)),
                _ => anyhow::bail!("beklenmeyen yanıt"),
            },
        };

        let mut ilerleme = Ilerleme::yeni();
        for (i, kaynak) in kaynaklar.iter().enumerate() {
            if durum[i].is_some() {
                continue;
            }
            if bay.bekle().await {
                return Ok(AktarimSonucu::Iptal);
            }
            let mut ofset = match baslangic[i] {
                Baslangic::Tamam => {
                    self.dosya_bitti(id, i, &mut durum[i], DosyaSonucu::Tamam { yol: None }).await;
                    continue;
                }
                Baslangic::Atla => {
                    let s = DosyaSonucu::Atlandi("Alıcı bu dosya adını kabul etmedi".into());
                    self.dosya_bitti(id, i, &mut durum[i], s).await;
                    continue;
                }
                Baslangic::Ofset(o) => o,
            };
            let mut yeniden = false;
            let sonuc = loop {
                let onceki: u64 = kaynaklar.iter().zip(durum.iter()).filter(|(_, d)| d.is_some()).map(|(k, _)| k.boyut).sum();
                match self.dosya_yolla(&mut w, &mut r, id, i as u32, ofset, kaynak, bay, onceki, &mut ilerleme).await? {
                    Yollama::Iptal => return Ok(AktarimSonucu::Iptal),
                    Yollama::Atlandi(s) => break DosyaSonucu::Atlandi(s),
                    Yollama::Dogru => break DosyaSonucu::Tamam { yol: None },
                    Yollama::Bozuk if !yeniden => {
                        yeniden = true;
                        ofset = 0;
                    }
                    Yollama::Bozuk => break DosyaSonucu::Hatali("Doğrulama iki kez tutmadı".into()),
                }
            };
            self.dosya_bitti(id, i, &mut durum[i], sonuc).await;
        }
        kontrol_yaz(&mut w, &Kontrol::Son).await?;
        let _ = w.finish();
        let _ = tokio::time::timeout(Duration::from_secs(5), baglanti.closed()).await;
        Ok(AktarimSonucu::Tamam)
    }

    async fn dosya_bitti(&self, id: u64, i: usize, yer: &mut Option<DosyaSonucu>, sonuc: DosyaSonucu) {
        *yer = Some(sonuc.clone());
        self.olay(Olay::DosyaBitti { aktarim: id, indeks: i as u32, sonuc }).await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn dosya_yolla(
        &self,
        w: &mut iroh::endpoint::SendStream,
        r: &mut iroh::endpoint::RecvStream,
        id: u64,
        indeks: u32,
        mut ofset: u64,
        kaynak: &Kaynak,
        bay: &Bayraklar,
        onceki: u64,
        ilerleme: &mut Ilerleme,
    ) -> Result<Yollama> {
        let mut dosya = match tokio::fs::File::open(&kaynak.yol).await {
            Ok(d) => d,
            Err(e) => {
                kontrol_yaz(w, &Kontrol::Atlandi { indeks, sebep: e.to_string() }).await?;
                return Ok(Yollama::Atlandi(format!("Açılamadı: {e}")));
            }
        };
        let boy = dosya.metadata().await.map(|m| m.len()).unwrap_or(0);
        if ofset > boy {
            // Dosya bu arada küçülmüş: baştan gönder.
            ofset = 0;
        }
        let mut ozet = blake3::Hasher::new();
        let mut tampon = vec![0u8; PARCA];
        // Kaldığı yerden sürüyorsa: özet için baştaki kısmı oku.
        let mut okunan = 0u64;
        while okunan < ofset {
            let n = (ofset - okunan).min(PARCA as u64) as usize;
            if let Err(e) = dosya.read_exact(&mut tampon[..n]).await {
                kontrol_yaz(w, &Kontrol::Atlandi { indeks, sebep: e.to_string() }).await?;
                return Ok(Yollama::Atlandi(format!("Okunamadı: {e}")));
            }
            ozet.update(&tampon[..n]);
            okunan += n as u64;
        }
        kontrol_yaz(w, &Kontrol::DosyaBasi { indeks, ofset }).await?;
        let mut gonderilen = ofset;
        loop {
            if bay.bekle().await {
                return Ok(Yollama::Iptal);
            }
            let n = match dosya.read(&mut tampon).await {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => {
                    kontrol_yaz(w, &Kontrol::Atlandi { indeks, sebep: e.to_string() }).await?;
                    return Ok(Yollama::Atlandi(format!("Okunamadı: {e}")));
                }
            };
            ozet.update(&tampon[..n]);
            veri_yaz(w, &tampon[..n]).await?;
            gonderilen += n as u64;
            if ilerleme.zamani_geldi() {
                self.olay(Olay::AktarimIlerleme { aktarim: id, aktarilan: onceki + gonderilen, dosya: indeks }).await;
            }
        }
        kontrol_yaz(w, &Kontrol::Bitti { indeks, ozet: *ozet.finalize().as_bytes() }).await?;
        self.olay(Olay::AktarimIlerleme { aktarim: id, aktarilan: onceki + gonderilen, dosya: indeks }).await;
        match kontrol_oku(r).await? {
            Kontrol::Sonuc { indeks: s, dogru } if s == indeks => Ok(if dogru { Yollama::Dogru } else { Yollama::Bozuk }),
            _ => anyhow::bail!("beklenmeyen yanıt"),
        }
    }

    /// Alıcı taraf: gelen dosya aktarım bağlantısını karşılar.
    pub(crate) async fn dosya_karsila(&self, baglanti: iroh::endpoint::Connection) {
        let kimden = baglanti.remote_id();
        if !self.izinli_mi(&kimden) {
            baglanti.close(crate::KAPAT_ESLESMEMIS.into(), b"eslesmemis");
            self.olay(Olay::EslesmemisReddedildi { id: kimden }).await;
            return;
        }
        let mut basladi = None;
        if let Err(e) = self.alma_konusmasi(&baglanti, kimden, &mut basladi).await {
            match basladi {
                // Aktarım başlamıştı: yarım dosyalar kalır, gönderen yeniden bağlanırsa oradan sürer.
                Some(id) => {
                    self.ic.aktarim.kollar.lock().expect("kilit").remove(&id);
                    self.olay(Olay::AktarimBitti { aktarim: id, sonuc: AktarimSonucu::Hata(format!("{e:#}")) }).await;
                }
                None if !karsi_iptal_etti(&baglanti) => {
                    self.olay(Olay::Hata(format!("dosya alma: {e:#}"))).await;
                }
                None => {}
            }
        }
    }

    async fn alma_konusmasi(
        &self,
        baglanti: &iroh::endpoint::Connection,
        kimden: EndpointId,
        basladi: &mut Option<u64>,
    ) -> Result<()> {
        let (mut w, mut r) = baglanti.accept_bi().await?;
        let (id, dosyalar) = match kontrol_oku(&mut r).await? {
            Kontrol::Teklif { id, dosyalar } if dosyalar.len() <= EN_FAZLA_DOSYA => (id, dosyalar),
            _ => anyhow::bail!("geçersiz teklif"),
        };
        let anahtar = (kimden, id);
        let devam = self.ic.aktarim.gelenler.lock().await.contains_key(&anahtar);
        let bay = self.ic.aktarim.kollar.lock().expect("kilit").entry(id).or_default().clone();

        if !devam {
            let guvenilir = self.ic.aktarim.guvenilir.read().expect("kilit").contains(&kimden);
            let kabul = guvenilir || {
                let (tx, rx) = tokio::sync::oneshot::channel();
                self.ic.aktarim.yanitlar.lock().expect("kilit").insert(id, tx);
                self.olay(Olay::AktarimTeklifi { aktarim: id, kimden, dosyalar: dosyalar.clone() }).await;
                let k = tokio::time::timeout(YANIT_SURESI, rx).await.ok().and_then(Result::ok).unwrap_or(false);
                self.ic.aktarim.yanitlar.lock().expect("kilit").remove(&id);
                k
            };
            if !kabul {
                self.ic.aktarim.kollar.lock().expect("kilit").remove(&id);
                kontrol_yaz(&mut w, &Kontrol::Red { sebep: "Alıcı kabul etmedi".into() }).await?;
                let _ = w.finish();
                let _ = tokio::time::timeout(Duration::from_secs(3), baglanti.closed()).await;
                self.olay(Olay::AktarimBitti { aktarim: id, sonuc: AktarimSonucu::Reddedildi("Reddettin".into()) })
                    .await;
                return Ok(());
            }
            let klasor = self.ic.aktarim.indirme.read().expect("kilit").clone();
            let mut yollar = Vec::with_capacity(dosyalar.len());
            for d in &dosyalar {
                yollar.push(guvenli_goreli_yol(&d.ad).map(|g| bos_ad_bul(&klasor.join(g))));
            }
            let tamam = vec![false; dosyalar.len()];
            self.ic.aktarim.gelenler.lock().await.insert(anahtar, GelenKayit { yollar, tamam });
        }
        self.olay(Olay::AktarimBasladi { aktarim: id, yon: Yon::Gelen, karsi: kimden, dosyalar: dosyalar.clone() })
            .await;
        *basladi = Some(id);

        let (yollar, tamam) = {
            let g = self.ic.aktarim.gelenler.lock().await;
            let k = g.get(&anahtar).expect("az önce eklendi");
            (k.yollar.clone(), k.tamam.clone())
        };
        let baslangic: Vec<Baslangic> = yollar
            .iter()
            .zip(&tamam)
            .map(|(y, t)| match (y, t) {
                (None, _) => Baslangic::Atla,
                (Some(_), true) => Baslangic::Tamam,
                (Some(y), false) => Baslangic::Ofset(std::fs::metadata(parca_yolu(y)).map(|m| m.len()).unwrap_or(0)),
            })
            .collect();
        kontrol_yaz(&mut w, &Kontrol::Kabul { baslangic }).await?;

        let toplam_onceki = |tamam: &[bool]| -> u64 {
            dosyalar.iter().zip(tamam).filter(|(_, t)| **t).map(|(d, _)| d.boyut).sum()
        };
        let mut tamam = tamam;
        let mut acik: Option<(u32, tokio::fs::File, blake3::Hasher, u64)> = None;
        let mut ilerleme = Ilerleme::yeni();
        loop {
            if bay.bekle().await {
                // Alıcı iptal etti.
                drop(acik.take());
                self.yarimlari_sil(&anahtar).await;
                baglanti.close(KAPAT_IPTAL.into(), b"iptal");
                self.ic.aktarim.kollar.lock().expect("kilit").remove(&id);
                self.olay(Olay::AktarimBitti { aktarim: id, sonuc: AktarimSonucu::Iptal }).await;
                return Ok(());
            }
            let cerceve = match cerceve_oku(&mut r).await {
                Ok(c) => c,
                Err(e) => {
                    drop(acik.take());
                    self.ic.aktarim.kollar.lock().expect("kilit").remove(&id);
                    if karsi_iptal_etti(baglanti) {
                        self.yarimlari_sil(&anahtar).await;
                        self.olay(Olay::AktarimBitti { aktarim: id, sonuc: AktarimSonucu::Iptal }).await;
                    } else {
                        // Yarım dosyalar kalır: gönderen yeniden bağlanırsa oradan sürer.
                        self.olay(Olay::AktarimBitti {
                            aktarim: id,
                            sonuc: AktarimSonucu::Hata(format!("Bağlantı koptu ({e:#}). Gönderen yeniden denerse kaldığı yerden sürer.")),
                        })
                        .await;
                    }
                    return Ok(());
                }
            };
            match cerceve {
                Cerceve::Kontrol(Kontrol::DosyaBasi { indeks, ofset }) => {
                    let Some(Some(son)) = yollar.get(indeks as usize) else { anyhow::bail!("geçersiz dosya") };
                    let parca = parca_yolu(son);
                    if let Some(k) = son.parent() {
                        tokio::fs::create_dir_all(k).await.context("klasör oluşturulamadı")?;
                    }
                    let mut dosya = tokio::fs::OpenOptions::new()
                        .create(true)
                        .read(true)
                        .write(true)
                        .truncate(false)
                        .open(&parca)
                        .await
                        .context("dosya yazılamadı")?;
                    dosya.set_len(ofset).await?;
                    let mut ozet = blake3::Hasher::new();
                    // Kaldığı yerden: var olan kısmın özetini çıkar.
                    let mut tampon = vec![0u8; PARCA];
                    let mut okunan = 0u64;
                    while okunan < ofset {
                        let n = (ofset - okunan).min(PARCA as u64) as usize;
                        dosya.read_exact(&mut tampon[..n]).await?;
                        ozet.update(&tampon[..n]);
                        okunan += n as u64;
                    }
                    dosya.seek(std::io::SeekFrom::Start(ofset)).await?;
                    acik = Some((indeks, dosya, ozet, ofset));
                }
                Cerceve::Veri(veri) => {
                    #[cfg(test)]
                    if let Some((_, d, _, yazilan)) = acik.as_mut() {
                        let sinir = self.ic.aktarim.test_kopar.load(Ordering::Relaxed);
                        if sinir > 0 && *yazilan >= sinir {
                            self.ic.aktarim.test_kopar.store(0, Ordering::Relaxed);
                            d.flush().await?;
                            baglanti.close(7u32.into(), b"test kopma");
                            anyhow::bail!("test kopması");
                        }
                    }
                    let Some((indeks, dosya, ozet, yazilan)) = acik.as_mut() else { anyhow::bail!("beklenmeyen veri") };
                    dosya.write_all(&veri).await.context("diske yazılamadı")?;
                    ozet.update(&veri);
                    *yazilan += veri.len() as u64;
                    if ilerleme.zamani_geldi() {
                        let a = toplam_onceki(&tamam) + *yazilan;
                        self.olay(Olay::AktarimIlerleme { aktarim: id, aktarilan: a, dosya: *indeks }).await;
                    }
                }
                Cerceve::Kontrol(Kontrol::Bitti { indeks, ozet: beklenen }) => {
                    let Some((i, mut dosya, ozet, _)) = acik.take() else { anyhow::bail!("beklenmeyen bitiş") };
                    anyhow::ensure!(i == indeks, "karışık dosya sırası");
                    dosya.flush().await?;
                    dosya.sync_all().await?;
                    drop(dosya);
                    let son = yollar[i as usize].clone().expect("açılan dosyanın yolu var");
                    let parca = parca_yolu(&son);
                    let dogru = ozet.finalize().as_bytes() == &beklenen;
                    let sonuc = if dogru {
                        // Bu arada aynı adda dosya oluştuysa üstüne yazma.
                        let hedef = if son.exists() { bos_ad_bul(&son) } else { son.clone() };
                        match tokio::fs::rename(&parca, &hedef).await {
                            Ok(()) => {
                                tamam[i as usize] = true;
                                if let Some(k) = self.ic.aktarim.gelenler.lock().await.get_mut(&anahtar) {
                                    k.tamam[i as usize] = true;
                                }
                                DosyaSonucu::Tamam { yol: Some(hedef) }
                            }
                            Err(e) => DosyaSonucu::Hatali(format!("Taşınamadı: {e}")),
                        }
                    } else {
                        let _ = tokio::fs::remove_file(&parca).await;
                        DosyaSonucu::Hatali("Doğrulama tutmadı; yeniden deneniyor".into())
                    };
                    kontrol_yaz(&mut w, &Kontrol::Sonuc { indeks, dogru }).await?;
                    self.olay(Olay::AktarimIlerleme { aktarim: id, aktarilan: toplam_onceki(&tamam), dosya: indeks })
                        .await;
                    self.olay(Olay::DosyaBitti { aktarim: id, indeks, sonuc }).await;
                }
                Cerceve::Kontrol(Kontrol::Atlandi { indeks, sebep }) => {
                    if let Some((i, ..)) = &acik {
                        if *i == indeks {
                            acik = None;
                        }
                    }
                    if let Some(Some(son)) = yollar.get(indeks as usize) {
                        let _ = tokio::fs::remove_file(parca_yolu(son)).await;
                    }
                    let sonuc = DosyaSonucu::Atlandi(format!("Gönderen okuyamadı: {sebep}"));
                    self.olay(Olay::DosyaBitti { aktarim: id, indeks, sonuc }).await;
                }
                Cerceve::Kontrol(Kontrol::Son) => {
                    self.ic.aktarim.gelenler.lock().await.remove(&anahtar);
                    self.ic.aktarim.kollar.lock().expect("kilit").remove(&id);
                    let _ = w.finish();
                    baglanti.close(0u32.into(), b"tamam");
                    self.olay(Olay::AktarimBitti { aktarim: id, sonuc: AktarimSonucu::Tamam }).await;
                    return Ok(());
                }
                Cerceve::Kontrol(_) => anyhow::bail!("beklenmeyen çerçeve"),
            }
        }
    }

    /// İptal edilen aktarımın yarım parçalarını siler (tamamlanmış dosyalara dokunmaz).
    async fn yarimlari_sil(&self, anahtar: &(EndpointId, u64)) {
        if let Some(k) = self.ic.aktarim.gelenler.lock().await.remove(anahtar) {
            for (y, t) in k.yollar.iter().zip(&k.tamam) {
                if let (Some(y), false) = (y, t) {
                    let _ = tokio::fs::remove_file(parca_yolu(y)).await;
                }
            }
        }
    }
}

enum Yollama {
    Dogru,
    Bozuk,
    Atlandi(String),
    Iptal,
}

#[cfg(test)]
mod testler {
    use super::*;
    use crate::testler_ortak::{eslesmis_cift, olay_bekle};

    fn rastgele(boyut: usize, tohum: u8) -> Vec<u8> {
        (0..boyut).map(|i| (i as u32).wrapping_mul(2654435761).rotate_left(tohum as u32) as u8).collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn klasor_ve_dosyalar_gider_okunamayan_atlanir() {
        let (a, b, mut rx_a, mut rx_b) = eslesmis_cift().await;
        let kaynak = tempfile::tempdir().unwrap();
        let hedef = tempfile::tempdir().unwrap();
        b.indirme_klasoru_ayarla(hedef.path().to_path_buf());
        b.guvenilir(a.id(), true);
        let buyuk = rastgele(3 * 1024 * 1024 + 17, 3);
        std::fs::write(kaynak.path().join("büyük.bin"), &buyuk).unwrap();
        std::fs::create_dir_all(kaynak.path().join("Tatil/Gün 1")).unwrap();
        std::fs::write(kaynak.path().join("Tatil/Gün 1/foto.jpg"), b"jpg").unwrap();
        std::fs::write(kaynak.path().join("bos.txt"), b"").unwrap();
        let (mut kaynaklar, _) =
            topla_test(&[kaynak.path().join("büyük.bin"), kaynak.path().join("Tatil"), kaynak.path().join("bos.txt")]);
        kaynaklar.insert(1, Kaynak { yol: kaynak.path().join("olmayan.txt"), ad: "olmayan.txt".into(), boyut: 5 });

        // Arayüz gibi tokio dışındaki bir iş parçacığından başlat.
        let a2 = a.clone();
        let hedef_id = b.id();
        let id = std::thread::spawn(move || a2.dosya_gonder(hedef_id, kaynaklar)).join().unwrap();
        let bitis = olay_bekle(&mut rx_a, |o| matches!(o, Olay::AktarimBitti { aktarim, .. } if *aktarim == id)).await;
        assert!(matches!(bitis, Olay::AktarimBitti { sonuc: AktarimSonucu::Tamam, .. }), "{bitis:?}");
        olay_bekle(&mut rx_b, |o| matches!(o, Olay::AktarimBitti { sonuc: AktarimSonucu::Tamam, .. })).await;

        assert_eq!(std::fs::read(hedef.path().join("büyük.bin")).unwrap(), buyuk);
        assert_eq!(std::fs::read(hedef.path().join("Tatil/Gün 1/foto.jpg")).unwrap(), b"jpg");
        assert_eq!(std::fs::read(hedef.path().join("bos.txt")).unwrap(), b"");
        assert!(!hedef.path().join("olmayan.txt").exists());
        assert!(!parca_yolu(&hedef.path().join("büyük.bin")).exists());
        a.kapat().await;
        b.kapat().await;
    }

    fn topla_test(y: &[PathBuf]) -> (Vec<Kaynak>, Vec<(PathBuf, String)>) {
        tirtil_files::topla(y)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn arkadas_sorulur_reddedilirse_gitmez() {
        let (a, b, mut rx_a, mut rx_b) = eslesmis_cift().await;
        let kaynak = tempfile::tempdir().unwrap();
        let hedef = tempfile::tempdir().unwrap();
        b.indirme_klasoru_ayarla(hedef.path().to_path_buf());
        std::fs::write(kaynak.path().join("x.txt"), b"merhaba").unwrap();
        let (k, _) = topla_test(&[kaynak.path().join("x.txt")]);
        let id = a.dosya_gonder(b.id(), k);
        let teklif = olay_bekle(&mut rx_b, |o| matches!(o, Olay::AktarimTeklifi { .. })).await;
        let Olay::AktarimTeklifi { aktarim, dosyalar, .. } = teklif else { unreachable!() };
        assert_eq!(dosyalar, vec![DosyaBilgi { ad: "x.txt".into(), boyut: 7 }]);
        b.aktarim_yanitla(aktarim, false);
        let bitis = olay_bekle(&mut rx_a, |o| matches!(o, Olay::AktarimBitti { aktarim, .. } if *aktarim == id)).await;
        assert!(matches!(bitis, Olay::AktarimBitti { sonuc: AktarimSonucu::Reddedildi(_), .. }), "{bitis:?}");
        assert!(!hedef.path().join("x.txt").exists());
        a.kapat().await;
        b.kapat().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn kopunca_kaldigi_yerden_surer() {
        let (a, b, mut rx_a, mut rx_b) = eslesmis_cift().await;
        let kaynak = tempfile::tempdir().unwrap();
        let hedef = tempfile::tempdir().unwrap();
        b.indirme_klasoru_ayarla(hedef.path().to_path_buf());
        b.guvenilir(a.id(), true);
        let veri = rastgele(6 * 1024 * 1024 + 5, 7);
        std::fs::write(kaynak.path().join("v.bin"), &veri).unwrap();
        let (k, _) = topla_test(&[kaynak.path().join("v.bin")]);
        // 2 MB yazıldıktan sonra bağlantı kopsun.
        b.ic.aktarim.test_kopar.store(2 * 1024 * 1024, Ordering::Relaxed);
        let id = a.dosya_gonder(b.id(), k);
        let kopma = olay_bekle(&mut rx_b, |o| matches!(o, Olay::AktarimBitti { .. })).await;
        assert!(matches!(kopma, Olay::AktarimBitti { sonuc: AktarimSonucu::Hata(_), .. }), "{kopma:?}");
        let yarim = std::fs::metadata(parca_yolu(&hedef.path().join("v.bin"))).unwrap().len();
        assert!(yarim > 0 && yarim < veri.len() as u64);
        // Gönderen yeniden bağlanır; ikinci başlangıçta kaldığı yerden sürer.
        let yeniden = olay_bekle(&mut rx_b, |o| matches!(o, Olay::AktarimBasladi { .. })).await;
        assert!(matches!(yeniden, Olay::AktarimBasladi { aktarim, .. } if aktarim == id));
        let bitis = olay_bekle(&mut rx_a, |o| matches!(o, Olay::AktarimBitti { aktarim, .. } if *aktarim == id)).await;
        assert!(matches!(bitis, Olay::AktarimBitti { sonuc: AktarimSonucu::Tamam, .. }), "{bitis:?}");
        assert_eq!(std::fs::read(hedef.path().join("v.bin")).unwrap(), veri);
        a.kapat().await;
        b.kapat().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn alici_iptal_edince_yarim_silinir_tekrar_denenmez() {
        let (a, b, mut rx_a, mut rx_b) = eslesmis_cift().await;
        let kaynak = tempfile::tempdir().unwrap();
        let hedef = tempfile::tempdir().unwrap();
        b.indirme_klasoru_ayarla(hedef.path().to_path_buf());
        b.guvenilir(a.id(), true);
        std::fs::write(kaynak.path().join("v.bin"), rastgele(8 * 1024 * 1024, 1)).unwrap();
        let (k, _) = topla_test(&[kaynak.path().join("v.bin")]);
        let id = a.dosya_gonder(b.id(), k);
        olay_bekle(&mut rx_b, |o| matches!(o, Olay::AktarimIlerleme { aktarilan, .. } if *aktarilan > 0)).await;
        b.aktarim_iptal(id);
        let bitis = olay_bekle(&mut rx_a, |o| matches!(o, Olay::AktarimBitti { aktarim, .. } if *aktarim == id)).await;
        assert!(matches!(bitis, Olay::AktarimBitti { sonuc: AktarimSonucu::Iptal, .. }), "{bitis:?}");
        olay_bekle(&mut rx_b, |o| matches!(o, Olay::AktarimBitti { sonuc: AktarimSonucu::Iptal, .. })).await;
        assert!(!parca_yolu(&hedef.path().join("v.bin")).exists());
        assert!(!hedef.path().join("v.bin").exists());
        a.kapat().await;
        b.kapat().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn duraklatinca_durur_devam_edince_biter() {
        let (a, b, mut rx_a, mut rx_b) = eslesmis_cift().await;
        let kaynak = tempfile::tempdir().unwrap();
        let hedef = tempfile::tempdir().unwrap();
        b.indirme_klasoru_ayarla(hedef.path().to_path_buf());
        b.guvenilir(a.id(), true);
        let veri = rastgele(8 * 1024 * 1024, 9);
        std::fs::write(kaynak.path().join("v.bin"), &veri).unwrap();
        let (k, _) = topla_test(&[kaynak.path().join("v.bin")]);
        let id = a.dosya_gonder(b.id(), k);
        olay_bekle(&mut rx_b, |o| matches!(o, Olay::AktarimIlerleme { aktarilan, .. } if *aktarilan > 0)).await;
        a.aktarim_duraklat(id, true);
        tokio::time::sleep(Duration::from_millis(600)).await;
        let once = std::fs::metadata(parca_yolu(&hedef.path().join("v.bin"))).map(|m| m.len()).unwrap_or(0);
        tokio::time::sleep(Duration::from_millis(800)).await;
        let sonra = std::fs::metadata(parca_yolu(&hedef.path().join("v.bin"))).map(|m| m.len()).unwrap_or(0);
        assert_eq!(once, sonra, "duraklatılmışken veri akmaya devam etti");
        assert!(sonra < veri.len() as u64);
        a.aktarim_duraklat(id, false);
        let bitis = olay_bekle(&mut rx_a, |o| matches!(o, Olay::AktarimBitti { aktarim, .. } if *aktarim == id)).await;
        assert!(matches!(bitis, Olay::AktarimBitti { sonuc: AktarimSonucu::Tamam, .. }), "{bitis:?}");
        assert_eq!(std::fs::read(hedef.path().join("v.bin")).unwrap(), veri);
        a.kapat().await;
        b.kapat().await;
    }
}

