//! "Ağ paneli" ve "Ağ testi" bölümleri.
//!
//! Panel: bu cihazın ağ bilgileri ve ev ağında bilinen cihazlar (yalnızca yerel bilgi, hiçbir şey gönderilmez).
//! Test: eşleşmiş bir cihazla gecikme ve iki yönde hız ölçümü (`tirtil_net::olcum`); son 50 sonuç
//! `ag_testleri.toml` dosyasında tutulur.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use tirtil_contacts::Durum;
use tirtil_net::{Dugum, EndpointId, GecikmeSonucu, HizSonucu, HizYonu};

use crate::aktarimlar::boyut_yaz;
use crate::cihazlar::once;
use crate::kup_menu::Tus;
use crate::kup_sahnesi::tus_cevir;
use crate::{AgOlcum, AgSatiri, AgVeri, AnaPencere};

pub type Paylasimli = Rc<RefCell<Ag>>;
/// (kendi durumun, cihaz bulma açık mı, cihazlar: kimlik, ad, eşleşmiş, çevrimiçi, engelli)
pub type AgOzeti = (Durum, bool, Vec<(EndpointId, String, bool, bool, bool)>);
pub type OzetAl = Box<dyn Fn() -> AgOzeti>;
/// (süren aktarım sayısı, toplam hız bayt/sn)
pub type AktarimOzetiAl = Box<dyn Fn() -> (usize, f64)>;

const KAYIT_SINIRI: usize = 50;
const GECIKME_SAYISI: u8 = 20;
const HIZ_SURESI: Duration = Duration::from_secs(5);
/// Çubukların tam dolduğu değerler: 100 ms gecikme, 125 MB/sn (gigabit).
const GECIKME_TAVAN_MS: f64 = 100.0;
const HIZ_TAVAN: f64 = 125.0 * 1024.0 * 1024.0;

fn simdi_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Bir test sonucunun kaydı.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TestKaydi {
    pub zaman_ms: u64,
    pub kisi_id: String,
    pub kisi_ad: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gecikme_ms: Option<[f64; 3]>,
    #[serde(default)]
    pub dalgalanma_ms: f64,
    #[serde(default)]
    pub olcum: usize,
    #[serde(default)]
    pub kayip: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gonderme: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alma: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hata: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct KayitDosyasi {
    #[serde(default, rename = "test")]
    kayitlar: Vec<TestKaydi>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum TestTuru {
    Tam,
    Gecikme,
    Hiz,
}

#[derive(Debug, Clone, PartialEq)]
enum Satir {
    Baslik(&'static str),
    Bilgi(&'static str),
    BuCihaz,
    Cihaz(EndpointId),
}

/// Bölümden dışarı taşan istekler.
pub enum Sonuc {
    Islendi,
    MenuyeDon,
    /// Ağ paneli → bu cihazla Ağ testi.
    TesteGit(EndpointId),
}

pub struct Ag {
    dugum: Dugum,
    ag: tokio::runtime::Handle,
    kayit_yolu: PathBuf,
    kayitlar: Vec<TestKaydi>,
    test_modu: bool,
    satirlar: Vec<Satir>,
    secim: usize,
    odak: u8,
    eylem: usize,
    ozet_al: OzetAl,
    aktarim_ozeti: AktarimOzetiAl,
    acik: Vec<EndpointId>,
    /// Süren test: kiminle ve hangi adımda.
    suren: Option<(EndpointId, String)>,
    /// Sürmekte olan testin ara sonucu.
    ara: Option<TestKaydi>,
    zamanlayici: Option<slint::Timer>,
}

thread_local! {
    pub static AG: RefCell<Option<Paylasimli>> = const { RefCell::new(None) };
}

fn agla<R>(f: impl FnOnce(&mut Ag) -> R) -> Option<R> {
    AG.with(|a| a.borrow().as_ref().map(|a| f(&mut a.borrow_mut())))
}

impl Ag {
    pub fn kur(
        dugum: Dugum,
        ag: tokio::runtime::Handle,
        kayit_yolu: PathBuf,
        ozet_al: OzetAl,
        aktarim_ozeti: AktarimOzetiAl,
    ) {
        let kayitlar = std::fs::read_to_string(&kayit_yolu)
            .ok()
            .and_then(|m| toml::from_str::<KayitDosyasi>(&m).ok())
            .map(|k| k.kayitlar)
            .unwrap_or_default();
        let a = Rc::new(RefCell::new(Ag {
            dugum,
            ag,
            kayit_yolu,
            kayitlar,
            test_modu: false,
            satirlar: Vec::new(),
            secim: 0,
            odak: 0,
            eylem: 0,
            ozet_al,
            aktarim_ozeti,
            acik: Vec::new(),
            suren: None,
            ara: None,
            zamanlayici: None,
        }));
        AG.with(|g| *g.borrow_mut() = Some(a));
    }

    /// Bölüm açılınca. `secilecek`: Ağ testinde baştan seçili gelecek cihaz.
    pub fn ac(&mut self, p: &AnaPencere, test: bool, secilecek: Option<EndpointId>) {
        self.test_modu = test;
        self.odak = 0;
        self.eylem = 0;
        self.secim = 0;
        self.listeyi_kur();
        if let Some(id) = secilecek {
            if let Some(i) = self.satirlar.iter().position(|s| *s == Satir::Cihaz(id)) {
                self.secim = i;
            }
        }
        if !secilebilir(self.satirlar.get(self.secim)) {
            self.kaydir(1);
        }
        // Panel açıkken bilgiler 2 sn'de bir tazelenir.
        let t = slint::Timer::default();
        let zayif = p.as_weak();
        t.start(slint::TimerMode::Repeated, Duration::from_secs(2), move || {
            let Some(p) = zayif.upgrade() else { return };
            let bolum = p.get_bolum();
            if p.get_ekran() != 2 || (bolum != "ag-paneli" && bolum != "ag-testi") {
                agla(|a| a.zamanlayici = None);
                return;
            }
            agla(|a| {
                a.baglantilari_sor();
                a.ciz(&p);
            });
        });
        self.zamanlayici = Some(t);
        self.baglantilari_sor();
        self.ciz(p);
    }

    fn baglantilari_sor(&self) {
        let dugum = self.dugum.clone();
        self.ag.spawn(async move {
            let acik = dugum.acik_baglantilar().await;
            let _ = slint::invoke_from_event_loop(move || {
                agla(|a| a.acik = acik);
            });
        });
    }

    fn kaydet(&self) {
        let metin = match toml::to_string_pretty(&KayitDosyasi { kayitlar: self.kayitlar.clone() }) {
            Ok(m) => format!("# Tırtıl — ağ testi sonuçları. Program bu dosyayı kendisi yazar.\n\n{m}"),
            Err(_) => return,
        };
        let gecici = self.kayit_yolu.with_extension("toml.gecici");
        if let Err(e) = std::fs::write(&gecici, metin).and_then(|_| std::fs::rename(&gecici, &self.kayit_yolu)) {
            eprintln!("Uyarı: ağ testi sonuçları yazılamadı: {e}");
        }
    }

    // ------------------------------------------------------------------ test

    fn test_baslat(&mut self, id: EndpointId, ad: String, tur: TestTuru) {
        if self.suren.is_some() {
            return;
        }
        self.suren = Some((id, "Başlıyor…".into()));
        self.ara = Some(TestKaydi { zaman_ms: simdi_ms(), kisi_id: id.to_string(), kisi_ad: ad, ..Default::default() });
        let dugum = self.dugum.clone();
        self.ag.spawn(async move {
            let adim = |metin: &'static str| {
                let _ = slint::invoke_from_event_loop(move || {
                    agla(|a| {
                        if let Some((_, s)) = a.suren.as_mut() {
                            *s = metin.into();
                        }
                    });
                    yeniden_ciz();
                });
            };
            let mut hata = None;
            if matches!(tur, TestTuru::Tam | TestTuru::Gecikme) {
                adim("Gecikme ölçülüyor (20 ölçüm)…");
                match dugum.gecikme_testi(id, GECIKME_SAYISI).await {
                    Ok(g) => ara_guncelle(move |k| gecikme_yaz(k, &g)),
                    Err(e) => hata = Some(format!("{e:#}")),
                }
            }
            if hata.is_none() && matches!(tur, TestTuru::Tam | TestTuru::Hiz) {
                // Karşı taraf testler arasında kısa bir bekleme ister.
                tokio::time::sleep(Duration::from_millis(2100)).await;
                adim("Gönderme hızı ölçülüyor (5 sn)…");
                match dugum.hiz_testi(id, HizYonu::Gonderme, HIZ_SURESI).await {
                    Ok(h) => ara_guncelle(move |k| k.gonderme = Some(hiz(&h))),
                    Err(e) => hata = Some(format!("{e:#}")),
                }
            }
            if hata.is_none() && matches!(tur, TestTuru::Tam | TestTuru::Hiz) {
                tokio::time::sleep(Duration::from_millis(2100)).await;
                adim("Alma hızı ölçülüyor (5 sn)…");
                match dugum.hiz_testi(id, HizYonu::Alma, HIZ_SURESI).await {
                    Ok(h) => ara_guncelle(move |k| k.alma = Some(hiz(&h))),
                    Err(e) => hata = Some(format!("{e:#}")),
                }
            }
            let _ = slint::invoke_from_event_loop(move || {
                agla(|a| a.test_bitti(hata));
                yeniden_ciz();
            });
        });
    }

    fn test_bitti(&mut self, hata: Option<String>) {
        self.suren = None;
        if let Some(mut k) = self.ara.take() {
            k.hata = hata;
            self.kayitlar.push(k);
            if self.kayitlar.len() > KAYIT_SINIRI {
                let fazla = self.kayitlar.len() - KAYIT_SINIRI;
                self.kayitlar.drain(..fazla);
            }
            self.kaydet();
        }
    }

    // ------------------------------------------------------------------ tuşlar

    pub fn tus(&mut self, p: &AnaPencere, metin: &str) -> Sonuc {
        let Some(t) = tus_cevir(metin) else { return Sonuc::Islendi };
        let mut sonuc = Sonuc::Islendi;
        let eylemler = self.eylemler();
        if self.odak == 0 {
            match t {
                Tus::Yukari => self.kaydir(-1),
                Tus::Asagi => self.kaydir(1),
                Tus::Geri => return Sonuc::MenuyeDon,
                Tus::Sag | Tus::Onay if !eylemler.is_empty() => {
                    self.odak = 1;
                    self.eylem = 0;
                }
                _ => {}
            }
        } else {
            match t {
                Tus::Yukari => self.eylem = self.eylem.saturating_sub(1),
                Tus::Asagi => self.eylem = (self.eylem + 1).min(eylemler.len().saturating_sub(1)),
                Tus::Sol | Tus::Geri => self.odak = 0,
                Tus::Onay => sonuc = self.eylemi_yap(self.eylem),
                Tus::Sag => {}
            }
        }
        self.ciz(p);
        sonuc
    }

    pub fn satir_tikla(&mut self, p: &AnaPencere, i: usize) {
        if secilebilir(self.satirlar.get(i)) {
            self.secim = i;
            self.odak = 0;
        }
        self.ciz(p);
    }

    pub fn eylem_tikla(&mut self, p: &AnaPencere, i: usize) -> Sonuc {
        self.odak = 1;
        self.eylem = i;
        let s = self.eylemi_yap(i);
        self.ciz(p);
        s
    }

    fn secili_cihaz(&self) -> Option<(EndpointId, String, bool)> {
        let Some(Satir::Cihaz(id)) = self.satirlar.get(self.secim) else { return None };
        let (_, _, cihazlar) = (self.ozet_al)();
        cihazlar.into_iter().find(|c| c.0 == *id).map(|c| (c.0, c.1, c.2 && !c.4))
    }

    /// (eylem adı, ne yapar)
    fn eylemler(&self) -> Vec<&'static str> {
        let Some((_, _, eslesmis)) = self.secili_cihaz() else { return Vec::new() };
        if !eslesmis {
            return Vec::new();
        }
        if self.test_modu {
            if self.suren.is_some() {
                return Vec::new();
            }
            vec!["Tam test (gecikme + iki yönde hız)", "Sadece gecikme", "Sadece hız"]
        } else {
            vec!["Bu cihazla ağ testi yap"]
        }
    }

    fn eylemi_yap(&mut self, i: usize) -> Sonuc {
        let Some((id, ad, eslesmis)) = self.secili_cihaz() else { return Sonuc::Islendi };
        if !eslesmis {
            return Sonuc::Islendi;
        }
        if !self.test_modu {
            return Sonuc::TesteGit(id);
        }
        let tur = match i {
            0 => TestTuru::Tam,
            1 => TestTuru::Gecikme,
            2 => TestTuru::Hiz,
            _ => return Sonuc::Islendi,
        };
        self.test_baslat(id, ad, tur);
        Sonuc::Islendi
    }

    fn kaydir(&mut self, yon: i32) {
        let mut i = self.secim as i32;
        loop {
            i += yon;
            if i < 0 || i >= self.satirlar.len() as i32 {
                return;
            }
            if secilebilir(self.satirlar.get(i as usize)) {
                self.secim = i as usize;
                self.eylem = 0;
                return;
            }
        }
    }

    // ------------------------------------------------------------------ çizim

    fn listeyi_kur(&mut self) {
        let eski = self.satirlar.get(self.secim).cloned();
        let (_, lan, cihazlar) = (self.ozet_al)();
        let mut s = Vec::new();
        if self.test_modu {
            s.push(Satir::Baslik("EŞLEŞMİŞ CİHAZLAR"));
            let mut v: Vec<_> = cihazlar.iter().filter(|c| c.2 && !c.4).collect();
            v.sort_by_key(|c| (!c.3, c.1.to_lowercase()));
            if v.is_empty() {
                s.push(Satir::Bilgi("Önce Arkadaşlar ve cihazlar'dan biriyle eşleş"));
            }
            s.extend(v.into_iter().map(|c| Satir::Cihaz(c.0)));
        } else {
            s.push(Satir::BuCihaz);
            s.push(Satir::Baslik("EV AĞINDA"));
            let mut v: Vec<_> = cihazlar.iter().filter(|c| c.3 || c.2).collect();
            v.sort_by_key(|c| (!c.3, !c.2, c.1.to_lowercase()));
            if v.is_empty() {
                s.push(Satir::Bilgi(if lan { "Ev ağında başka Tırtıl yok" } else { "Cihaz bulma kapalı" }));
            }
            s.extend(v.into_iter().map(|c| Satir::Cihaz(c.0)));
        }
        self.satirlar = s;
        match eski.and_then(|e| self.satirlar.iter().position(|x| *x == e)) {
            Some(i) => self.secim = i,
            None => self.secim = self.secim.min(self.satirlar.len() - 1),
        }
    }

    pub fn ciz(&mut self, p: &AnaPencere) {
        let bolum = p.get_bolum();
        if p.get_ekran() != 2 || (bolum != "ag-paneli" && bolum != "ag-testi") {
            return;
        }
        self.listeyi_kur();
        let (kendi, lan, cihazlar) = (self.ozet_al)();
        let v = p.global::<AgVeri>();
        let satirlar: Vec<AgSatiri> = self
            .satirlar
            .iter()
            .map(|s| match s {
                Satir::Baslik(b) => AgSatiri { tur: 0, baslik: (*b).into(), alt: "".into(), durum: 2 },
                Satir::Bilgi(b) => AgSatiri { tur: 4, baslik: (*b).into(), alt: "".into(), durum: 2 },
                Satir::BuCihaz => AgSatiri { tur: 2, baslik: "Bu cihaz".into(), alt: kendi.ad().into(), durum: 0 },
                Satir::Cihaz(id) => {
                    let c = cihazlar.iter().find(|c| c.0 == *id);
                    let (ad, eslesmis, cevrimici) = c.map(|c| (c.1.clone(), c.2, c.3)).unwrap_or_default();
                    let alt = if !eslesmis {
                        "eşleşmemiş"
                    } else if self.acik.contains(id) {
                        "bağlı"
                    } else if cevrimici {
                        "çevrimiçi"
                    } else {
                        "çevrimdışı"
                    };
                    AgSatiri {
                        tur: 2,
                        baslik: ad.into(),
                        alt: alt.into(),
                        durum: if cevrimici && eslesmis { 0 } else if cevrimici { 1 } else { 2 },
                    }
                }
            })
            .collect();
        v.set_satirlar(ModelRc::new(VecModel::from(satirlar)));
        v.set_secim(self.secim as i32);
        let eylemler = self.eylemler();
        if eylemler.is_empty() {
            self.odak = 0;
        }
        self.eylem = self.eylem.min(eylemler.len().saturating_sub(1));
        v.set_odak(self.odak as i32);
        v.set_eylemler(ModelRc::new(VecModel::from(eylemler.into_iter().map(SharedString::from).collect::<Vec<_>>())));
        v.set_eylem_secim(self.eylem as i32);
        v.set_calisiyor(self.suren.is_some());

        let mut olcumler = Vec::new();
        let mut olcum_yazi = String::new();
        let (baslik, bilgi) = match self.satirlar.get(self.secim) {
            Some(Satir::BuCihaz) => {
                let soketler: Vec<String> = self.dugum.yerel_soketler().iter().map(|s| s.to_string()).collect();
                let (aktarim, hiz) = (self.aktarim_ozeti)();
                let gorunur = if !lan {
                    "Ev ağında cihaz bulma kapalı (ayar dosyası: lan_kesfi)"
                } else if kendi == Durum::Gorunmez {
                    "Cihaz bulma açık · sen görünmezsin (ev ağında duyurulmuyorsun)"
                } else {
                    "Cihaz bulma açık · ev ağında görünürsün"
                };
                (
                    self.dugum.ad(),
                    format!(
                        "Durum: {}\n{gorunur}\nKimlik: {}\nDinlenen adresler: {}\nİnternet: kapalı (yalnızca ev ağı; sunucu sonra eklenecek)\n\
                         Açık bağlantı: {} · Süren aktarım: {} · Toplam hız: {}/sn\n\n\
                         Bütün bağlantılar uçtan uca şifreli (QUIC/TLS 1.3). Yalnızca eşleşmiş cihazlarla mesaj, dosya ve test kabul edilir.",
                        kendi.ad(),
                        self.dugum.id(),
                        if soketler.is_empty() { "—".into() } else { soketler.join(", ") },
                        self.acik.len(),
                        aktarim,
                        boyut_yaz(hiz as u64),
                    ),
                )
            }
            Some(Satir::Cihaz(id)) => {
                let c = cihazlar.iter().find(|c| c.0 == *id).cloned();
                let (ad, eslesmis, cevrimici, engelli) = c.map(|c| (c.1, c.2, c.3, c.4)).unwrap_or_default();
                if self.test_modu {
                    let son: Vec<&TestKaydi> = self.kayitlar.iter().rev().filter(|k| k.kisi_id == id.to_string()).collect();
                    let gosterilecek = match (&self.suren, &self.ara) {
                        (Some((sid, _)), Some(ara)) if sid == id => Some(ara),
                        _ => son.first().copied(),
                    };
                    if let Some(k) = gosterilecek {
                        olcumler = olcum_satirlari(k);
                    }
                    let durum = match &self.suren {
                        Some((sid, adim)) if sid == id => adim.clone(),
                        Some(_) => "Başka bir cihazla test sürüyor".into(),
                        None => match son.first() {
                            Some(k) => {
                                let ek = k.hata.as_ref().map(|h| format!(" · yarıda kaldı: {h}")).unwrap_or_default();
                                format!("Son test {}{ek}", once(k.zaman_ms))
                            }
                            None => "Henüz test yapılmadı".into(),
                        },
                    };
                    if son.len() > 1 {
                        olcum_yazi = format!("Bu cihazla {} test kaydı var (son 50 test saklanır).", son.len());
                    }
                    let uyari = if cevrimici { "" } else { "\nCihaz şu an çevrimdışı görünüyor; test başarısız olabilir." };
                    (
                        ad,
                        format!(
                            "{durum}{uyari}\n\nGecikme: 20 küçük paketin gidip gelme süresi. Hız: 5'er saniye gönderip alma, diske dokunmadan.\n\
                             Test yalnızca eşleşmiş cihazla yapılır; karşı taraf aynı anda tek teste izin verir."
                        ),
                    )
                } else {
                    let durum = if engelli {
                        "Engelli"
                    } else if !eslesmis {
                        "Eşleşmemiş · yalnızca eşleştirme isteği kabul edilir"
                    } else if self.acik.contains(id) {
                        "Eşleşmiş · bağlantı açık"
                    } else if cevrimici {
                        "Eşleşmiş · ev ağında"
                    } else {
                        "Eşleşmiş · çevrimdışı"
                    };
                    (ad, format!("{durum}\nKimlik: {id}\nBağlantı türü: doğrudan (ev ağı), uçtan uca şifreli"))
                }
            }
            _ => (String::new(), String::new()),
        };
        v.set_detay_baslik(baslik.into());
        v.set_detay_bilgi(bilgi.into());
        v.set_olcumler(ModelRc::new(VecModel::from(olcumler)));
        v.set_olcum_yazi(olcum_yazi.into());
    }
}

fn secilebilir(s: Option<&Satir>) -> bool {
    matches!(s, Some(Satir::BuCihaz) | Some(Satir::Cihaz(_)))
}

fn yeniden_ciz() {
    if let Some(p) = crate::cihazlar::PENCERE.with(|w| w.borrow().as_ref().and_then(|w| w.upgrade())) {
        agla(|a| a.ciz(&p));
    }
}

fn ara_guncelle(f: impl FnOnce(&mut TestKaydi) + Send + 'static) {
    let _ = slint::invoke_from_event_loop(move || {
        agla(|a| {
            if let Some(k) = a.ara.as_mut() {
                f(k);
            }
        });
        yeniden_ciz();
    });
}

fn gecikme_yaz(k: &mut TestKaydi, g: &GecikmeSonucu) {
    k.gecikme_ms = g.ozet().map(|(a, b, c)| [a, b, c]);
    k.dalgalanma_ms = g.dalgalanma();
    k.olcum = g.olcumler.len();
    k.kayip = g.kayip();
}

fn hiz(h: &HizSonucu) -> f64 {
    h.hiz()
}

fn ms(v: f64) -> String {
    if v < 10.0 {
        format!("{v:.2} ms").replace('.', ",")
    } else {
        format!("{v:.0} ms")
    }
}

fn olcum_satirlari(k: &TestKaydi) -> Vec<AgOlcum> {
    let mut v = Vec::new();
    if let Some([min, ort, max]) = k.gecikme_ms {
        let cubuk = |x: f64| (x / GECIKME_TAVAN_MS) as f32;
        v.push(AgOlcum { etiket: "Gecikme (ortalama)".into(), deger: ms(ort).into(), oran: cubuk(ort) });
        v.push(AgOlcum { etiket: "En düşük / en yüksek".into(), deger: format!("{} / {}", ms(min), ms(max)).into(), oran: -1.0 });
        v.push(AgOlcum { etiket: "Dalgalanma".into(), deger: ms(k.dalgalanma_ms).into(), oran: cubuk(k.dalgalanma_ms) });
        v.push(AgOlcum {
            etiket: "Kayıp".into(),
            deger: format!("{} / {}", k.kayip, k.olcum).into(),
            oran: if k.olcum > 0 { k.kayip as f32 / k.olcum as f32 } else { 0.0 },
        });
    }
    if let Some(h) = k.gonderme {
        v.push(AgOlcum { etiket: "Gönderme hızı".into(), deger: format!("{}/sn", boyut_yaz(h as u64)).into(), oran: (h / HIZ_TAVAN) as f32 });
    }
    if let Some(h) = k.alma {
        v.push(AgOlcum { etiket: "Alma hızı".into(), deger: format!("{}/sn", boyut_yaz(h as u64)).into(), oran: (h / HIZ_TAVAN) as f32 });
    }
    v
}
