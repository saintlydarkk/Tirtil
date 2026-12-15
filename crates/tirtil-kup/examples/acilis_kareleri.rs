//! Geliştirici aracı: açılış animasyonunun karelerini ekran açmadan PNG olarak kaydeder.
//!
//! Kullanım: cargo run -p tirtil-kup --example acilis_kareleri -- klasor [kare_hizi]
//! Klasöre kare_0000.png, kare_0001.png … yazılır (video ya da önizleme yapmak için).

use tirtil_kup::{acilis, bagimsiz_cihaz, piksellere_oku, KupCizici, KupDurumu};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let klasor = std::path::PathBuf::from(args.get(1).cloned().unwrap_or_else(|| "acilis".into()));
    let hiz: f32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(30.0);
    std::fs::create_dir_all(&klasor).expect("klasör açılamadı");
    let (en, boy) = (960u32, 540u32);
    let (cihaz, kuyruk) = bagimsiz_cihaz().expect("çizim cihazı yok");
    let mut cizici = KupCizici::yeni(&cihaz, &kuyruk);
    // Menünün dinlenme duruşu (tirtil-ui/kup_menu ile aynı).
    let son = KupDurumu { rx: 0.16, ry: -0.26, ..Default::default() };
    let toplam = (acilis::SURE * hiz).ceil() as u32 + 1;
    for n in 0..toplam {
        let t = n as f32 / hiz;
        let k = acilis::kare(t, &son);
        let doku = cizici.ciz_coklu(&cihaz, &kuyruk, en, boy, &k.kupler);
        let veri = piksellere_oku(&cihaz, &kuyruk, &doku);
        let zemin = [14u8, 11, 42];
        let mut piksel = Vec::with_capacity((en * boy * 3) as usize);
        for p in veri.chunks_exact(4) {
            let a = p[3] as f32 / 255.0;
            for c in 0..3 {
                piksel.push((p[c] as f32 + zemin[c] as f32 * (1.0 - a)).min(255.0) as u8);
            }
        }
        let f = std::fs::File::create(klasor.join(format!("kare_{n:04}.png"))).expect("yazılamadı");
        let mut png = png::Encoder::new(std::io::BufWriter::new(f), en, boy);
        png.set_color(png::ColorType::Rgb);
        png.set_depth(png::BitDepth::Eight);
        png.write_header().unwrap().write_image_data(&piksel).unwrap();
    }
    eprintln!("{toplam} kare yazıldı: {}", klasor.display());
}
