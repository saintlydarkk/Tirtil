//! tirtil-contacts — arkadaşlar, engelleme ve çevrimiçi durumu.

/// Kullanıcının durumu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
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
}

/// Bir arkadaş için ayrı izinler.
#[derive(Debug, Clone)]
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

/// Arkadaş listesindeki bir kişi.
#[derive(Debug, Clone)]
pub struct Arkadas {
    pub ad: String,
    pub takma_ad: Option<String>,
    /// Listede bulunduğu klasör ("Aile", "Oyun" gibi).
    pub klasor: Option<String>,
    pub durum: Durum,
    pub engelli: bool,
    pub izinler: ArkadasIzinleri,
}

/// Arkadaş silinirken geçmişe ne olacağı. Her seferinde kullanıcıya sorulur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SilmeSecimi {
    GecmisiSakla,
    GecmisiSil,
}
