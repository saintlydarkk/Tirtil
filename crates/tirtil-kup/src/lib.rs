//! tirtil-kup — Tırtıl'ın 3D cam küp menüsünü wgpu ile çizer.
//!
//! Küp bir dokuya (texture) çizilir; arayüz (Slint) bu dokuyu resim olarak gösterir.
//! Böylece 3D kısım ile yazı/menü kısmı birbirinden ayrı kalır.
//!
//! Kullanım:
//! ```ignore
//! let mut cizici = KupCizici::yeni(&device, &queue);
//! let doku = cizici.ciz(&device, &queue, 1280, 720, &KupDurumu::default());
//! ```

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3, Vec4};
use wgpu::util::DeviceExt;

pub use wgpu;

pub mod acilis;
pub mod etiket;

/// Çizim dokusunun piksel biçimi (Slint'e aktarım için RGBA8).
pub const DOKU_BICIMI: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Kenar yumuşatma (MSAA) örnek sayısı.
const ORNEK: u32 = 4;
/// Kamera ile sahne merkezi arası uzaklık.
const KAMERA_Z: f32 = 7.0;
/// Görüş açısı (derece).
const GORUS_ACISI: f32 = 30.0;

/// Küpün o anki durumu. Animasyon kodu bunu her karede günceller.
#[derive(Debug, Clone, Copy)]
pub struct KupDurumu {
    /// X ekseni etrafında dönüş (radyan). Pozitif: üst yüz izleyiciye doğru gelir.
    pub rx: f32,
    /// Y ekseni etrafında dönüş (radyan). Pozitif: sol yüz izleyiciye doğru gelir.
    pub ry: f32,
    /// Z ekseni etrafında dönüş (radyan).
    pub rz: f32,
    /// Küpün boyutu (1.0 normal).
    pub olcek: f32,
    /// Ekrandaki konumu (dünya birimi; 0,0 merkez).
    pub konum: [f32; 2],
    /// Seçim parlaması (0..1).
    pub parlama: f32,
    /// Genel saydamlık (0..1).
    pub saydamlik: f32,
    /// Animasyon zamanı (saniye), renk geçişini kaydırmak için.
    pub zaman: f32,
    /// Küpün ana rengi (doğrusal RGB, 0..1).
    pub renk: [f32; 3],
    /// Gölgenin düşeceği zemin yüksekliği. `None`: küpün hemen altı.
    pub zemin: Option<f32>,
    /// Ön yüzdeki kenar yazılarının görünürlüğü (0..1).
    pub etiketler: f32,
    /// Vurgulanan kenar yazısı (0: üst, 1: sağ, 2: alt, 3: sol).
    pub vurgulu: Option<u8>,
}

impl Default for KupDurumu {
    fn default() -> Self {
        Self {
            rx: 0.0,
            ry: 0.0,
            rz: 0.0,
            olcek: 1.0,
            konum: [0.0, 0.0],
            parlama: 0.0,
            saydamlik: 1.0,
            zaman: 0.0,
            renk: [0.30, 0.24, 0.78],
            zemin: None,
            etiketler: 0.0,
            vurgulu: None,
        }
    }
}

/// Ön yüz kenarlarındaki yazıların ekrandaki yeri.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EtiketKonumu {
    /// Ekran koordinatı (piksel, sol üst 0,0).
    pub x: f32,
    pub y: f32,
    /// Yazının döndürülme açısı (derece, saat yönü pozitif).
    pub aci: f32,
    /// 0..1: yüz izleyiciye ne kadar dönük (yazının görünürlüğü için).
    pub gorunurluk: f32,
}

/// Kenar sırası: üst, sağ, alt, sol.
pub type KenarEtiketleri = [EtiketKonumu; 4];

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Kose {
    konum: [f32; 3],
    normal: [f32; 3],
    uv: [f32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SahneVerisi {
    mvp: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    vp: [[f32; 4]; 4],
    kamera: [f32; 4],
    ayar: [f32; 4],
    renk: [f32; 4],
    etiket: [f32; 4],
}

struct Hedef {
    en: u32,
    boy: u32,
    msaa: wgpu::TextureView,
    /// İki sonuç dokusu sırayla kullanılır: arayüz her karede gerçekten yeni bir doku
    /// görür (aynı doku verilirse bazı sistemlerde değiştiği anlaşılmaz, ekran donar).
    sonuc: [wgpu::Texture; 2],
    sonuc_gorunum: [wgpu::TextureView; 2],
    sira: usize,
}

/// Küpü çizen nesne. Bir kez oluşturulur, her karede `ciz` çağrılır.
pub struct KupCizici {
    golge_hatti: wgpu::RenderPipeline,
    arka_hatti: wgpu::RenderPipeline,
    on_hatti: wgpu::RenderPipeline,
    koseler: wgpu::Buffer,
    siralar: wgpu::Buffer,
    sira_sayisi: u32,
    sahne: wgpu::Buffer,
    /// Sahne tamponunun kaç küplük yeri var.
    kapasite: usize,
    duzen: wgpu::BindGroupLayout,
    baglanti: wgpu::BindGroup,
    hedef: Option<Hedef>,
    etiket_gorunum: wgpu::TextureView,
    ornekleyici: wgpu::Sampler,
}

/// Her küpün sahne verisi tamponda bu aralıkla durur (dinamik ofset hizası).
const ADIM: u64 = 256;

fn sahne_tamponu(cihaz: &wgpu::Device, kapasite: usize) -> (wgpu::Buffer, usize) {
    let tampon = cihaz.create_buffer(&wgpu::BufferDescriptor {
        label: Some("kup-sahne"),
        size: ADIM * kapasite as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    (tampon, kapasite)
}

fn baglanti_olustur(
    cihaz: &wgpu::Device,
    duzen: &wgpu::BindGroupLayout,
    sahne: &wgpu::Buffer,
    etiket: &wgpu::TextureView,
    ornekleyici: &wgpu::Sampler,
) -> wgpu::BindGroup {
    cihaz.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("kup-baglanti"),
        layout: duzen,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: sahne,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<SahneVerisi>() as u64),
                }),
            },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(etiket) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(ornekleyici) },
        ],
    })
}

/// Kenar yazıları dokusunu oluşturur ve yükler.
fn etiket_dokusu_yukle(cihaz: &wgpu::Device, kuyruk: &wgpu::Queue, metinler: [&str; 4]) -> wgpu::TextureView {
    let n = etiket::ETIKET_BOYUTU;
    let doku = cihaz.create_texture_with_data(
        kuyruk,
        &wgpu::TextureDescriptor {
            label: Some("kup-etiketler"),
            size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &etiket::etiket_dokusu(metinler),
    );
    doku.create_view(&Default::default())
}

impl KupCizici {
    /// Çiziciyi hazırlar (shader'ı derler, küp modelini yükler).
    /// Kenar yazıları boş başlar; `etiketleri_ayarla` ile verilir.
    pub fn yeni(cihaz: &wgpu::Device, kuyruk: &wgpu::Queue) -> Self {
        let shader = cihaz.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("tirtil-kup"),
            source: wgpu::ShaderSource::Wgsl(include_str!("kup.wgsl").into()),
        });

        let (kose_verisi, sira_verisi) = kup_modeli();
        let koseler = cihaz.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("kup-koseler"),
            contents: bytemuck::cast_slice(&kose_verisi),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let siralar = cihaz.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("kup-siralar"),
            contents: bytemuck::cast_slice(&sira_verisi),
            usage: wgpu::BufferUsages::INDEX,
        });
        let (sahne, kapasite) = sahne_tamponu(cihaz, 8);

        let duzen = cihaz.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("kup-duzen"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<SahneVerisi>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let ornekleyici = cihaz.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("kup-ornekleyici"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let etiket_gorunum = etiket_dokusu_yukle(cihaz, kuyruk, ["", "", "", ""]);
        let baglanti = baglanti_olustur(cihaz, &duzen, &sahne, &etiket_gorunum, &ornekleyici);
        let hat_duzeni = cihaz.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("kup-hat-duzeni"),
            bind_group_layouts: &[Some(&duzen)],
            immediate_size: 0,
        });

        let karisim = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
        let hedefler = [Some(wgpu::ColorTargetState {
            format: DOKU_BICIMI,
            blend: karisim,
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let kose_duzeni = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Kose>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2],
        };

        let kup_hatti = |ad: &str, ayiklama: Option<wgpu::Face>| {
            cihaz.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(ad),
                layout: Some(&hat_duzeni),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_kup"),
                    compilation_options: Default::default(),
                    buffers: &[Some(kose_duzeni.clone())],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: ayiklama,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState { count: ORNEK, ..Default::default() },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_kup"),
                    compilation_options: Default::default(),
                    targets: &hedefler,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        // Önce iç (arka) yüzler, sonra ön yüzler: dışbükey küpte derinlik tamponu gerekmez.
        let arka_hatti = kup_hatti("kup-arka", Some(wgpu::Face::Front));
        let on_hatti = kup_hatti("kup-on", Some(wgpu::Face::Back));

        let golge_hatti = cihaz.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("kup-golge"),
            layout: Some(&hat_duzeni),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_golge"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState { count: ORNEK, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_golge"),
                compilation_options: Default::default(),
                targets: &hedefler,
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            golge_hatti,
            arka_hatti,
            on_hatti,
            koseler,
            siralar,
            sira_sayisi: sira_verisi.len() as u32,
            sahne,
            kapasite,
            duzen,
            baglanti,
            hedef: None,
            etiket_gorunum,
            ornekleyici,
        }
    }

    /// Ön yüzün dört kenar yazısını (üst, sağ, alt, sol) ayarlar.
    pub fn etiketleri_ayarla(&mut self, cihaz: &wgpu::Device, kuyruk: &wgpu::Queue, metinler: [&str; 4]) {
        self.etiket_gorunum = etiket_dokusu_yukle(cihaz, kuyruk, metinler);
        self.baglanti =
            baglanti_olustur(cihaz, &self.duzen, &self.sahne, &self.etiket_gorunum, &self.ornekleyici);
    }

    /// Küpü verilen boyutta bir dokuya çizer ve dokuyu döndürür.
    /// Dönen doku saydam zeminlidir (premultiplied alfa) ve Slint'e resim olarak verilebilir.
    pub fn ciz(
        &mut self,
        cihaz: &wgpu::Device,
        kuyruk: &wgpu::Queue,
        en: u32,
        boy: u32,
        durum: &KupDurumu,
    ) -> wgpu::Texture {
        self.ciz_coklu(cihaz, kuyruk, en, boy, std::slice::from_ref(durum))
    }

    /// Birden çok küpü aynı dokuya çizer (açılış animasyonu için).
    /// Önce bütün gölgeler, sonra küpler verilen sırayla çizilir: arkada kalacak küp önce gelmeli.
    pub fn ciz_coklu(
        &mut self,
        cihaz: &wgpu::Device,
        kuyruk: &wgpu::Queue,
        en: u32,
        boy: u32,
        kupler: &[KupDurumu],
    ) -> wgpu::Texture {
        let en = en.max(1);
        let boy = boy.max(1);
        if self.hedef.as_ref().map(|h| (h.en, h.boy)) != Some((en, boy)) {
            self.hedef = Some(hedef_olustur(cihaz, en, boy));
        }
        if kupler.len() > self.kapasite {
            let (tampon, kapasite) = sahne_tamponu(cihaz, kupler.len().next_power_of_two());
            self.baglanti = baglanti_olustur(cihaz, &self.duzen, &tampon, &self.etiket_gorunum, &self.ornekleyici);
            self.sahne = tampon;
            self.kapasite = kapasite;
        }
        let oran = en as f32 / boy as f32;
        let mut veri = vec![0u8; ADIM as usize * kupler.len()];
        for (i, durum) in kupler.iter().enumerate() {
            let (model, vp) = matrisler(durum, oran);
            let sv = SahneVerisi {
                mvp: (vp * model).to_cols_array_2d(),
                model: model.to_cols_array_2d(),
                vp: vp.to_cols_array_2d(),
                kamera: [0.0, 0.0, KAMERA_Z, durum.olcek],
                ayar: [durum.zaman, durum.parlama, golge_yuksekligi(durum), durum.saydamlik],
                renk: [durum.renk[0], durum.renk[1], durum.renk[2], 1.0],
                etiket: [durum.vurgulu.map_or(-1.0, |v| v as f32), durum.etiketler, 0.0, 0.0],
            };
            let bas = i * ADIM as usize;
            veri[bas..bas + std::mem::size_of::<SahneVerisi>()].copy_from_slice(bytemuck::bytes_of(&sv));
        }
        if !veri.is_empty() {
            kuyruk.write_buffer(&self.sahne, 0, &veri);
        }
        let hedef = self.hedef.as_mut().expect("hedef az önce oluşturuldu");
        hedef.sira ^= 1;
        let hedef = &*hedef;
        let sira = hedef.sira;

        let mut kodlayici =
            cihaz.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("kup") });
        {
            let mut gecis = kodlayici.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("kup-gecis"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &hedef.msaa,
                    depth_slice: None,
                    resolve_target: Some(&hedef.sonuc_gorunum[sira]),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            gecis.set_pipeline(&self.golge_hatti);
            for (i, d) in kupler.iter().enumerate() {
                if d.saydamlik > 0.001 && d.olcek > 0.001 {
                    gecis.set_bind_group(0, &self.baglanti, &[(i as u64 * ADIM) as u32]);
                    gecis.draw(0..6, 0..1);
                }
            }
            gecis.set_vertex_buffer(0, self.koseler.slice(..));
            gecis.set_index_buffer(self.siralar.slice(..), wgpu::IndexFormat::Uint16);
            for (i, d) in kupler.iter().enumerate() {
                if d.saydamlik <= 0.001 || d.olcek <= 0.001 {
                    continue;
                }
                gecis.set_bind_group(0, &self.baglanti, &[(i as u64 * ADIM) as u32]);
                gecis.set_pipeline(&self.arka_hatti);
                gecis.draw_indexed(0..self.sira_sayisi, 0, 0..1);
                gecis.set_pipeline(&self.on_hatti);
                gecis.draw_indexed(0..self.sira_sayisi, 0, 0..1);
            }
        }
        kuyruk.submit(Some(kodlayici.finish()));
        hedef.sonuc[sira].clone()
    }
}

/// Çizilmiş dokuyu işlemci belleğine okur: sıkışık satırlı, premultiplied RGBA8.
/// (Uyumlu mod ve test araçları için; normal modda doku doğrudan arayüze verilir.)
pub fn piksellere_oku(cihaz: &wgpu::Device, kuyruk: &wgpu::Queue, doku: &wgpu::Texture) -> Vec<u8> {
    let (en, boy) = (doku.width(), doku.height());
    let satir = (en * 4).div_ceil(256) * 256;
    let tampon = cihaz.create_buffer(&wgpu::BufferDescriptor {
        label: Some("kup-okuma"),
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
    let _ = cihaz.poll(wgpu::PollType::wait_indefinitely());
    let mut cikti = Vec::with_capacity((en * boy * 4) as usize);
    if let Ok(veri) = tampon.slice(..).get_mapped_range() {
        for y in 0..boy {
            let bas = (y * satir) as usize;
            cikti.extend_from_slice(&veri[bas..bas + (en * 4) as usize]);
        }
    }
    cikti
}

/// İşlemciyle (ya da herhangi bir ekran kartıyla) kendi başına çalışan bir wgpu cihazı açar.
/// Uyumlu mod için: Slint'in wgpu'su kullanılamadığında küp bununla çizilir.
pub fn bagimsiz_cihaz() -> Option<(wgpu::Device, wgpu::Queue)> {
    let ornek = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adaptor = [false, true].into_iter().find_map(|yedek| {
        pollster::block_on(ornek.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: yedek,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .ok()
    })?;
    pollster::block_on(adaptor.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

/// Ön yüzün dört kenarına yakın noktaların ekrandaki yerini hesaplar
/// (kenar yazılarını küple birlikte hareket ettirmek için).
pub fn kenar_etiketleri(durum: &KupDurumu, en: f32, boy: f32) -> KenarEtiketleri {
    let (model, vp) = matrisler(durum, en / boy);
    let mvp = vp * model;
    let ekrana = |p: Vec3| -> (f32, f32) {
        let c = mvp * Vec4::new(p.x, p.y, p.z, 1.0);
        let ndc = c.truncate() / c.w;
        ((ndc.x + 1.0) * 0.5 * en, (1.0 - ndc.y) * 0.5 * boy)
    };
    // Ön yüz (+Z) izleyiciye ne kadar dönük?
    let normal = (model * Vec4::new(0.0, 0.0, 1.0, 0.0)).truncate().normalize();
    let merkez = (model * Vec4::new(0.0, 0.0, 1.0, 1.0)).truncate();
    let bakis = (Vec3::new(0.0, 0.0, KAMERA_Z) - merkez).normalize();
    let gorunurluk = normal.dot(bakis).clamp(0.0, 1.0);

    // Her kenar için: yazı noktası ve yazının okunma yönünü veren iki nokta.
    let ic = 0.79; // kenardan içeri ne kadar (çerçevenin hemen içi)
    let tanim = [
        (Vec3::new(0.0, ic, 1.0), Vec3::new(-0.5, ic, 1.0), Vec3::new(0.5, ic, 1.0)), // üst: soldan sağa
        (Vec3::new(ic, 0.0, 1.0), Vec3::new(ic, 0.5, 1.0), Vec3::new(ic, -0.5, 1.0)), // sağ: yukarıdan aşağı
        (Vec3::new(0.0, -ic, 1.0), Vec3::new(-0.5, -ic, 1.0), Vec3::new(0.5, -ic, 1.0)), // alt: soldan sağa
        (Vec3::new(-ic, 0.0, 1.0), Vec3::new(-ic, -0.5, 1.0), Vec3::new(-ic, 0.5, 1.0)), // sol: aşağıdan yukarı
    ];
    tanim.map(|(nokta, bas, son)| {
        let (x, y) = ekrana(nokta);
        let (x1, y1) = ekrana(bas);
        let (x2, y2) = ekrana(son);
        EtiketKonumu { x, y, aci: (y2 - y1).atan2(x2 - x1).to_degrees(), gorunurluk }
    })
}

fn golge_yuksekligi(d: &KupDurumu) -> f32 {
    d.zemin.unwrap_or(d.konum[1] - 1.45 * d.olcek)
}

fn matrisler(d: &KupDurumu, oran: f32) -> (Mat4, Mat4) {
    let donus = Quat::from_rotation_x(d.rx) * Quat::from_rotation_y(d.ry) * Quat::from_rotation_z(d.rz);
    let model = Mat4::from_scale_rotation_translation(
        Vec3::splat(d.olcek),
        donus,
        Vec3::new(d.konum[0], d.konum[1], 0.0),
    );
    let gorus = glam::camera::rh::view::look_at_mat4(Vec3::new(0.0, 0.0, KAMERA_Z), Vec3::ZERO, Vec3::Y);
    // wgpu: derinlik 0..1, Y yukarı → "directx" kuralı
    let izdusum = glam::camera::rh::proj::directx::perspective(GORUS_ACISI.to_radians(), oran, 0.1, 50.0);
    (model, izdusum * gorus)
}

fn hedef_olustur(cihaz: &wgpu::Device, en: u32, boy: u32) -> Hedef {
    let boyut = wgpu::Extent3d { width: en, height: boy, depth_or_array_layers: 1 };
    let msaa = cihaz.create_texture(&wgpu::TextureDescriptor {
        label: Some("kup-msaa"),
        size: boyut,
        mip_level_count: 1,
        sample_count: ORNEK,
        dimension: wgpu::TextureDimension::D2,
        format: DOKU_BICIMI,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let sonuc_yap = || cihaz.create_texture(&wgpu::TextureDescriptor {
        label: Some("kup-sonuc"),
        size: boyut,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DOKU_BICIMI,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let sonuc = [sonuc_yap(), sonuc_yap()];
    Hedef {
        en,
        boy,
        msaa: msaa.create_view(&Default::default()),
        sonuc_gorunum: [sonuc[0].create_view(&Default::default()), sonuc[1].create_view(&Default::default())],
        sonuc,
        sira: 0,
    }
}

/// Dış kenar yuvarlaklığının yarıçapı (küp yarı-boyu 1.0 iken).
const KENAR_YARICAPI: f32 = 0.06;
/// Çerçevenin iç sınırı: yüz ortasından bu orana kadar çerçeve düz ve en yüksektedir.
const CERCEVE_IC: f32 = 0.905;
/// İçe inen eğimin bittiği yer; bundan içerisi gömük panel.
const PANEL_SINIRI: f32 = 0.845;
/// Panelin gömülme derinliği.
const PANEL_DERINLIGI: f32 = 0.04;

/// Yüz üzerindeki bir ızgara durağı: konumu ve normalin hangi taraftan okunacağı
/// (keskin kırımlarda iki yanın normali ayrı olsun diye aynı konuma iki durak konur).
#[derive(Clone, Copy)]
struct Durak {
    deger: f32,
    taraf: f32,
}

/// Bir yüz boyunca ızgara durakları (-1..1): dış kavis, düz çerçeve, eğim, panel.
fn izgara() -> Vec<Durak> {
    let r = KENAR_YARICAPI;
    let mut yari = Vec::new(); // 0..1 arası, sonra aynalanır
    let ekle = |v: &mut Vec<Durak>, d: f32, t: f32| v.push(Durak { deger: d, taraf: t });
    // panel (merkezden dışa)
    for i in 0..4 {
        ekle(&mut yari, PANEL_SINIRI * i as f32 / 4.0, 0.0);
    }
    ekle(&mut yari, PANEL_SINIRI, -1.0); // panel tarafı
    ekle(&mut yari, PANEL_SINIRI, 1.0); // eğim tarafı
    ekle(&mut yari, (PANEL_SINIRI + CERCEVE_IC) * 0.5, 0.0);
    ekle(&mut yari, CERCEVE_IC, -1.0); // eğim tarafı
    ekle(&mut yari, CERCEVE_IC, 1.0); // çerçeve tarafı
    ekle(&mut yari, (CERCEVE_IC + 1.0 - r) * 0.5, 0.0);
    for i in 0..=6 {
        ekle(&mut yari, (1.0 - r) + r * i as f32 / 6.0, 0.0);
    }
    let mut tum: Vec<Durak> = yari.iter().rev().map(|d| Durak { deger: -d.deger, taraf: -d.taraf }).collect();
    tum.pop(); // 0 iki kez olmasın
    tum.extend(yari);
    tum
}

/// Yüzün ortasından uzaklığa (m = max(|u|,|v|)) göre yükseklik: panel gömük, çerçeve tam.
fn yukseklik(m: f32) -> f32 {
    if m <= PANEL_SINIRI {
        1.0 - PANEL_DERINLIGI
    } else if m >= CERCEVE_IC {
        1.0
    } else {
        let t = (m - PANEL_SINIRI) / (CERCEVE_IC - PANEL_SINIRI);
        1.0 - PANEL_DERINLIGI * (1.0 - t)
    }
}

/// Pahlı çerçeveli, kenarları yuvarlatılmış, tek parça kapalı küp.
/// Her yüz: gömük bir panel, içe doğru eğimli pah, düz kalın çerçeve ve yuvarlak dış kenar.
/// Komşu yüzlerin kenar noktaları aynı yere düşer; arada boşluk kalmaz.
fn kup_modeli() -> (Vec<Kose>, Vec<u16>) {
    let yuzler = [
        (Vec3::Z, Vec3::X, Vec3::Y),
        (Vec3::NEG_Z, Vec3::NEG_X, Vec3::Y),
        (Vec3::X, Vec3::NEG_Z, Vec3::Y),
        (Vec3::NEG_X, Vec3::Z, Vec3::Y),
        (Vec3::Y, Vec3::X, Vec3::NEG_Z),
        (Vec3::NEG_Y, Vec3::X, Vec3::Z),
    ];
    let r = KENAR_YARICAPI;
    let ic = 1.0 - r;
    let duraklar = izgara();
    let k = duraklar.len();
    let egim = PANEL_DERINLIGI / (CERCEVE_IC - PANEL_SINIRI);
    let mut koseler = Vec::with_capacity(6 * k * k);
    let mut siralar = Vec::with_capacity(6 * (k - 1) * (k - 1) * 6);
    for (n, u, v) in yuzler {
        let bas = koseler.len();
        for (j, dv) in duraklar.iter().enumerate() {
            for (i, du) in duraklar.iter().enumerate() {
                let (su, sv) = (du.deger, dv.deger);
                let m = su.abs().max(sv.abs());
                let (konum, normal) = if m > ic {
                    // dış kavis: yuvarlak kabuk
                    let kup_noktasi = n + u * su + v * sv;
                    let cekirdek = kup_noktasi.clamp(Vec3::splat(-ic), Vec3::splat(ic));
                    let nn = (kup_noktasi - cekirdek).normalize_or(n);
                    (cekirdek + nn * r, nn)
                } else {
                    let h = yukseklik(m);
                    // Normal: hangi eksen m'yi belirliyor ve durak hangi taraftan okunuyor
                    let (eksen, deger, taraf) = if su.abs() >= sv.abs() { (u, su, du.taraf) } else { (v, sv, dv.taraf) };
                    let tarafli = (m + 1e-4 * if deger >= 0.0 { taraf } else { -taraf }).clamp(0.0, 1.0);
                    let egimde = tarafli > PANEL_SINIRI && tarafli < CERCEVE_IC;
                    let nn = if egimde {
                        // yükseklik dışa doğru artıyor: normal yüz ortasına doğru eğilir
                        (n - eksen * deger.signum() * egim).normalize()
                    } else {
                        n
                    };
                    (n * h + u * su + v * sv, nn)
                };
                koseler.push(Kose {
                    konum: konum.to_array(),
                    normal: normal.to_array(),
                    uv: [i as f32 / (k - 1) as f32, 1.0 - j as f32 / (k - 1) as f32],
                });
            }
        }
        for j in 0..k - 1 {
            for i in 0..k - 1 {
                let a = (bas + j * k + i) as u16;
                let b = a + 1;
                let c = a + 1 + k as u16;
                let d = a + k as u16;
                // Köşelerdeki gönye (çapraz birleşim) kırımına uysun diye dörtgeni
                // o kırım yönünde böl: aynı işaretli çeyreklerde u=v, karşıtta u=-v.
                let orta_u = duraklar[i].deger + duraklar[i + 1].deger;
                let orta_v = duraklar[j].deger + duraklar[j + 1].deger;
                if orta_u * orta_v >= 0.0 {
                    siralar.extend_from_slice(&[a, b, c, a, c, d]);
                } else {
                    siralar.extend_from_slice(&[a, b, d, b, c, d]);
                }
            }
        }
    }
    (koseler, siralar)
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn model_boyutu_ve_sira_sinirlari() {
        let (k, s) = kup_modeli();
        let n = izgara().len();
        assert_eq!(k.len(), 6 * n * n);
        assert_eq!(s.len(), 6 * (n - 1) * (n - 1) * 6);
        assert!(k.len() < u16::MAX as usize);
        assert!(s.iter().all(|&i| (i as usize) < k.len()));
    }

    #[test]
    fn sarim_disa_bakiyor() {
        // Alanı olan her üçgenin (b-a)×(c-a) yönü dışa (merkezden uzağa) bakmalı.
        let (k, s) = kup_modeli();
        for uc in s.chunks(3) {
            let a = Vec3::from(k[uc[0] as usize].konum);
            let b = Vec3::from(k[uc[1] as usize].konum);
            let c = Vec3::from(k[uc[2] as usize].konum);
            let alan = (b - a).cross(c - a);
            if alan.length() > 1e-7 {
                assert!(alan.dot((a + b + c) / 3.0) > 0.0, "{a:?} {b:?} {c:?} {alan:?}");
            }
        }
    }

    #[test]
    fn kabuk_kapali_bosluk_yok() {
        // Her köşe noktası yuvarlak kabuğun üzerinde; her kenar noktasının komşu yüzde eşi var.
        let (k, _) = kup_modeli();
        let ic = 1.0 - KENAR_YARICAPI;
        for v in &k {
            let p = Vec3::from(v.konum);
            // Küpün dışına taşan nokta olmamalı; kavisteki noktalar kabuğun üzerinde olmalı.
            assert!(p.abs().max_element() <= 1.0 + 1e-4);
            let q = p.abs();
            let ikinci = q.x + q.y + q.z - q.max_element() - q.min_element();
            if ikinci > ic + 1e-3 {
                let cekirdek = p.clamp(Vec3::splat(-ic), Vec3::splat(ic));
                assert!(((p - cekirdek).length() - KENAR_YARICAPI).abs() < 1e-3);
            }
        }
        // Kenar noktaları (yüz ızgarasının dış halkası) en az iki kez bulunmalı.
        let mut sayac = std::collections::HashMap::new();
        for v in &k {
            let anahtar = v.konum.map(|x| (x * 1e4).round() as i32);
            *sayac.entry(anahtar).or_insert(0) += 1;
        }
        let n = izgara().len();
        for yuz in 0..6 {
            for i in 0..n {
                for &j in &[0, n - 1] {
                    for (a, b) in [(i, j), (j, i)] {
                        let v = &k[yuz * n * n + a * n + b];
                        let anahtar = v.konum.map(|x| (x * 1e4).round() as i32);
                        assert!(sayac[&anahtar] >= 2, "kenarda boşluk: {:?}", v.konum);
                    }
                }
            }
        }
    }

    #[test]
    fn duz_durusta_etiketler_dogru_tarafta() {
        let e = kenar_etiketleri(&KupDurumu::default(), 1280.0, 720.0);
        let (ust, sag, alt, sol) = (e[0], e[1], e[2], e[3]);
        assert!(ust.y < alt.y);
        assert!(sol.x < sag.x);
        assert!((ust.aci).abs() < 1.0);
        assert!((sag.aci - 90.0).abs() < 1.0);
        assert!((sol.aci + 90.0).abs() < 1.0);
        assert!(ust.gorunurluk > 0.99);
    }

    #[test]
    fn ust_yuz_one_gelince_on_yuz_gorunmez() {
        let d = KupDurumu { rx: std::f32::consts::FRAC_PI_2, ..Default::default() };
        let e = kenar_etiketleri(&d, 1280.0, 720.0);
        assert!(e[0].gorunurluk < 0.01);
    }
}
