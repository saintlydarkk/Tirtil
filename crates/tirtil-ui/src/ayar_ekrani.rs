//! "Ayarlar" ve "Geliştirici" bölümleri.
//!
//! Yalnızca gerçekten işleyen ayarlar gösterilir. Her değişiklik hemen `ayarlar.toml`'a yazılır
//! (dosyadaki yorumlar ve elle eklenmiş satırlar korunur) ve mümkünse hemen uygulanır; hemen
//! uygulanamayanlar "program yeniden açılınca" diye belirtilir.

use std::path::{Path, PathBuf};
use std::time::Duration;

use slint::{ComponentHandle, ModelRc, VecModel};
use tirtil_contacts::Durum;
use tirtil_net::Dugum;
use tirtil_settings::Ayarlar;

use crate::kup_menu::Tus;
use crate::kup_sahnesi::tus_cevir;
use crate::{AnaPencere, AyarSatiri, AyarVeri};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Ayar {
    Ad,
    AcilisDurumu,
    Animasyon,
    Muzik,
    SesDuzeyi,
    Kuyruk,
    Eszamanli,
    IndirmeKlasoru,
    YenidenDeneme,
    LanKesfi,
    YaziTipi,
    MenuSesleri,
    MenuSesDuzeyi,
    SesPaketi,
    /// Özel ses dosyası: 0 hareket, 1 giriş, 2 geri, 3 geçersiz.
    OzelSes(u8),
    AcilisMuzigiDosyasi,
    BildirimAcik,
    BildirimMesaj,
    BildirimDosya,
    BildirimOnizleme,
    BildirimSesi,
    BildirimKose,
    BildirimSure,
    GamepadAcik,
    GamepadTuru,
    OluBolge,
}

const KOSELER: [(&str, &str); 4] = [("sag-alt", "Sağ alt"), ("sag-ust", "Sağ üst"), ("sol-alt", "Sol alt"), ("sol-ust", "Sol üst")];
const GAMEPAD_TURLERI: [(&str, &str); 4] =
    [("otomatik", "Otomatik"), ("xbox", "Xbox"), ("playstation", "PlayStation"), ("nintendo", "Nintendo")];

/// Seçilebilir yazı tipleri (Windows, Mac ve Linux'ta yaygın olanlar; yoksa sistem benzerini kullanır).
const YAZI_TIPLERI: [&str; 8] =
    ["Trebuchet MS", "Segoe UI", "Verdana", "Tahoma", "Arial", "Georgia", "Consolas", "Comic Sans MS"];
const SES_PAKETLERI: [(&str, &str); 3] = [("cam", "Cam"), ("yumusak", "Yumuşak"), ("retro", "Retro")];
const OZEL_SES_ADLARI: [&str; 4] = ["Küp dönüşü sesi", "Menüye giriş sesi", "Geri dönüş sesi", "Geçersiz tuş sesi"];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Gel {
    AyarDosyasiniAc,
    VeriKlasorunuAc,
    YenidenYukle,
    Varsayilan,
    Kayitlar,
    KayitlariKaydet,
    KayitlariTemizle,
    Bilgi,
}

#[derive(Debug, Clone, PartialEq)]
enum Satir {
    Baslik(&'static str),
    Ayar(Ayar),
    Gel(Gel),
}

enum Katman {
    Yok,
    Metin,
    Onay(Gel, usize),
    Bilgi(String, String),
}

const DURUMLAR: [&str; 4] = ["cevrimici", "mesgul", "uzakta", "gorunmez"];

pub struct AyarEkrani {
    ayarlar: Ayarlar,
    yol: PathBuf,
    dugum: Dugum,
    gelistirici: bool,
    satirlar: Vec<Satir>,
    secim: usize,
    katman: Katman,
}

impl AyarEkrani {
    pub fn yeni(ayarlar: Ayarlar, yol: PathBuf, dugum: Dugum) -> Self {
        Self { ayarlar, yol, dugum, gelistirici: false, satirlar: Vec::new(), secim: 1, katman: Katman::Yok }
    }

    pub fn ac(&mut self, p: &AnaPencere, gelistirici: bool) {
        self.gelistirici = gelistirici;
        self.katman = Katman::Yok;
        self.satirlari_kur();
        self.secim = self.satirlar.iter().position(|s| !matches!(s, Satir::Baslik(_))).unwrap_or(0);
        self.ciz(p);
    }

    fn satirlari_kur(&mut self) {
        use Satir::*;
        self.satirlar = if self.gelistirici {
            vec![
                Baslik("DOSYALAR"),
                Gel(self::Gel::AyarDosyasiniAc),
                Gel(self::Gel::YenidenYukle),
                Gel(self::Gel::VeriKlasorunuAc),
                Gel(self::Gel::Varsayilan),
                Baslik("KAYITLAR"),
                Gel(self::Gel::Kayitlar),
                Gel(self::Gel::KayitlariKaydet),
                Gel(self::Gel::KayitlariTemizle),
                Baslik("PROGRAM"),
                Gel(self::Gel::Bilgi),
            ]
        } else {
            let mut v = vec![
                Baslik("GENEL"),
                Ayar(self::Ayar::Ad),
                Ayar(self::Ayar::AcilisDurumu),
                Baslik("GÖRÜNÜM"),
                Ayar(self::Ayar::YaziTipi),
                Baslik("AÇILIŞ"),
                Ayar(self::Ayar::Animasyon),
                Ayar(self::Ayar::Muzik),
                Ayar(self::Ayar::SesDuzeyi),
                Ayar(self::Ayar::AcilisMuzigiDosyasi),
                Baslik("MENÜ SESLERİ"),
                Ayar(self::Ayar::MenuSesleri),
                Ayar(self::Ayar::MenuSesDuzeyi),
                Ayar(self::Ayar::SesPaketi),
                Ayar(self::Ayar::OzelSes(0)),
                Ayar(self::Ayar::OzelSes(1)),
                Ayar(self::Ayar::OzelSes(2)),
                Ayar(self::Ayar::OzelSes(3)),
                Baslik("BİLDİRİMLER"),
                Ayar(self::Ayar::BildirimAcik),
                Ayar(self::Ayar::BildirimMesaj),
                Ayar(self::Ayar::BildirimDosya),
                Ayar(self::Ayar::BildirimOnizleme),
                Ayar(self::Ayar::BildirimSesi),
                Ayar(self::Ayar::BildirimKose),
                Ayar(self::Ayar::BildirimSure),
                Baslik("GAMEPAD"),
                Ayar(self::Ayar::GamepadAcik),
                Ayar(self::Ayar::GamepadTuru),
                Ayar(self::Ayar::OluBolge),
                Baslik("DOSYA AKTARIMI"),
                Ayar(self::Ayar::Kuyruk),
            ];
            if !self.ayarlar.aktarim.sirali_kuyruk {
                v.push(Ayar(self::Ayar::Eszamanli));
            }
            v.extend([
                Ayar(self::Ayar::IndirmeKlasoru),
                Ayar(self::Ayar::YenidenDeneme),
                Baslik("AĞ"),
                Ayar(self::Ayar::LanKesfi),
            ]);
            v
        };
        self.secim = self.secim.min(self.satirlar.len() - 1);
    }

    // ------------------------------------------------------------------ değiştirme

    fn kaydet_ve_uygula(&mut self, a: Ayar) {
        if let Err(e) = self.ayarlar.kaydet(&self.yol) {
            self.katman = Katman::Bilgi("KAYDEDİLEMEDİ".into(), e.to_string());
            return;
        }
        self.uygula(a);
    }

    fn degistir(&mut self, p: &AnaPencere, a: Ayar, yon: i32) {
        let g = &mut self.ayarlar;
        match a {
            Ayar::Ad => {
                p.global::<AyarVeri>().set_metin(g.genel.ad.as_str().into());
                self.katman = Katman::Metin;
                let z = p.as_weak();
                slint::Timer::single_shot(Duration::from_millis(30), move || {
                    if let Some(p) = z.upgrade() {
                        p.invoke_ayar_metin_odak();
                    }
                });
                return;
            }
            Ayar::AcilisDurumu => {
                let i = DURUMLAR.iter().position(|d| *d == g.genel.acilis_durumu).unwrap_or(0) as i32;
                g.genel.acilis_durumu = DURUMLAR[(i + yon).rem_euclid(DURUMLAR.len() as i32) as usize].into();
            }
            Ayar::Animasyon => g.acilis.animasyon = !g.acilis.animasyon,
            Ayar::Muzik => g.acilis.muzik = !g.acilis.muzik,
            Ayar::SesDuzeyi => {
                let yeni = ((g.acilis.ses_duzeyi * 10.0).round() as i32 + yon).clamp(0, 10);
                g.acilis.ses_duzeyi = yeni as f64 / 10.0;
            }
            Ayar::Kuyruk => g.aktarim.sirali_kuyruk = !g.aktarim.sirali_kuyruk,
            Ayar::Eszamanli => {
                g.aktarim.eszamanli_aktarim = (g.aktarim.eszamanli_aktarim as i32 + yon).clamp(1, 8) as u8;
            }
            Ayar::YenidenDeneme => {
                g.aktarim.yeniden_deneme = (g.aktarim.yeniden_deneme as i32 + yon).clamp(0, 10) as u8;
            }
            Ayar::IndirmeKlasoru => {
                if yon < 0 {
                    // ◀: varsayılana dön
                    g.aktarim.indirme_klasoru.clear();
                } else {
                    match rfd::FileDialog::new().set_title("Gelen dosyalar nereye kaydedilsin?").pick_folder() {
                        Some(k) => g.aktarim.indirme_klasoru = k.display().to_string(),
                        None => return,
                    }
                }
            }
            Ayar::LanKesfi => g.ag.lan_kesfi = !g.ag.lan_kesfi,
            Ayar::YaziTipi => {
                let i = YAZI_TIPLERI.iter().position(|y| *y == g.gorunum.yazi_tipi).unwrap_or(0) as i32;
                g.gorunum.yazi_tipi = YAZI_TIPLERI[(i + yon).rem_euclid(YAZI_TIPLERI.len() as i32) as usize].into();
            }
            Ayar::MenuSesleri => g.ses.menu_sesleri = !g.ses.menu_sesleri,
            Ayar::MenuSesDuzeyi => {
                let yeni = ((g.ses.menu_ses_duzeyi * 10.0).round() as i32 + yon).clamp(0, 10);
                g.ses.menu_ses_duzeyi = yeni as f64 / 10.0;
            }
            Ayar::SesPaketi => {
                let i = SES_PAKETLERI.iter().position(|(k, _)| *k == g.ses.ses_paketi).unwrap_or(0) as i32;
                g.ses.ses_paketi = SES_PAKETLERI[(i + yon).rem_euclid(SES_PAKETLERI.len() as i32) as usize].0.into();
            }
            Ayar::BildirimAcik => g.bildirim.acik = !g.bildirim.acik,
            Ayar::BildirimMesaj => g.bildirim.mesaj = !g.bildirim.mesaj,
            Ayar::BildirimDosya => g.bildirim.dosya = !g.bildirim.dosya,
            Ayar::BildirimOnizleme => g.bildirim.mesaj_onizleme = !g.bildirim.mesaj_onizleme,
            Ayar::BildirimSesi => g.bildirim.ses = !g.bildirim.ses,
            Ayar::BildirimKose => {
                let i = KOSELER.iter().position(|(k, _)| *k == g.bildirim.kose).unwrap_or(0) as i32;
                g.bildirim.kose = KOSELER[(i + yon).rem_euclid(4) as usize].0.into();
            }
            Ayar::BildirimSure => g.bildirim.sure_sn = (g.bildirim.sure_sn as i32 + yon * 2).clamp(2, 30) as u32,
            Ayar::GamepadAcik => g.gamepad.acik = !g.gamepad.acik,
            Ayar::GamepadTuru => {
                let i = GAMEPAD_TURLERI.iter().position(|(k, _)| *k == g.gamepad.tur).unwrap_or(0) as i32;
                g.gamepad.tur = GAMEPAD_TURLERI[(i + yon).rem_euclid(GAMEPAD_TURLERI.len() as i32) as usize].0.into();
            }
            Ayar::OluBolge => {
                let yeni = ((g.gamepad.olu_bolge * 20.0).round() as i32 + yon).clamp(2, 12);
                g.gamepad.olu_bolge = yeni as f64 / 20.0;
            }
            Ayar::OzelSes(_) | Ayar::AcilisMuzigiDosyasi => {
                let alan = match a {
                    Ayar::OzelSes(0) => &mut g.ses.hareket_sesi,
                    Ayar::OzelSes(1) => &mut g.ses.giris_sesi,
                    Ayar::OzelSes(2) => &mut g.ses.geri_sesi,
                    Ayar::OzelSes(_) => &mut g.ses.gecersiz_sesi,
                    _ => &mut g.ses.acilis_muzigi_dosyasi,
                };
                if yon < 0 {
                    alan.clear(); // ◀: hazır sese dön
                } else {
                    match rfd::FileDialog::new().set_title("Ses dosyası seç (.wav)").add_filter("WAV ses", &["wav"]).pick_file() {
                        Some(f) => *alan = f.display().to_string(),
                        None => return,
                    }
                }
            }
        }
        self.kaydet_ve_uygula(a);
        self.satirlari_kur();
    }

    fn gel_yap(&mut self, p: &AnaPencere, g: Gel) {
        match g {
            Gel::AyarDosyasiniAc => {
                if !self.yol.exists() {
                    if let Err(e) = self.ayarlar.kaydet(&self.yol) {
                        self.katman = Katman::Bilgi("DOSYA OLUŞTURULAMADI".into(), e.to_string());
                        return;
                    }
                }
                self.ac_disarida(&self.yol.clone());
            }
            Gel::VeriKlasorunuAc => {
                let k = self.yol.parent().map(Path::to_path_buf).unwrap_or_default();
                self.ac_disarida(&k);
            }
            Gel::YenidenYukle => match Ayarlar::yukle(&self.yol) {
                Ok(a) => {
                    self.ayarlar = a;
                    for x in [Ayar::Ad, Ayar::IndirmeKlasoru, Ayar::YenidenDeneme, Ayar::Kuyruk] {
                        self.uygula(x);
                    }
                    self.katman = Katman::Bilgi(
                        "YENİDEN YÜKLENDİ".into(),
                        "Ad, gelen dosyalar klasörü, kuyruk ve yeniden deneme hemen uygulandı. \
                         Açılış, açılış durumu ve cihaz bulma değişiklikleri program yeniden açılınca geçerli olur."
                            .into(),
                    );
                }
                Err(e) => {
                    self.katman = Katman::Bilgi("AYAR DOSYASINDA HATA".into(), format!("{e}\n\nŞu anki ayarlar değişmedi."))
                }
            },
            Gel::Varsayilan | Gel::KayitlariTemizle => self.katman = Katman::Onay(g, 0),
            Gel::Kayitlar | Gel::Bilgi => {}
            Gel::KayitlariKaydet => {
                let yol = self.yol.with_file_name("kayitlar.txt");
                match std::fs::write(&yol, crate::kayit::hepsi().join("\n")) {
                    Ok(()) => self.ac_disarida(&yol),
                    Err(e) => self.katman = Katman::Bilgi("YAZILAMADI".into(), e.to_string()),
                }
            }
        }
        let _ = p;
    }

    /// Kaydedilmiş ayarı programa uygular (kaydetmeden).
    fn uygula(&self, a: Ayar) {
        match a {
            Ayar::Ad => self.dugum.ad_ayarla(&crate::cihaz_adi(&self.ayarlar.genel.ad)),
            Ayar::IndirmeKlasoru => self.dugum.indirme_klasoru_ayarla(crate::indirme_klasoru(&self.ayarlar)),
            Ayar::YenidenDeneme => self.dugum.yeniden_deneme_ayarla(self.ayarlar.aktarim.yeniden_deneme),
            Ayar::Kuyruk | Ayar::Eszamanli => {
                let n = crate::aktarim_siniri(&self.ayarlar);
                crate::aktarimlarla(|x| x.sinir_ayarla(n));
            }
            Ayar::YaziTipi => crate::yazi_tipini_uygula(&self.ayarlar),
            Ayar::GamepadAcik | Ayar::GamepadTuru | Ayar::OluBolge => crate::gamepad::ayarla(&self.ayarlar.gamepad),
            Ayar::BildirimAcik
            | Ayar::BildirimMesaj
            | Ayar::BildirimDosya
            | Ayar::BildirimOnizleme
            | Ayar::BildirimSesi
            | Ayar::BildirimKose
            | Ayar::BildirimSure => crate::bildirim::ayarla(&self.ayarlar.bildirim, &self.ayarlar.gorunum.yazi_tipi),
            Ayar::MenuSesleri | Ayar::MenuSesDuzeyi | Ayar::SesPaketi | Ayar::OzelSes(_) => {
                for h in crate::kup_sahnesi::sesleri_uygula(&self.ayarlar.ses) {
                    crate::kayit!("Uyarı: ses dosyası okunamadı — {h}");
                }
            }
            _ => {}
        }
    }

    fn ac_disarida(&mut self, yol: &Path) {
        if let Err(e) = opener::open(yol) {
            self.katman = Katman::Bilgi("AÇILAMADI".into(), format!("{}\n{e}", yol.display()));
        }
    }

    fn onayla(&mut self, g: Gel, secim: usize) {
        self.katman = Katman::Yok;
        if secim != 1 {
            return;
        }
        match g {
            Gel::Varsayilan => {
                self.ayarlar = Ayarlar::default();
                if let Err(e) = self.ayarlar.kaydet(&self.yol) {
                    self.katman = Katman::Bilgi("KAYDEDİLEMEDİ".into(), e.to_string());
                    return;
                }
                for x in [Ayar::Ad, Ayar::IndirmeKlasoru, Ayar::YenidenDeneme, Ayar::Kuyruk] {
                    self.uygula(x);
                }
                self.katman = Katman::Bilgi(
                    "VARSAYILANLARA DÖNÜLDÜ".into(),
                    "Bilinen bütün ayarlar varsayılan değerine döndü; ayar dosyasına elle eklediğin satırlara dokunulmadı.".into(),
                );
            }
            Gel::KayitlariTemizle => crate::kayit::temizle(),
            _ => {}
        }
    }

    // ------------------------------------------------------------------ tuşlar ve fare

    /// `false`: bölümden çık.
    pub fn tus(&mut self, p: &AnaPencere, metin: &str) -> bool {
        let devam = self.tus_isle(p, metin);
        self.ciz(p);
        devam
    }

    fn tus_isle(&mut self, p: &AnaPencere, metin: &str) -> bool {
        let Some(t) = tus_cevir(metin) else { return true };
        match &mut self.katman {
            Katman::Yok => {}
            Katman::Metin => {
                // Enter metin kutusunda işlenir (metin_bitti); Esc buraya gelir.
                if t == Tus::Geri && metin.starts_with(char::from(slint::platform::Key::Escape)) {
                    self.katman = Katman::Yok;
                    p.invoke_menu_odak();
                }
                return true;
            }
            Katman::Onay(g, secim) => {
                match t {
                    Tus::Sol | Tus::Sag => *secim = 1 - *secim,
                    Tus::Onay => {
                        let (g, s) = (*g, *secim);
                        self.onayla(g, s);
                    }
                    Tus::Geri => self.katman = Katman::Yok,
                    _ => {}
                }
                return true;
            }
            Katman::Bilgi(..) => {
                if matches!(t, Tus::Onay | Tus::Geri) {
                    self.katman = Katman::Yok;
                }
                return true;
            }
        }
        match t {
            Tus::Yukari => self.kaydir(-1),
            Tus::Asagi => self.kaydir(1),
            Tus::Geri => return false,
            Tus::Sol | Tus::Sag | Tus::Onay => {
                let yon = if t == Tus::Sol { -1 } else { 1 };
                match self.satirlar.get(self.secim).cloned() {
                    Some(Satir::Ayar(a)) => {
                        // Enter: ad ve klasör için düzenleme açar, diğerlerinde bir sonraki değer.
                        self.degistir(p, a, yon);
                    }
                    Some(Satir::Gel(g)) if t == Tus::Onay => self.gel_yap(p, g),
                    _ => {}
                }
            }
        }
        true
    }

    fn kaydir(&mut self, yon: i32) {
        let mut i = self.secim as i32;
        loop {
            i += yon;
            if i < 0 || i >= self.satirlar.len() as i32 {
                return;
            }
            if !matches!(self.satirlar[i as usize], Satir::Baslik(_)) {
                self.secim = i as usize;
                return;
            }
        }
    }

    pub fn satir_tikla(&mut self, p: &AnaPencere, i: usize) {
        if matches!(self.katman, Katman::Yok) && !matches!(self.satirlar.get(i), Some(Satir::Baslik(_)) | None) {
            let ayni = self.secim == i;
            self.secim = i;
            if ayni {
                match self.satirlar[i].clone() {
                    Satir::Ayar(a) => self.degistir(p, a, 1),
                    Satir::Gel(g) => self.gel_yap(p, g),
                    Satir::Baslik(_) => {}
                }
            }
        }
        self.ciz(p);
    }

    pub fn ok_tikla(&mut self, p: &AnaPencere, i: usize, yon: i32) {
        if matches!(self.katman, Katman::Yok) {
            if let Some(Satir::Ayar(a)) = self.satirlar.get(i).cloned() {
                self.secim = i;
                self.degistir(p, a, yon);
            }
        }
        self.ciz(p);
    }

    pub fn secenek_tikla(&mut self, p: &AnaPencere, i: usize) {
        match &self.katman {
            Katman::Onay(g, _) => {
                let g = *g;
                self.onayla(g, i);
            }
            Katman::Bilgi(..) => self.katman = Katman::Yok,
            _ => {}
        }
        self.ciz(p);
    }

    pub fn metin_bitti(&mut self, p: &AnaPencere, metin: &str) {
        if matches!(self.katman, Katman::Metin) {
            let ad: String = metin.trim().chars().take(40).collect();
            self.katman = Katman::Yok;
            if !ad.is_empty() {
                self.ayarlar.genel.ad = ad;
                self.kaydet_ve_uygula(Ayar::Ad);
            }
            p.invoke_menu_odak();
        }
        self.ciz(p);
    }

    // ------------------------------------------------------------------ çizim

    fn deger(&self, a: Ayar) -> (String, bool) {
        let g = &self.ayarlar;
        let acik = |b: bool| if b { "Açık" } else { "Kapalı" }.to_string();
        match a {
            Ayar::Ad => (g.genel.ad.clone(), false),
            Ayar::AcilisDurumu => (Durum::ayardan(&g.genel.acilis_durumu).ad().into(), true),
            Ayar::Animasyon => (acik(g.acilis.animasyon), true),
            Ayar::Muzik => (acik(g.acilis.muzik), true),
            Ayar::SesDuzeyi => (format!("%{:.0}", g.acilis.ses_duzeyi * 100.0), true),
            Ayar::Kuyruk => (if g.aktarim.sirali_kuyruk { "Sıralı" } else { "Eşzamanlı" }.into(), true),
            Ayar::Eszamanli => (g.aktarim.eszamanli_aktarim.to_string(), true),
            Ayar::IndirmeKlasoru => {
                let y = g.aktarim.indirme_klasoru.trim();
                if y.is_empty() {
                    ("Varsayılan".into(), false)
                } else {
                    (Path::new(y).file_name().map(|a| a.to_string_lossy().to_string()).unwrap_or_else(|| y.into()), false)
                }
            }
            Ayar::YenidenDeneme => (format!("{} kez", g.aktarim.yeniden_deneme), true),
            Ayar::LanKesfi => (acik(g.ag.lan_kesfi), true),
            Ayar::YaziTipi => (g.gorunum.yazi_tipi.clone(), true),
            Ayar::MenuSesleri => (acik(g.ses.menu_sesleri), true),
            Ayar::MenuSesDuzeyi => (format!("%{:.0}", g.ses.menu_ses_duzeyi * 100.0), true),
            Ayar::SesPaketi => {
                (SES_PAKETLERI.iter().find(|(k, _)| *k == g.ses.ses_paketi).map_or("Cam", |(_, a)| a).into(), true)
            }
            Ayar::BildirimAcik => (acik(g.bildirim.acik), true),
            Ayar::BildirimMesaj => (acik(g.bildirim.mesaj), true),
            Ayar::BildirimDosya => (acik(g.bildirim.dosya), true),
            Ayar::BildirimOnizleme => (acik(g.bildirim.mesaj_onizleme), true),
            Ayar::BildirimSesi => (acik(g.bildirim.ses), true),
            Ayar::BildirimKose => (KOSELER.iter().find(|(k, _)| *k == g.bildirim.kose).map_or("Sağ alt", |(_, a)| a).into(), true),
            Ayar::BildirimSure => (format!("{} sn", g.bildirim.sure_sn), true),
            Ayar::GamepadAcik => (acik(g.gamepad.acik), true),
            Ayar::GamepadTuru => {
                (GAMEPAD_TURLERI.iter().find(|(k, _)| *k == g.gamepad.tur).map_or("Otomatik", |(_, a)| a).into(), true)
            }
            Ayar::OluBolge => (format!("%{:.0}", g.gamepad.olu_bolge * 100.0), true),
            Ayar::OzelSes(_) | Ayar::AcilisMuzigiDosyasi => {
                let y = match a {
                    Ayar::OzelSes(0) => &g.ses.hareket_sesi,
                    Ayar::OzelSes(1) => &g.ses.giris_sesi,
                    Ayar::OzelSes(2) => &g.ses.geri_sesi,
                    Ayar::OzelSes(_) => &g.ses.gecersiz_sesi,
                    _ => &g.ses.acilis_muzigi_dosyasi,
                };
                if y.trim().is_empty() {
                    ((if a == Ayar::AcilisMuzigiDosyasi { "Tırtıl müziği" } else { "Paketteki ses" }).into(), false)
                } else {
                    (Path::new(y).file_name().map(|a| a.to_string_lossy().to_string()).unwrap_or_else(|| y.clone()), false)
                }
            }
        }
    }

    fn ad(&self, s: &Satir) -> String {
        match s {
            Satir::Baslik(b) => (*b).into(),
            Satir::Ayar(a) => match a {
                Ayar::Ad => "Adın",
                Ayar::AcilisDurumu => "Açılıştaki durum",
                Ayar::Animasyon => "Açılış animasyonu",
                Ayar::Muzik => "Açılış müziği",
                Ayar::SesDuzeyi => "Müzik ses düzeyi",
                Ayar::Kuyruk => "Gönderim kuyruğu",
                Ayar::Eszamanli => "Aynı anda gönderim",
                Ayar::IndirmeKlasoru => "Gelen dosyalar klasörü",
                Ayar::YenidenDeneme => "Kopunca yeniden deneme",
                Ayar::LanKesfi => "Ev ağında cihaz bulma",
                Ayar::YaziTipi => "Yazı tipi",
                Ayar::MenuSesleri => "Menü sesleri",
                Ayar::MenuSesDuzeyi => "Menü ses düzeyi",
                Ayar::SesPaketi => "Ses paketi",
                Ayar::OzelSes(n) => OZEL_SES_ADLARI[(*n as usize).min(3)],
                Ayar::AcilisMuzigiDosyasi => "Açılış müziği dosyası",
                Ayar::BildirimAcik => "Bildirimler",
                Ayar::BildirimMesaj => "Mesaj bildirimi",
                Ayar::BildirimDosya => "Dosya bildirimi",
                Ayar::BildirimOnizleme => "Mesajı bildirimde göster",
                Ayar::BildirimSesi => "Bildirim sesi",
                Ayar::BildirimKose => "Bildirimin köşesi",
                Ayar::BildirimSure => "Ekranda kalma süresi",
                Ayar::GamepadAcik => "Gamepad",
                Ayar::GamepadTuru => "Gamepad türü",
                Ayar::OluBolge => "Analog ölü bölge",
            }
            .into(),
            Satir::Gel(g) => match g {
                Gel::AyarDosyasiniAc => "Ayar dosyasını aç",
                Gel::YenidenYukle => "Ayarları dosyadan yeniden yükle",
                Gel::VeriKlasorunuAc => "Veri klasörünü aç",
                Gel::Varsayilan => "Varsayılan ayarlara dön",
                Gel::Kayitlar => "Kayıtları göster",
                Gel::KayitlariKaydet => "Kayıtları dosyaya kaydet ve aç",
                Gel::KayitlariTemizle => "Kayıtları temizle",
                Gel::Bilgi => "Program bilgisi",
            }
            .into(),
        }
    }

    fn ayrinti(&self) -> (String, String, bool) {
        let hemen = "\n\nNe zaman geçerli: hemen.";
        let sonra = "\n\nNe zaman geçerli: program yeniden açılınca.";
        let Some(s) = self.satirlar.get(self.secim) else { return Default::default() };
        let baslik = self.ad(s);
        let yazi: String = match s {
            Satir::Ayar(a) => match a {
                Ayar::Ad => format!(
                    "Diğer cihazlarda görünen adın. Bilgisayarın adı yanına eklenir: “{}”.\nEnter ile düzenle.{hemen}",
                    crate::cihaz_adi(&self.ayarlar.genel.ad)
                ),
                Ayar::AcilisDurumu => format!("Program açılırken hangi durumda başlayacağın. Program açıkken durumunu Arkadaşlar ve cihazlar'ın en üstünden değiştirebilirsin.{sonra}"),
                Ayar::Animasyon => format!("Küplerin yuvarlanıp tırtıla dönüştüğü açılış. Açıkken de herhangi bir tuşla geçilebilir.{sonra}"),
                Ayar::Muzik => format!("Açılış animasyonundaki müzik. Animasyon kapalıysa çalmaz.{sonra}"),
                Ayar::SesDuzeyi => format!("Açılış müziğinin ses düzeyi. %0 sessiz.{sonra}"),
                Ayar::Kuyruk => format!("Sıralı: gönderimler tek tek gider (en kararlı). Eşzamanlı: birkaç gönderim aynı anda gider.{hemen}"),
                Ayar::Eszamanli => format!("Eşzamanlı kuyrukta aynı anda en fazla kaç gönderim gitsin (1–8).{hemen}"),
                Ayar::IndirmeKlasoru => format!(
                    "Gelen dosyaların kaydedildiği klasör.\nŞu an: {}\n\nEnter / ▶: klasör seç · ◀: varsayılana dön (İndirilenler\\Tırtıl).{hemen}",
                    crate::indirme_klasoru(&self.ayarlar).display()
                ),
                Ayar::YenidenDeneme => format!("Bağlantı koparsa aktarım kaç kez yeniden denensin. Her denemede kaldığı yerden sürer.{hemen}"),
                Ayar::LanKesfi => format!("Ev ağındaki Tırtıl cihazlarını kendiliğinden bulma (mDNS). Kapalıyken yeni cihaz bulunmaz ve eşleşilemez.{sonra}"),
                Ayar::YaziTipi => format!("Programdaki yazıların yazı tipi. Bilgisayarda kurulu değilse sistem en yakın yazı tipini kullanır. Büyük başlıklar her zaman noktalı (LED) yazıdır.{hemen}"),
                Ayar::MenuSesleri => format!("Küp dönerken, bir menüye girip çıkarken çalan kısa sesler.{hemen}"),
                Ayar::MenuSesDuzeyi => format!("Menü seslerinin düzeyi. %0 sessiz.{hemen}"),
                Ayar::SesPaketi => format!("Hazır ses takımları:\nCam — cam ve marimba tınısı\nYumuşak — alçak, yuvarlak, yastık gibi\nRetro — eski konsollar gibi kare dalga bip'ler\n\nÖzel ses dosyası seçtiğin efektlerde senin dosyan çalar.{hemen}"),
                Ayar::OzelSes(_) => format!("Bu an için kendi sesini seç (.wav, en fazla 3 sn).\nEnter / ▶: dosya seç · ◀: paketteki sese dön.{hemen}"),
                Ayar::BildirimAcik => format!("Tırtıl arka plandayken (başka pencere öndeyken ya da küçültülmüşken) ekranın köşesinde Tırtıl temasında küçük bir bildirim çıkar. Tıklayınca Tırtıl öne gelir.{hemen}"),
                Ayar::BildirimMesaj => format!("Yeni mesaj gelince bildirim.{hemen}"),
                Ayar::BildirimDosya => format!("Dosya gönderilmek istenince ve gelen dosyalar bitince bildirim.{hemen}"),
                Ayar::BildirimOnizleme => format!("Kapalıysa bildirimde mesajın kendisi değil yalnızca \"Yeni mesaj\" yazar.{hemen}"),
                Ayar::BildirimSesi => format!("Bildirim gelince kısa bir ses (menü seslerinden \"giriş\" sesi).{hemen}"),
                Ayar::BildirimKose => format!("Bildirimin çıkacağı ekran köşesi.{hemen}"),
                Ayar::BildirimSure => format!("Bildirimin ekranda kalma süresi (2–30 sn).{hemen}"),
                Ayar::GamepadAcik => format!(
                    "Xbox, PlayStation (DualSense/DualShock), Nintendo Switch Pro ve diğer kumandalarla kullanım. \
                     Yön tuşları ya da sol çubukla gezin; onay ve geri tuşlarıyla seç.\n\nŞu an bağlı: {}{hemen}",
                    crate::gamepad::bagli().map_or("yok".to_string(), |(ad, t)| format!("{ad} ({})", t.ad()))
                ),
                Ayar::GamepadTuru => format!(
                    "Otomatik: takılan kumanda tanınır, ekrandaki tuş simgeleri ona göre değişir.\n\
                     Tanınmazsa elle seç:\nXbox — A onay, B geri\nPlayStation — ✕ onay, ○ geri\n\
                     Nintendo — A (sağdaki) onay, B (alttaki) geri{hemen}"
                ),
                Ayar::OluBolge => format!("Sol çubuğun ne kadar itilince tepki vereceği. Çubuk kendi kendine kayıyorsa artır.{hemen}"),
                Ayar::AcilisMuzigiDosyasi => format!("Açılışta Tırtıl'ın müziği yerine kendi sesini çal (.wav, en fazla 30 sn). Animasyon aynı kalır.\nEnter / ▶: dosya seç · ◀: Tırtıl müziğine dön.{sonra}"),
            },
            Satir::Gel(g) => match g {
                Gel::AyarDosyasiniAc => format!(
                    "Ayar dosyasını varsayılan metin düzenleyicide açar. Buradan ayar ekleyip çıkarabilirsin; \
                     programın tanımadığı satırlar korunur.\nDosyayı kaydettikten sonra “Ayarları dosyadan yeniden yükle”yi seç.\n\n{}",
                    self.yol.display()
                ),
                Gel::YenidenYukle => "Ayar dosyasını tekrar okur. Dosyada hata varsa hangi satırda olduğu gösterilir ve şu anki ayarlar değişmez.".into(),
                Gel::VeriKlasorunuAc => format!(
                    "Programın dosyalarının durduğu klasör:\n{}\n\nayarlar.toml · kisiler.toml · aktarimlar.toml · ag_testleri.toml · veri/anahtar.bin (cihaz kimliğin, kimseyle paylaşma)",
                    self.yol.parent().map(|k| k.display().to_string()).unwrap_or_default()
                ),
                Gel::Varsayilan => "Bilinen bütün ayarları varsayılan değerine döndürür. Kişilerine, geçmişine ve ayar dosyasına elle eklediğin satırlara dokunmaz.".into(),
                Gel::Kayitlar => {
                    let k = crate::kayit::hepsi();
                    return (
                        format!("Kayıtlar ({} satır)", k.len()),
                        if k.is_empty() { "Henüz kayıt yok.".into() } else { k.iter().rev().cloned().collect::<Vec<_>>().join("\n") },
                        true,
                    );
                }
                Gel::KayitlariKaydet => "Kayıtları veri klasöründeki kayitlar.txt dosyasına yazar ve açar (bir sorunu bildirirken işe yarar).".into(),
                Gel::KayitlariTemizle => "Program içindeki kayıt listesini boşaltır.".into(),
                Gel::Bilgi => format!(
                    "Tırtıl {}\nCihaz adı: {}\nCihaz kimliği: {}\nVeri klasörü: {}\nGelen dosyalar: {}\n\nBağlantılar QUIC/TLS 1.3 ile uçtan uca şifreli; eşleştirme 6 haneli kod + SPAKE2; dosyalar BLAKE3 ile doğrulanır.",
                    env!("CARGO_PKG_VERSION"),
                    self.dugum.ad(),
                    self.dugum.id(),
                    self.yol.parent().map(|k| k.display().to_string()).unwrap_or_default(),
                    crate::indirme_klasoru(&self.ayarlar).display(),
                ),
            },
            Satir::Baslik(_) => String::new(),
        };
        (baslik, yazi, false)
    }

    pub fn ciz(&mut self, p: &AnaPencere) {
        let bolum = p.get_bolum();
        if p.get_ekran() != 2 || (bolum != "ayarlar" && bolum != "gelistirici") {
            return;
        }
        let v = p.global::<AyarVeri>();
        let satirlar: Vec<AyarSatiri> = self
            .satirlar
            .iter()
            .map(|s| match s {
                Satir::Baslik(_) => AyarSatiri { tur: 0, ad: self.ad(s).into(), deger: "".into(), oklu: false },
                Satir::Ayar(a) => {
                    let (d, oklu) = self.deger(*a);
                    AyarSatiri { tur: 1, ad: self.ad(s).into(), deger: d.into(), oklu }
                }
                Satir::Gel(_) => AyarSatiri { tur: 2, ad: self.ad(s).into(), deger: "".into(), oklu: false },
            })
            .collect();
        v.set_satirlar(ModelRc::new(VecModel::from(satirlar)));
        v.set_secim(self.secim as i32);
        let (b, y, es) = self.ayrinti();
        v.set_detay_baslik(b.into());
        v.set_detay_yazi(y.into());
        v.set_detay_es_aralikli(es);
        // Seçili ayarın değeri büyük noktalı yazıyla.
        match self.satirlar.get(self.secim) {
            Some(Satir::Ayar(a)) => {
                let (d, oklu) = self.deger(*a);
                let (n, g) = crate::nokta_yazi::noktalar(&d);
                v.set_deger_noktalari(ModelRc::new(VecModel::from(n)));
                v.set_deger_genislik(g);
                v.set_deger_oklu(oklu);
            }
            _ => {
                v.set_deger_noktalari(ModelRc::default());
                v.set_deger_genislik(0.0);
                v.set_deger_oklu(false);
            }
        }
        match &self.katman {
            Katman::Yok => v.set_katman(0),
            Katman::Metin => {
                v.set_katman(4);
                v.set_katman_baslik("ADIN".into());
                v.set_katman_yazi("Diğer cihazlarda görünecek ad (en fazla 40 harf).".into());
            }
            Katman::Onay(g, secim) => {
                v.set_katman(5);
                let (b, y) = match g {
                    Gel::Varsayilan => ("VARSAYILANLARA DÖN", "Bilinen bütün ayarlar varsayılan değerine dönsün mü?"),
                    _ => ("KAYITLARI TEMİZLE", "Program içindeki kayıt listesi boşaltılsın mı?"),
                };
                v.set_katman_baslik(b.into());
                v.set_katman_yazi(y.into());
                v.set_secenek(*secim as i32);
            }
            Katman::Bilgi(b, y) => {
                v.set_katman(6);
                v.set_katman_baslik(b.as_str().into());
                v.set_katman_yazi(y.as_str().into());
            }
        }
    }
}
