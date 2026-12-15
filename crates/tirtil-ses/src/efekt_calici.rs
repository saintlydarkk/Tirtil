//! Menü efektlerini çalan sürekli ses akışı. Efektler bir kez üretilir, sonra
//! karıştırıcıya eklenir; aynı anda birkaç efekt üst üste çalabilir.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::{Arc, Mutex};

use crate::efekt::{efekt_uret, Efekt};

struct Ses {
    hangi: usize,
    konum: usize,
}

struct Ortak {
    sesler: Vec<Vec<f32>>,
    calanlar: Mutex<Vec<Ses>>,
    duzey: Mutex<f32>,
}

/// Menü efekt çalıcısı. Ses aygıtı yoksa oluşturulamaz (program sessiz devam eder).
pub struct EfektCalici {
    _akis: cpal::Stream,
    ortak: Arc<Ortak>,
}

impl EfektCalici {
    pub fn yeni(ses_duzeyi: f32) -> Option<Self> {
        let aygit = cpal::default_host().default_output_device()?;
        let yapi = aygit.default_output_config().ok()?;
        let bicim = yapi.sample_format();
        let ayar: cpal::StreamConfig = yapi.config();
        let kanal = ayar.channels as usize;
        let hiz = ayar.sample_rate;
        let ortak = Arc::new(Ortak {
            sesler: Efekt::HEPSI.iter().map(|&e| efekt_uret(e, hiz)).collect(),
            calanlar: Mutex::new(Vec::new()),
            duzey: Mutex::new(ses_duzeyi.clamp(0.0, 1.0)),
        });
        let o = ortak.clone();
        let hata = |e| eprintln!("Ses hatası: {e}");
        let akis = match bicim {
            cpal::SampleFormat::F32 => {
                aygit.build_output_stream(ayar, move |b: &mut [f32], _| doldur(&o, b, kanal, |v| v), hata, None).ok()?
            }
            cpal::SampleFormat::I16 => aygit
                .build_output_stream(ayar, move |b: &mut [i16], _| doldur(&o, b, kanal, |v| (v * 32767.0) as i16), hata, None)
                .ok()?,
            cpal::SampleFormat::I32 => aygit
                .build_output_stream(
                    ayar,
                    move |b: &mut [i32], _| doldur(&o, b, kanal, |v| (v as f64 * 2147483647.0) as i32),
                    hata,
                    None,
                )
                .ok()?,
            _ => return None,
        };
        akis.play().ok()?;
        Some(Self { _akis: akis, ortak })
    }

    /// Bir efekti çalmaya başlar.
    pub fn cal(&self, e: Efekt) {
        let hangi = Efekt::HEPSI.iter().position(|&x| x == e).unwrap_or(0);
        if let Ok(mut c) = self.ortak.calanlar.lock() {
            // Aynı efekt üst üste çok birikmesin (hızlı tuşlamada).
            c.retain(|s| !(s.hangi == hangi && s.konum < 400));
            if c.len() < 8 {
                c.push(Ses { hangi, konum: 0 });
            }
        }
    }

    /// Ses düzeyini değiştirir (0..1).
    pub fn duzey_ayarla(&self, d: f32) {
        if let Ok(mut x) = self.ortak.duzey.lock() {
            *x = d.clamp(0.0, 1.0);
        }
    }
}

fn doldur<T: Copy + Default>(o: &Ortak, b: &mut [T], kanal: usize, donustur: impl Fn(f32) -> T) {
    let duzey = o.duzey.try_lock().map(|d| *d).unwrap_or(0.6);
    let Ok(mut calanlar) = o.calanlar.try_lock() else {
        b.fill(T::default());
        return;
    };
    for kare in b.chunks_mut(kanal.max(1)) {
        let (mut s, mut g) = (0.0f32, 0.0f32);
        for c in calanlar.iter_mut() {
            let v = &o.sesler[c.hangi];
            if c.konum + 1 < v.len() {
                s += v[c.konum];
                g += v[c.konum + 1];
            }
            c.konum += 2;
        }
        let (s, g) = ((s * duzey).clamp(-1.0, 1.0), (g * duzey).clamp(-1.0, 1.0));
        match kare.len() {
            1 => kare[0] = donustur((s + g) * 0.5),
            _ => {
                kare[0] = donustur(s);
                kare[1] = donustur(g);
                for k in kare.iter_mut().skip(2) {
                    *k = T::default();
                }
            }
        }
    }
    calanlar.retain(|c| c.konum < o.sesler[c.hangi].len());
}
