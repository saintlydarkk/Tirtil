//! tirtil-contacts — eşleşmiş kişiler (kendi cihazların ve arkadaşların), engelleme ve durum.
//!
//! Kişiler ayar klasöründe `kisiler.toml` dosyasında okunabilir biçimde durur.
//! Dosya önce geçici bir dosyaya yazılıp sonra yerine taşınır: yazma yarıda kesilse bile bozulmaz.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Kullanıcının durumu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Durum {
    #[default]
    Cevrimici,
    Mesgul,
    Uzakta,
    /// Çevrimdışı görünür ama mesajları almaya devam eder.
    Gorunmez,
    Cevrimdisi,
}

impl Durum {
    /// Arkadaşlara gösterilecek durum. Görünmez, dışarıya çevrimdışı olarak yansır.
    pub fn disaridan_gorunen(self) -> Durum {
        match self {
            Durum::Gorunmez => Durum::Cevrimdisi,
            d => d,
        }
    }

    /// Kullanıcının seçebileceği durumlar (Çevrimdışı seçilemez; programı kapatınca olur).
    pub const SECILEBILIR: [Durum; 4] = [Durum::Cevrimici, Durum::Mesgul, Durum::Uzakta, Durum::Gorunmez];

    pub fn ad(self) -> &'static str {
        match self {
            Durum::Cevrimici => "Çevrimiçi",
            Durum::Mesgul => "Meşgul",
            Durum::Uzakta => "Uzakta",
            Durum::Gorunmez => "Görünmez",
            Durum::Cevrimdisi => "Çevrimdışı",
        }
    }

    /// Ayar dosyasındaki yazımdan (ör. "mesgul") okur.
    pub fn ayardan(metin: &str) -> Durum {
        match metin.trim().to_lowercase().as_str() {
            "mesgul" | "meşgul" => Durum::Mesgul,
            "uzakta" => Durum::Uzakta,
            "gorunmez" | "görünmez" => Durum::Gorunmez,
            _ => Durum::Cevrimici,
        }
    }
}

/// Bir arkadaş için ayrı izinler.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ArkadasIzinleri {
    /// Bu arkadaştan kabul edilecek en büyük dosya (bayt). `None` = sınırsız.
    pub en_buyuk_dosya: Option<u64>,
    /// Durumumu bu arkadaş görebilsin mi.
    pub durumumu_gorsun: bool,
}

impl Default for ArkadasIzinleri {
    fn default() -> Self {
        Self { en_buyuk_dosya: None, durumumu_gorsun: true }
    }
}

/// Eşleşmiş kişinin türü.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Tur {
    /// Senin başka bir cihazın: tam güven.
    BenimCihazim,
    /// Başka birinin cihazı: dosyalar gelmeden önce sorulur.
    #[default]
    Arkadas,
}

impl Tur {
    pub fn ad(self) -> &'static str {
        match self {
            Tur::BenimCihazim => "Benim cihazım",
            Tur::Arkadas => "Arkadaş",
        }
    }

    pub fn diger(self) -> Tur {
        match self {
            Tur::BenimCihazim => Tur::Arkadas,
            Tur::Arkadas => Tur::BenimCihazim,
        }
    }
}

fn cevrimdisi() -> Durum {
    Durum::Cevrimdisi
}

/// Eşleşmiş bir kişi (kendi cihazın ya da bir arkadaşın cihazı).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Arkadas {
    /// Cihaz kimliği (açık anahtar, metin olarak).
    pub id: String,
    /// Karşı tarafın kendine verdiği ad.
    pub ad: String,
    /// Senin verdiğin takma ad (varsa listede bu görünür).
    #[serde(default)]
    pub takma_ad: Option<String>,
    /// Listede bulunduğu klasör ("Aile", "Oyun" gibi).
    #[serde(default)]
    pub klasor: Option<String>,
    #[serde(default)]
    pub tur: Tur,
    /// Anlık durum (kaydedilmez; ağdan gelir). Program açılırken çevrimdışı sayılır.
    #[serde(skip, default = "cevrimdisi")]
    pub durum: Durum,
    #[serde(default)]
    pub engelli: bool,
    #[serde(default)]
    pub izinler: ArkadasIzinleri,
    /// Eşleşme zamanı (Unix ms).
    #[serde(default)]
    pub eslesme_ms: u64,
    /// En son ev ağında görüldüğü an (Unix ms).
    #[serde(default)]
    pub son_gorulme_ms: Option<u64>,
}

impl Arkadas {
    pub fn yeni(id: impl Into<String>, ad: impl Into<String>, tur: Tur, eslesme_ms: u64) -> Self {
        Self {
            id: id.into(),
            ad: ad.into(),
            takma_ad: None,
            klasor: None,
            tur,
            durum: Durum::Cevrimdisi,
            engelli: false,
            izinler: ArkadasIzinleri::default(),
            eslesme_ms,
            son_gorulme_ms: None,
        }
    }

    /// Listede gösterilecek ad: takma ad varsa o, yoksa kendi adı.
    pub fn gorunen_ad(&self) -> &str {
        match &self.takma_ad {
            Some(t) if !t.trim().is_empty() => t,
            _ => &self.ad,
        }
    }
}

/// Arkadaş silinirken geçmişe ne olacağı. Her seferinde kullanıcıya sorulur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SilmeSecimi {
    GecmisiSakla,
    GecmisiSil,
}

/// Bütün eşleşmiş kişiler.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rehber {
    #[serde(default, rename = "kisi")]
    pub kisiler: Vec<Arkadas>,
}

/// Rehber dosyası okunamadı ya da yazılamadı.
#[derive(Debug)]
pub enum RehberHatasi {
    Okuma(std::io::Error),
    Bicim(toml::de::Error),
    Yazma(std::io::Error),
}

impl std::fmt::Display for RehberHatasi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RehberHatasi::Okuma(e) => write!(f, "kişiler dosyası okunamadı: {e}"),
            RehberHatasi::Bicim(e) => write!(f, "kişiler dosyası bozuk: {e}"),
            RehberHatasi::Yazma(e) => write!(f, "kişiler dosyası yazılamadı: {e}"),
        }
    }
}

impl std::error::Error for RehberHatasi {}

impl Rehber {
    /// Dosyadan okur. Dosya yoksa boş rehber döner.
    pub fn yukle(yol: &Path) -> Result<Self, RehberHatasi> {
        if !yol.exists() {
            return Ok(Self::default());
        }
        let metin = std::fs::read_to_string(yol).map_err(RehberHatasi::Okuma)?;
        toml::from_str(&metin).map_err(RehberHatasi::Bicim)
    }

    /// Dosyaya yazar: önce `.gecici` dosyasına, sonra yerine taşır.
    pub fn kaydet(&self, yol: &Path) -> Result<(), RehberHatasi> {
        if let Some(k) = yol.parent() {
            std::fs::create_dir_all(k).map_err(RehberHatasi::Yazma)?;
        }
        let metin = format!(
            "# Tırtıl — eşleşmiş kişiler. Program bu dosyayı kendisi yazar.\n\n{}",
            toml::to_string_pretty(self).expect("rehber her zaman TOML'a çevrilebilir")
        );
        let gecici = yol.with_extension("toml.gecici");
        std::fs::write(&gecici, metin).map_err(RehberHatasi::Yazma)?;
        std::fs::rename(&gecici, yol).map_err(RehberHatasi::Yazma)
    }

    pub fn bul(&self, id: &str) -> Option<&Arkadas> {
        self.kisiler.iter().find(|k| k.id == id)
    }

    pub fn bul_mut(&mut self, id: &str) -> Option<&mut Arkadas> {
        self.kisiler.iter_mut().find(|k| k.id == id)
    }

    /// Yeni eşleşmeyi ekler; aynı cihaz zaten varsa adını, türünü ve zamanını günceller
    /// (takma adı ve izinleri korunur, engeli kalkar).
    pub fn ekle_veya_guncelle(&mut self, yeni: Arkadas) {
        match self.bul_mut(&yeni.id) {
            Some(k) => {
                k.ad = yeni.ad;
                k.tur = yeni.tur;
                k.eslesme_ms = yeni.eslesme_ms;
                k.engelli = false;
            }
            None => self.kisiler.push(yeni),
        }
    }

    /// Kişiyi siler. Silindiyse `true`.
    pub fn kaldir(&mut self, id: &str) -> bool {
        let once = self.kisiler.len();
        self.kisiler.retain(|k| k.id != id);
        self.kisiler.len() != once
    }

    /// Mesaj kabul edilecek cihazlar: eşleşmiş ve engellenmemiş olanlar.
    pub fn izinli_idler(&self) -> impl Iterator<Item = &str> {
        self.kisiler.iter().filter(|k| !k.engelli).map(|k| k.id.as_str())
    }
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn kaydet_yukle_gidis_donus() {
        let klasor = tempfile::tempdir().unwrap();
        let yol = klasor.path().join("kisiler.toml");
        let mut r = Rehber::default();
        let mut a = Arkadas::yeni("abc", "Ahmet · PC", Tur::Arkadas, 1);
        a.takma_ad = Some("Ahmet".into());
        r.ekle_veya_guncelle(a);
        r.ekle_veya_guncelle(Arkadas::yeni("def", "Mac M4", Tur::BenimCihazim, 2));
        r.kaydet(&yol).unwrap();
        assert!(!yol.with_extension("toml.gecici").exists());

        let r2 = Rehber::yukle(&yol).unwrap();
        assert_eq!(r2.kisiler.len(), 2);
        assert_eq!(r2.bul("abc").unwrap().gorunen_ad(), "Ahmet");
        assert_eq!(r2.bul("def").unwrap().tur, Tur::BenimCihazim);
        assert_eq!(r2.bul("def").unwrap().durum, Durum::Cevrimdisi);
    }

    #[test]
    fn yeniden_eslesme_takma_adi_korur_engeli_kaldirir() {
        let mut r = Rehber::default();
        let mut a = Arkadas::yeni("abc", "Eski ad", Tur::Arkadas, 1);
        a.takma_ad = Some("Kanka".into());
        a.engelli = true;
        r.kisiler.push(a);
        r.ekle_veya_guncelle(Arkadas::yeni("abc", "Yeni ad", Tur::BenimCihazim, 5));
        let k = r.bul("abc").unwrap();
        assert_eq!(k.ad, "Yeni ad");
        assert_eq!(k.gorunen_ad(), "Kanka");
        assert!(!k.engelli);
        assert_eq!(r.kisiler.len(), 1);
    }

    #[test]
    fn engelliler_izinli_degil() {
        let mut r = Rehber::default();
        r.kisiler.push(Arkadas::yeni("a", "A", Tur::Arkadas, 0));
        let mut b = Arkadas::yeni("b", "B", Tur::Arkadas, 0);
        b.engelli = true;
        r.kisiler.push(b);
        assert_eq!(r.izinli_idler().collect::<Vec<_>>(), vec!["a"]);
        assert!(r.kaldir("a"));
        assert!(!r.kaldir("a"));
    }

    #[test]
    fn olmayan_dosya_bos_rehber() {
        let r = Rehber::yukle(Path::new("/olmayan/klasor/kisiler.toml")).unwrap();
        assert!(r.kisiler.is_empty());
    }

    #[test]
    fn bos_takma_ad_kendi_adini_gosterir() {
        let mut a = Arkadas::yeni("x", "PC", Tur::Arkadas, 0);
        a.takma_ad = Some("  ".into());
        assert_eq!(a.gorunen_ad(), "PC");
    }
}
