//! Hoparlöre çalma (cpal). Ses arka planda üretilir; hazır olunca animasyonun
//! o anki zamanından başlar, böylece görüntüyle hep aynı yerde kalır.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use crate::{acilis_muzigi, Olay};


struct Ortak {
    veri: OnceLock<Vec<f32>>,
    baslangic: Instant,
    sustur: AtomicBool,
}

/// Çalan bir ses. Düşürülünce (drop) ses kesilir.
pub struct Calici {
    _akis: cpal::Stream,
    ortak: Arc<Ortak>,
}

impl Calici {
    /// Açılış müziğini çalmaya başlar. Ses aygıtı yoksa `None` (program sessiz devam eder).
    /// `baslangic`: animasyonun başladığı an — ses bu ana göre hizalanır.
    pub fn acilis(olaylar: Vec<Olay>, sure: f32, ses_duzeyi: f32, baslangic: Instant) -> Option<Self> {
        Self::baslat(Box::new(move |hiz| acilis_muzigi(hiz, &olaylar, sure)), ses_duzeyi, baslangic)
    }

    /// Açılışta Tırtıl'ın müziği yerine bir .wav dosyası çalar (en fazla 30 sn).
    /// Dosya okunamazsa sessiz kalır ve hata günlüğe yazılır.
    pub fn acilis_dosyadan(yol: std::path::PathBuf, ses_duzeyi: f32, baslangic: Instant) -> Option<Self> {
        Self::baslat(
            Box::new(move |hiz| match crate::wav_oku(&yol, hiz, 30.0) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("Açılış müziği okunamadı: {e}");
                    Vec::new()
                }
            }),
            ses_duzeyi,
            baslangic,
        )
    }

    fn baslat(uretici: Box<dyn FnOnce(u32) -> Vec<f32> + Send>, ses_duzeyi: f32, baslangic: Instant) -> Option<Self> {
        let aygit = cpal::default_host().default_output_device()?;
        let yapi = aygit.default_output_config().ok()?;
        let bicim = yapi.sample_format();
        let ayar: cpal::StreamConfig = yapi.config();
        let kanal = ayar.channels as usize;
        let hiz = ayar.sample_rate;

        let ortak = Arc::new(Ortak { veri: OnceLock::new(), baslangic, sustur: AtomicBool::new(false) });
        {
            let ortak = ortak.clone();
            std::thread::Builder::new()
                .name("tirtil-ses-sentez".into())
                .spawn(move || {
                    let mut m = uretici(hiz);
                    let d = ses_duzeyi.clamp(0.0, 1.0);
                    m.iter_mut().for_each(|v| *v *= d);
                    let _ = ortak.veri.set(m);
                })
                .ok()?;
        }

        let mut durum = Durum { konum: None, kazanc: 1.0, hiz: hiz as f32 };
        let o = ortak.clone();
        let hata = |e| eprintln!("Ses hatası: {e}");
        let akis = match bicim {
            cpal::SampleFormat::F32 => aygit
                .build_output_stream(ayar, move |b: &mut [f32], _| durum.doldur(&o, b, kanal, |v| v), hata, None)
                .ok()?,
            cpal::SampleFormat::I16 => aygit
                .build_output_stream(
                    ayar,
                    move |b: &mut [i16], _| durum.doldur(&o, b, kanal, |v| (v * 32767.0) as i16),
                    hata,
                    None,
                )
                .ok()?,
            cpal::SampleFormat::I32 => aygit
                .build_output_stream(
                    ayar,
                    move |b: &mut [i32], _| durum.doldur(&o, b, kanal, |v| (v as f64 * 2147483647.0) as i32),
                    hata,
                    None,
                )
                .ok()?,
            _ => return None,
        };
        akis.play().ok()?;
        Some(Self { _akis: akis, ortak })
    }

    /// Sesi 0.2 sn içinde kısarak durdurur (animasyon atlanınca).
    pub fn sustur(&self) {
        self.ortak.sustur.store(true, Ordering::Relaxed);
    }
}

struct Durum {
    konum: Option<usize>,
    kazanc: f32,
    hiz: f32,
}

impl Durum {
    fn doldur<T: Copy + Default>(&mut self, o: &Ortak, b: &mut [T], kanal: usize, donustur: impl Fn(f32) -> T) {
        let Some(veri) = o.veri.get() else {
            b.fill(T::default());
            return;
        };
        // İlk çağrıda animasyonun şu anki yerinden başla.
        let konum = self
            .konum
            .get_or_insert_with(|| (o.baslangic.elapsed().as_secs_f32() * self.hiz) as usize * 2);
        let azalma = 1.0 / (0.2 * self.hiz);
        let susmali = o.sustur.load(Ordering::Relaxed);
        for kare in b.chunks_mut(kanal.max(1)) {
            if susmali {
                self.kazanc = (self.kazanc - azalma).max(0.0);
            }
            let (s, g) = if *konum + 1 < veri.len() {
                (veri[*konum] * self.kazanc, veri[*konum + 1] * self.kazanc)
            } else {
                (0.0, 0.0)
            };
            *konum += 2;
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
    }
}
