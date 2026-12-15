//! Küp menünün durum makinesi (klasik, GameCube tarzı kullanım).
//!
//! - Ana ekranda yön tuşu → küp o kenara eğilir.
//! - Onay (A/Enter) → küp döner, o yüzün önizlemesi (iki alt seçenek) gelir.
//! - Önizlemede yukarı/aşağı → alt seçenek seçilir; Onay → bölüm tam ekran açılır.
//! - Geri (B/Esc) → bir önceki adıma döner.
//!
//! Bu modül çizimden bağımsızdır; sadece "şu an neredeyiz" ve "küp hangi açıda olmalı"yı bilir.

use std::f32::consts::FRAC_PI_2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Yon {
    Ust,
    Sag,
    Alt,
    Sol,
}

impl Yon {
    pub const HEPSI: [Yon; 4] = [Yon::Ust, Yon::Sag, Yon::Alt, Yon::Sol];

    pub fn sira(self) -> usize {
        match self {
            Yon::Ust => 0,
            Yon::Sag => 1,
            Yon::Alt => 2,
            Yon::Sol => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tus {
    Yukari,
    Asagi,
    Sol,
    Sag,
    Onay,
    Geri,
}

impl Tus {
    fn yon(self) -> Option<Yon> {
        match self {
            Tus::Yukari => Some(Yon::Ust),
            Tus::Asagi => Some(Yon::Alt),
            Tus::Sol => Some(Yon::Sol),
            Tus::Sag => Some(Yon::Sag),
            _ => None,
        }
    }
}

/// Bir yüzün adı ve iki alt seçeneği.
pub struct Yuz {
    pub ad: &'static str,
    pub secenekler: [&'static str; 2],
    pub aciklamalar: [&'static str; 2],
    /// Küpün bu yüzdeyken alacağı renk (doğrusal RGB).
    pub renk: [f32; 3],
}

pub const YUZLER: [Yuz; 4] = [
    Yuz {
        ad: "Mesajlar",
        secenekler: ["Sohbetler", "Arkadaşlar ve cihazlar"],
        aciklamalar: ["Ev ağındaki sohbetler", "Eşleştir, ekle, yönet"],
        renk: [0.36, 0.26, 0.70],
    },
    Yuz {
        ad: "Dosyalar",
        secenekler: ["Dosya gönder", "Aktarım geçmişi"],
        aciklamalar: ["TeraCopy tarzı kuyruk", "Gelenler ve raporlar"],
        renk: [0.22, 0.40, 0.55],
    },
    Yuz {
        ad: "Ağ",
        secenekler: ["Bağlantı paneli", "Ağ testi"],
        aciklamalar: ["Canlı bağlantı durumu", "Hız ve gecikme ölçümü"],
        renk: [0.20, 0.34, 0.66],
    },
    Yuz {
        ad: "Ayarlar",
        secenekler: ["Ayarlar", "Geliştirici"],
        aciklamalar: ["Tüm ince ayarlar", "Ayar ekle, çıkar, loglar"],
        renk: [0.34, 0.30, 0.62],
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ekran {
    /// Ana küp. `egik`: hangi kenara eğik (yoksa düz).
    Ana { egik: Option<Yon> },
    /// Küp dönmüş, yüzde iki alt seçenek var.
    Onizleme { yon: Yon, secim: usize },
    /// Bölüm tam ekran açık.
    Bolum { yon: Yon, secim: usize },
}

/// Bir tuşun sonucu (ses ve görsel geri bildirim için).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sonuc {
    /// Hiçbir şey olmadı (geçersiz tuş): hafif "dum" sesi.
    Gecersiz,
    /// Eğilme ya da seçim değişti: "tık".
    Hareket,
    /// İleri gidildi (önizleme/bölüm açıldı): "plink".
    Ileri,
    /// Geri dönüldü: alçak ses.
    Geri,
}

pub struct Menu {
    pub ekran: Ekran,
}

impl Default for Menu {
    fn default() -> Self {
        Self { ekran: Ekran::Ana { egik: None } }
    }
}

/// Dinlenme duruşu: küp hafif açılı dursun ki 3D olduğu hissedilsin.
pub const DINLENME_RX: f32 = 0.10;
pub const DINLENME_RY: f32 = -0.12;
/// Ana menüde küpün boyutu (ekranın ortasında, çevresinde bol boşluk).
pub const ANA_OLCEK: f32 = 0.80;
/// Kenara eğilme miktarı.
const EGIM: f32 = 0.40;

impl Menu {
    pub fn tus(&mut self, t: Tus) -> Sonuc {
        match self.ekran {
            Ekran::Ana { egik } => match t {
                Tus::Onay => match egik {
                    Some(yon) => {
                        self.ekran = Ekran::Onizleme { yon, secim: 0 };
                        Sonuc::Ileri
                    }
                    None => Sonuc::Gecersiz,
                },
                Tus::Geri => match egik {
                    Some(_) => {
                        self.ekran = Ekran::Ana { egik: None };
                        Sonuc::Geri
                    }
                    None => Sonuc::Gecersiz,
                },
                yon_tusu => {
                    let yon = yon_tusu.yon().expect("yön tuşu");
                    if egik == Some(yon) {
                        // Aynı yöne ikinci kez basmak o menüye girer (Onay gibi).
                        self.ekran = Ekran::Onizleme { yon, secim: 0 };
                        Sonuc::Ileri
                    } else {
                        self.ekran = Ekran::Ana { egik: Some(yon) };
                        Sonuc::Hareket
                    }
                }
            },
            Ekran::Onizleme { yon, secim } => match t {
                Tus::Yukari | Tus::Sol if secim > 0 => {
                    self.ekran = Ekran::Onizleme { yon, secim: secim - 1 };
                    Sonuc::Hareket
                }
                Tus::Asagi | Tus::Sag if secim < 1 => {
                    self.ekran = Ekran::Onizleme { yon, secim: secim + 1 };
                    Sonuc::Hareket
                }
                Tus::Onay => {
                    self.ekran = Ekran::Bolum { yon, secim };
                    Sonuc::Ileri
                }
                Tus::Geri => {
                    // Menüden çıkınca küp tam ortadaki dinlenme duruşuna döner.
                    let _ = yon;
                    self.ekran = Ekran::Ana { egik: None };
                    Sonuc::Geri
                }
                _ => Sonuc::Gecersiz,
            },
            Ekran::Bolum { yon, secim } => match t {
                Tus::Geri => {
                    self.ekran = Ekran::Onizleme { yon, secim };
                    Sonuc::Geri
                }
                _ => Sonuc::Gecersiz,
            },
        }
    }

    /// Küpün hedef açıları (rx, ry), ölçeği ve saydamlığı.
    pub fn hedef(&self) -> Hedef {
        match self.ekran {
            Ekran::Ana { egik } => {
                let (dx, dy) = egik.map(egim_acisi).unwrap_or((0.0, 0.0));
                Hedef { rx: DINLENME_RX + dx * EGIM, ry: DINLENME_RY + dy * EGIM, olcek: ANA_OLCEK, saydamlik: 1.0 }
            }
            Ekran::Onizleme { yon, .. } => {
                let (dx, dy) = egim_acisi(yon);
                // Önizleme yüzü öne gelir; küçük bir açı 3D hissini korur.
                Hedef { rx: dx * FRAC_PI_2 + 0.06, ry: dy * FRAC_PI_2 - 0.08, olcek: 0.92, saydamlik: 1.0 }
            }
            Ekran::Bolum { yon, .. } => {
                let (dx, dy) = egim_acisi(yon);
                Hedef { rx: dx * FRAC_PI_2, ry: dy * FRAC_PI_2, olcek: 3.2, saydamlik: 0.0 }
            }
        }
    }

    /// Kenar yazılarından hangisi vurgulu (eğik olan kenar).
    pub fn vurgulu(&self) -> Option<Yon> {
        match self.ekran {
            Ekran::Ana { egik } => egik,
            _ => None,
        }
    }
}

/// Bir yüzü öne getirmek için gereken dönüş yönleri (rx çarpanı, ry çarpanı).
fn egim_acisi(yon: Yon) -> (f32, f32) {
    match yon {
        Yon::Ust => (1.0, 0.0),  // rx +90°: üst yüz öne gelir
        Yon::Alt => (-1.0, 0.0), // rx -90°: alt yüz öne gelir
        Yon::Sag => (0.0, -1.0), // ry -90°: sağ yüz öne gelir
        Yon::Sol => (0.0, 1.0),  // ry +90°: sol yüz öne gelir
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hedef {
    pub rx: f32,
    pub ry: f32,
    pub olcek: f32,
    pub saydamlik: f32,
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn tam_tur_ileri_ve_geri() {
        let mut m = Menu::default();
        assert_eq!(m.tus(Tus::Onay), Sonuc::Gecersiz); // eğik değilken onay bir şey yapmaz
        assert_eq!(m.tus(Tus::Sag), Sonuc::Hareket);
        assert_eq!(m.ekran, Ekran::Ana { egik: Some(Yon::Sag) });
        assert_eq!(m.tus(Tus::Onay), Sonuc::Ileri);
        assert_eq!(m.ekran, Ekran::Onizleme { yon: Yon::Sag, secim: 0 });
        assert_eq!(m.tus(Tus::Asagi), Sonuc::Hareket);
        assert_eq!(m.tus(Tus::Asagi), Sonuc::Gecersiz); // ikiden fazla seçenek yok
        assert_eq!(m.tus(Tus::Onay), Sonuc::Ileri);
        assert_eq!(m.ekran, Ekran::Bolum { yon: Yon::Sag, secim: 1 });
        assert_eq!(m.tus(Tus::Geri), Sonuc::Geri);
        assert_eq!(m.tus(Tus::Geri), Sonuc::Geri);
        assert_eq!(m.ekran, Ekran::Ana { egik: None }); // çıkışta küp ortalanır
        assert_eq!(m.tus(Tus::Geri), Sonuc::Gecersiz);
    }

    #[test]
    fn ayni_yone_ikinci_basis_menuye_girer() {
        for (tus, yon) in [(Tus::Sag, Yon::Sag), (Tus::Sol, Yon::Sol), (Tus::Yukari, Yon::Ust), (Tus::Asagi, Yon::Alt)] {
            let mut m = Menu::default();
            assert_eq!(m.tus(tus), Sonuc::Hareket);
            assert_eq!(m.tus(tus), Sonuc::Ileri);
            assert_eq!(m.ekran, Ekran::Onizleme { yon, secim: 0 });
        }
    }

    #[test]
    fn her_yonun_onizlemesi_dogru_yuzu_one_getirir() {
        for yon in Yon::HEPSI {
            let mut m = Menu { ekran: Ekran::Ana { egik: Some(yon) } };
            m.tus(Tus::Onay);
            let h = m.hedef();
            let toplam = h.rx.abs() + h.ry.abs();
            assert!((toplam - FRAC_PI_2).abs() < 0.2, "{yon:?} için 90° dönmeli");
        }
    }

    #[test]
    fn bolumde_kup_buyuyup_kaybolur() {
        let m = Menu { ekran: Ekran::Bolum { yon: Yon::Ust, secim: 0 } };
        let h = m.hedef();
        assert!(h.olcek > 2.0 && h.saydamlik == 0.0);
    }
}
