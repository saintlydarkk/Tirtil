//! Geliştirici aracı: küpü ekran açmadan çizip PNG olarak kaydeder.
//!
//! Kullanım: cargo run -p tirtil-kup --example kup_resmi -- cikti.png [rx_derece] [ry_derece]

use tirtil_kup::{KupCizici, KupDurumu, DOKU_BICIMI};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dosya = args.get(1).cloned().unwrap_or_else(|| "kup.png".into());
    let rx: f32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(-12.0);
    let ry: f32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(18.0);
    let (en, boy) = (800u32, 560u32);

    let ornek = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adaptor = pollster::block_on(ornek.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .expect("ekran kartı bulunamadı");
    eprintln!("Kullanılan: {:?}", adaptor.get_info().name);
    let (cihaz, kuyruk) =
        pollster::block_on(adaptor.request_device(&wgpu::DeviceDescriptor::default())).expect("cihaz açılamadı");

    let mut cizici = KupCizici::yeni(&cihaz, &kuyruk);
    let durum = KupDurumu { rx: rx.to_radians(), ry: ry.to_radians(), zaman: 1.5, ..Default::default() };
    let doku = cizici.ciz(&cihaz, &kuyruk, en, boy, &durum);

    // Dokuyu belleğe kopyala (satır uzunluğu 256'nın katı olmalı).
    let satir = (en * 4).div_ceil(256) * 256;
    let tampon = cihaz.create_buffer(&wgpu::BufferDescriptor {
        label: Some("okuma"),
        size: (satir * boy) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut kod = cihaz.create_command_encoder(&Default::default());
    kod.copy_texture_to_buffer(
        doku.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &tampon,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(satir), rows_per_image: Some(boy) },
        },
        wgpu::Extent3d { width: en, height: boy, depth_or_array_layers: 1 },
    );
    kuyruk.submit(Some(kod.finish()));
    tampon.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    cihaz.poll(wgpu::PollType::wait_indefinitely()).expect("bekleme başarısız");
    let veri = tampon.slice(..).get_mapped_range().expect("tampon okunamadı");

    // Önizleme için koyu zemin üzerine bindir (premultiplied alfa).
    let zemin = [0u8, 0, 0];
    let mut piksel = Vec::with_capacity((en * boy * 3) as usize);
    for y in 0..boy {
        for x in 0..en {
            let i = (y * satir + x * 4) as usize;
            let a = veri[i + 3] as f32 / 255.0;
            for k in 0..3 {
                let c = veri[i + k] as f32 + zemin[k] as f32 * (1.0 - a);
                piksel.push(c.min(255.0) as u8);
            }
        }
    }
    assert_eq!(DOKU_BICIMI, wgpu::TextureFormat::Rgba8Unorm);
    let f = std::fs::File::create(&dosya).expect("dosya yazılamadı");
    let mut png = png::Encoder::new(std::io::BufWriter::new(f), en, boy);
    png.set_color(png::ColorType::Rgb);
    png.set_depth(png::BitDepth::Eight);
    png.write_header().unwrap().write_image_data(&piksel).unwrap();
    eprintln!("Kaydedildi: {dosya}");
}
