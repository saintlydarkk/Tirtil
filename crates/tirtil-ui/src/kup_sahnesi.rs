//! Küp menünün çizimi ve animasyonu: menü durumunu (kup_menu) yaylara, yayları 3D küpe çevirir.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, ModelRc, VecModel};
use tirtil_kup::acilis::{self, AcilisOlayi};
use tirtil_kup::{bagimsiz_cihaz, kenar_etiketleri, piksellere_oku, KupCizici, KupDurumu};
use tirtil_ses::{Calici, Olay};

use crate::kup_menu::{Ekran, Menu, Sonuc, Tus, Yon, YUZLER};
use crate::yay::Yay;
use crate::{AnaPencere, Etiket, LedNokta};

const CANLI_ARALIK: Duration = Duration::from_millis(16);
const BEKLEME_ARALIGI: Duration = Duration::from_millis(250);

pub struct KupSahnesi {
    pub menu: Menu,
    rx: Yay,
    ry: Yay,
    olcek: Yay,
    saydam: Yay,
    renk: [Yay; 3],
    cizici: Option<KupCizici>,
    gpu: Option<(wgpu::Device, wgpu::Queue)>,
    son: Instant,
    zaman: f32,
    /// Ana menüdeki hafif süzülme salınımının o anki gücü (0..1, yumuşak geçişli).
    salinim: f32,
    son_boyut: (u32, u32),
    etiketler: Rc<VecModel<Etiket>>,
    zamanlayici: slint::Timer,
    /// Bölüm açılınca/kapanınca arayüze bildirmek için.
    acik_bolum: Option<(Yon, usize)>,
    /// true: Slint de wgpu ile çiziyor, doku doğrudan verilir.
    /// false: uyumlu mod — küp ayrı bir wgpu cihazında çizilip piksel olarak kopyalanır.
    dogrudan: bool,
    /// Açılış animasyonu sürüyorsa başladığı an.
    acilis: Option<Instant>,
    /// Açılış müziği (çalıyorsa). Atlanınca kısılarak susar, sonra bırakılır.
    muzik: Option<Calici>,
    /// Menü ses efektleri (dönüş, giriş, çıkış). Ses aygıtı yoksa ya da ses kapalıysa yok.
    efekt: Option<tirtil_ses::EfektCalici>,
    /// Fareyle sürükleme: basılan nokta ve sürükleme oldu mu.
    fare_bas: Option<(f32, f32)>,
    suruklendi: bool,
    muzik_bitis: Option<Instant>,
    /// Açılış istendi ama çizim cihazı henüz hazır değil: ilk karede başlar.
    bekleyen_acilis: Option<AcilisAyari>,
    /// Açılış öncesi ısınma: üst üste kaç kare akıcı çizildi, ısınma ne zaman başladı.
    /// (Ekran kartı ilk karelerde shader derlerken takılır; animasyon o sırada başlarsa
    /// ilk saniyeler atlanmış görünür.)
    akici_kare: u32,
    son_kare_ani: Option<Instant>,
    /// Ekran kartı yolunda gerçekten ekrana basılan kare sayısı (çizim bildiriminden).
    /// `None`: bu bilgi yok (uyumlu mod), zamanlayıcıya güvenilir.
    basilan_kare: Option<u32>,
    /// Farenin ileri tuşu için: geri çıkılan ekranlar (en sonuncusu en üstte).
    ileri_gecmisi: Vec<Ekran>,
    /// Bölüme girerken küp minik küplere dağılır, çıkarken toplanır: (başlangıç, dağılıyor mu).
    dagilma: Option<(Instant, bool)>,
    onceki_bolumde: bool,
    isinma_bas: Option<Instant>,
}

/// Açılış ayarları (tirtil-settings'ten).
#[derive(Debug, Clone)]
pub struct AcilisAyari {
    pub animasyon: bool,
    pub muzik: bool,
    pub ses_duzeyi: f32,
    /// Tırtıl müziği yerine çalınacak .wav (ayarlardan).
    pub muzik_dosyasi: Option<std::path::PathBuf>,
}

thread_local! {
    /// Ayar ekranının menü seslerini anında değiştirebilmesi için sahneye zayıf bağ.
    static SAHNE: RefCell<std::rc::Weak<RefCell<KupSahnesi>>> = const { RefCell::new(std::rc::Weak::new()) };
}

/// Menü ses ayarlarını uygular (paket, özel dosyalar, düzey). Okunamayan dosyaların hatalarını döndürür.
pub fn sesleri_uygula(ses: &tirtil_settings::Ses) -> Vec<String> {
    SAHNE.with(|z| {
        let Some(sahne) = z.borrow().upgrade() else { return Vec::new() };
        let s = sahne.borrow();
        let Some(e) = &s.efekt else { return Vec::new() };
        e.duzey_ayarla(if ses.menu_sesleri { ses.menu_ses_duzeyi as f32 } else { 0.0 });
        let yol = |y: &String| (!y.trim().is_empty()).then(|| std::path::PathBuf::from(y.trim()));
        e.sesleri_ayarla(
            tirtil_ses::Paket::adindan(&ses.ses_paketi),
            [yol(&ses.hareket_sesi), yol(&ses.giris_sesi), yol(&ses.geri_sesi), yol(&ses.gecersiz_sesi)],
        )
    })
}

pub type Paylasimli = Rc<RefCell<KupSahnesi>>;

/// Bölüm kimliği (arayüzdeki `bolum` özelliği) ve başlığı.
pub fn bolum_kimligi(yon: Yon, secim: usize) -> &'static str {
    match (yon, secim) {
        (Yon::Ust, 0) => "sohbetler",
        (Yon::Ust, _) => "cihazlar",
        (Yon::Sag, 0) => "dosya-gonder",
        (Yon::Sag, _) => "aktarim-gecmisi",
        (Yon::Alt, 0) => "ag-paneli",
        (Yon::Alt, _) => "ag-testi",
        (Yon::Sol, 0) => "ayarlar",
        (Yon::Sol, _) => "gelistirici",
    }
}

impl KupSahnesi {
    pub fn kur(pencere: &AnaPencere, dogrudan: bool, acilis_ayari: AcilisAyari) -> Paylasimli {
        let menu = Menu::default();
        let h = menu.hedef();
        let etiketler = Rc::new(VecModel::from(vec![Etiket::default(); 4]));
        pencere.set_etiketler(ModelRc::from(etiketler.clone()));
        let renk0 = YUZLER[0].renk;
        let sahne = Rc::new(RefCell::new(KupSahnesi {
            menu,
            rx: Yay::yeni(h.rx, 150.0, 16.0),
            ry: Yay::yeni(h.ry, 150.0, 16.0),
            olcek: Yay::yeni(h.olcek, 120.0, 20.0),
            saydam: Yay::yeni(h.saydamlik, 90.0, 19.0),
            renk: renk0.map(|c| Yay::yeni(c, 60.0, 15.5)),
            cizici: None,
            gpu: None,
            son: Instant::now(),
            zaman: 0.0,
            salinim: 0.0,
            son_boyut: (0, 0),
            etiketler,
            zamanlayici: slint::Timer::default(),
            acik_bolum: None,
            dogrudan,
            acilis: None,
            muzik: None,
            fare_bas: None,
            suruklendi: false,
            efekt: tirtil_ses::EfektCalici::yeni(0.7),
            muzik_bitis: None,
            bekleyen_acilis: None,
            akici_kare: 0,
            son_kare_ani: None,
            basilan_kare: None,
            ileri_gecmisi: Vec::new(),
            dagilma: None,
            onceki_bolumde: false,
            isinma_bas: None,
        }));
        SAHNE.with(|z| *z.borrow_mut() = Rc::downgrade(&sahne));

        if acilis_ayari.animasyon {
            // Saat, ilk kare çizilebildiğinde başlar (pencere ve ekran kartı hazır olunca).
            sahne.borrow_mut().bekleyen_acilis = Some(acilis_ayari);
            pencere.set_acilis_acik(true);
            pencere.set_menu_gorunur(0.0);
            pencere.set_baslik_noktalari(ModelRc::new(VecModel::from(led_noktalari("TIRTIL"))));
        }

        if !dogrudan {
            // Uyumlu mod: kendi wgpu cihazımızı aç (gerekirse işlemciyle).
            match bagimsiz_cihaz() {
                Some((cihaz, kuyruk)) => {
                    let mut s = sahne.borrow_mut();
                    s.cizici = Some(menu_cizicisi(&cihaz, &kuyruk));
                    s.gpu = Some((cihaz, kuyruk));
                }
                None => kayit!("Uyarı: küp çizilemiyor; hiçbir çizim cihazı bulunamadı."),
            }
            let zayif = pencere.as_weak();
            let sahne2 = sahne.clone();
            slint::Timer::single_shot(Duration::from_millis(1), move || {
                if let Some(p) = zayif.upgrade() {
                    canlandir(&p, &sahne2);
                }
            });
            return sahne;
        }

        // Slint'in kullandığı wgpu cihazını al ve çiziciyi kur.
        {
            let sahne = sahne.clone();
            let zayif = pencere.as_weak();
            pencere
                .window()
                .set_rendering_notifier(move |durum, api| {
                    // Ekrana gerçekten basılan kareleri say (açılış ancak görüntü akarken başlasın).
                    if matches!(durum, slint::RenderingState::AfterRendering) {
                        if let Ok(mut s) = sahne.try_borrow_mut() {
                            s.basilan_kare = Some(s.basilan_kare.unwrap_or(0).saturating_add(1));
                        }
                        return;
                    }
                    if let (slint::RenderingState::RenderingSetup, slint::GraphicsAPI::WGPU30 { device, queue, .. }) =
                        (durum, api)
                    {
                        kayit!("Ekran kartı hazır; küp çizicisi kuruluyor.");
                        let mut s = sahne.borrow_mut();
                        s.cizici = Some(menu_cizicisi(device, queue));
                        kayit!("Küp çizicisi hazır.");
                        s.gpu = Some((device.clone(), queue.clone()));
                        let zayif = zayif.clone();
                        let sahne2 = sahne.clone();
                        // Çizim döngüsünün dışında ilk kareyi iste.
                        slint::Timer::single_shot(Duration::from_millis(1), move || {
                            if let Some(p) = zayif.upgrade() {
                                canlandir(&p, &sahne2);
                            }
                        });
                    }
                })
                .expect("çizim bildirimi kurulamadı");
        }
        sahne
    }

    /// Bir tuşu menüye uygular ve animasyonu başlatır.
    pub fn tus(&mut self, t: Tus) -> Sonuc {
        let sonuc = self.menu.tus(t);
        let h = self.menu.hedef();
        self.rx.hedef = h.rx;
        self.ry.hedef = h.ry;
        self.olcek.hedef = h.olcek;
        self.saydam.hedef = h.saydamlik;
        let yuz_rengi = match self.menu.ekran {
            Ekran::Ana { egik: Some(y) } | Ekran::Onizleme { yon: y, .. } | Ekran::Bolum { yon: y, .. } => {
                YUZLER[y.sira()].renk
            }
            Ekran::Ana { egik: None } => [0.30, 0.24, 0.78],
        };
        for (yay, c) in self.renk.iter_mut().zip(yuz_rengi) {
            yay.hedef = c;
        }
        sonuc
    }

    /// Açılış sürüyor mu?
    pub fn acilista(&self) -> bool {
        self.acilis.is_some() || self.bekleyen_acilis.is_some()
    }

    /// Açılışı bitirir (atlanınca ya da süre dolunca).
    fn acilisi_bitir(&mut self, p: &AnaPencere) {
        let bekliyordu = self.bekleyen_acilis.take().is_some();
        if self.acilis.take().is_some() || bekliyordu {
            if let Some(m) = &self.muzik {
                m.sustur();
                self.muzik_bitis = Some(Instant::now() + Duration::from_millis(300));
            }
            p.set_acilis_acik(false);
            p.set_acilis_baslik(0.0);
            p.set_menu_gorunur(1.0);
            // Menüyü dinlenme duruşundan başlat (yaylar zaten orada).
            self.son_boyut = (0, 0);
        }
    }

    fn durdu(&self) -> bool {
        self.rx.durdu() && self.ry.durdu() && self.olcek.durdu() && self.saydam.durdu() && self.renk.iter().all(|r| r.durdu())
    }
}

static ILK_KARE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static KARE_HATASI: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dağılma / toplanma animasyonunun süresi (sn).
const DAGILMA_SURESI: f32 = 0.75;
/// Kaç minik küp.
const MINIK_SAYISI: usize = 36;

/// Basit, tekrarlanabilir sözde rastgele sayı (0..1).
fn karistir(i: usize, tuz: u32) -> f32 {
    let mut x = (i as u32).wrapping_mul(0x9E37_79B9) ^ tuz.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2C1B_3C6D);
    x ^= x >> 12;
    (x & 0xFFFF) as f32 / 65535.0
}

/// Küpten çıkıp ekrana yayılan (ya da geri toplanan) minik küpler.
/// `p`: 0..1 ilerleme; `dagil`: true ise küpten dışarı, false ise dışarıdan küpe.
fn minik_kupler(p: f32, dagil: bool, zaman: f32) -> Vec<KupDurumu> {
    let t = if dagil { p } else { 1.0 - p };
    // Yumuşak çıkış: hızlı başlar, yavaşlayarak yerine oturur.
    let e = 1.0 - (1.0 - t).powi(3);
    (0..MINIK_SAYISI)
        .map(|i| {
            let (a, b, c) = (karistir(i, 1), karistir(i, 2), karistir(i, 3));
            // Küpün yüzeyinde bir başlangıç noktası
            let bas = [(a - 0.5) * 1.2, (b - 0.5) * 1.2];
            // Ekranda, ızgaraya oturan bir bitiş noktası
            let son = [((a - 0.5) * 7.0 * 2.0).round() / 2.0, ((b - 0.5) * 4.0 * 2.0).round() / 2.0];
            let gecikme = c * 0.25;
            let ee = ((e - gecikme) / (1.0 - gecikme)).clamp(0.0, 1.0);
            KupDurumu {
                rx: zaman * 2.0 + c * 6.0,
                ry: zaman * 1.5 + a * 6.0,
                rz: b * 3.0,
                olcek: 0.07 + 0.05 * c,
                konum: [bas[0] + (son[0] - bas[0]) * ee, bas[1] + (son[1] - bas[1]) * ee],
                saydamlik: (1.0 - ee).powf(0.7) * if dagil { 1.0 } else { (p * 3.0).min(1.0) },
                zaman,
                zemin: Some(-50.0),
                ..Default::default()
            }
        })
        .collect()
}

/// Küp çiziciyi kurar ve menü adlarını ön yüzün kenarlarına yazar.
fn menu_cizicisi(cihaz: &tirtil_kup::wgpu::Device, kuyruk: &tirtil_kup::wgpu::Queue) -> KupCizici {
    let mut c = KupCizici::yeni(cihaz, kuyruk);
    c.etiketleri_ayarla(cihaz, kuyruk, Yon::HEPSI.map(|y| YUZLER[y.sira()].ad));
    c
}

/// Animasyonu başlat (zaten çalışıyorsa hızlı moda al).
pub fn canlandir(p: &AnaPencere, sahne: &Paylasimli) {
    let s = sahne.borrow();
    if s.zamanlayici.running() {
        s.zamanlayici.set_interval(CANLI_ARALIK);
        return;
    }
    let zayif = p.as_weak();
    let sahne2 = sahne.clone();
    s.zamanlayici.start(slint::TimerMode::Repeated, CANLI_ARALIK, move || {
        if let Some(p) = zayif.upgrade() {
            kare(&p, &sahne2);
        }
    });
    drop(s);
    let mut s = sahne.borrow_mut();
    s.son = Instant::now();
}

/// Bir kare: yayları ilerlet, küpü çiz, yazıları yerleştir.
fn kare(p: &AnaPencere, sahne: &Paylasimli) {
    let mut s = sahne.borrow_mut();
    let simdi = Instant::now();
    let dt = (simdi - s.son).as_secs_f32().min(0.05);
    s.son = simdi;

    let boyut = p.window().size();
    let boyut = (boyut.width.max(1), boyut.height.max(1));
    let boyut_degisti = boyut != s.son_boyut;
    // Bekleyen açılışı, çizim cihazı hazır ve kareler akıcı akmaya başlayınca başlat
    // (müzik de aynı andan hizalanır). En fazla 2 sn beklenir.
    if s.cizici.is_some() && s.bekleyen_acilis.is_some() {
        let isinma_bas = *s.isinma_bas.get_or_insert(simdi);
        s.akici_kare = if dt < 0.04 { s.akici_kare + 1 } else { 0 };
        // Ekran kartı yolunda: küp dokusu en az birkaç kez ekrana gerçekten basılmış olmalı.
        let ekranda = s.basilan_kare.is_none_or(|n| n >= 6);
        if (s.akici_kare >= 4 && ekranda) || simdi - isinma_bas > Duration::from_secs(4) {
            if let Some(ayar) = s.bekleyen_acilis.take() {
                let bas = Instant::now();
                s.acilis = Some(bas);
                kayit!("Açılış animasyonu başladı ({} ms ısınmadan sonra).", (simdi - isinma_bas).as_millis());
                if ayar.muzik && ayar.ses_duzeyi > 0.0 {
                    s.muzik = match ayar.muzik_dosyasi {
                        Some(yol) => Calici::acilis_dosyadan(yol, ayar.ses_duzeyi, bas),
                        None => Calici::acilis(ses_olaylari(), acilis::SURE, ayar.ses_duzeyi, bas),
                    };
                }
            }
        }
    }
    // Animasyon sırasında uzun bir takılma olursa (pencere taşıma, sistem yükü) animasyonu
    // atlatmak yerine o kadar ileri kaydır; böylece hiçbir an kaçmaz.
    if let Some(bas) = s.acilis {
        let gercek = (simdi - s.son_kare_ani.unwrap_or(simdi)).as_secs_f32();
        if gercek > 0.15 && s.muzik.is_none() {
            s.acilis = Some(bas + Duration::from_secs_f32(gercek - 0.05));
        }
    }
    s.son_kare_ani = Some(simdi);
    // Ana menüde küp, havada süzülüyormuş gibi çok hafif salınır (her zaman canlı).
    let ana_menude = matches!(s.menu.ekran, Ekran::Ana { .. }) && !s.acilista();
    let hedef_salinim = if ana_menude { 1.0 } else { 0.0 };
    s.salinim += (hedef_salinim - s.salinim) * (dt * 3.0).min(1.0);
    let hareketli = !s.durdu() || s.acilista() || s.salinim > 0.001 || s.dagilma.is_some();

    // Atlanan müzik kısıldıysa bırak.
    if s.muzik_bitis.is_some_and(|b| simdi >= b) {
        s.muzik = None;
        s.muzik_bitis = None;
    }

    if !hareketli && !boyut_degisti {
        // Hiçbir şey değişmiyor: çizme, yavaş moda geç (işlemci neredeyse boşta).
        s.zamanlayici.set_interval(BEKLEME_ARALIGI);
        return;
    }
    s.zamanlayici.set_interval(CANLI_ARALIK);
    s.son_boyut = boyut;
    s.zaman += dt;
    {
        let KupSahnesi { rx, ry, olcek, saydam, renk, .. } = &mut *s;
        for y in [rx, ry, olcek, saydam] {
            y.ilerle(dt);
        }
        for y in renk.iter_mut() {
            y.ilerle(dt);
        }
    }

    let (t, k) = (s.zaman, s.salinim);
    let durum = KupDurumu {
        rx: s.rx.deger + k * 0.035 * (t * 0.8).sin(),
        ry: s.ry.deger + k * 0.05 * (t * 0.55 + 1.0).sin(),
        rz: k * (-0.06 + 0.02 * (t * 0.45).sin()),
        olcek: s.olcek.deger,
        saydamlik: s.saydam.deger.clamp(0.0, 1.0),
        zaman: s.zaman,
        renk: [s.renk[0].deger, s.renk[1].deger, s.renk[2].deger],
        parlama: if s.menu.vurgulu().is_some() { 0.6 } else { 0.0 },
        etiketler: if matches!(s.menu.ekran, Ekran::Ana { .. }) { 1.0 } else { 0.0 },
        vurgulu: s.menu.vurgulu().map(|y| y.sira() as u8),
        ..Default::default()
    };

    // Açılış animasyonu: küp listesi zamana göre hesaplanır.
    let mut menu_gorunur = 1.0;
    let kupler: Vec<KupDurumu> = match s.acilis {
        Some(bas) => {
            let k = acilis::kare(bas.elapsed().as_secs_f32(), &durum);
            p.set_acilis_baslik(k.baslik);
            p.set_menu_gorunur(k.menu);
            menu_gorunur = k.menu;
            if k.bitti {
                s.acilisi_bitir(p);
                vec![durum]
            } else {
                // Büyük küp doğarken kenar yazıları menüyle birlikte belirsin.
                let mut kupler = k.kupler;
                if let Some(son) = kupler.last_mut() {
                    // Yazılar, TIRTIL başlığı söndükçe belirsin (üst üste binmesin).
                    son.etiketler = k.menu * (1.0 - k.baslik).clamp(0.0, 1.0);
                }
                kupler
            }
        }
        // Açılış ısınırken ekran boş (siyah) kalır; menü küpü önceden görünmez.
        None if s.bekleyen_acilis.is_some() => Vec::new(),
        None => vec![durum],
    };
    // Bölüme giriş/çıkış: minik küplerin dağılıp toplanması.
    let bolumde = matches!(s.menu.ekran, Ekran::Bolum { .. });
    if bolumde != s.onceki_bolumde {
        s.onceki_bolumde = bolumde;
        s.dagilma = Some((simdi, bolumde));
    }
    let mut kupler = kupler;
    if let Some((bas, dagil)) = s.dagilma {
        let gecen = (simdi - bas).as_secs_f32();
        if gecen >= DAGILMA_SURESI {
            s.dagilma = None;
        } else {
            kupler.extend(minik_kupler(gecen / DAGILMA_SURESI, dagil, s.zaman));
        }
    }

    // 3D küp
    let dogrudan = s.dogrudan;
    let KupSahnesi { cizici, gpu, .. } = &mut *s;
    if let (Some(cizici), Some((cihaz, kuyruk))) = (cizici.as_mut(), gpu.as_ref()) {
        if dogrudan {
            let doku = cizici.ciz_coklu(cihaz, kuyruk, boyut.0, boyut.1, &kupler);
            match slint::Image::try_from(doku) {
                Ok(resim) => {
                    if !ILK_KARE.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        kayit!("İlk küp karesi ekrana verildi ({}×{}).", boyut.0, boyut.1);
                    }
                    p.set_kup_dokusu(resim);
                    // Doku aynı nesne olduğu için Slint değiştiğini anlamaz: pencereyi açıkça
                    // yeniden çizdir. (Yoksa açılışta görüntü donuk kalır, yalnızca ses gelir.)
                    p.window().request_redraw();
                }
                Err(e) => {
                    if !KARE_HATASI.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        kayit!("HATA: küp dokusu arayüze verilemedi: {e:?}");
                    }
                }
            }
        } else {
            // Uyumlu mod: yarı çözünürlükte çiz, işlemci belleğine kopyala.
            let (en, boy) = ((boyut.0 / 2).max(1), (boyut.1 / 2).max(1));
            let doku = cizici.ciz_coklu(cihaz, kuyruk, en, boy, &kupler);
            let pikseller = piksellere_oku(cihaz, kuyruk, &doku);
            if pikseller.len() == (en * boy * 4) as usize {
                let tampon = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&pikseller, en, boy);
                p.set_kup_dokusu(slint::Image::from_rgba8_premultiplied(tampon));
            }
        }
    }

    // Kenar yazıları (fiziksel pikselden mantıksal piksele)
    let olcek = p.window().scale_factor();
    let konumlar = kenar_etiketleri(&durum, boyut.0 as f32, boyut.1 as f32);
    let ana_ekranda = matches!(s.menu.ekran, Ekran::Ana { .. });
    let vurgulu = s.menu.vurgulu();
    for (i, yon) in Yon::HEPSI.into_iter().enumerate() {
        let k = konumlar[i];
        // Yazılar artık küpün yüzeyine 3D olarak çiziliyor; düz katman yalnızca konum bilgisi taşır.
        let _ = (ana_ekranda, menu_gorunur);
        let gorunur = 0.0;
        s.etiketler.set_row_data(
            i,
            Etiket {
                x: k.x / olcek,
                y: k.y / olcek,
                aci: k.aci,
                gorunur,
                metin: YUZLER[yon.sira()].ad.into(),
                vurgulu: vurgulu == Some(yon),
            },
        );
    }

    // Önizleme ve bölüm görünürlüğü
    let h = s.menu.hedef();
    let yakinlik = 1.0 - (((s.rx.deger - h.rx).abs() + (s.ry.deger - h.ry).abs()) / 0.35).clamp(0.0, 1.0);
    match s.menu.ekran {
        Ekran::Onizleme { .. } => {
            p.set_onizleme_gorunur(yakinlik);
            p.set_bolum_gorunur(0.0);
        }
        Ekran::Bolum { .. } => {
            p.set_onizleme_gorunur(0.0);
            p.set_bolum_gorunur((1.0 - s.saydam.deger).clamp(0.0, 1.0));
        }
        Ekran::Ana { .. } => {
            p.set_onizleme_gorunur(0.0);
            p.set_bolum_gorunur(0.0);
        }
    }
}

/// Tuşu işler, arayüz durumunu günceller. `Sonuc` ses çalmak için döner.
pub fn tusa_bas(p: &AnaPencere, sahne: &Paylasimli, t: Tus) -> Sonuc {
    // Açılış sürerken her tuş yalnızca animasyonu geçer.
    if sahne.borrow().acilista() {
        atla(p, sahne);
        return Sonuc::Gecersiz;
    }
    let onceki = sahne.borrow().menu.ekran;
    let sonuc = sahne.borrow_mut().tus(t);
    {
        let mut s = sahne.borrow_mut();
        match sonuc {
            // Geri çıkılan yer "ileri" için saklanır; yeni bir yere girilince geçmiş sıfırlanır.
            Sonuc::Geri if !matches!(onceki, Ekran::Ana { .. }) => s.ileri_gecmisi.push(onceki),
            Sonuc::Ileri => s.ileri_gecmisi.clear(),
            _ => {}
        }
    }
    ses_cal(sahne, sonuc);
    ekrani_uygula(p, sahne);
    sonuc
}

/// Fareyle küp yönetimi. `tur`: 0 basıldı, 1 sürükleniyor, 2 bırakıldı.
/// Sürükleme: imleç bir yöne ~45 px gidince küp o yöne eğilir; aynı yöne devam etmek
/// (ya da aynı yöne yeniden sürüklemek) o menüye girer. Tıklama: kenar yazısına
/// tıklanırsa küp oraya eğilir ve kısa bir an sonra o menü açılır.
pub fn fare(p: &AnaPencere, sahne: &Paylasimli, tur: i32, x: f32, y: f32) {
    if sahne.borrow().acilista() {
        if tur == 2 {
            atla(p, sahne);
        }
        return;
    }
    match tur {
        0 => {
            let mut s = sahne.borrow_mut();
            s.fare_bas = Some((x, y));
            s.suruklendi = false;
        }
        1 => {
            let Some((bx, by)) = sahne.borrow().fare_bas else { return };
            let (dx, dy) = (x - bx, y - by);
            if dx.hypot(dy) < 45.0 {
                return;
            }
            let t = if dx.abs() > dy.abs() {
                if dx > 0.0 { Tus::Sag } else { Tus::Sol }
            } else if dy > 0.0 {
                Tus::Asagi
            } else {
                Tus::Yukari
            };
            {
                let mut s = sahne.borrow_mut();
                // Bir sonraki adım bu noktadan ölçülsün (aynı yöne devam = gir).
                s.fare_bas = Some((x, y));
                s.suruklendi = true;
            }
            tusa_bas(p, sahne, t);
        }
        _ => {
            let (bas, suruklendi) = {
                let mut s = sahne.borrow_mut();
                (s.fare_bas.take(), s.suruklendi)
            };
            if suruklendi || bas.is_none() {
                return;
            }
            // Tıklama: en yakın kenar yazısı (yüz izleyiciye dönükken).
            let yakin = {
                let s = sahne.borrow();
                let mut en_iyi: Option<(Yon, f32)> = None;
                for (i, yon) in Yon::HEPSI.into_iter().enumerate() {
                    if let Some(e) = s.etiketler.row_data(i) {
                        let d = (e.x - x).hypot(e.y - y);
                        if d < 120.0 && en_iyi.is_none_or(|(_, m)| d < m) {
                            en_iyi = Some((yon, d));
                        }
                    }
                }
                en_iyi.map(|(y, _)| y)
            };
            match yakin {
                Some(yon) => {
                    let egik = matches!(sahne.borrow().menu.ekran, Ekran::Ana { egik: Some(e) } if e == yon);
                    if egik {
                        tusa_bas(p, sahne, Tus::Onay);
                    } else {
                        tusa_bas(p, sahne, yon_tusu(yon));
                        // Küp oraya dönsün, sonra menü açılsın.
                        let zayif = p.as_weak();
                        let sahne2 = sahne.clone();
                        slint::Timer::single_shot(Duration::from_millis(260), move || {
                            if let Some(p) = zayif.upgrade() {
                                let hala = matches!(sahne2.borrow().menu.ekran, Ekran::Ana { egik: Some(e) } if e == yon);
                                if hala {
                                    tusa_bas(&p, &sahne2, Tus::Onay);
                                }
                            }
                        });
                    }
                }
                None => {
                    // Küpün ortasına tıklama: eğikse o menüye gir.
                    if matches!(sahne.borrow().menu.ekran, Ekran::Ana { egik: Some(_) }) {
                        tusa_bas(p, sahne, Tus::Onay);
                    }
                }
            }
        }
    }
}

/// Önizlemede bir seçenek seçer (fareyle tıklama). Açmak için ardından Enter işlenir
/// (main'deki yol, bölümün kendi denetçisini de kurar). Önizlemede değilse `false`.
pub fn onizleme_sec(sahne: &Paylasimli, i: usize) -> bool {
    let yon = match sahne.borrow().menu.ekran {
        Ekran::Onizleme { yon, .. } => yon,
        _ => return false,
    };
    sahne.borrow_mut().menu.ekran = Ekran::Onizleme { yon, secim: i.min(1) };
    true
}

/// Farenin "ileri" tuşu: en son geri çıkılan yere yeniden girer (tarayıcıdaki gibi).
pub fn ileri(p: &AnaPencere, sahne: &Paylasimli) {
    let hedef = sahne.borrow().ileri_gecmisi.last().copied();
    let Some(hedef) = hedef else { return };
    let simdiki = sahne.borrow().menu.ekran;
    // Yalnızca o yerin bir üstündeysek ileri gidilir.
    let uygun = match (simdiki, hedef) {
        (Ekran::Ana { .. }, Ekran::Onizleme { .. }) => true,
        (Ekran::Onizleme { yon: a, .. }, Ekran::Bolum { yon: b, .. }) => a == b,
        _ => false,
    };
    if !uygun {
        sahne.borrow_mut().ileri_gecmisi.clear();
        return;
    }
    sahne.borrow_mut().ileri_gecmisi.pop();
    sahne.borrow_mut().menu.ekran = hedef;
    ses_cal(sahne, Sonuc::Ileri);
    ekrani_uygula(p, sahne);
}

fn yon_tusu(y: Yon) -> Tus {
    match y {
        Yon::Ust => Tus::Yukari,
        Yon::Sag => Tus::Sag,
        Yon::Alt => Tus::Asagi,
        Yon::Sol => Tus::Sol,
    }
}

/// Bildirim geldiğinde kısa ses (menü seslerinin "giriş" sesi).
pub fn bildirim_sesi() {
    SAHNE.with(|z| {
        if let Some(sahne) = z.borrow().upgrade() {
            if let Some(e) = &sahne.borrow().efekt {
                e.cal(tirtil_ses::Efekt::Ileri);
            }
        }
    });
}

/// Menü sonucuna uygun efekti çalar.
pub fn ses_cal(sahne: &Paylasimli, sonuc: Sonuc) {
    use tirtil_ses::Efekt;
    if let Some(e) = &sahne.borrow().efekt {
        e.cal(match sonuc {
            Sonuc::Hareket => Efekt::Hareket,
            Sonuc::Ileri => Efekt::Ileri,
            Sonuc::Geri => Efekt::Geri,
            Sonuc::Gecersiz => Efekt::Gecersiz,
        });
    }
}

/// Menüyü doğrudan bir bölüme götürür (ör. kişiden "Mesaj gönder" → Sohbetler).
pub fn bolume_gec(p: &AnaPencere, sahne: &Paylasimli, yon: Yon, secim: usize) {
    sahne.borrow_mut().menu.ekran = Ekran::Bolum { yon, secim };
    ekrani_uygula(p, sahne);
}

/// Menünün durumunu arayüze yansıtır (ekran, önizleme, bölüm, odak) ve canlandırmayı başlatır.
fn ekrani_uygula(p: &AnaPencere, sahne: &Paylasimli) {
    let (ekran, eski_bolum) = {
        let s = sahne.borrow();
        (s.menu.ekran, s.acik_bolum)
    };
    match ekran {
        Ekran::Ana { .. } => p.set_ekran(0),
        Ekran::Onizleme { yon, secim } => {
            p.set_ekran(1);
            let y = &YUZLER[yon.sira()];
            p.set_onizleme_baslik(y.ad.into());
            p.set_onizleme_secenekler(ModelRc::new(VecModel::from(
                y.secenekler.iter().map(|s| (*s).into()).collect::<Vec<slint::SharedString>>(),
            )));
            p.set_onizleme_aciklamalar(ModelRc::new(VecModel::from(
                y.aciklamalar.iter().map(|s| (*s).into()).collect::<Vec<slint::SharedString>>(),
            )));
            p.set_onizleme_secim(secim as i32);
        }
        Ekran::Bolum { yon, secim } => {
            p.set_ekran(2);
            p.set_bolum(bolum_kimligi(yon, secim).into());
            kayit!("Bölüm açıldı: {}", bolum_kimligi(yon, secim));
            let baslik = YUZLER[yon.sira()].secenekler[secim];
            p.set_bolum_baslik(baslik.into());
            let (noktalar, genislik) = crate::nokta_yazi::noktalar(baslik);
            p.set_bolum_baslik_noktalari(ModelRc::new(VecModel::from(noktalar)));
            p.set_bolum_baslik_genislik(genislik);
            // Her bölümün kendi LED rengi (GameCube'deki yeşil seçenekler, turuncu takvim gibi).
            p.set_bolum_renk(match yon {
                Yon::Ust => slint::Color::from_rgb_u8(0x8F, 0xE3, 0x6A),
                Yon::Sag => slint::Color::from_rgb_u8(0xF2, 0xA6, 0x3B),
                Yon::Alt => slint::Color::from_rgb_u8(0x5F, 0xD4, 0xE8),
                Yon::Sol => slint::Color::from_rgb_u8(0xB5, 0xE8, 0x4C),
            });
        }
    }
    let yeni_bolum = match ekran {
        Ekran::Bolum { yon, secim } => Some((yon, secim)),
        _ => None,
    };
    if yeni_bolum != eski_bolum {
        sahne.borrow_mut().acik_bolum = yeni_bolum;
        match yeni_bolum {
            Some((Yon::Ust, 0)) => p.invoke_sohbet_odak(),
            _ => p.invoke_menu_odak(),
        }
    }
    canlandir(p, sahne);
}

/// Açılış animasyonunu geçer (tuş ya da fare tıklaması).
pub fn atla(p: &AnaPencere, sahne: &Paylasimli) {
    // Program açılırken kazara gelen tıklama/tuş (ör. pencereyi odaklamak) açılışı
    // hemen geçmesin: ilk 0,7 sn atlama kabul edilmez.
    if let Some(bas) = sahne.borrow().acilis {
        if bas.elapsed() < Duration::from_millis(700) {
            return;
        }
    } else if sahne.borrow().bekleyen_acilis.is_some() {
        return;
    }
    kayit!("Açılış animasyonu kullanıcı tarafından geçildi.");
    sahne.borrow_mut().acilisi_bitir(p);
    canlandir(p, sahne);
}

/// Animasyon olaylarını müzik olaylarına çevirir.
fn ses_olaylari() -> Vec<Olay> {
    acilis::olaylar()
        .into_iter()
        .map(|o| match o {
            AcilisOlayi::Tik { zaman, x } => Olay::Tik { zaman, pan: x },
            AcilisOlayi::Varis { zaman, sira, x } => Olay::Nota { zaman, sira, pan: x },
            AcilisOlayi::Zipla { zaman, sira, x } => Olay::Zipla { zaman, sira, pan: x },
            AcilisOlayi::Birlesme { zaman } => Olay::Birlesme { zaman },
        })
        .collect()
}

/// 5×7 nokta vuruşlu yazı tipi: başlığı LED noktalarına çevirir (harf arası 1 nokta).
pub fn led_noktalari(metin: &str) -> Vec<LedNokta> {
    let mut noktalar = Vec::new();
    for (sira, harf) in metin.chars().enumerate() {
        let satirlar: [&str; 7] = match harf {
            'T' => ["#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#.."],
            'I' => [".###.", "..#..", "..#..", "..#..", "..#..", "..#..", ".###."],
            'R' => ["####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#"],
            'L' => ["#....", "#....", "#....", "#....", "#....", "#....", "#####"],
            _ => continue,
        };
        for (y, satir) in satirlar.iter().enumerate() {
            for (x, c) in satir.chars().enumerate() {
                if c == '#' {
                    noktalar.push(LedNokta { x: (sira * 6 + x) as f32, y: y as f32 });
                }
            }
        }
    }
    noktalar
}

/// Slint'in gönderdiği tuş metnini menü tuşuna çevirir.
pub fn tus_cevir(metin: &str) -> Option<Tus> {
    use slint::platform::Key;
    let c = metin.chars().next()?;
    let k = |anahtar: Key| char::from(anahtar);
    Some(match c {
        _ if c == k(Key::UpArrow) => Tus::Yukari,
        _ if c == k(Key::DownArrow) => Tus::Asagi,
        _ if c == k(Key::LeftArrow) => Tus::Sol,
        _ if c == k(Key::RightArrow) => Tus::Sag,
        _ if c == k(Key::Return) || c == ' ' => Tus::Onay,
        _ if c == k(Key::Escape) || c == k(Key::Backspace) => Tus::Geri,
        _ => return None,
    })
}

// `Model` trait'i set_row_data için gerekli.
#[allow(unused_imports)]
use Model as _;

#[cfg(test)]
mod dagilma_testleri {
    use super::*;

    #[test]
    fn dagilma_kupten_baslar_ve_soner() {
        let bas = minik_kupler(0.0, true, 0.0);
        assert_eq!(bas.len(), MINIK_SAYISI);
        assert!(bas.iter().all(|k| k.konum[0].abs() <= 0.61 && k.konum[1].abs() <= 0.61 && k.saydamlik > 0.99));
        let son = minik_kupler(1.0, true, 0.0);
        assert!(son.iter().all(|k| k.saydamlik < 0.01));
        // Yayılınca ekrana dağılmış olmalı
        assert!(son.iter().any(|k| k.konum[0].abs() > 2.0));
    }

    #[test]
    fn toplanma_kupte_biter() {
        let son = minik_kupler(1.0, false, 0.0);
        assert!(son.iter().all(|k| k.konum[0].abs() <= 0.61 && k.konum[1].abs() <= 0.61));
    }
}
