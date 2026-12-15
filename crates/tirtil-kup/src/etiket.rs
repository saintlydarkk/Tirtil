//! Küpün ön yüzündeki dört kenar yazısını bir dokuya çizer.
//!
//! Yazılar küpün yüzeyine 3D olarak oturur: küp dönünce perspektifle birlikte eğilir,
//! yüz arkaya dönünce kaybolur. Doku kanalları:
//! - R: yazının kendisi (kenar yumuşatmalı kapsama)
//! - G: yumuşak gölge (yazının bulanık, hafif kaydırılmış kopyası)
//! - B: hangi kenara ait olduğu ((sıra + 1) × 60; seçili kenarı vurgulamak için)

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

/// Yazı tipi: Inter Bold (SIL Open Font License 1.1, bkz. `yazi/Inter-LISANS.txt`).
const YAZI_TIPI: &[u8] = include_bytes!("../yazi/Inter-Bold.otf");

/// Doku kenar uzunluğu (piksel). Yüzün tamamını (-1..1) kapsar.
pub const ETIKET_BOYUTU: u32 = 768;
/// Yazıların kenardan içeri konumu (yüz koordinatında, 0..1).
pub const ETIKET_ICERI: f32 = 0.80;
/// Yazı yüksekliği, yüz genişliğine oranla.
const YAZI_ORANI: f32 = 0.125;
/// Bir yazının sığabileceği en büyük genişlik (yüz genişliğine oranla).
const EN_GENIS: f32 = 0.66;

/// Dört kenar yazısını (üst, sağ, alt, sol) çizip RGBA8 piksel dizisi döndürür.
pub fn etiket_dokusu(metinler: [&str; 4]) -> Vec<u8> {
    let n = ETIKET_BOYUTU as usize;
    let mut yazi = vec![0f32; n * n];
    let mut sira = vec![0u8; n * n];
    let font = FontRef::try_from_slice(YAZI_TIPI).expect("gömülü yazı tipi okunamadı");

    for (i, metin) in metinler.iter().enumerate() {
        let (maske, en, boy) = yatay_yazi(&font, metin, n as f32);
        // Yazı merkezinin doku üzerindeki yeri ve dönüşü.
        let c = n as f32 * 0.5;
        let d = ETIKET_ICERI * c;
        let (mx, my) = match i {
            0 => (c, c - d),
            1 => (c + d, c),
            2 => (c, c + d),
            _ => (c - d, c),
        };
        for y in 0..boy {
            for x in 0..en {
                let k = maske[y * en + x];
                if k <= 0.0 {
                    continue;
                }
                // Yazının kendi koordinatı (merkez 0) → dokuya dönüş.
                let (ox, oy) = (x as f32 - en as f32 * 0.5, y as f32 - boy as f32 * 0.5);
                let (tx, ty) = match i {
                    1 => (mx - oy, my + ox), // sağ: yukarıdan aşağı okunur
                    3 => (mx + oy, my - ox), // sol: aşağıdan yukarı okunur
                    _ => (mx + ox, my + oy),
                };
                let (px, py) = (tx.round() as isize, ty.round() as isize);
                if px >= 0 && py >= 0 && (px as usize) < n && (py as usize) < n {
                    let j = py as usize * n + px as usize;
                    yazi[j] = yazi[j].max(k);
                    sira[j] = (i as u8 + 1) * 60;
                }
            }
        }
    }

    // Gölge: yazının bulanık kopyası, hafif aşağı-sağa kaymış.
    let mut golge = yazi.clone();
    for _ in 0..3 {
        golge = kutu_bulaniklik(&golge, n, 3);
    }
    let kay = 3usize;
    let mut cikti = vec![0u8; n * n * 4];
    for y in 0..n {
        for x in 0..n {
            let j = y * n + x;
            let g = if x >= kay && y >= kay { golge[(y - kay) * n + (x - kay)] } else { 0.0 };
            // Seçim vurgusu yazının çevresine de taşsın diye sıra bilgisini gölgeye yay.
            cikti[j * 4] = (yazi[j].clamp(0.0, 1.0) * 255.0) as u8;
            cikti[j * 4 + 1] = ((g * 1.6).clamp(0.0, 1.0) * 255.0) as u8;
            cikti[j * 4 + 2] = sira[j];
            cikti[j * 4 + 3] = 255;
        }
    }
    cikti
}

/// Metni yatay olarak bir kapsama maskesine çizer; çok uzunsa sığacak kadar küçültür.
fn yatay_yazi(font: &FontRef<'_>, metin: &str, doku: f32) -> (Vec<f32>, usize, usize) {
    let mut yukseklik = YAZI_ORANI * doku;
    let en_genis = EN_GENIS * doku;
    // Genişliği ölç, gerekirse küçült.
    let olc = |px: f32| -> f32 {
        let s = font.as_scaled(PxScale::from(px));
        let mut x = 0.0;
        let mut onceki = None;
        for ch in metin.chars() {
            let id = s.glyph_id(ch);
            if let Some(o) = onceki {
                x += s.kern(o, id);
            }
            x += s.h_advance(id);
            onceki = Some(id);
        }
        x
    };
    let genislik = olc(yukseklik);
    if genislik > en_genis {
        yukseklik *= en_genis / genislik;
    }
    let s = font.as_scaled(PxScale::from(yukseklik));
    let en = (olc(yukseklik).ceil() as usize + 8).max(1);
    let boy = ((s.ascent() - s.descent()).ceil() as usize + 8).max(1);
    let mut maske = vec![0f32; en * boy];
    let mut x = 4.0;
    let mut onceki = None;
    for ch in metin.chars() {
        let id = s.glyph_id(ch);
        if let Some(o) = onceki {
            x += s.kern(o, id);
        }
        let glif = id.with_scale_and_position(PxScale::from(yukseklik), ab_glyph::point(x, 4.0 + s.ascent()));
        if let Some(cizim) = font.outline_glyph(glif) {
            let sinir = cizim.px_bounds();
            cizim.draw(|gx, gy, k| {
                let px = sinir.min.x as i32 + gx as i32;
                let py = sinir.min.y as i32 + gy as i32;
                if px >= 0 && py >= 0 && (px as usize) < en && (py as usize) < boy {
                    let j = py as usize * en + px as usize;
                    maske[j] = (maske[j] + k).min(1.0);
                }
            });
        }
        x += s.h_advance(id);
        onceki = Some(id);
    }
    (maske, en, boy)
}

fn kutu_bulaniklik(girdi: &[f32], n: usize, r: usize) -> Vec<f32> {
    let mut ara = vec![0f32; n * n];
    let mut cikti = vec![0f32; n * n];
    let bol = (2 * r + 1) as f32;
    for y in 0..n {
        let mut top = 0.0;
        for x in 0..=r.min(n - 1) {
            top += girdi[y * n + x];
        }
        for x in 0..n {
            ara[y * n + x] = top / bol;
            if x + r + 1 < n {
                top += girdi[y * n + x + r + 1];
            }
            if x >= r {
                top -= girdi[y * n + x - r];
            }
        }
    }
    for x in 0..n {
        let mut top = 0.0;
        for y in 0..=r.min(n - 1) {
            top += ara[y * n + x];
        }
        for y in 0..n {
            cikti[y * n + x] = top / bol;
            if y + r + 1 < n {
                top += ara[(y + r + 1) * n + x];
            }
            if y >= r {
                top -= ara[(y - r) * n + x];
            }
        }
    }
    cikti
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn dort_yazi_dogru_kenarlarda() {
        let d = etiket_dokusu(["Mesajlar", "Dosyalar", "Ağ", "Ayarlar"]);
        let n = ETIKET_BOYUTU as usize;
        // Her kenar bölgesinde o kenara ait yazı pikseli olmalı, ortada hiç olmamalı.
        let bolge_var = |sira: u8, x0: usize, x1: usize, y0: usize, y1: usize| {
            (y0..y1).any(|y| (x0..x1).any(|x| d[(y * n + x) * 4] > 128 && d[(y * n + x) * 4 + 2] == sira))
        };
        assert!(bolge_var(60, n / 4, 3 * n / 4, 0, n / 5));
        assert!(bolge_var(120, 4 * n / 5, n, n / 4, 3 * n / 4));
        assert!(bolge_var(180, n / 4, 3 * n / 4, 4 * n / 5, n));
        assert!(bolge_var(240, 0, n / 5, n / 4, 3 * n / 4));
        let orta = (n / 3..2 * n / 3).all(|y| (n / 3..2 * n / 3).all(|x| d[(y * n + x) * 4] == 0));
        assert!(orta);
    }

    #[test]
    fn uzun_yazi_sigar() {
        let d = etiket_dokusu(["Çok uzun bir menü adı burada duruyor", "", "", ""]);
        let n = ETIKET_BOYUTU as usize;
        // Yazı yüzün kenarlarına taşmamalı (en sol ve en sağ şeritte piksel yok).
        let serit = |x: usize| (0..n / 4).any(|y| d[(y * n + x) * 4] > 0);
        assert!(!serit(4) && !serit(n - 5));
    }
}
