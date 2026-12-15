//! Bildirimler: ekranın köşesinde açılan, Tırtıl temasındaki küçük pencere.
//!
//! İşletim sisteminin kendi bildirim kutusu kullanılmaz (temaya bürünemez); bunun yerine
//! çerçevesiz, her zaman üstte duran kendi penceremiz açılır. Ana pencere öndeyken
//! bildirim çıkmaz (zaten görüyorsun); arka plandayken, küçültülmüşken ya da gizliyken çıkar.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::{AnaPencere, BildirimOgesi, BildirimPenceresi};

/// Bildirim türü.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tur {
    Mesaj,
    DosyaTeklifi,
    AktarimBitti,
    Hata,
}

impl Tur {
    fn sira(self) -> i32 {
        match self {
            Tur::Mesaj => 0,
            Tur::DosyaTeklifi => 1,
            Tur::AktarimBitti => 2,
            Tur::Hata => 3,
        }
    }
    fn baslik(self) -> &'static str {
        match self {
            Tur::Mesaj => "MESAJ",
            Tur::DosyaTeklifi => "DOSYA",
            Tur::AktarimBitti => "AKTARIM",
            Tur::Hata => "UYARI",
        }
    }
}

/// Aynı anda en fazla kaç bildirim üst üste durur.
const EN_FAZLA: usize = 3;

struct Kayit {
    oge: BildirimOgesi,
    bitis: Instant,
}

struct Durum {
    pencere: Option<BildirimPenceresi>,
    ana: Option<slint::Weak<AnaPencere>>,
    ogeler: VecDeque<Kayit>,
    zamanlayici: Option<slint::Timer>,
    ayar: tirtil_settings::Bildirim,
    yazi_tipi: String,
}

thread_local! {
    static DURUM: RefCell<Durum> = RefCell::new(Durum {
        pencere: None,
        ana: None,
        ogeler: VecDeque::new(),
        zamanlayici: None,
        ayar: tirtil_settings::Bildirim::default(),
        yazi_tipi: "Trebuchet MS".into(),
    });
}

/// Ana pencereyi ve ayarları bağlar (program açılırken bir kez).
pub fn kur(ana: &AnaPencere, ayar: &tirtil_settings::Bildirim, yazi_tipi: &str) {
    DURUM.with(|d| {
        let mut d = d.borrow_mut();
        d.ana = Some(ana.as_weak());
        d.ayar = ayar.clone();
        d.yazi_tipi = yazi_tipi.to_string();
    });
}

/// Ayarlar değişince.
pub fn ayarla(ayar: &tirtil_settings::Bildirim, yazi_tipi: &str) {
    DURUM.with(|d| {
        let mut d = d.borrow_mut();
        d.ayar = ayar.clone();
        d.yazi_tipi = yazi_tipi.to_string();
        if let Some(p) = &d.pencere {
            p.set_yazi_tipi(yazi_tipi.into());
        }
    });
}

/// Mesaj bildiriminde metin görünsün mü.
pub fn mesaj_onizleme() -> bool {
    DURUM.with(|d| d.borrow().ayar.mesaj_onizleme)
}

/// Ana pencere şu an önde ve odakta mı?
fn ana_onde(ana: &AnaPencere) -> bool {
    use slint::winit_030::WinitWindowAccessor;
    if !ana.window().is_visible() || ana.window().is_minimized() {
        return false;
    }
    ana.window().with_winit_window(|w| w.has_focus()).unwrap_or(true)
}

/// Bildirim gösterir (ayarlar ve ana pencerenin durumu izin veriyorsa).
pub fn goster(tur: Tur, baslik: &str, metin: &str) {
    let gosterilsin = DURUM.with(|d| {
        let d = d.borrow();
        let a = &d.ayar;
        let tur_acik = match tur {
            Tur::Mesaj => a.mesaj,
            Tur::DosyaTeklifi | Tur::AktarimBitti => a.dosya,
            Tur::Hata => true,
        };
        let onde = d.ana.as_ref().and_then(|z| z.upgrade()).is_some_and(|p| ana_onde(&p));
        a.acik && tur_acik && !onde
    });
    if !gosterilsin {
        return;
    }
    crate::kayit!("Bildirim: {} — {baslik}", tur.baslik());
    let (noktalar, genislik) = crate::nokta_yazi::noktalar(tur.baslik());
    let oge = BildirimOgesi {
        tur: tur.sira(),
        tur_noktalari: ModelRc::new(VecModel::from(noktalar)),
        tur_genislik: genislik,
        baslik: baslik.into(),
        metin: metin.into(),
        saat: "şimdi".into(),
    };
    let (sure, ses) = DURUM.with(|d| {
        let d = d.borrow();
        (Duration::from_secs(d.ayar.sure_sn.clamp(2, 60) as u64), d.ayar.ses)
    });
    DURUM.with(|d| {
        let mut d = d.borrow_mut();
        d.ogeler.push_front(Kayit { oge, bitis: Instant::now() + sure });
        d.ogeler.truncate(EN_FAZLA);
    });
    if ses {
        crate::kup_sahnesi::bildirim_sesi();
    }
    yenile();
}

/// Pencereyi oluşturur / günceller / gizler ve köşeye yerleştirir.
fn yenile() {
    let gerek_pencere = DURUM.with(|d| d.borrow().pencere.is_none());
    if gerek_pencere {
        let Ok(p) = BildirimPenceresi::new() else {
            crate::kayit!("Uyarı: bildirim penceresi açılamadı.");
            return;
        };
        p.on_tikla(|i| {
            ana_pencereyi_one_getir();
            kaldir(i.max(0) as usize);
        });
        p.on_kapat(|i| kaldir(i.max(0) as usize));
        DURUM.with(|d| {
            let mut d = d.borrow_mut();
            p.set_yazi_tipi(d.yazi_tipi.as_str().into());
            d.pencere = Some(p);
        });
    }
    // Süresi dolanları at.
    let simdi = Instant::now();
    DURUM.with(|d| d.borrow_mut().ogeler.retain(|k| k.bitis > simdi));
    let (bos, ogeler, kose) = DURUM.with(|d| {
        let d = d.borrow();
        (
            d.ogeler.is_empty(),
            d.ogeler.iter().map(|k| k.oge.clone()).collect::<Vec<_>>(),
            d.ayar.kose.clone(),
        )
    });
    DURUM.with(|d| {
        let mut d = d.borrow_mut();
        let Some(p) = d.pencere.as_ref() else { return };
        if bos {
            let _ = p.hide();
            d.zamanlayici = None;
            return;
        }
        let n = ogeler.len();
        p.set_ogeler(ModelRc::new(VecModel::from(ogeler)));
        koseye_yerlestir(p, &kose, n);
        let _ = p.show();
        // Bir sonraki süre dolumunda yeniden bak.
        let en_yakin = d.ogeler.iter().map(|k| k.bitis).min().unwrap_or(simdi);
        let bekle = en_yakin.saturating_duration_since(simdi) + Duration::from_millis(50);
        let t = slint::Timer::default();
        t.start(slint::TimerMode::SingleShot, bekle, yenile);
        d.zamanlayici = Some(t);
    });
}

fn kaldir(i: usize) {
    DURUM.with(|d| {
        let mut d = d.borrow_mut();
        if i < d.ogeler.len() {
            d.ogeler.remove(i);
        }
    });
    yenile();
}

/// Bildirime tıklanınca Tırtıl'ı öne getirir (gizliyse gösterir).
pub fn ana_pencereyi_one_getir() {
    let ana = DURUM.with(|d| d.borrow().ana.clone());
    if let Some(p) = ana.and_then(|z| z.upgrade()) {
        let _ = p.show();
        p.window().set_minimized(false);
        use slint::winit_030::WinitWindowAccessor;
        p.window().with_winit_window(|w| w.focus_window());
    }
}

fn koseye_yerlestir(p: &BildirimPenceresi, kose: &str, n: usize) {
    use slint::winit_030::WinitWindowAccessor;
    let olcek = p.window().scale_factor();
    let en = (380.0 * olcek) as i32;
    let boy = ((n.max(1) as f32 * 96.0 + 8.0) * olcek) as i32;
    let pay = (16.0 * olcek) as i32;
    // Ekranın (ana pencerenin bulunduğu ya da birincil ekranın) çalışma alanı.
    let alan = DURUM.with(|d| d.borrow().ana.clone())
        .and_then(|z| z.upgrade())
        .and_then(|a| a.window().with_winit_window(|w| w.current_monitor().or_else(|| w.primary_monitor())).flatten())
        .map(|m| (m.position(), m.size()));
    let Some((konum, boyut)) = alan else { return };
    let alt_pay = (48.0 * olcek) as i32; // görev çubuğu / dock için
    let (sol, ust) = (konum.x, konum.y);
    let (sag, alt) = (konum.x + boyut.width as i32, konum.y + boyut.height as i32);
    let (x, y) = match kose {
        "sag-ust" => (sag - en - pay, ust + pay),
        "sol-ust" => (sol + pay, ust + pay),
        "sol-alt" => (sol + pay, alt - boy - alt_pay),
        _ => (sag - en - pay, alt - boy - alt_pay),
    };
    p.window().set_position(slint::PhysicalPosition::new(x, y));
}

/// Şu an ekranda kaç bildirim var (test ve ayarlar için).
#[allow(dead_code)]
pub fn sayi() -> usize {
    DURUM.with(|d| d.borrow().pencere.as_ref().map_or(0, |p| p.get_ogeler().row_count()))
}
