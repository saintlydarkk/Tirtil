//! tirtil-files — TeraCopy tarzı aktarım kuyruğu.
//!
//! Kuyruk, duraklat/devam, kaldığı yerden devam, BLAKE3 doğrulama,
//! hatalı dosyayı atlayıp sonda listeleme, yeniden deneme, birden çok hedefe gönderme.

/// Bir aktarımın durumu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AktarimDurumu {
    Bekliyor,
    Aktariliyor,
    Duraklatildi,
    Dogrulaniyor,
    Tamamlandi,
    Atlandi,
    Hatali,
}

/// Kuyruktaki bir iş.
#[derive(Debug, Clone)]
pub struct Aktarim {
    pub dosya_adi: String,
    pub boyut: u64,
    pub aktarilan: u64,
    /// Aynı dosya birden çok kişiye/cihaza gidebilir.
    pub hedefler: Vec<String>,
    pub durum: AktarimDurumu,
    pub deneme_sayisi: u8,
}

impl Aktarim {
    /// 0.0–1.0 arası ilerleme.
    pub fn ilerleme(&self) -> f32 {
        if self.boyut == 0 { 1.0 } else { self.aktarilan as f32 / self.boyut as f32 }
    }
}

// ---------------------------------------------------------------------------
// Dosya sistemi yardımcıları (ağ bilmez; aktarımın iki ucu da kullanır).

use std::path::{Component, Path, PathBuf};

/// Gönderilecek bir dosya: diskteki yeri, karşıya gidecek göreli adı ve boyutu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kaynak {
    pub yol: PathBuf,
    /// Karşıdaki göreli ad, "/" ile ayrılmış ("Tatil/foto 1.jpg").
    pub ad: String,
    pub boyut: u64,
}

/// Seçilen dosya ve klasörleri gönderilecek dosya listesine çevirir. Klasörler içiyle birlikte
/// (alt klasörler dahil) gider ve klasörün adı korunur. Okunamayan öğeler ayrı listede döner.
pub fn topla(secilenler: &[PathBuf]) -> (Vec<Kaynak>, Vec<(PathBuf, String)>) {
    let mut kaynaklar = Vec::new();
    let mut hatalar = Vec::new();
    for yol in secilenler {
        let ad = yol.file_name().map(|a| a.to_string_lossy().to_string()).unwrap_or_else(|| "dosya".into());
        topla_ic(yol, &ad, &mut kaynaklar, &mut hatalar);
    }
    (kaynaklar, hatalar)
}

fn topla_ic(yol: &Path, ad: &str, kaynaklar: &mut Vec<Kaynak>, hatalar: &mut Vec<(PathBuf, String)>) {
    let bilgi = match std::fs::metadata(yol) {
        Ok(b) => b,
        Err(e) => {
            hatalar.push((yol.to_path_buf(), e.to_string()));
            return;
        }
    };
    if bilgi.is_file() {
        kaynaklar.push(Kaynak { yol: yol.to_path_buf(), ad: ad.to_string(), boyut: bilgi.len() });
    } else if bilgi.is_dir() {
        let girdiler = match std::fs::read_dir(yol) {
            Ok(g) => g,
            Err(e) => {
                hatalar.push((yol.to_path_buf(), e.to_string()));
                return;
            }
        };
        let mut alt: Vec<PathBuf> = girdiler.filter_map(|g| g.ok().map(|g| g.path())).collect();
        alt.sort();
        for a in alt {
            let alt_ad = a.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
            topla_ic(&a, &format!("{ad}/{alt_ad}"), kaynaklar, hatalar);
        }
    }
}

/// Windows'ta dosya adı olamayan adlar.
const AYRILMIS: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9", "LPT1",
    "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Karşıdan gelen göreli adı güvenli bir göreli yola çevirir. İndirme klasörünün dışına çıkmaya
/// çalışan (`..`, mutlak yol, sürücü harfi) adlar reddedilir; Windows'ta geçersiz karakterler `_` olur.
pub fn guvenli_goreli_yol(ad: &str) -> Option<PathBuf> {
    let mut yol = PathBuf::new();
    for parca in ad.split(['/', '\\']) {
        if parca.is_empty() || parca == "." {
            continue;
        }
        if parca == ".." {
            return None;
        }
        let mut temiz: String = parca
            .chars()
            .map(|c| if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || c.is_control() { '_' } else { c })
            .collect();
        while temiz.ends_with('.') || temiz.ends_with(' ') {
            temiz.pop();
        }
        if temiz.is_empty() {
            temiz = "_".into();
        }
        let govde = temiz.split('.').next().unwrap_or("").to_uppercase();
        if AYRILMIS.contains(&govde.as_str()) {
            temiz = format!("_{temiz}");
        }
        yol.push(temiz);
    }
    if yol.as_os_str().is_empty() || yol.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(yol)
}

/// Yarım kalan dosyanın adı: "ad.uzantı.tirtil-parca".
pub fn parca_yolu(son: &Path) -> PathBuf {
    let mut ad = son.as_os_str().to_os_string();
    ad.push(".tirtil-parca");
    PathBuf::from(ad)
}

/// Aynı adda dosya (ya da yarım parçası) varsa "ad (2).uzantı", "ad (3).uzantı"… dener.
pub fn bos_ad_bul(istenen: &Path) -> PathBuf {
    let dolu = |p: &Path| p.exists() || parca_yolu(p).exists();
    if !dolu(istenen) {
        return istenen.to_path_buf();
    }
    let klasor = istenen.parent().map(Path::to_path_buf).unwrap_or_default();
    let govde = istenen.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let uzanti = istenen.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2..)
        .map(|n| klasor.join(format!("{govde} ({n}){uzanti}")))
        .find(|p| !dolu(p))
        .expect("sonsuz aralıkta boş ad var")
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn kotu_yollar_reddedilir() {
        assert_eq!(guvenli_goreli_yol("../gizli.txt"), None);
        assert_eq!(guvenli_goreli_yol("a/../../b"), None);
        assert_eq!(guvenli_goreli_yol(""), None);
        assert_eq!(guvenli_goreli_yol("///"), None);
        // Mutlak yol ve sürücü harfi göreli hale gelir, dışarı çıkamaz.
        assert_eq!(guvenli_goreli_yol("/etc/passwd"), Some(PathBuf::from("etc").join("passwd")));
        assert_eq!(guvenli_goreli_yol("C:\\Windows\\x.dll"), Some(PathBuf::from("C_").join("Windows").join("x.dll")));
    }

    #[test]
    fn windows_adlari_temizlenir() {
        assert_eq!(guvenli_goreli_yol("Tatil/foto?.jpg"), Some(PathBuf::from("Tatil").join("foto_.jpg")));
        assert_eq!(guvenli_goreli_yol("con.txt"), Some(PathBuf::from("_con.txt")));
        assert_eq!(guvenli_goreli_yol("ad. "), Some(PathBuf::from("ad")));
        assert_eq!(guvenli_goreli_yol("Türkçe ğüş/ı.txt"), Some(PathBuf::from("Türkçe ğüş").join("ı.txt")));
    }

    #[test]
    fn bos_ad_numaralanir() {
        let k = tempfile::tempdir().unwrap();
        let a = k.path().join("rapor.pdf");
        assert_eq!(bos_ad_bul(&a), a);
        std::fs::write(&a, b"x").unwrap();
        assert_eq!(bos_ad_bul(&a), k.path().join("rapor (2).pdf"));
        std::fs::write(parca_yolu(&k.path().join("rapor (2).pdf")), b"x").unwrap();
        assert_eq!(bos_ad_bul(&a), k.path().join("rapor (3).pdf"));
    }

    #[test]
    fn klasor_ici_toplanir() {
        let k = tempfile::tempdir().unwrap();
        let tatil = k.path().join("Tatil");
        std::fs::create_dir_all(tatil.join("Gün 1")).unwrap();
        std::fs::write(tatil.join("a.jpg"), b"12345").unwrap();
        std::fs::write(tatil.join("Gün 1").join("b.jpg"), b"12").unwrap();
        let (kaynaklar, hatalar) = topla(&[tatil, k.path().join("olmayan.txt")]);
        let adlar: Vec<_> = kaynaklar.iter().map(|k| (k.ad.as_str(), k.boyut)).collect();
        assert_eq!(adlar, vec![("Tatil/Gün 1/b.jpg", 2), ("Tatil/a.jpg", 5)]);
        assert_eq!(hatalar.len(), 1);
    }
}
