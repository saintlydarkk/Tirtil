//! tirtil-core — kimlik, profil ve cihaz zinciri.
//!
//! Klasik hesap yok: her kullanıcının bir *profili* (gizli kimlik anahtarı) vardır.
//! Cihazlar bu profile eşleştirme (6 haneli kod, kelime kodu, QR, NFC, USB) ile katılır.
//! Gerçek anahtar üretimi v1 geliştirmesinde eklenecek.

/// Bir cihazın profil içindeki rolü.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CihazRolu {
    /// Yeni cihaz ekleme / silme yetkisi olan cihaz (genelde telefon).
    Yonetici,
    /// Normal cihaz: mesaj ve dosya alır/gönderir.
    Uye,
}

/// Desteklenen platformlar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    Mac,
    Linux,
    SteamOs,
    Android,
}

/// Profile bağlı bir cihaz.
#[derive(Debug, Clone)]
pub struct Cihaz {
    pub ad: String,
    pub platform: Platform,
    pub rol: CihazRolu,
}

/// Cihaz eşleştirme yöntemleri.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EslesmeYontemi {
    /// Aynı ağda otomatik bulma + iki ekranda 6 haneli kod.
    LanKodu,
    /// "7-gitar-kalem" gibi tek kullanımlık kelime kodu (PAKE).
    KelimeKodu,
    Qr,
    Nfc,
    UsbDosyasi,
}
