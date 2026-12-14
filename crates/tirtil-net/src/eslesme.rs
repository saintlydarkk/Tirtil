//! Cihaz eşleştirme: 6 haneli kod + SPAKE2.
//!
//! Akış (A kodu gösteren, B kodu giren cihaz):
//! 1. A "eşleşmeye açık" olur ve rastgele bir kod gösterir (2 dk geçerli).
//! 2. B, A'ya `tirtil/eslesme/1` protokolüyle bağlanır, SPAKE2'nin ilk mesajını yollar.
//! 3. A kendi SPAKE2 mesajını yollar. İki taraf da aynı kodu girdiyse aynı gizli anahtarı bulur.
//! 4. B, anahtardan türettiği onay etiketini yollar; A doğrular. Yanlışsa deneme hakkı azalır.
//! 5. A kendi onay etiketini ve adını yollar; B doğrular. İki taraf da birbirini izinli listesine ekler.
//!
//! Kod ağda hiçbir zaman açık gitmez. Ağı dinleyen biri kodu öğrenemez, çevrimdışı tahmin de
//! edemez: her tahmin için A'ya gerçekten bağlanması gerekir, A da 3 yanlıştan sonra kodu iptal eder.
//! SPAKE2 kimlikleri iki cihazın açık anahtarlarına bağlıdır; QUIC/TLS de bu anahtarları doğrular.
//! Böylece araya giren biri, kodu bilse bile başka bir cihaz kimliğiyle eşleşmeyi tamamlayamaz.

use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use spake2::{Ed25519Group, Identity, Password, Spake2};

/// Eşleştirme protokolünün kimliği.
pub const ESLESME_ALPN: &[u8] = b"tirtil/eslesme/1";
/// Kodun geçerlilik süresi.
pub const KOD_SURESI: Duration = Duration::from_secs(120);
/// Bu kadar yanlış denemeden sonra kod iptal edilir.
pub const EN_FAZLA_DENEME: u8 = 3;
/// Bütün eşleştirme konuşması bu sürede bitmeli.
pub(crate) const KONUSMA_SURESI: Duration = Duration::from_secs(15);
/// Bir çerçevenin en büyük boyutu.
const EN_BUYUK_CERCEVE: usize = 4096;

/// Kodu gösteren cihazdaki açık eşleştirme oturumu.
#[derive(Debug, Clone)]
pub(crate) struct Oturum {
    pub kod: String,
    pub bitis: Instant,
    pub yanlis: u8,
}

impl Oturum {
    pub fn yeni(kod: String) -> Self {
        Self { kod, bitis: Instant::now() + KOD_SURESI, yanlis: 0 }
    }

    pub fn gecerli(&self) -> bool {
        Instant::now() < self.bitis && self.yanlis < EN_FAZLA_DENEME
    }
}

/// Eşleştirme neden olmadı?
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RedSebebi {
    /// Karşı cihazda şu an açık bir eşleştirme kodu yok (ya da süresi doldu).
    KodAcikDegil,
    /// Kod yanlış. Kaç deneme hakkı kaldı.
    YanlisKod { kalan: u8 },
    /// Çok fazla yanlış deneme: kod iptal edildi.
    KodIptal,
    /// Bu cihaz seni engellemiş.
    Engelli,
}

impl std::fmt::Display for RedSebebi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RedSebebi::KodAcikDegil => write!(f, "Karşı cihazda açık bir eşleştirme kodu yok"),
            RedSebebi::YanlisKod { kalan } => write!(f, "Kod yanlış. {kalan} deneme hakkı kaldı"),
            RedSebebi::KodIptal => write!(f, "Çok fazla yanlış deneme: kod iptal edildi"),
            RedSebebi::Engelli => write!(f, "Bu cihazla eşleşilemiyor"),
        }
    }
}

/// Eşleştirme konuşmasının çerçeveleri.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Cerceve {
    /// B → A: SPAKE2 mesajı ve B'nin adı.
    Baslat { pake: Vec<u8>, ad: String },
    /// A → B: SPAKE2 mesajı.
    Pake { pake: Vec<u8> },
    /// B → A: B'nin onay etiketi.
    OnayB { etiket: [u8; 32] },
    /// A → B: A'nın onay etiketi ve adı. Eşleşme tamam.
    Tamam { etiket: [u8; 32], ad: String },
    /// Reddedildi.
    Red(RedSebebi),
}

/// Rastgele 6 haneli kod (000000–999999), işletim sisteminin rastgele üreteciyle.
pub fn kod_uret() -> String {
    // iroh'un anahtar üreteci işletim sisteminin güvenli rastgele kaynağını kullanır.
    let anahtar = iroh::SecretKey::generate();
    let b = anahtar.to_bytes();
    let sayi = u64::from_le_bytes(b[..8].try_into().expect("8 bayt")) % 1_000_000;
    format!("{sayi:06}")
}

pub(crate) fn pake_baslat(
    gosteren: bool,
    kod: &str,
    a_id: &[u8; 32],
    b_id: &[u8; 32],
) -> (Spake2<Ed25519Group>, Vec<u8>) {
    let parola = Password::new(kod.as_bytes());
    let (a, b) = (Identity::new(a_id), Identity::new(b_id));
    if gosteren {
        Spake2::<Ed25519Group>::start_a(&parola, &a, &b)
    } else {
        Spake2::<Ed25519Group>::start_b(&parola, &a, &b)
    }
}

/// Ortak anahtardan bir tarafın onay etiketini türetir.
pub(crate) fn etiket(anahtar: &[u8], taraf: &str) -> [u8; 32] {
    let mut k = [0u8; 32];
    let uzunluk = anahtar.len().min(32);
    k[..uzunluk].copy_from_slice(&anahtar[..uzunluk]);
    *blake3::keyed_hash(&k, format!("tirtil-eslesme-onay-{taraf}").as_bytes()).as_bytes()
}

/// Etiketleri sabit sürede karşılaştırır (zamanlama sızıntısı olmasın).
pub(crate) fn esit(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter().zip(b).fold(0u8, |f, (x, y)| f | (x ^ y)) == 0
}

pub(crate) async fn yaz(akis: &mut iroh::endpoint::SendStream, c: &Cerceve) -> Result<()> {
    let veri = postcard::to_stdvec(c).context("çerçeve kodlanamadı")?;
    akis.write_all(&(veri.len() as u32).to_le_bytes()).await.context("yazılamadı")?;
    akis.write_all(&veri).await.context("yazılamadı")?;
    Ok(())
}

pub(crate) async fn oku(akis: &mut iroh::endpoint::RecvStream) -> Result<Cerceve> {
    let mut uzunluk = [0u8; 4];
    akis.read_exact(&mut uzunluk).await.context("bağlantı kesildi")?;
    let uzunluk = u32::from_le_bytes(uzunluk) as usize;
    anyhow::ensure!(uzunluk <= EN_BUYUK_CERCEVE, "çerçeve çok büyük");
    let mut veri = vec![0u8; uzunluk];
    akis.read_exact(&mut veri).await.context("bağlantı kesildi")?;
    postcard::from_bytes(&veri).context("bozuk çerçeve")
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn ayni_kodla_ayni_anahtar_farkli_kodla_farkli() {
        let a_id = [1u8; 32];
        let b_id = [2u8; 32];
        let (sa, ma) = pake_baslat(true, "482917", &a_id, &b_id);
        let (sb, mb) = pake_baslat(false, "482917", &a_id, &b_id);
        let ka = sa.finish(&mb).unwrap();
        let kb = sb.finish(&ma).unwrap();
        assert_eq!(ka, kb);
        assert!(esit(&etiket(&ka, "b"), &etiket(&kb, "b")));
        assert!(!esit(&etiket(&ka, "a"), &etiket(&kb, "b")));

        let (sa, ma) = pake_baslat(true, "482917", &a_id, &b_id);
        let (sb, mb) = pake_baslat(false, "482918", &a_id, &b_id);
        let ka = sa.finish(&mb).unwrap();
        let kb = sb.finish(&ma).unwrap();
        assert_ne!(ka, kb);
    }

    #[test]
    fn kimlik_degisirse_anahtar_tutmaz() {
        let (sa, ma) = pake_baslat(true, "111111", &[1u8; 32], &[2u8; 32]);
        let (sb, mb) = pake_baslat(false, "111111", &[1u8; 32], &[3u8; 32]);
        assert_ne!(sa.finish(&mb).unwrap(), sb.finish(&ma).unwrap());
    }

    #[test]
    fn kod_alti_hane() {
        for _ in 0..50 {
            let k = kod_uret();
            assert_eq!(k.len(), 6);
            assert!(k.chars().all(|c| c.is_ascii_digit()));
        }
    }
}
