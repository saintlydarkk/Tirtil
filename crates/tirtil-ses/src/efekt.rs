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
