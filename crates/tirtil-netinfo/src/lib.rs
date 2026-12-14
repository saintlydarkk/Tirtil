//! tirtil-netinfo — ağ bilgisi paneli için ölçümler.

/// Bir bağlantının nasıl kurulduğu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaglantiTuru {
    /// Ev ağında doğrudan.
    LanDogrudan,
    /// İnternette doğrudan (NAT delme başarılı).
    InternetDogrudan,
    /// Relay sunucusu üzerinden.
    Relay,
}

/// Paneldeki tek bir bağlantının anlık durumu.
#[derive(Debug, Clone)]
pub struct BaglantiOlcumu {
    pub karsi_taraf: String,
    pub tur: BaglantiTuru,
    pub ping_ms: f32,
    pub paket_kaybi_yuzde: f32,
    pub hiz_bayt_sn: u64,
}
