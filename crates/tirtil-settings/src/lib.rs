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
    pub gorunum: Gorunum,
    pub ses: Ses,
    pub gamepad: Gamepad,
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
    pub ses_duzeyi: f64,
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
    /// Bildirim gelince kısa bir ses çalsın mı
    pub ses: bool,
    /// Mesaj bildiriminde mesajın kendisi görünsün mü (kapalıysa yalnızca "Yeni mesaj")
    pub mesaj_onizleme: bool,
    /// Bildirimler açık mı
    pub acik: bool,
    /// Gelen mesajlar için bildirim
    pub mesaj: bool,
    /// Gelen dosya teklifleri ve biten aktarımlar için bildirim
    pub dosya: bool,
    /// Bildirimin çıkacağı köşe: "sag-alt", "sag-ust", "sol-alt", "sol-ust"
    pub kose: String,
    /// Bildirimin ekranda kalma süresi (saniye)
    pub sure_sn: u32,
}

impl Default for Bildirim {
    fn default() -> Self {
        Self { ses: true, mesaj_onizleme: true, acik: true, mesaj: true, dosya: true, kose: "sag-alt".into(), sure_sn: 6 }
    }
}

/// Görünüm: yazı tipi.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Gorunum {
    /// Programın yazı tipi (sistemde kurulu bir yazı tipi adı)
    pub yazi_tipi: String,
}

impl Default for Gorunum {
    fn default() -> Self {
        Self { yazi_tipi: "Trebuchet MS".into() }
    }
}

/// Gamepad (oyun kumandası).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Gamepad {
    /// Gamepad ile kullanım açık mı
    pub acik: bool,
    /// "otomatik", "xbox", "playstation" ya da "nintendo" (tuş simgeleri ve A/B yerleşimi)
    pub tur: String,
    /// Analog çubuğun tepki vermeye başladığı oran (0.1 – 0.6)
    pub olu_bolge: f64,
}

impl Default for Gamepad {
    fn default() -> Self {
        Self { acik: true, tur: "otomatik".into(), olu_bolge: 0.35 }
    }
}

/// Menü sesleri ve özel ses dosyaları.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Ses {
    /// Küp dönerken, menüye girip çıkarken ses çalsın mı
    pub menu_sesleri: bool,
    /// Menü seslerinin düzeyi (0.0 – 1.0)
    pub menu_ses_duzeyi: f64,
    /// Hazır ses paketi: "cam", "yumusak" ya da "retro"
    pub ses_paketi: String,
    /// Özel ses dosyaları (.wav). Boşsa paketteki ses çalar.
    pub hareket_sesi: String,
    pub giris_sesi: String,
    pub geri_sesi: String,
    pub gecersiz_sesi: String,
    /// Açılış müziği yerine çalacak .wav dosyası. Boşsa Tırtıl'ın kendi müziği.
    pub acilis_muzigi_dosyasi: String,
}

impl Default for Ses {
    fn default() -> Self {
        Self {
            menu_sesleri: true,
            menu_ses_duzeyi: 0.7,
            ses_paketi: "cam".into(),
            hareket_sesi: String::new(),
            giris_sesi: String::new(),
            geri_sesi: String::new(),
            gecersiz_sesi: String::new(),
            acilis_muzigi_dosyasi: String::new(),
        }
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

    /// Ayarları dosyaya yazar. Dosyadaki yorumlar, sıralama ve programın tanımadığı (elle eklenmiş)
    /// satırlar korunur; yalnızca bilinen değerler güncellenir. Önce geçici dosyaya yazılıp taşınır.
    pub fn kaydet(&self, yol: &Path) -> std::io::Result<()> {
        let eski = std::fs::read_to_string(yol).unwrap_or_default();
        // Dosya bozuksa üstüne yazma: kullanıcının elle yazdıkları kaybolmasın.
        let mut belge: toml_edit::DocumentMut = eski.parse().map_err(|e| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, format!("ayar dosyasında hata var, önce düzeltilmeli: {e}"))
        })?;
        let deger = toml::Value::try_from(self).map_err(std::io::Error::other)?;
        if let toml::Value::Table(bolumler) = deger {
            for (bolum, icerik) in bolumler {
                let toml::Value::Table(alanlar) = icerik else { continue };
                if !belge.contains_table(&bolum) {
                    belge[&bolum] = toml_edit::table();
                }
                for (anahtar, v) in alanlar {
                    let yeni: toml_edit::Value = match v.to_string().parse() {
                        Ok(y) => y,
                        Err(_) => continue,
                    };
                    let tablo = &mut belge[&bolum];
                    match tablo.get_mut(&anahtar).and_then(|i| i.as_value_mut()) {
                        // Satırın sonundaki yorum korunur.
                        Some(eski) => {
                            let suslu = eski.decor().clone();
                            *eski = yeni;
                            *eski.decor_mut() = suslu;
                        }
                        None => tablo[&anahtar] = toml_edit::value(yeni),
                    }
                }
            }
        }
        if let Some(k) = yol.parent() {
            std::fs::create_dir_all(k)?;
        }
        let gecici = yol.with_extension("toml.gecici");
        std::fs::write(&gecici, belge.to_string())?;
        std::fs::rename(&gecici, yol)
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
    fn kaydet_yorumlari_ve_bilinmeyenleri_korur() {
        let k = tempfile::tempdir().unwrap();
        let yol = k.path().join("ayarlar.toml");
        std::fs::write(&yol, "# baş yorumu\n[genel]\n# adın\nad = \"Faruk\" # sonda yorum\nbenim_ayarim = 5\n").unwrap();
        let mut a = Ayarlar::yukle(&yol).unwrap();
        a.genel.ad = "Ahmet".into();
        a.acilis.muzik = false;
        a.kaydet(&yol).unwrap();
        let m = std::fs::read_to_string(&yol).unwrap();
        assert!(m.contains("# baş yorumu") && m.contains("# adın") && m.contains("# sonda yorum"), "{m}");
        assert!(m.contains("benim_ayarim = 5"), "{m}");
        let b = Ayarlar::yukle(&yol).unwrap();
        assert_eq!(b.genel.ad, "Ahmet");
        assert!(!b.acilis.muzik);
        assert!(!yol.with_extension("toml.gecici").exists());
    }

    #[test]
    fn bozuk_dosyanin_ustune_yazilmaz() {
        let k = tempfile::tempdir().unwrap();
        let yol = k.path().join("ayarlar.toml");
        std::fs::write(&yol, "[genel\nad = ").unwrap();
        assert!(Ayarlar::default().kaydet(&yol).is_err());
        assert_eq!(std::fs::read_to_string(&yol).unwrap(), "[genel\nad = ");
    }

    #[test]
    fn ornek_dosya_okunur() {
        let metin = include_str!("../../../ayarlar.ornek.toml");
        let a: Ayarlar = toml::from_str(metin).unwrap();
        assert_eq!(a.genel.dil, "tr");
        assert!(a.acilis.animasyon);
    }
}
