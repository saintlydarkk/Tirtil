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
