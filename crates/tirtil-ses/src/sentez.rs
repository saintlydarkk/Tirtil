//! Açılış müziği sentezi. Tamamen özgün: cam marimba notaları, yuvarlanma tıkları,
//! "bloop" zıplamaları ve sonunda sıcak bir akor + çan. Hepsi D majör pentatonik.

use std::f32::consts::TAU;

/// Müziğe bağlanacak anlar (açılış animasyonundan gelir).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Olay {
    /// Küp bir yüzüne düştü: kısa, yumuşak tık. `pan`: -1 sol … 1 sağ.
    Tik { zaman: f32, pan: f32 },
    /// Küp yerine vardı: cam marimba notası. `sira` 0'dan başlar, her biri bir üst nota.
    Nota { zaman: f32, sira: usize, pan: f32 },
    /// Tırtıl dalgasında zıplama: yukarı kayan "bloop".
    Zipla { zaman: f32, sira: usize, pan: f32 },
    /// Küpler birleşti: derin vuruş + akor + çan.
    Birlesme { zaman: f32 },
}

/// Varış notaları: D5 F#5 A5 B5 D6.
const NOTALAR: [f32; 5] = [587.33, 739.99, 880.0, 987.77, 1174.66];
/// Zıplama başlangıç perdeleri: A4 B4 D5 E5 F#5.
const ZIPLAMA: [f32; 5] = [440.0, 493.88, 587.33, 659.25, 739.99];
/// Birleşme akoru: D3 A3 F#4 C#5 E5 (Dmaj9 rengi).
const AKOR: [f32; 5] = [146.83, 220.0, 369.99, 554.37, 659.25];

/// Olaylardan stereo müzik üretir. Dönüş: sırayla sol, sağ örnekleri (−1..1).
/// `sure`: animasyon süresi (sn); sonuna yankının sönmesi için birkaç saniye eklenir.
pub fn acilis_muzigi(hiz: u32, olaylar: &[Olay], sure: f32) -> Vec<f32> {
    let hiz_f = hiz as f32;
    let uzunluk = ((sure + 3.2) * hiz_f) as usize;
    let mut sol = vec![0.0f32; uzunluk];
    let mut sag = vec![0.0f32; uzunluk];
    let mut gurultu = Gurultu(0x9E37_79B9);

    for olay in olaylar {
        match *olay {
            Olay::Tik { zaman, pan } => tik(&mut sol, &mut sag, hiz_f, zaman, pan, &mut gurultu),
            Olay::Nota { zaman, sira, pan } => {
                let f = NOTALAR[sira.min(NOTALAR.len() - 1)];
                cam_marimba(&mut sol, &mut sag, hiz_f, zaman, f, 0.16, pan);
            }
            Olay::Zipla { zaman, sira, pan } => {
                let f = ZIPLAMA[sira.min(ZIPLAMA.len() - 1)];
                bloop(&mut sol, &mut sag, hiz_f, zaman, f, pan);
            }
            Olay::Birlesme { zaman } => birlesme(&mut sol, &mut sag, hiz_f, zaman),
        }
    }

    yanki(&mut sol, &mut sag, hiz_f);

    // Tepe değeri 0.85'e getir, yumuşak sınırlayıcıdan geçir, iç içe diz.
    let tepe = sol.iter().chain(sag.iter()).fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
    let kazanc = 0.85 / tepe;
    let mut cikti = Vec::with_capacity(uzunluk * 2);
    for i in 0..uzunluk {
        // Son 0.4 sn'de sıfıra in (tıklama olmasın).
        let son = ((uzunluk - i) as f32 / (0.4 * hiz_f)).min(1.0);
        cikti.push(yumusak_sinir(sol[i] * kazanc) * son);
        cikti.push(yumusak_sinir(sag[i] * kazanc) * son);
    }
    cikti
}

/// 16 bit stereo WAV dosyası yazar (önizleme ve test için).
pub fn wav_yaz(yol: &std::path::Path, hiz: u32, ornekler: &[f32]) -> std::io::Result<()> {
    use std::io::Write;
    let veri_boyu = (ornekler.len() * 2) as u32;
    let mut f = std::io::BufWriter::new(std::fs::File::create(yol)?);
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + veri_boyu).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?; // PCM
    f.write_all(&2u16.to_le_bytes())?; // stereo
    f.write_all(&hiz.to_le_bytes())?;
    f.write_all(&(hiz * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&veri_boyu.to_le_bytes())?;
    for s in ornekler {
        f.write_all(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())?;
    }
    f.flush()
}

// ---------------------------------------------------------------------------
// Çalgılar

/// Eşit güçlü sağ-sol dağıtımı.
fn pan_kazanc(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * std::f32::consts::PI;
    (a.cos(), a.sin())
}

fn ekle(sol: &mut [f32], sag: &mut [f32], i: usize, v: f32, pan: (f32, f32)) {
    if i < sol.len() {
        sol[i] += v * pan.0;
        sag[i] += v * pan.1;
    }
}

/// Cam marimba: uyumsuz kısmi sesler (1, 2.76, 5.40) ile kısa, parlak bir vuruş.
fn cam_marimba(sol: &mut [f32], sag: &mut [f32], hiz: f32, zaman: f32, f: f32, guc: f32, pan: f32) {
    let bas = (zaman * hiz) as usize;
    let kismiler = [(1.0, 1.0, 1.10), (2.756, 0.34, 0.40), (5.404, 0.12, 0.16), (2.0, 0.08, 0.7)];
    let uzun = (1.6 * hiz) as usize;
    let p = pan_kazanc(pan * 0.7);
    for n in 0..uzun {
        let t = n as f32 / hiz;
        let atak = (t / 0.002).min(1.0);
        let mut v = 0.0;
        for (oran, genlik, sonum) in kismiler {
            v += genlik * (TAU * f * oran * t).sin() * (-t / sonum).exp();
        }
        ekle(sol, sag, bas + n, v * atak * guc, p);
    }
}

/// Yuvarlanma tıkı: süzülmüş gürültü + küçük bir alçak "tok".
fn tik(sol: &mut [f32], sag: &mut [f32], hiz: f32, zaman: f32, pan: f32, g: &mut Gurultu) {
    let bas = (zaman * hiz) as usize;
    let uzun = (0.07 * hiz) as usize;
    let p = pan_kazanc(pan);
    let a = (-TAU * 2400.0 / hiz).exp(); // tek kutuplu alçak geçiren
    let mut lp = 0.0;
    for n in 0..uzun {
        let t = n as f32 / hiz;
        lp = lp * a + g.sonraki() * (1.0 - a);
        let tok = (TAU * 190.0 * t).sin() * (-t / 0.018).exp();
        let v = lp * 2.2 * (-t / 0.008).exp() + tok * 0.5;
        ekle(sol, sag, bas + n, v * 0.10, p);
    }
}

/// Zıplama "bloop"u: perdesi yukarı kayan yumuşak ton.
fn bloop(sol: &mut [f32], sag: &mut [f32], hiz: f32, zaman: f32, f: f32, pan: f32) {
    let bas = (zaman * hiz) as usize;
    let uzun = (0.35 * hiz) as usize;
    let p = pan_kazanc(pan);
    let mut faz = 0.0f32;
    for n in 0..uzun {
        let t = n as f32 / hiz;
        let perde = f * (1.0 + 0.5 * (1.0 - (-t / 0.05).exp()));
        faz += TAU * perde / hiz;
        let zarf = (t / 0.006).min(1.0) * (-t / 0.09).exp();
        let v = faz.sin() + 0.18 * (2.0 * faz).sin();
        ekle(sol, sag, bas + n, v * zarf * 0.16, p);
    }
}

/// Birleşme: derin vuruş + yayılmış sıcak akor + iki çan.
fn birlesme(sol: &mut [f32], sag: &mut [f32], hiz: f32, zaman: f32) {
    let bas = (zaman * hiz) as usize;

    // Derin vuruş: 110 Hz'den 73 Hz'e (D2) düşen sinüs.
    let uzun = (1.2 * hiz) as usize;
    let mut faz = 0.0f32;
    for n in 0..uzun {
        let t = n as f32 / hiz;
        let perde = 73.42 + 40.0 * (-t / 0.05).exp();
        faz += TAU * perde / hiz;
        let zarf = (t / 0.004).min(1.0) * (-t / 0.35).exp();
        ekle(sol, sag, bas + n, faz.sin() * zarf * 0.55, (0.707, 0.707));
    }

    // Akor: her nota 3 hafif akortsuz ses, yumuşak testere (azalan harmonikler).
    let uzun = (4.2 * hiz) as usize;
    for (k, &f) in AKOR.iter().enumerate() {
        let harmonik = if f < 300.0 { 7 } else { 4 };
        for (d, kayma) in [(-1.0f32, 0.0f32), (0.0, 0.6), (1.0, 1.3)] {
            let fd = f * (1.0 + d * 0.0024);
            let pan = pan_kazanc(d * 0.55 + (k as f32 - 2.0) * 0.08);
            for n in 0..uzun {
                let t = n as f32 / hiz;
                let atak = 1.0 - (-t / 0.22).exp();
                let birak = if t > 1.4 { (-(t - 1.4) / 0.9).exp() } else { 1.0 };
                let mut v = 0.0;
                for h in 1..=harmonik {
                    v += (TAU * fd * h as f32 * t + kayma * h as f32).sin() / (h * h) as f32;
                }
                ekle(sol, sag, bas + n, v * atak * birak * 0.10, pan);
            }
        }
    }

    // Çanlar: D6 ve biraz sonra A6.
    for (f, gecikme, pan) in [(1174.66, 0.04, -0.35), (1760.0, 0.20, 0.35), (2349.32, 0.42, 0.0)] {
        let b = bas + (gecikme * hiz) as usize;
        let uzun = (3.0 * hiz) as usize;
        let p = pan_kazanc(pan);
        for n in 0..uzun {
            let t = n as f32 / hiz;
            let atak = (t / 0.002).min(1.0);
            let v = (TAU * f * t).sin() * (-t / 1.1).exp()
                + 0.4 * (TAU * f * 2.76 * t).sin() * (-t / 0.35).exp()
                + 0.15 * (TAU * f * 5.4 * t).sin() * (-t / 0.12).exp();
            ekle(sol, sag, b + n, v * atak * 0.13, p);
        }
    }
}

// ---------------------------------------------------------------------------
// Yankı (Schroeder: paralel tarak + seri geçiren süzgeçler)

fn yanki(sol: &mut [f32], sag: &mut [f32], hiz: f32) {
    let olcek = hiz / 44100.0;
    let taraklar = [1116, 1188, 1277, 1356];
    let gecirenler = [556, 441];
    let islem = |kanal: &mut [f32], kayma: usize| {
        let kuru: Vec<f32> = kanal.to_vec();
        let mut islak = vec![0.0f32; kanal.len()];
        for &u in &taraklar {
            let u = ((u + kayma) as f32 * olcek) as usize;
            let mut tampon = vec![0.0f32; u];
            let mut filtre = 0.0f32;
            for (i, &x) in kuru.iter().enumerate() {
                let j = i % u;
                let y = tampon[j];
                filtre = y * 0.75 + filtre * 0.25; // sönümleme
                tampon[j] = x + filtre * 0.80;
                islak[i] += y * 0.25;
            }
        }
        for &u in &gecirenler {
            let u = ((u + kayma / 2) as f32 * olcek) as usize;
            let mut tampon = vec![0.0f32; u];
            for (i, v) in islak.iter_mut().enumerate() {
                let j = i % u;
                let y = tampon[j];
                let girdi = *v;
                tampon[j] = girdi + y * 0.5;
                *v = y - girdi;
            }
        }
        for (k, w) in kanal.iter_mut().zip(islak) {
            *k = *k * 0.82 + w * 0.30;
        }
    };
    islem(sol, 0);
    islem(sag, 23);
}

fn yumusak_sinir(x: f32) -> f32 {
    if x.abs() < 0.6 {
        x
    } else {
        x.signum() * (0.6 + 0.4 * ((x.abs() - 0.6) / 0.4).tanh())
    }
}

/// Basit, tekrarlanabilir gürültü (xorshift).
struct Gurultu(u32);

impl Gurultu {
    fn sonraki(&mut self) -> f32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        (x as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

#[cfg(test)]
mod testler {
    use super::*;

    fn ornek_olaylar() -> Vec<Olay> {
        vec![
            Olay::Tik { zaman: 0.2, pan: -0.5 },
            Olay::Nota { zaman: 0.5, sira: 0, pan: 0.5 },
            Olay::Zipla { zaman: 1.0, sira: 2, pan: 0.0 },
            Olay::Birlesme { zaman: 1.5 },
        ]
    }

    #[test]
    fn uzunluk_ve_sinirlar_dogru() {
        let m = acilis_muzigi(48_000, &ornek_olaylar(), 2.0);
        assert_eq!(m.len(), ((2.0f32 + 3.2) * 48_000.0) as usize * 2);
        assert!(m.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        let tepe = m.iter().fold(0.0f32, |a, v| a.max(v.abs()));
        assert!(tepe > 0.5, "ses çok kısık: {tepe}");
    }

    #[test]
    fn olaydan_once_sessiz_sonra_sesli() {
        let m = acilis_muzigi(48_000, &[Olay::Nota { zaman: 1.0, sira: 0, pan: 0.0 }], 2.0);
        let once = m[..(0.9 * 48_000.0) as usize * 2].iter().fold(0.0f32, |a, v| a.max(v.abs()));
        let sonra = m[(1.0 * 48_000.0) as usize * 2..(1.2 * 48_000.0) as usize * 2]
            .iter()
            .fold(0.0f32, |a, v| a.max(v.abs()));
        assert!(once < 1e-4);
        assert!(sonra > 0.3);
    }

    #[test]
    fn sonu_sessizlige_iner() {
        let m = acilis_muzigi(44_100, &ornek_olaylar(), 2.0);
        assert!(m[m.len() - 2].abs() < 1e-3 && m[m.len() - 1].abs() < 1e-3);
    }
}
