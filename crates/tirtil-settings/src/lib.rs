//! tirtil-settings — katmanlı ayarlar.
//!
//! 1. Varsayılanlar (bu dosyadaki `Default` uygulamaları)
//! 2. `ayarlar.toml` (kullanıcının elle düzenlediği dosya)
//! 3. `[gelistirici]` bölümü (geliştirici ayarları ekranı)
//!
//! Dosyada yazılmayan her alan varsayılanını kullanır (`#[serde(default)]`).
//! Dosya bozuksa uygulama çökmez: hata döner, varsayılanlarla devam edilir.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Ayarlar {
    pub genel: Genel,
    pub acilis: Acilis,
    pub aktarim: Aktarim,
    pub ag: Ag,
    pub bildirim: Bildirim,
    pub gelistirici: Gelistirici,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Genel {
    pub ad: String,
    pub dil: String,
    pub tema: String,
    pub acilis_durumu: String,
    pub okundu_bilgisi: bool,
}

impl Default for Genel {
    fn default() -> Self {
        Self {
            ad: "Kullanıcı".into(),
            dil: "tr".into(),
            tema: "win98".into(),
            acilis_durumu: "cevrimici".into(),
            okundu_bilgisi: true,
        }
    }
}

/// Açılış animasyonu ve müziği.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Acilis {
    /// Küplerin tırtıla dönüştüğü açılış animasyonu oynasın mı
    pub animasyon: bool,
    /// Açılış müziği çalsın mı (animasyon kapalıysa çalmaz)
    pub muzik: bool,
    /// Müzik ses düzeyi (0.0 – 1.0)
    pub ses_duzeyi: f32,
}

impl Default for Acilis {
    fn default() -> Self {
        Self { animasyon: true, muzik: true, ses_duzeyi: 0.8 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Aktarim {
    pub sirali_kuyruk: bool,
    pub eszamanli_aktarim: u8,
    pub indirme_klasoru: String,
    pub yeniden_deneme: u8,
}

impl Default for Aktarim {
    fn default() -> Self {
        Self { sirali_kuyruk: true, eszamanli_aktarim: 2, indirme_klasoru: String::new(), yeniden_deneme: 3 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Ag {
    pub lan_kesfi: bool,
    pub relaylar: Vec<String>,
}

impl Default for Ag {
    fn default() -> Self {
        Self { lan_kesfi: true, relaylar: Vec::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Bildirim {
    pub ses: bool,
    pub mesaj_onizleme: bool,
}

impl Default for Bildirim {
    fn default() -> Self {
        Self { ses: true, mesaj_onizleme: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Gelistirici {
    pub acik: bool,
    pub log_seviyesi: String,
    pub yapay_gecikme_ms: u32,
    pub yapay_paket_kaybi: f32,
    pub guvenli_mod: bool,
}

impl Default for Gelistirici {
    fn default() -> Self {
        Self {
            acik: false,
            log_seviyesi: "bilgi".into(),
            yapay_gecikme_ms: 0,
            yapay_paket_kaybi: 0.0,
            guvenli_mod: false,
        }
    }
}

/// Ayar dosyası okunamazsa ne olduğunu anlatan hata.
#[derive(Debug)]
pub enum AyarHatasi {
    Okuma(std::io::Error),
    Bicim(toml::de::Error),
}

impl std::fmt::Display for AyarHatasi {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AyarHatasi::Okuma(e) => write!(f, "ayar dosyası okunamadı: {e}"),
            AyarHatasi::Bicim(e) => write!(f, "ayar dosyasında hatalı satır: {e}"),
        }
    }
}

impl Ayarlar {
    /// `ayarlar.toml` dosyasını okur. Dosya yoksa varsayılanları döndürür.
    pub fn yukle(yol: &Path) -> Result<Self, AyarHatasi> {
        if !yol.exists() {
            return Ok(Self::default());
        }
        let metin = std::fs::read_to_string(yol).map_err(AyarHatasi::Okuma)?;
        toml::from_str(&metin).map_err(AyarHatasi::Bicim)
    }

    /// Hata olursa uyarıyı döndürür ama varsayılanlarla devam eder — uygulama çökmez.
    pub fn yukle_veya_varsayilan(yol: &Path) -> (Self, Option<String>) {
        match Self::yukle(yol) {
            Ok(a) => (a, None),
            Err(e) => (Self::default(), Some(e.to_string())),
        }
    }
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn eksik_alanlar_varsayilani_kullanir() {
        let a: Ayarlar = toml::from_str("[genel]\nad = \"Faruk\"").unwrap();
        assert_eq!(a.genel.ad, "Faruk");
        assert_eq!(a.genel.tema, "win98");
        assert!(a.aktarim.sirali_kuyruk);
    }

    #[test]
    fn ornek_dosya_okunur() {
        let metin = include_str!("../../../ayarlar.ornek.toml");
        let a: Ayarlar = toml::from_str(metin).unwrap();
        assert_eq!(a.genel.dil, "tr");
        assert!(a.acilis.animasyon);
    }
}
