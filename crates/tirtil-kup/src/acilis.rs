//! Açılış animasyonu: beş küçük cam küp yuvarlanarak gelir, sıraya dizilip tırtıl olur,
//! dalga gibi zıplar, sonra birleşip büyük menü küpüne dönüşür.
//!
//! Tamamen zamana bağlı ve saf: `kare(t, ..)` aynı `t` için hep aynı sonucu verir.
//! Böylece animasyon kare kare test edilebilir; ses olayları da aynı zamanlamadan çıkar.

use crate::KupDurumu;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

/// Küçük küplerin ölçeği (büyük küp 1.0).
const KUCUK: f32 = 0.30;
/// Küçük küplerin durduğu zemin.
const ZEMIN: f32 = -0.62;
/// Küp sayısı (son küp tırtılın başı).
pub const KUP_SAYISI: usize = 5;
/// Küpler arası boşluk çarpanı.
const ARALIK: f32 = 1.38;
/// Küplerin geldiği yer (ekranın solu, görüş dışı).
const BASLANGIC_X: f32 = -4.6;
/// Bir yuvarlanma adımının süresi (sn).
const ADIM_SURESI: f32 = 0.15;
/// İlk küpün yola çıkışı ve küpler arası gecikme (sn).
const ILK_CIKIS: f32 = 0.35;
const CIKIS_ARASI: f32 = 0.30;
/// Dalga (zıplama) başlangıcı, bir zıplamanın süresi ve küpler arası gecikme.
const DALGA: f32 = 2.75;
const ZIPLAMA: f32 = 0.30;
const DALGA_ARASI: f32 = 0.11;
/// Birleşme: küçükler merkeze akar, büyük küp doğar.
const TOPLANMA: f32 = 3.55;
const TOPLANMA_SURESI: f32 = 0.55;
const DOGUS: f32 = 3.85;
const DOGUS_SURESI: f32 = 0.85;
/// Başlık yazısı ve menü yazıları.
const BASLIK_GIRIS: f32 = 4.05;
const BASLIK_CIKIS: f32 = 4.95;
const MENU_GIRIS: f32 = 4.85;
/// Animasyonun toplam süresi (sn).
pub const SURE: f32 = 5.35;

/// Tırtılın gövde ve baş renkleri (doğrusal RGB).
const GOVDE: [[f32; 3]; 4] = [[0.26, 0.22, 0.70], [0.30, 0.24, 0.76], [0.34, 0.26, 0.80], [0.38, 0.27, 0.82]];
const BAS: [f32; 3] = [0.92, 0.60, 0.14];

/// Animasyonun bir karesi.
#[derive(Debug, Clone)]
pub struct AcilisKaresi {
    /// Çizilecek küpler (arkada kalan önce).
    pub kupler: Vec<KupDurumu>,
    /// "TIRTIL" başlığının görünürlüğü (0..1).
    pub baslik: f32,
    /// Menü yazılarının ve tuş açıklamalarının görünürlüğü (0..1).
    pub menu: f32,
    /// Animasyon bitti mi?
    pub bitti: bool,
}

/// Animasyon sırasında sesin bağlanacağı anlar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AcilisOlayi {
    /// Bir küp bir yüzünün üstüne düştü (yuvarlanma tıkı). `x`: -1 sol … 1 sağ.
    Tik { zaman: f32, x: f32 },
    /// Bir küp yerine vardı. `sira`: varış sırası (0 ilk).
    Varis { zaman: f32, sira: usize, x: f32 },
    /// Dalgada bir küp zıpladı. `sira`: dalga sırası (0 ilk).
    Zipla { zaman: f32, sira: usize, x: f32 },
    /// Küçük küpler birleşti, büyük küp doğuyor.
    Birlesme { zaman: f32 },
}

impl AcilisOlayi {
    pub fn zaman(&self) -> f32 {
        match *self {
            Self::Tik { zaman, .. }
            | Self::Varis { zaman, .. }
            | Self::Zipla { zaman, .. }
            | Self::Birlesme { zaman } => zaman,
        }
    }
}

/// `i`. küpün hedef x konumu (0 kuyruk, son küp baş).
fn hedef_x(i: usize) -> f32 {
    (i as f32 - (KUP_SAYISI as f32 - 1.0) * 0.5) * 2.0 * KUCUK * ARALIK
}

/// Yuvarlanma planı: kaç adım, nereden, ne zaman.
struct Yol {
    adim: u32,
    bas_x: f32,
    cikis: f32,
}

fn yol(i: usize) -> Yol {
    let hedef = hedef_x(i);
    let adim = ((hedef - BASLANGIC_X) / (2.0 * KUCUK)).ceil() as u32;
    // Önce baş yola çıkar, kuyruk en son: baş en uzağa gider.
    let sira = (KUP_SAYISI - 1 - i) as f32;
    Yol { adim, bas_x: hedef - adim as f32 * 2.0 * KUCUK, cikis: ILK_CIKIS + sira * CIKIS_ARASI }
}

fn varis_zamani(i: usize) -> f32 {
    let y = yol(i);
    y.cikis + y.adim as f32 * ADIM_SURESI
}

fn yumusak(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn cikis_egrisi(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

/// Hafif taşmalı yavaşlama (büyük küp doğarken).
fn tasmali(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    let c = 1.9;
    1.0 + (c + 1.0) * (x - 1.0).powi(3) + c * (x - 1.0).powi(2)
}

fn karistir(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Küçük bir küpün `t` anındaki durumu (birleşme hariç).
fn kucuk_kup(i: usize, t: f32) -> KupDurumu {
    let y = yol(i);
    // Yuvarlanma: her adımda alt-ön kenarın etrafında 90° döner.
    let ilerleme = ((t - y.cikis) / ADIM_SURESI).clamp(0.0, y.adim as f32);
    let k = ilerleme.floor().min(y.adim as f32 - 1.0).max(0.0);
    let f = yumusak(ilerleme - k);
    let pivot_x = y.bas_x + k * 2.0 * KUCUK + KUCUK;
    let aci = -f * FRAC_PI_2;
    // Merkezin pivota göre konumu (-s, s), aci kadar döndürülmüş.
    let (sn, cs) = aci.sin_cos();
    let x = pivot_x + (-KUCUK * cs - KUCUK * sn);
    let mut yk = ZEMIN + (-KUCUK * sn + KUCUK * cs);

    // Dalga: kuyruktan başa doğru zıplama.
    let dalga_bas = DALGA + i as f32 * DALGA_ARASI;
    let u = (t - dalga_bas) / ZIPLAMA;
    let mut rx = 0.0;
    if (0.0..1.0).contains(&u) {
        yk += 0.32 * (PI * u).sin();
        rx = -0.35 * (TAU * u).sin();
    }
    // Baş küp yerine varınca hafifçe başını kaldırır.
    if i == KUP_SAYISI - 1 {
        let v = cikis_egrisi((t - varis_zamani(i)) / 0.4);
        rx += -0.18 * v;
    }
    let renk = if i == KUP_SAYISI - 1 { BAS } else { GOVDE[i.min(GOVDE.len() - 1)] };
    // Ekrana girerken belirme.
    let gorunur = yumusak((x - (BASLANGIC_X + 0.3)) / 1.2);
    KupDurumu {
        rx,
        ry: -0.42,
        rz: aci,
        olcek: KUCUK,
        konum: [x, yk],
        parlama: if i == KUP_SAYISI - 1 { 0.35 } else { 0.0 },
        saydamlik: gorunur,
        zaman: t,
        renk,
        zemin: Some(ZEMIN - 0.02),
        etiketler: 0.0,
        vurgulu: None,
    }
}

/// `t` anındaki kareyi hesaplar. `son`: menünün dinlenme duruşu (büyük küp buna varır).
pub fn kare(t: f32, son: &KupDurumu) -> AcilisKaresi {
    let t = t.max(0.0);
    let mut kupler = Vec::with_capacity(KUP_SAYISI + 1);

    // Küçük küpler
    let toplan = yumusak((t - TOPLANMA) / TOPLANMA_SURESI);
    for i in 0..KUP_SAYISI {
        let mut d = kucuk_kup(i, t.min(TOPLANMA));
        if toplan > 0.0 {
            d.konum = [karistir(d.konum[0], son.konum[0], toplan), karistir(d.konum[1], son.konum[1], toplan)];
            d.olcek = KUCUK * (1.0 - toplan);
            d.ry += toplan * PI * (if i % 2 == 0 { 1.0 } else { -1.0 });
            d.rz *= 1.0 - toplan;
            d.zemin = None;
            d.parlama = toplan;
        }
        if d.olcek > 0.002 {
            kupler.push(d);
        }
    }

    // Büyük küp
    let dogus = (t - DOGUS) / DOGUS_SURESI;
    if dogus > 0.0 {
        let o = tasmali(dogus);
        let a = cikis_egrisi(dogus);
        let mut b = *son;
        b.olcek = son.olcek * o.max(0.0);
        b.ry = son.ry - (1.0 - a) * PI;
        b.rx = son.rx * a;
        b.saydamlik = son.saydamlik * yumusak(dogus * 2.0);
        b.parlama = son.parlama + (1.0 - a) * 0.8;
        b.zaman = t;
        kupler.push(b);
    }

    let baslik = yumusak((t - BASLIK_GIRIS) / 0.35) * (1.0 - yumusak((t - BASLIK_CIKIS) / 0.35));
    let menu = yumusak((t - MENU_GIRIS) / 0.45);
    AcilisKaresi { kupler, baslik, menu, bitti: t >= SURE }
}

/// Sesin bağlanacağı bütün anlar, zamana göre sıralı.
pub fn olaylar() -> Vec<AcilisOlayi> {
    let ekran = |x: f32| (x / 2.0).clamp(-1.0, 1.0);
    let mut o = Vec::new();
    // Varış sırası: baş önce.
    let mut sira: Vec<usize> = (0..KUP_SAYISI).collect();
    sira.sort_by(|a, b| varis_zamani(*a).total_cmp(&varis_zamani(*b)));
    for (n, &i) in sira.iter().enumerate() {
        let y = yol(i);
        for k in 1..y.adim {
            let x = y.bas_x + k as f32 * 2.0 * KUCUK;
            if x > BASLANGIC_X + 0.6 {
                o.push(AcilisOlayi::Tik { zaman: y.cikis + k as f32 * ADIM_SURESI, x: ekran(x) });
            }
        }
        o.push(AcilisOlayi::Varis { zaman: varis_zamani(i), sira: n, x: ekran(hedef_x(i)) });
    }
    for i in 0..KUP_SAYISI {
        o.push(AcilisOlayi::Zipla { zaman: DALGA + i as f32 * DALGA_ARASI, sira: i, x: ekran(hedef_x(i)) });
    }
    o.push(AcilisOlayi::Birlesme { zaman: DOGUS });
    o.sort_by(|a, b| a.zaman().total_cmp(&b.zaman()));
    o
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn kupler_yerine_tam_varir_ve_zemine_oturur() {
        for i in 0..KUP_SAYISI {
            let d = kucuk_kup(i, varis_zamani(i) + 0.01);
            assert!((d.konum[0] - hedef_x(i)).abs() < 1e-3, "küp {i} x");
            assert!((d.konum[1] - (ZEMIN + KUCUK)).abs() < 1e-3, "küp {i} y");
        }
    }

    #[test]
    fn yuvarlanirken_zemine_girmez() {
        for i in 0..KUP_SAYISI {
            for n in 0..400 {
                let t = n as f32 * 0.01;
                let d = kucuk_kup(i, t.min(DALGA - 0.01));
                // Köşegen yarıçapı kadar yükselebilir ama zeminin altına inmez.
                assert!(d.konum[1] >= ZEMIN + KUCUK - 1e-3);
                assert!(d.konum[1] <= ZEMIN + KUCUK * 2f32.sqrt() + 1e-3);
            }
        }
    }

    #[test]
    fn hepsi_dalgadan_once_varir() {
        for i in 0..KUP_SAYISI {
            assert!(varis_zamani(i) < DALGA - 0.1, "küp {i}: {}", varis_zamani(i));
        }
    }

    #[test]
    fn son_karede_tek_buyuk_kup_dinlenme_durusunda() {
        let son = KupDurumu { rx: 0.16, ry: -0.26, ..Default::default() };
        let k = kare(SURE, &son);
        assert!(k.bitti);
        assert_eq!(k.kupler.len(), 1);
        let b = k.kupler[0];
        assert!((b.olcek - 1.0).abs() < 1e-3);
        assert!((b.ry - son.ry).abs() < 1e-3);
        assert!((b.rx - son.rx).abs() < 1e-3);
        assert!(k.menu > 0.99);
        assert!(k.baslik < 0.01);
    }

    #[test]
    fn olaylar_sirali_ve_bes_varis_var() {
        let o = olaylar();
        assert!(o.windows(2).all(|w| w[0].zaman() <= w[1].zaman()));
        let varis = o.iter().filter(|e| matches!(e, AcilisOlayi::Varis { .. })).count();
        assert_eq!(varis, KUP_SAYISI);
        assert!(o.iter().all(|e| e.zaman() < SURE));
    }
}
