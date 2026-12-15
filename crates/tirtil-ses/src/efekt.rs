//! Menü ses efektleri: küp dönerken, seçim değişirken, bir yere girip çıkarken.
//! Hepsi özgün ve burada sayılardan üretilir (cam/marimba karakterinde, kısa ve yumuşak).

use std::f32::consts::TAU;

/// Hangi anın sesi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Efekt {
    /// Küp bir yöne eğildi ya da döndü: camsı hışırtı + küçük çınlama.
    Hareket,
    /// Bir menüye girildi / onaylandı: yükselen iki nota.
    Ileri,
    /// Geri dönüldü: alçalan iki nota.
    Geri,
    /// Geçersiz tuş: yumuşak, alçak "dum".
    Gecersiz,
}

impl Efekt {
    pub const HEPSI: [Efekt; 4] = [Efekt::Hareket, Efekt::Ileri, Efekt::Geri, Efekt::Gecersiz];
}

/// Hazır ses paketleri.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paket {
    /// Cam ve marimba tınısı (varsayılan).
    Cam,
    /// Daha alçak, yuvarlak, yastık gibi yumuşak sesler.
    Yumusak,
    /// Eski konsollar gibi kare dalga "bip"ler.
    Retro,
}

impl Paket {
    pub fn adindan(ad: &str) -> Self {
        match ad {
            "yumusak" => Paket::Yumusak,
            "retro" => Paket::Retro,
            _ => Paket::Cam,
        }
    }
}

/// Kare dalga (retro paket için), hafif yumuşatılmış.
fn kare_nota(c: &mut [f32], hiz: f32, bas: f32, frekans: f32, sure: f32, guc: f32) {
    let bas_i = (bas * hiz) as usize;
    let n = (sure * hiz) as usize;
    for i in 0..n {
        let j = bas_i + i;
        if 2 * j + 1 >= c.len() {
            break;
        }
        let t = i as f32 / hiz;
        let faz = (frekans * t).fract();
        let kare = if faz < 0.5 { 1.0 } else { -1.0 };
        let zarf = (t / 0.002).min(1.0) * (1.0 - t / sure).max(0.0);
        let v = kare * zarf * guc;
        c[2 * j] += v;
        c[2 * j + 1] += v;
    }
}

/// Bir efektin seçili paketteki sesi.
pub fn paket_efekti(e: Efekt, hiz: u32, paket: Paket) -> Vec<f32> {
    match paket {
        Paket::Cam => efekt_uret(e, hiz),
        Paket::Yumusak => {
            let h = hiz as f32;
            let mut c = vec![0f32; (0.7 * h) as usize * 2];
            match e {
                Efekt::Hareket => nota(&mut c, h, 0.0, 523.25, 0.10, 0.0),
                Efekt::Ileri => {
                    nota(&mut c, h, 0.0, 440.0, 0.16, -0.1);
                    nota(&mut c, h, 0.09, 659.25, 0.15, 0.1);
                }
                Efekt::Geri => {
                    nota(&mut c, h, 0.0, 587.33, 0.14, 0.1);
                    nota(&mut c, h, 0.09, 392.0, 0.14, -0.1);
                }
                Efekt::Gecersiz => nota(&mut c, h, 0.0, 146.83, 0.20, 0.0),
            }
            // Sesi yumuşat: basit alçak geçiren süzgeç.
            let (mut l, mut r) = (0.0f32, 0.0f32);
            for k in c.chunks_mut(2) {
                l += (k[0] - l) * 0.25;
                r += (k[1] - r) * 0.25;
                k[0] = l;
                k[1] = r;
            }
            kirp(c)
        }
        Paket::Retro => {
            let h = hiz as f32;
            let mut c = vec![0f32; (0.4 * h) as usize * 2];
            match e {
                Efekt::Hareket => kare_nota(&mut c, h, 0.0, 1046.5, 0.04, 0.07),
                Efekt::Ileri => {
                    kare_nota(&mut c, h, 0.0, 784.0, 0.06, 0.08);
                    kare_nota(&mut c, h, 0.06, 1174.66, 0.09, 0.08);
                }
                Efekt::Geri => {
                    kare_nota(&mut c, h, 0.0, 1174.66, 0.06, 0.08);
                    kare_nota(&mut c, h, 0.06, 784.0, 0.09, 0.08);
                }
                Efekt::Gecersiz => kare_nota(&mut c, h, 0.0, 130.81, 0.12, 0.08),
            }
            kirp(c)
        }
    }
}

fn kirp(mut c: Vec<f32>) -> Vec<f32> {
    while c.len() > 2 && c[c.len() - 1].abs() < 1e-5 && c[c.len() - 2].abs() < 1e-5 {
        c.truncate(c.len() - 2);
    }
    c
}

/// Bir .wav dosyasını okur ve verilen örnekleme hızında stereo örneklere çevirir (−1..1).
/// En fazla `en_uzun` saniye okunur.
pub fn wav_oku(yol: &std::path::Path, hiz: u32, en_uzun: f32) -> Result<Vec<f32>, String> {
    let mut r = hound::WavReader::open(yol).map_err(|e| format!("{}: {e}", yol.display()))?;
    let spec = r.spec();
    let kanal = spec.channels.max(1) as usize;
    let ham: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().filter_map(Result::ok).collect(),
        hound::SampleFormat::Int => {
            let olcek = (1i64 << (spec.bits_per_sample.saturating_sub(1))) as f32;
            r.samples::<i32>().filter_map(Result::ok).map(|v| v as f32 / olcek).collect()
        }
    };
    let kare_sayisi = ham.len() / kanal;
    let en_fazla = (en_uzun * spec.sample_rate as f32) as usize;
    let kare_sayisi = kare_sayisi.min(en_fazla);
    if kare_sayisi == 0 {
        return Err(format!("{}: ses dosyası boş", yol.display()));
    }
    // Doğrusal yeniden örnekleme.
    let oran = spec.sample_rate as f64 / hiz as f64;
    let cikti_kare = (kare_sayisi as f64 / oran) as usize;
    let mut c = Vec::with_capacity(cikti_kare * 2);
    let al = |kare: usize, k: usize| ham[kare * kanal + k.min(kanal - 1)];
    for i in 0..cikti_kare {
        let x = i as f64 * oran;
        let a = x as usize;
        let b = (a + 1).min(kare_sayisi - 1);
        let t = (x - a as f64) as f32;
        for k in 0..2 {
            c.push(al(a, k) * (1.0 - t) + al(b, k) * t);
        }
    }
    Ok(c)
}

/// Basit, tekrarlanabilir gürültü (dosya ya da rastgelelik kaynağı gerektirmez).
struct Gurultu(u32);
impl Gurultu {
    fn sonraki(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// Marimba/cam tınısında tek nota (temel + kuvvetli 4. kısmi ses, hızlı sönüm).
fn nota(c: &mut [f32], hiz: f32, bas: f32, frekans: f32, guc: f32, pan: f32) {
    let bas_i = (bas * hiz) as usize;
    let sure = (0.45 * hiz) as usize;
    let (sol, sag) = ((1.0 - pan) * 0.5, (1.0 + pan) * 0.5);
    for i in 0..sure {
        let j = bas_i + i;
        if 2 * j + 1 >= c.len() {
            break;
        }
        let t = i as f32 / hiz;
        let atak = (t / 0.003).min(1.0);
        let v = atak
            * guc
            * ((TAU * frekans * t).sin() * (-t * 9.0).exp() + 0.35 * (TAU * frekans * 3.98 * t).sin() * (-t * 28.0).exp());
        c[2 * j] += v * sol;
        c[2 * j + 1] += v * sag;
    }
}

/// Bir efektin stereo örneklerini üretir (sol, sağ, sol, sağ …), −1..1.
pub fn efekt_uret(e: Efekt, hiz: u32) -> Vec<f32> {
    let h = hiz as f32;
    let uzunluk = (0.6 * h) as usize;
    let mut c = vec![0f32; uzunluk * 2];
    match e {
        Efekt::Hareket => {
            // Camın havayı yarışı: süzgeçten geçmiş gürültü, iki kanalda hafif kayan.
            let mut g = Gurultu(0x1234_5678);
            let (mut a1, mut a2) = (0.0f32, 0.0f32);
            let sure = (0.16 * h) as usize;
            for i in 0..sure {
                let t = i as f32 / h;
                let zarf = (t / 0.02).min(1.0) * (-t * 22.0).exp();
                let n = g.sonraki();
                a1 += (n - a1) * 0.18; // alçak geçiren
                a2 += (a1 - a2) * 0.35;
                let v = (a1 - a2) * zarf * 0.55; // bant geçiren
                let pan = -0.4 + 0.8 * (i as f32 / sure as f32);
                c[2 * i] += v * (1.0 - pan) * 0.5;
                c[2 * i + 1] += v * (1.0 + pan) * 0.5;
            }
            nota(&mut c, h, 0.035, 1567.98, 0.10, 0.2); // G6, çok hafif
        }
        Efekt::Ileri => {
            nota(&mut c, h, 0.0, 880.0, 0.22, -0.15); // A5
            nota(&mut c, h, 0.075, 1318.51, 0.20, 0.15); // E6
        }
        Efekt::Geri => {
            nota(&mut c, h, 0.0, 1174.66, 0.18, 0.15); // D6
            nota(&mut c, h, 0.075, 783.99, 0.18, -0.15); // G5
        }
        Efekt::Gecersiz => {
            let sure = (0.14 * h) as usize;
            for i in 0..sure {
                let t = i as f32 / h;
                let f = 196.0 * (1.0 - 0.25 * (t / 0.14));
                let v = (TAU * f * t).sin() * (t / 0.004).min(1.0) * (-t * 26.0).exp() * 0.30;
                c[2 * i] += v;
                c[2 * i + 1] += v;
            }
        }
    }
    // Sonda tamamen sessiz kuyruğu kırp.
    while c.len() > 2 && c[c.len() - 1].abs() < 1e-5 && c[c.len() - 2].abs() < 1e-5 {
        c.truncate(c.len() - 2);
    }
    c
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn butun_paketler_ses_uretir() {
        for p in [Paket::Cam, Paket::Yumusak, Paket::Retro] {
            for e in Efekt::HEPSI {
                let v = paket_efekti(e, 44_100, p);
                assert!(v.iter().any(|x| x.abs() > 0.01), "{p:?} {e:?} sessiz");
                assert!(v.iter().all(|x| x.abs() < 1.0));
            }
        }
    }

    #[test]
    fn wav_okunur_ve_donusturulur() {
        let yol = std::env::temp_dir().join("tirtil_wav_testi.wav");
        let spec = hound::WavSpec { channels: 1, sample_rate: 22_050, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(&yol, spec).unwrap();
        for i in 0..22_050 {
            w.write_sample(((i as f32 * 0.05).sin() * 10_000.0) as i16).unwrap();
        }
        w.finalize().unwrap();
        let v = wav_oku(&yol, 44_100, 10.0).unwrap();
        assert!((v.len() as i64 - 88_200).abs() < 10); // 1 sn, stereo, 44.1 kHz
        let kisa = wav_oku(&yol, 44_100, 0.5).unwrap();
        assert!(kisa.len() < 45_000);
        let _ = std::fs::remove_file(yol);
    }

    #[test]
    fn efektler_kisa_ve_sinirda() {
        for e in Efekt::HEPSI {
            let v = efekt_uret(e, 48_000);
            assert!(!v.is_empty() && v.len() % 2 == 0);
            assert!(v.len() <= (0.6 * 48_000.0) as usize * 2);
            let tepe = v.iter().fold(0f32, |m, x| m.max(x.abs()));
            assert!(tepe > 0.02 && tepe < 0.9, "{e:?}: tepe {tepe}");
        }
    }
}
