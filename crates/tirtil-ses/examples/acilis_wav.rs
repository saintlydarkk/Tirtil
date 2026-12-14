//! Geliştirici aracı: açılış müziğini WAV dosyasına yazar (hoparlör gerekmez).
//!
//! Kullanım: cargo run -p tirtil-ses --example acilis_wav -- acilis.wav

use tirtil_kup::acilis::{self, AcilisOlayi};
use tirtil_ses::{acilis_muzigi, wav_yaz, Olay};

fn main() {
    let yol = std::env::args().nth(1).unwrap_or_else(|| "acilis.wav".into());
    let olaylar: Vec<Olay> = acilis::olaylar()
        .into_iter()
        .map(|o| match o {
            AcilisOlayi::Tik { zaman, x } => Olay::Tik { zaman, pan: x },
            AcilisOlayi::Varis { zaman, sira, x } => Olay::Nota { zaman, sira, pan: x },
            AcilisOlayi::Zipla { zaman, sira, x } => Olay::Zipla { zaman, sira, pan: x },
            AcilisOlayi::Birlesme { zaman } => Olay::Birlesme { zaman },
        })
        .collect();
    let bas = std::time::Instant::now();
    let m = acilis_muzigi(48_000, &olaylar, acilis::SURE);
    eprintln!("Sentez süresi: {:?}", bas.elapsed());
    wav_yaz(std::path::Path::new(&yol), 48_000, &m).expect("yazılamadı");
    eprintln!("Kaydedildi: {yol}");
}
