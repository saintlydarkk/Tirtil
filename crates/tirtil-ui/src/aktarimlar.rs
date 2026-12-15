//! "Dosya gönder" ve "Aktarım geçmişi" bölümleri + gelen dosya teklifi penceresi.
//!
//! Aktarımı ağ katmanı (`tirtil_net::dosya`) yapar; burası kuyruğu (sıralı / eşzamanlı sınırı),
//! hız ve kalan süre hesabını, hız grafiğini ve geçmişi (`aktarimlar.toml`) yönetir.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use tirtil_net::{AktarimSonucu, DosyaBilgi, DosyaSonucu, Dugum, EndpointId, Kaynak, Olay, Yon};

use crate::cihazlar::once;
use crate::kup_menu::Tus;
use crate::kup_sahnesi::tus_cevir;
use crate::{AktarimSatiri, AktarimVeri, AnaPencere, DosyaSatiri, TeklifVeri, YeniSatir};

pub type Paylasimli = Rc<RefCell<Aktarimlar>>;
/// Kişinin görünen adını bulur.
pub type AdBul = Box<dyn Fn(&EndpointId) -> Option<String>>;
/// Dosya gönderilebilecek kişiler: (kimlik, ad, çevrimiçi mi).
pub type AlicilariAl = Box<dyn Fn() -> Vec<(EndpointId, String, bool)>>;

/// Geçmişte en fazla kaç aktarım tutulur.
const GECMIS_SINIRI: usize = 500;
/// Bir geçmiş kaydında en fazla kaç dosyanın ayrıntısı tutulur.
const KAYIT_DOSYA_SINIRI: usize = 1000;
/// Ekranda en fazla kaç dosya satırı gösterilir.
const EKRAN_DOSYA_SINIRI: usize = 300;
/// Hız grafiğinin uzunluğu (saniye).
const GRAFIK: usize = 60;

fn simdi_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// "1,2 GB" gibi.
pub fn boyut_yaz(b: u64) -> String {
    const BIRIM: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut d = b as f64;
    let mut i = 0;
    while d >= 1024.0 && i < BIRIM.len() - 1 {
        d /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else {
        format!("{d:.1} {}", BIRIM[i]).replace('.', ",")
    }
}

/// "1 sa 5 dk", "3 dk 2 sn", "12 sn".
pub fn sure_yaz(sn: u64) -> String {
    match sn {
        0..=59 => format!("{sn} sn"),
        60..=3599 => format!("{} dk {} sn", sn / 60, sn % 60),
        _ => format!("{} sa {} dk", sn / 3600, (sn % 3600) / 60),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Durum {
    /// Sırasını bekliyor (henüz ağa verilmedi).
    Bekliyor,
    Suruyor,
    Duraklatildi,
    Bitti(AktarimSonucu),
}

struct Aktarim {
    /// Bu oturumdaki sıra numarası (ekrandaki kimlik).
    no: u64,
    /// Ağ katmanındaki kimlik (başlayınca).
    net: Option<u64>,
    yon: Yon,
    karsi: EndpointId,
    karsi_ad: String,
    dosyalar: Vec<DosyaBilgi>,
    sonuclar: Vec<Option<DosyaSonucu>>,
    /// Giden aktarımda diskteki kaynaklar (yeniden göndermek için).
    kaynaklar: Vec<Kaynak>,
    toplam: u64,
    aktarilan: u64,
    su_an: u32,
    durum: Durum,
    baslangic: Instant,
    baslangic_ms: u64,
    /// İlk verinin aktığı an (ortalama hız, onay bekleme süresini saymasın).
    veri_baslangic: Option<Instant>,
    bitis: Option<Instant>,
    /// Hız için son 3 saniyenin örnekleri.
    ornekler: VecDeque<(Instant, u64)>,
    /// Saniyelik hız (bayt/sn), son 60 sn.
    grafik: VecDeque<u64>,
    grafik_son: (Instant, u64),
}

impl Aktarim {
    fn hiz(&self) -> f64 {
        let (Some(ilk), Some(son)) = (self.ornekler.front(), self.ornekler.back()) else { return 0.0 };
        let sure = son.0.duration_since(ilk.0).as_secs_f64();
        if sure < 0.3 {
            return 0.0;
        }
        (son.1.saturating_sub(ilk.1)) as f64 / sure
    }

    fn sayim(&self) -> (usize, usize, usize) {
        let mut tamam = 0;
        let mut atlandi = 0;
        let mut hatali = 0;
        for s in self.sonuclar.iter().flatten() {
            match s {
                DosyaSonucu::Tamam { .. } => tamam += 1,
                DosyaSonucu::Atlandi(_) => atlandi += 1,
                DosyaSonucu::Hatali(_) => hatali += 1,
            }
        }
        (tamam, atlandi, hatali)
    }

    fn ok(&self) -> &'static str {
        if self.yon == Yon::Giden {
            "→"
        } else {
            "←"
        }
    }
}

/// Geçmişte saklanan bir dosya.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct GecmisDosya {
    ad: String,
    boyut: u64,
    /// "tamam", "atlandı: …", "hatalı: …", "yarım"
    sonuc: String,
    /// Alıcıda kaydedildiği yer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    yol: Option<String>,
    /// Gönderende diskteki kaynağı.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    kaynak: Option<String>,
}

/// Geçmişte saklanan bir aktarım.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct GecmisKaydi {
    zaman_ms: u64,
    /// "giden" / "gelen"
    yon: String,
    karsi_id: String,
    karsi_ad: String,
    dosya_sayisi: usize,
    toplam: u64,
    aktarilan: u64,
    sure_ms: u64,
    /// "tamam", "kısmen", "iptal", "reddedildi", "hata"
    sonuc: String,
    #[serde(default)]
    aciklama: String,
    #[serde(default)]
    dosyalar: Vec<GecmisDosya>,
}

#[derive(Default, Serialize, Deserialize)]
struct GecmisDosyasi {
    #[serde(default, rename = "aktarim")]
    kayitlar: Vec<GecmisKaydi>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Eylem {
    Duraklat,
    Devam,
    Iptal,
    YenidenGonder,
    KlasoruAc,
    BitenleriTemizle,
}

#[derive(Debug, Clone, PartialEq)]
enum Satir {
    Baslik(&'static str),
    Bilgi(&'static str),
    YeniGonderim,
    Aktarim(u64),
    Gecmis(usize),
}

#[derive(Debug, Clone, PartialEq)]
enum YeniSatirTuru {
    Baslik(String),
    Bilgi(String),
    DosyaEkle,
    KlasorEkle,
    Dosya(usize),
    Kisi(EndpointId),
    Gonder,
}

enum Katman {
    Yok,
    Yeni,
    Onay { no: u64, secim: usize },
    Bilgi { baslik: String, yazi: String },
}

/// Gelen bir teklif (yanıt bekliyor).
struct Teklif {
    net: u64,
    kimden: String,
    dosyalar: Vec<DosyaBilgi>,
    bitis: Instant,
    secim: usize,
}

pub struct Aktarimlar {
    dugum: Dugum,
    gecmis_yolu: PathBuf,
    gecmis: Vec<GecmisKaydi>,
    aktarimlar: Vec<Aktarim>,
    sonraki_no: u64,
    /// Aynı anda en fazla kaç giden aktarım.
    sinir: usize,
    /// true: geçmiş ekranı, false: dosya gönder ekranı.
    gecmis_modu: bool,
    satirlar: Vec<Satir>,
    secim: usize,
    odak: u8,
    eylemler: Vec<Eylem>,
    eylem: usize,
    katman: Katman,
    // Yeni gönderim
    secilenler: Vec<Kaynak>,
    okunamayan: usize,
    alicilar: Vec<(EndpointId, String, bool)>,
    secili_alicilar: Vec<EndpointId>,
    yeni_satirlar: Vec<YeniSatirTuru>,
    yeni_secim: usize,
    teklifler: VecDeque<Teklif>,
    /// Kişi adlarını ve alıcı listesini "Arkadaşlar ve cihazlar"dan alır.
    ad_bul: AdBul,
    alicilari_al: AlicilariAl,
    zamanlayici: Option<slint::Timer>,
    kendisi: Weak<RefCell<Aktarimlar>>,
    pencere: slint::Weak<AnaPencere>,
}

impl Aktarimlar {
    pub fn yeni(
        p: &AnaPencere,
        dugum: Dugum,
        gecmis_yolu: PathBuf,
        sinir: usize,
        ad_bul: AdBul,
        alicilari_al: AlicilariAl,
    ) -> Paylasimli {
        let gecmis = std::fs::read_to_string(&gecmis_yolu)
            .ok()
            .and_then(|m| match toml::from_str::<GecmisDosyasi>(&m) {
                Ok(g) => Some(g.kayitlar),
                Err(e) => {
                    kayit!("Uyarı: aktarım geçmişi okunamadı: {e}");
                    None
                }
            })
            .unwrap_or_default();
        let c = Rc::new(RefCell::new(Aktarimlar {
            dugum,
            gecmis_yolu,
            gecmis,
            aktarimlar: Vec::new(),
            sonraki_no: 1,
            sinir: sinir.max(1),
            gecmis_modu: false,
            satirlar: Vec::new(),
            secim: 0,
            odak: 0,
            eylemler: Vec::new(),
            eylem: 0,
            katman: Katman::Yok,
            secilenler: Vec::new(),
            okunamayan: 0,
            alicilar: Vec::new(),
            secili_alicilar: Vec::new(),
            yeni_satirlar: Vec::new(),
            yeni_secim: 0,
            teklifler: VecDeque::new(),
            ad_bul,
            alicilari_al,
            zamanlayici: None,
            kendisi: Weak::new(),
            pencere: p.as_weak(),
        }));
        c.borrow_mut().kendisi = Rc::downgrade(&c);
        c
    }

    /// Bölüm açılınca: `gecmis` true ise Aktarım geçmişi, değilse Dosya gönder.
    pub fn ac(&mut self, p: &AnaPencere, gecmis: bool) {
        self.gecmis_modu = gecmis;
        self.secim = 0;
        self.odak = 0;
        self.eylem = 0;
        self.katman = Katman::Yok;
        self.listeyi_kur();
        // İlk seçilebilir satıra in.
        if self.satirlar.get(self.secim).is_some_and(|s| !secilebilir(s)) {
            self.kaydir(1);
        }
        self.ciz(p);
    }

    fn gecmisi_kaydet(&self) {
        let dosya = GecmisDosyasi { kayitlar: self.gecmis.clone() };
        let metin = match toml::to_string_pretty(&dosya) {
            Ok(m) => format!("# Tırtıl — aktarım geçmişi. Program bu dosyayı kendisi yazar.\n\n{m}"),
            Err(e) => {
                kayit!("Uyarı: geçmiş yazılamadı: {e}");
                return;
            }
        };
        if let Some(k) = self.gecmis_yolu.parent() {
            let _ = std::fs::create_dir_all(k);
        }
        let gecici = self.gecmis_yolu.with_extension("toml.gecici");
        if let Err(e) = std::fs::write(&gecici, metin).and_then(|_| std::fs::rename(&gecici, &self.gecmis_yolu)) {
            kayit!("Uyarı: geçmiş yazılamadı: {e}");
        }
    }

    // ------------------------------------------------------------------ kuyruk

    fn kuyruga_ekle(&mut self, hedef: EndpointId, kaynaklar: Vec<Kaynak>) {
        let dosyalar: Vec<DosyaBilgi> = kaynaklar.iter().map(|k| DosyaBilgi { ad: k.ad.clone(), boyut: k.boyut }).collect();
        let toplam = dosyalar.iter().map(|d| d.boyut).sum();
        let ad = (self.ad_bul)(&hedef).unwrap_or_else(|| hedef.fmt_short().to_string());
        let no = self.sonraki_no;
        self.sonraki_no += 1;
        self.aktarimlar.push(Aktarim {
            no,
            net: None,
            yon: Yon::Giden,
            karsi: hedef,
            karsi_ad: ad,
            sonuclar: vec![None; dosyalar.len()],
            dosyalar,
            kaynaklar,
            toplam,
            aktarilan: 0,
            su_an: 0,
            durum: Durum::Bekliyor,
            baslangic: Instant::now(),
            baslangic_ms: simdi_ms(),
            veri_baslangic: None,
            bitis: None,
            ornekler: VecDeque::new(),
            grafik: VecDeque::new(),
            grafik_son: (Instant::now(), 0),
        });
    }

    /// Sınır izin verdikçe bekleyen gönderimleri başlatır.
    fn kuyrugu_yurut(&mut self) {
        loop {
            let suren = self
                .aktarimlar
                .iter()
                .filter(|a| a.yon == Yon::Giden && matches!(a.durum, Durum::Suruyor | Durum::Duraklatildi))
                .count();
            if suren >= self.sinir {
                return;
            }
            let Some(a) = self.aktarimlar.iter_mut().find(|a| a.durum == Durum::Bekliyor) else { return };
            a.net = Some(self.dugum.dosya_gonder(a.karsi, a.kaynaklar.clone()));
            a.durum = Durum::Suruyor;
            a.baslangic = Instant::now();
            a.baslangic_ms = simdi_ms();
            a.grafik_son = (Instant::now(), 0);
        }
    }

    fn bul(&mut self, net: u64) -> Option<&mut Aktarim> {
        self.aktarimlar.iter_mut().rev().find(|a| a.net == Some(net))
    }

    /// Ağdan gelen aktarım olayları.
    pub fn olay(&mut self, p: &AnaPencere, olay: &Olay) {
        match olay {
            Olay::AktarimTeklifi { aktarim, kimden, dosyalar } => {
                let ad = (self.ad_bul)(kimden).unwrap_or_else(|| kimden.fmt_short().to_string());
                crate::bildirim::goster(
                    crate::bildirim::Tur::DosyaTeklifi,
                    &ad,
                    &format!("{} öğe göndermek istiyor — kabul etmek için Tırtıl'a dön", dosyalar.len()),
                );
                self.teklifler.push_back(Teklif {
                    net: *aktarim,
                    kimden: ad,
                    dosyalar: dosyalar.clone(),
                    bitis: Instant::now() + tirtil_net::dosya::YANIT_SURESI,
                    secim: 0,
                });
            }
            Olay::AktarimBasladi { aktarim, yon, karsi, dosyalar } => {
                if let Some(a) = self.bul(*aktarim) {
                    // Koptuktan sonra yeniden başladı.
                    a.durum = Durum::Suruyor;
                    a.bitis = None;
                } else if *yon == Yon::Gelen {
                    let ad = (self.ad_bul)(karsi).unwrap_or_else(|| karsi.fmt_short().to_string());
                    let no = self.sonraki_no;
                    self.sonraki_no += 1;
                    self.aktarimlar.push(Aktarim {
                        no,
                        net: Some(*aktarim),
                        yon: Yon::Gelen,
                        karsi: *karsi,
                        karsi_ad: ad,
                        sonuclar: vec![None; dosyalar.len()],
                        toplam: dosyalar.iter().map(|d| d.boyut).sum(),
                        dosyalar: dosyalar.clone(),
                        kaynaklar: Vec::new(),
                        aktarilan: 0,
                        su_an: 0,
                        durum: Durum::Suruyor,
                        baslangic: Instant::now(),
                        baslangic_ms: simdi_ms(),
                        veri_baslangic: None,
                        bitis: None,
                        ornekler: VecDeque::new(),
                        grafik: VecDeque::new(),
                        grafik_son: (Instant::now(), 0),
                    });
                }
            }
            Olay::AktarimIlerleme { aktarim, aktarilan, dosya } => {
                if let Some(a) = self.bul(*aktarim) {
                    if a.veri_baslangic.is_none() {
                        a.veri_baslangic = Some(Instant::now());
                    }
                    a.aktarilan = *aktarilan;
                    a.su_an = *dosya;
                    let simdi = Instant::now();
                    a.ornekler.push_back((simdi, *aktarilan));
                    while a.ornekler.front().is_some_and(|(t, _)| simdi.duration_since(*t) > Duration::from_secs(3)) {
                        a.ornekler.pop_front();
                    }
                }
            }
            Olay::DosyaBitti { aktarim, indeks, sonuc } => {
                if let Some(a) = self.bul(*aktarim) {
                    if let Some(yer) = a.sonuclar.get_mut(*indeks as usize) {
                        *yer = Some(sonuc.clone());
                    }
                }
            }
            Olay::AktarimBitti { aktarim, sonuc } => {
                // Yanıt bekleyen teklif zaman aşımına uğradıysa pencereden kaldır.
                self.teklifler.retain(|t| t.net != *aktarim);
                if let Some(a) = self.bul(*aktarim) {
                    if a.yon == Yon::Gelen && matches!(sonuc, AktarimSonucu::Tamam) {
                        crate::bildirim::goster(crate::bildirim::Tur::AktarimBitti, &a.karsi_ad, "Dosyalar geldi");
                    }
                    a.durum = Durum::Bitti(sonuc.clone());
                    a.bitis = Some(Instant::now());
                    a.ornekler.clear();
                    // Gelen aktarım koptuysa ve gönderen yeniden bağlanırsa aynı satır sürer: geçmişe yazma.
                    let kalici = !(a.yon == Yon::Gelen && matches!(sonuc, AktarimSonucu::Hata(_)));
                    if kalici {
                        let kayit = gecmis_kaydi(a);
                        self.gecmis.push(kayit);
                        if self.gecmis.len() > GECMIS_SINIRI {
                            let fazla = self.gecmis.len() - GECMIS_SINIRI;
                            self.gecmis.drain(..fazla);
                        }
                        self.gecmisi_kaydet();
                    }
                }
                self.kuyrugu_yurut();
            }
            _ => return,
        }
        self.zamanlayici_gerekirse_kur();
        self.ciz(p);
    }

    fn zamanlayici_gerekirse_kur(&mut self) {
        let gerek = !self.teklifler.is_empty()
            || self.aktarimlar.iter().any(|a| matches!(a.durum, Durum::Suruyor | Durum::Duraklatildi));
        if !gerek {
            self.zamanlayici = None;
            return;
        }
        if self.zamanlayici.is_some() {
            return;
        }
        let zayif = self.kendisi.clone();
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_millis(500), move || {
            let Some(c) = zayif.upgrade() else { return };
            let Ok(mut c) = c.try_borrow_mut() else { return };
            c.tik();
        });
        self.zamanlayici = Some(t);
    }

    /// Yarım saniyede bir: grafik, kalan süre, süresi dolan teklifler.
    fn tik(&mut self) {
        let simdi = Instant::now();
        for a in &mut self.aktarimlar {
            if matches!(a.durum, Durum::Suruyor | Durum::Duraklatildi) {
                let gecen = simdi.duration_since(a.grafik_son.0);
                if gecen >= Duration::from_secs(1) {
                    let hiz = (a.aktarilan.saturating_sub(a.grafik_son.1)) as f64 / gecen.as_secs_f64();
                    a.grafik.push_back(hiz as u64);
                    while a.grafik.len() > GRAFIK {
                        a.grafik.pop_front();
                    }
                    a.grafik_son = (simdi, a.aktarilan);
                    // Veri gelmiyorsa hız sıfıra insin.
                    if hiz == 0.0 {
                        a.ornekler.clear();
                    }
                }
            }
        }
        // Süresi dolan teklifi ağ katmanı zaten reddeder; burada sadece pencereyi kapatırız.
        while self.teklifler.front().is_some_and(|t| simdi >= t.bitis) {
            self.teklifler.pop_front();
        }
        if let Some(p) = self.pencere.upgrade() {
            self.ciz(&p);
        }
        self.zamanlayici_gerekirse_kur();
    }

    /// Aynı anda en fazla kaç giden aktarım olsun (Ayarlar'dan; hemen geçerli).
    pub fn sinir_ayarla(&mut self, sinir: usize) {
        self.sinir = sinir.max(1);
        self.kuyrugu_yurut();
        self.zamanlayici_gerekirse_kur();
    }

    /// Ağ paneli için: süren aktarım sayısı ve anlık toplam hız (bayt/sn).
    pub fn ozet(&self) -> (usize, f64) {
        let suren: Vec<&Aktarim> = self.aktarimlar.iter().filter(|a| matches!(a.durum, Durum::Suruyor | Durum::Duraklatildi)).collect();
        (suren.len(), suren.iter().map(|a| a.hiz()).sum())
    }

    // ------------------------------------------------------------------ teklif

    /// Teklif penceresi açık mı (tuşlar önce ona gider).
    pub fn teklif_acik(&self) -> bool {
        !self.teklifler.is_empty()
    }

    pub fn teklif_tus(&mut self, p: &AnaPencere, metin: &str) {
        let Some(t) = self.teklifler.front_mut() else { return };
        match tus_cevir(metin) {
            Some(Tus::Sol) | Some(Tus::Sag) => t.secim = 1 - t.secim,
            Some(Tus::Onay) => {
                let kabul = t.secim == 0;
                self.teklif_yanitla(kabul);
            }
            Some(Tus::Geri) => self.teklif_yanitla(false),
            _ => {}
        }
        self.ciz(p);
    }

    pub fn teklif_tikla(&mut self, p: &AnaPencere, i: usize) {
        self.teklif_yanitla(i == 0);
        self.ciz(p);
    }

    fn teklif_yanitla(&mut self, kabul: bool) {
        if let Some(t) = self.teklifler.pop_front() {
            self.dugum.aktarim_yanitla(t.net, kabul);
        }
    }

    // ------------------------------------------------------------------ tuşlar

    pub fn tus(&mut self, p: &AnaPencere, metin: &str) -> bool {
        let devam = self.tus_isle(p, metin);
        self.ciz(p);
        devam
    }

    /// `false`: bölümden çıkılsın (menüye dön).
    fn tus_isle(&mut self, p: &AnaPencere, metin: &str) -> bool {
        let Some(t) = tus_cevir(metin) else { return true };
        match &mut self.katman {
            Katman::Yok => {}
            Katman::Yeni => {
                match t {
                    Tus::Yukari => self.yeni_kaydir(-1),
                    Tus::Asagi => self.yeni_kaydir(1),
                    Tus::Onay => self.yeni_sec(p),
                    Tus::Geri => self.katman = Katman::Yok,
                    _ => {}
                }
                return true;
            }
            Katman::Onay { no, secim } => {
                match t {
                    Tus::Sol | Tus::Sag => *secim = 1 - *secim,
                    Tus::Onay => {
                        let (no, secim) = (*no, *secim);
                        self.onayla(no, secim);
                    }
                    Tus::Geri => self.katman = Katman::Yok,
                    _ => {}
                }
                return true;
            }
            Katman::Bilgi { .. } => {
                if matches!(t, Tus::Onay | Tus::Geri) {
                    self.katman = Katman::Yok;
                }
                return true;
            }
        }
        if self.odak == 0 {
            match t {
                Tus::Yukari => self.kaydir(-1),
                Tus::Asagi => self.kaydir(1),
                Tus::Geri => return false,
                Tus::Sag | Tus::Onay => match self.satirlar.get(self.secim) {
                    Some(Satir::YeniGonderim) => self.yeni_ac(),
                    _ if !self.eylemler.is_empty() => {
                        self.odak = 1;
                        self.eylem = 0;
                    }
                    _ => {}
                },
                Tus::Sol => {}
            }
            return true;
        }
        match t {
            Tus::Yukari => self.eylem = self.eylem.saturating_sub(1),
            Tus::Asagi => self.eylem = (self.eylem + 1).min(self.eylemler.len().saturating_sub(1)),
            Tus::Sol | Tus::Geri => self.odak = 0,
            Tus::Onay => {
                if let Some(e) = self.eylemler.get(self.eylem).copied() {
                    self.eylemi_yap(e);
                }
            }
            Tus::Sag => {}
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
            if secilebilir(&self.satirlar[i as usize]) {
                self.secim = i as usize;
                self.eylem = 0;
                return;
            }
        }
    }

    fn secili_aktarim(&self) -> Option<&Aktarim> {
        match self.satirlar.get(self.secim) {
            Some(Satir::Aktarim(no)) => self.aktarimlar.iter().find(|a| a.no == *no),
            _ => None,
        }
    }

    fn eylemi_yap(&mut self, e: Eylem) {
        let secili_no = match self.satirlar.get(self.secim) {
            Some(Satir::Aktarim(no)) => Some(*no),
            _ => None,
        };
        match e {
            Eylem::Duraklat | Eylem::Devam => {
                let duraklat = e == Eylem::Duraklat;
                if let Some(a) = secili_no.and_then(|no| self.aktarimlar.iter_mut().find(|a| a.no == no)) {
                    if let Some(net) = a.net {
                        self.dugum.aktarim_duraklat(net, duraklat);
                        a.durum = if duraklat { Durum::Duraklatildi } else { Durum::Suruyor };
                    }
                }
            }
            Eylem::Iptal => {
                if let Some(no) = secili_no {
                    self.katman = Katman::Onay { no, secim: 0 };
                }
            }
            Eylem::YenidenGonder => {
                let (karsi, kaynaklar) = match self.satirlar.get(self.secim) {
                    Some(Satir::Aktarim(_)) => match self.secili_aktarim() {
                        Some(a) => (
                            a.karsi,
                            a.kaynaklar
                                .iter()
                                .zip(&a.sonuclar)
                                .filter(|(_, s)| !matches!(s, Some(DosyaSonucu::Tamam { .. })))
                                .map(|(k, _)| k.clone())
                                .collect::<Vec<_>>(),
                        ),
                        None => return,
                    },
                    Some(Satir::Gecmis(i)) => {
                        let Some(k) = self.gecmis.get(*i) else { return };
                        let Ok(karsi) = k.karsi_id.parse::<EndpointId>() else { return };
                        let kaynaklar = k
                            .dosyalar
                            .iter()
                            .filter(|d| d.sonuc != "tamam")
                            .filter_map(|d| {
                                let yol = PathBuf::from(d.kaynak.as_ref()?);
                                let boyut = std::fs::metadata(&yol).ok()?.len();
                                Some(Kaynak { yol, ad: d.ad.clone(), boyut })
                            })
                            .collect();
                        (karsi, kaynaklar)
                    }
                    _ => return,
                };
                if kaynaklar.is_empty() {
                    self.katman = Katman::Bilgi {
                        baslik: "GÖNDERİLECEK DOSYA YOK".into(),
                        yazi: "Başarısız dosyaların hiçbiri artık diskte bulunamadı.".into(),
                    };
                    return;
                }
                let sayi = kaynaklar.len();
                self.kuyruga_ekle(karsi, kaynaklar);
                self.kuyrugu_yurut();
                self.zamanlayici_gerekirse_kur();
                self.katman = Katman::Bilgi {
                    baslik: "KUYRUĞA EKLENDİ".into(),
                    yazi: format!("{sayi} dosya yeniden gönderiliyor. İlerlemeyi Dosya gönder bölümünde görebilirsin."),
                };
            }
            Eylem::KlasoruAc => {
                let yol = match self.satirlar.get(self.secim) {
                    Some(Satir::Aktarim(_)) => self.secili_aktarim().and_then(|a| {
                        a.sonuclar.iter().flatten().find_map(|s| match s {
                            DosyaSonucu::Tamam { yol: Some(y) } => Some(y.clone()),
                            _ => None,
                        })
                    }),
                    Some(Satir::Gecmis(i)) => self
                        .gecmis
                        .get(*i)
                        .and_then(|k| k.dosyalar.iter().find_map(|d| d.yol.as_ref().map(PathBuf::from))),
                    _ => None,
                };
                let klasor = yol.and_then(|y| y.parent().map(Path::to_path_buf));
                match klasor {
                    Some(k) if k.exists() => {
                        if let Err(e) = opener::open(&k) {
                            self.katman = Katman::Bilgi { baslik: "KLASÖR AÇILAMADI".into(), yazi: e.to_string() };
                        }
                    }
                    _ => {
                        self.katman = Katman::Bilgi {
                            baslik: "KLASÖR BULUNAMADI".into(),
                            yazi: "Dosyalar taşınmış ya da silinmiş olabilir.".into(),
                        }
                    }
                }
            }
            Eylem::BitenleriTemizle => {
                self.aktarimlar.retain(|a| !matches!(a.durum, Durum::Bitti(_)));
                self.odak = 0;
            }
        }
    }

    fn onayla(&mut self, no: u64, secim: usize) {
        self.katman = Katman::Yok;
        if secim != 1 {
            return;
        }
        if let Some(a) = self.aktarimlar.iter_mut().find(|a| a.no == no) {
            match a.net {
                Some(net) => self.dugum.aktarim_iptal(net),
                None => {
                    a.durum = Durum::Bitti(AktarimSonucu::Iptal);
                    a.bitis = Some(Instant::now());
                }
            }
        }
        self.odak = 0;
    }

    // ------------------------------------------------------------------ yeni gönderim

    fn yeni_ac(&mut self) {
        self.alicilar = (self.alicilari_al)();
        self.secili_alicilar.retain(|id| self.alicilar.iter().any(|(a, ..)| a == id));
        self.katman = Katman::Yeni;
        self.yeni_secim = 0;
    }

    /// Dosya ya da klasör ekler (dosya seçme penceresinden ya da test aracından).
    pub fn ekle(&mut self, p: &AnaPencere, yollar: Vec<PathBuf>) {
        let (kaynaklar, hatalar) = tirtil_net::topla(&yollar);
        self.okunamayan += hatalar.len();
        for k in kaynaklar {
            if !self.secilenler.iter().any(|s| s.yol == k.yol) {
                self.secilenler.push(k);
            }
        }
        self.ciz(p);
    }

    fn yeni_kur(&mut self) {
        let mut s = vec![YeniSatirTuru::DosyaEkle, YeniSatirTuru::KlasorEkle];
        let toplam: u64 = self.secilenler.iter().map(|k| k.boyut).sum();
        s.push(YeniSatirTuru::Baslik(format!(
            "SEÇİLENLER · {} DOSYA · {}",
            self.secilenler.len(),
            boyut_yaz(toplam)
        )));
        if self.secilenler.is_empty() {
            s.push(YeniSatirTuru::Bilgi("Henüz dosya seçilmedi".into()));
        }
        s.extend((0..self.secilenler.len()).map(YeniSatirTuru::Dosya));
        if self.okunamayan > 0 {
            s.push(YeniSatirTuru::Bilgi(format!("{} öğe okunamadığı için eklenmedi", self.okunamayan)));
        }
        s.push(YeniSatirTuru::Baslik("KİME".into()));
        if self.alicilar.is_empty() {
            s.push(YeniSatirTuru::Bilgi("Önce Arkadaşlar ve cihazlar'dan biriyle eşleş".into()));
        }
        s.extend(self.alicilar.iter().map(|(id, ..)| YeniSatirTuru::Kisi(*id)));
        s.push(YeniSatirTuru::Gonder);
        self.yeni_satirlar = s;
        self.yeni_secim = self.yeni_secim.min(self.yeni_satirlar.len() - 1);
        if !yeni_secilebilir(&self.yeni_satirlar[self.yeni_secim]) {
            self.yeni_kaydir(1);
        }
    }

    fn yeni_kaydir(&mut self, yon: i32) {
        let mut i = self.yeni_secim as i32;
        loop {
            i += yon;
            if i < 0 || i >= self.yeni_satirlar.len() as i32 {
                return;
            }
            if yeni_secilebilir(&self.yeni_satirlar[i as usize]) {
                self.yeni_secim = i as usize;
                return;
            }
        }
    }

    fn yeni_sec(&mut self, p: &AnaPencere) {
        match self.yeni_satirlar.get(self.yeni_secim).cloned() {
            Some(YeniSatirTuru::DosyaEkle) => {
                if let Some(d) = rfd::FileDialog::new().set_title("Gönderilecek dosyalar").pick_files() {
                    self.ekle(p, d);
                }
            }
            Some(YeniSatirTuru::KlasorEkle) => {
                if let Some(d) = rfd::FileDialog::new().set_title("Gönderilecek klasörler").pick_folders() {
                    self.ekle(p, d);
                }
            }
            Some(YeniSatirTuru::Dosya(i)) => {
                if i < self.secilenler.len() {
                    self.secilenler.remove(i);
                }
            }
            Some(YeniSatirTuru::Kisi(id)) => {
                if let Some(i) = self.secili_alicilar.iter().position(|a| *a == id) {
                    self.secili_alicilar.remove(i);
                } else {
                    self.secili_alicilar.push(id);
                }
            }
            Some(YeniSatirTuru::Gonder) => {
                if self.secilenler.is_empty() || self.secili_alicilar.is_empty() {
                    return;
                }
                let kaynaklar = std::mem::take(&mut self.secilenler);
                for id in std::mem::take(&mut self.secili_alicilar) {
                    self.kuyruga_ekle(id, kaynaklar.clone());
                }
                self.okunamayan = 0;
                self.kuyrugu_yurut();
                self.zamanlayici_gerekirse_kur();
                self.katman = Katman::Yok;
                self.listeyi_kur();
                // En son eklenen aktarımı seç.
                if let Some(i) = self.satirlar.iter().rposition(|s| matches!(s, Satir::Aktarim(_))) {
                    self.secim = i;
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ fare

    pub fn satir_tikla(&mut self, p: &AnaPencere, i: usize) {
        if matches!(self.katman, Katman::Yok) {
            if let Some(s) = self.satirlar.get(i) {
                if secilebilir(s) {
                    let yeni = *s == Satir::YeniGonderim;
                    self.secim = i;
                    self.odak = 0;
                    if yeni {
                        self.yeni_ac();
                    }
                }
            }
        }
        self.ciz(p);
    }

    pub fn eylem_tikla(&mut self, p: &AnaPencere, i: usize) {
        if matches!(self.katman, Katman::Yok) {
            self.eylemleri_kur();
            if let Some(e) = self.eylemler.get(i).copied() {
                self.odak = 1;
                self.eylem = i;
                self.eylemi_yap(e);
            }
        }
        self.ciz(p);
    }

    pub fn yeni_tikla(&mut self, p: &AnaPencere, i: usize) {
        if matches!(self.katman, Katman::Yeni) && self.yeni_satirlar.get(i).is_some_and(yeni_secilebilir) {
            self.yeni_secim = i;
            self.yeni_sec(p);
        }
        self.ciz(p);
    }

    pub fn secenek_tikla(&mut self, p: &AnaPencere, i: usize) {
        match &self.katman {
            Katman::Onay { no, .. } => {
                let no = *no;
                self.onayla(no, i);
            }
            Katman::Bilgi { .. } => self.katman = Katman::Yok,
            _ => {}
        }
        self.ciz(p);
    }

    // ------------------------------------------------------------------ çizim

    fn listeyi_kur(&mut self) {
        let eski = self.satirlar.get(self.secim).cloned();
        let mut s = Vec::new();
        if self.gecmis_modu {
            s.push(Satir::Baslik("SON AKTARIMLAR"));
            if self.gecmis.is_empty() {
                s.push(Satir::Bilgi("Henüz aktarım yok"));
            }
            s.extend((0..self.gecmis.len()).rev().map(Satir::Gecmis));
        } else {
            s.push(Satir::YeniGonderim);
            let suren: Vec<u64> =
                self.aktarimlar.iter().filter(|a| !matches!(a.durum, Durum::Bitti(_))).map(|a| a.no).collect();
            let biten: Vec<u64> =
                self.aktarimlar.iter().rev().filter(|a| matches!(a.durum, Durum::Bitti(_))).map(|a| a.no).collect();
            s.push(Satir::Baslik("SÜREN"));
            if suren.is_empty() {
                s.push(Satir::Bilgi("Şu an aktarım yok"));
            }
            s.extend(suren.into_iter().map(Satir::Aktarim));
            if !biten.is_empty() {
                s.push(Satir::Baslik("BİTEN · BU OTURUM"));
                s.extend(biten.into_iter().map(Satir::Aktarim));
            }
        }
        self.satirlar = s;
        match eski.and_then(|e| self.satirlar.iter().position(|x| *x == e)) {
            Some(i) => self.secim = i,
            None => {
                self.secim = self.secim.min(self.satirlar.len() - 1);
                if !secilebilir(&self.satirlar[self.secim]) {
                    self.kaydir(-1);
                    if !secilebilir(&self.satirlar[self.secim]) {
                        self.kaydir(1);
                    }
                }
            }
        }
    }

    fn eylemleri_kur(&mut self) {
        let mut v = Vec::new();
        match self.satirlar.get(self.secim) {
            Some(Satir::Aktarim(_)) => {
                if let Some(a) = self.secili_aktarim() {
                    match &a.durum {
                        Durum::Suruyor => v.extend([Eylem::Duraklat, Eylem::Iptal]),
                        Durum::Duraklatildi => v.extend([Eylem::Devam, Eylem::Iptal]),
                        Durum::Bekliyor => v.push(Eylem::Iptal),
                        Durum::Bitti(_) => {
                            let basarisiz = a.sonuclar.iter().any(|s| !matches!(s, Some(DosyaSonucu::Tamam { .. })));
                            if a.yon == Yon::Giden && basarisiz {
                                v.push(Eylem::YenidenGonder);
                            }
                            if a.sonuclar.iter().flatten().any(|s| matches!(s, DosyaSonucu::Tamam { yol: Some(_) })) {
                                v.push(Eylem::KlasoruAc);
                            }
                            v.push(Eylem::BitenleriTemizle);
                        }
                    }
                }
            }
            Some(Satir::Gecmis(i)) => {
                if let Some(k) = self.gecmis.get(*i) {
                    if k.yon == "giden" && k.dosyalar.iter().any(|d| d.sonuc != "tamam" && d.kaynak.is_some()) {
                        v.push(Eylem::YenidenGonder);
                    }
                    if k.dosyalar.iter().any(|d| d.yol.is_some()) {
                        v.push(Eylem::KlasoruAc);
                    }
                }
            }
            _ => {}
        }
        self.eylemler = v;
        if self.eylemler.is_empty() {
            self.odak = 0;
        }
        self.eylem = self.eylem.min(self.eylemler.len().saturating_sub(1));
    }

    pub fn ciz(&mut self, p: &AnaPencere) {
        self.teklifi_ciz(p);
        // Bölüm kapalıyken liste çizimine gerek yok (teklif penceresi her yerde görünür).
        let bolum = p.get_bolum();
        if p.get_ekran() != 2 || (bolum != "dosya-gonder" && bolum != "aktarim-gecmisi") {
            return;
        }
        self.listeyi_kur();
        self.eylemleri_kur();
        let v = p.global::<AktarimVeri>();

        let satirlar: Vec<AktarimSatiri> = self.satirlar.iter().map(|s| self.satir_ciz(s)).collect();
        v.set_satirlar(ModelRc::new(VecModel::from(satirlar)));
        v.set_secim(self.secim as i32);
        v.set_odak(self.odak as i32);

        let (baslik, bilgi, dosyalar, grafik, grafik_yazi) = self.ayrinti();
        v.set_detay_baslik(baslik.into());
        v.set_detay_bilgi(bilgi.into());
        v.set_dosyalar(ModelRc::new(VecModel::from(dosyalar)));
        v.set_grafik(ModelRc::new(VecModel::from(grafik)));
        v.set_grafik_yazi(grafik_yazi.into());
        let etiketler: Vec<SharedString> = self
            .eylemler
            .iter()
            .map(|e| {
                match e {
                    Eylem::Duraklat => "Duraklat",
                    Eylem::Devam => "Devam et",
                    Eylem::Iptal => "İptal et",
                    Eylem::YenidenGonder => "Başarısızları yeniden gönder",
                    Eylem::KlasoruAc => "Klasörü aç",
                    Eylem::BitenleriTemizle => "Bitenleri listeden kaldır (geçmişte kalır)",
                }
                .into()
            })
            .collect();
        v.set_tehlikeli_eylem(self.eylemler.iter().position(|e| *e == Eylem::Iptal).map_or(-1, |i| i as i32));
        v.set_eylemler(ModelRc::new(VecModel::from(etiketler)));
        v.set_eylem_secim(self.eylem as i32);

        match &self.katman {
            Katman::Yok => v.set_katman(0),
            Katman::Yeni => {
                self.yeni_kur();
                v.set_katman(1);
                v.set_katman_baslik("YENİ GÖNDERİM".into());
                let ipucu = if self.secilenler.is_empty() {
                    "Dosya ya da klasör ekle, sonra kime gideceğini seç."
                } else if self.secili_alicilar.is_empty() {
                    "Şimdi kime gideceğini seç (birden fazla seçebilirsin)."
                } else {
                    "Hazır: en alttaki Gönder'e bas."
                };
                v.set_katman_yazi(ipucu.into());
                let satirlar: Vec<YeniSatir> = self.yeni_satirlar.iter().map(|s| self.yeni_satir_ciz(s)).collect();
                v.set_yeni_satirlar(ModelRc::new(VecModel::from(satirlar)));
                v.set_yeni_secim(self.yeni_secim as i32);
            }
            Katman::Onay { no, secim } => {
                v.set_katman(5);
                v.set_katman_baslik("AKTARIMI İPTAL ET".into());
                let a = self.aktarimlar.iter().find(|a| a.no == *no);
                let yazi = match a {
                    Some(a) if a.yon == Yon::Gelen => {
                        format!("“{}” cihazından gelen aktarım durdurulsun mu? Yarım kalan dosyalar silinir; bitmiş dosyalar kalır.", a.karsi_ad)
                    }
                    Some(a) => format!("“{}” cihazına giden aktarım durdurulsun mu? Karşıda yarım kalan dosyalar silinir.", a.karsi_ad),
                    None => String::new(),
                };
                v.set_katman_yazi(yazi.into());
                v.set_secenek(*secim as i32);
            }
            Katman::Bilgi { baslik, yazi } => {
                v.set_katman(6);
                v.set_katman_baslik(baslik.as_str().into());
                v.set_katman_yazi(yazi.as_str().into());
            }
        }
    }

    fn teklifi_ciz(&self, p: &AnaPencere) {
        let v = p.global::<TeklifVeri>();
        let Some(t) = self.teklifler.front() else {
            v.set_gorunur(false);
            return;
        };
        v.set_gorunur(true);
        let toplam: u64 = t.dosyalar.iter().map(|d| d.boyut).sum();
        v.set_baslik(format!("“{}” sana {} dosya göndermek istiyor", t.kimden, t.dosyalar.len()).into());
        let mut yazi: Vec<String> = t.dosyalar.iter().take(6).map(|d| format!("• {}  ({})", d.ad, boyut_yaz(d.boyut))).collect();
        if t.dosyalar.len() > 6 {
            yazi.push(format!("… ve {} dosya daha", t.dosyalar.len() - 6));
        }
        yazi.push(format!("\nToplam {}", boyut_yaz(toplam)));
        v.set_yazi(yazi.join("\n").into());
        let kalan = t.bitis.saturating_duration_since(Instant::now()).as_secs();
        let diger = if self.teklifler.len() > 1 { format!(" · sırada {} teklif daha", self.teklifler.len() - 1) } else { String::new() };
        v.set_sure(format!("◀ ▶ seç, Enter onayla · yanıt vermezsen {} sonra reddedilir{diger}", sure_yaz(kalan)).into());
        v.set_secenek(t.secim as i32);
    }

    fn satir_ciz(&self, s: &Satir) -> AktarimSatiri {
        let bos = |tur: i32, b: &str| AktarimSatiri {
            tur,
            baslik: b.into(),
            alt: "".into(),
            sag: "".into(),
            ilerleme: -1.0,
            durum: 0,
        };
        match s {
            Satir::Baslik(b) => bos(0, b),
            Satir::Bilgi(b) => bos(4, b),
            Satir::YeniGonderim => bos(1, "+  Yeni gönderim"),
            Satir::Aktarim(no) => {
                let Some(a) = self.aktarimlar.iter().find(|a| a.no == *no) else { return bos(4, "") };
                let oran = if a.toplam == 0 { 1.0 } else { a.aktarilan as f32 / a.toplam as f32 };
                let (alt, sag, durum) = match &a.durum {
                    Durum::Bekliyor => ("Sırada bekliyor".to_string(), String::new(), 4),
                    Durum::Duraklatildi => (format!("Duraklatıldı · {}", boyut_yaz(a.aktarilan)), format!("%{:.0}", oran * 100.0), 1),
                    Durum::Suruyor if a.veri_baslangic.is_none() => ("Onay bekleniyor…".to_string(), String::new(), 4),
                    Durum::Suruyor => {
                        let hiz = a.hiz();
                        let kalan = if hiz > 1.0 { sure_yaz(((a.toplam - a.aktarilan.min(a.toplam)) as f64 / hiz) as u64) } else { "…".into() };
                        (format!("{}/sn · kalan {kalan}", boyut_yaz(hiz as u64)), format!("%{:.0}", oran * 100.0), 0)
                    }
                    Durum::Bitti(s) => {
                        let (tamam, atlandi, hatali) = a.sayim();
                        let (yazi, d) = sonuc_yazisi(s, tamam, atlandi + hatali, a.dosyalar.len());
                        (yazi, boyut_yaz(a.toplam), d)
                    }
                };
                AktarimSatiri {
                    tur: 2,
                    baslik: format!("{} {} · {} dosya", a.ok(), a.karsi_ad, a.dosyalar.len()).into(),
                    alt: alt.into(),
                    sag: sag.into(),
                    ilerleme: if matches!(a.durum, Durum::Bitti(_)) { -1.0 } else { oran },
                    durum,
                }
            }
            Satir::Gecmis(i) => {
                let Some(k) = self.gecmis.get(*i) else { return bos(4, "") };
                let durum = match k.sonuc.as_str() {
                    "tamam" => 2,
                    "kısmen" => 5,
                    _ => 3,
                };
                AktarimSatiri {
                    tur: 2,
                    baslik: format!("{} {} · {} dosya", if k.yon == "giden" { "→" } else { "←" }, k.karsi_ad, k.dosya_sayisi)
                        .into(),
                    alt: format!("{} · {}", once(k.zaman_ms), sonuc_adi(&k.sonuc)).into(),
                    sag: boyut_yaz(k.toplam).into(),
                    ilerleme: -1.0,
                    durum,
                }
            }
        }
    }

    #[allow(clippy::type_complexity)]
    fn ayrinti(&self) -> (String, String, Vec<DosyaSatiri>, Vec<f32>, String) {
        match self.satirlar.get(self.secim) {
            Some(Satir::YeniGonderim) => (
                "Yeni gönderim".into(),
                "Dosya ya da klasör seç, kime gideceğini işaretle, gönder.\n\n\
                 Birden çok kişi seçersen her birine ayrı aktarım açılır. Klasörler alt klasörleriyle birlikte gider.\n\
                 Her dosya varınca BLAKE3 ile doğrulanır; okunamayan dosya atlanır, aktarım sürer.\n\
                 Bağlantı koparsa kaldığı yerden devam eder."
                    .into(),
                Vec::new(),
                Vec::new(),
                String::new(),
            ),
            Some(Satir::Aktarim(no)) => {
                let Some(a) = self.aktarimlar.iter().find(|a| a.no == *no) else { return Default::default() };
                let yon = if a.yon == Yon::Giden { "Giden" } else { "Gelen" };
                let oran = if a.toplam == 0 { 100.0 } else { a.aktarilan as f64 * 100.0 / a.toplam as f64 };
                let mut bilgi = vec![format!("{yon} · {} / {} · %{oran:.0}", boyut_yaz(a.aktarilan), boyut_yaz(a.toplam))];
                match &a.durum {
                    Durum::Suruyor if a.veri_baslangic.is_none() => {
                        bilgi.push("Bağlanılıyor ya da karşı tarafın onayı bekleniyor…".into());
                    }
                    Durum::Suruyor => {
                        let hiz = a.hiz();
                        let kalan = if hiz > 1.0 { sure_yaz(((a.toplam - a.aktarilan.min(a.toplam)) as f64 / hiz) as u64) } else { "hesaplanıyor".into() };
                        bilgi.push(format!("Hız {}/sn · kalan {kalan}", boyut_yaz(hiz as u64)));
                        if let Some(d) = a.dosyalar.get(a.su_an as usize) {
                            bilgi.push(format!("Şu an: {}", d.ad));
                        }
                    }
                    Durum::Duraklatildi => bilgi.push("Duraklatıldı".into()),
                    Durum::Bekliyor => bilgi.push("Sırada: önündeki aktarım bitince başlar".into()),
                    Durum::Bitti(s) => {
                        let sure = a.bitis.map(|b| b.duration_since(a.veri_baslangic.unwrap_or(a.baslangic))).unwrap_or_default();
                        let ort = if sure.as_secs_f64() > 0.0 { a.aktarilan as f64 / sure.as_secs_f64() } else { 0.0 };
                        let (tamam, atlandi, hatali) = a.sayim();
                        bilgi.push(format!("{} · {} · ort. {}/sn", sonuc_metni(s), sure_yaz(sure.as_secs()), boyut_yaz(ort as u64)));
                        bilgi.push(format!("{tamam} tamam · {atlandi} atlandı · {hatali} hatalı"));
                    }
                }
                let dosyalar = a
                    .dosyalar
                    .iter()
                    .zip(&a.sonuclar)
                    .enumerate()
                    .take(EKRAN_DOSYA_SINIRI)
                    .map(|(i, (d, s))| {
                        let (alt, durum) = match s {
                            Some(DosyaSonucu::Tamam { .. }) => (boyut_yaz(d.boyut), 2),
                            Some(DosyaSonucu::Atlandi(e)) => (format!("atlandı: {e}"), 4),
                            Some(DosyaSonucu::Hatali(e)) => (format!("hatalı: {e}"), 3),
                            None if i as u32 == a.su_an && matches!(a.durum, Durum::Suruyor) => (boyut_yaz(d.boyut), 1),
                            None => (boyut_yaz(d.boyut), 0),
                        };
                        DosyaSatiri { ad: d.ad.as_str().into(), alt: alt.into(), durum }
                    })
                    .collect();
                let tepe = a.grafik.iter().copied().max().unwrap_or(0).max(1);
                let grafik: Vec<f32> = a.grafik.iter().map(|g| *g as f32 / tepe as f32).collect();
                let grafik_yazi = if grafik.is_empty() {
                    String::new()
                } else if tepe <= 1 {
                    "Henüz veri akmadı".into()
                } else {
                    format!("Son {} sn · en yüksek {}/sn", grafik.len(), boyut_yaz(tepe))
                };
                (format!("{} {}", a.ok(), a.karsi_ad), bilgi.join("\n"), dosyalar, grafik, grafik_yazi)
            }
            Some(Satir::Gecmis(i)) => {
                let Some(k) = self.gecmis.get(*i) else { return Default::default() };
                let ort = (k.aktarilan * 1000).checked_div(k.sure_ms).unwrap_or(0);
                let mut bilgi = vec![
                    format!("{} · {}", if k.yon == "giden" { "Giden" } else { "Gelen" }, once(k.zaman_ms)),
                    format!(
                        "{} · {} / {} · {} · ort. {}/sn",
                        sonuc_adi(&k.sonuc),
                        boyut_yaz(k.aktarilan),
                        boyut_yaz(k.toplam),
                        sure_yaz(k.sure_ms / 1000),
                        boyut_yaz(ort)
                    ),
                ];
                if !k.aciklama.is_empty() {
                    bilgi.push(k.aciklama.clone());
                }
                if k.dosya_sayisi > k.dosyalar.len() {
                    bilgi.push(format!("(ilk {} dosyanın ayrıntısı tutuldu)", k.dosyalar.len()));
                }
                let dosyalar = k
                    .dosyalar
                    .iter()
                    .take(EKRAN_DOSYA_SINIRI)
                    .map(|d| {
                        let durum = if d.sonuc == "tamam" {
                            2
                        } else if d.sonuc.starts_with("atlandı") {
                            4
                        } else {
                            3
                        };
                        let alt = if d.sonuc == "tamam" { boyut_yaz(d.boyut) } else { d.sonuc.clone() };
                        DosyaSatiri { ad: d.ad.as_str().into(), alt: alt.into(), durum }
                    })
                    .collect();
                (
                    format!("{} {}", if k.yon == "giden" { "→" } else { "←" }, k.karsi_ad),
                    bilgi.join("\n"),
                    dosyalar,
                    Vec::new(),
                    String::new(),
                )
            }
            _ => Default::default(),
        }
    }

    fn yeni_satir_ciz(&self, s: &YeniSatirTuru) -> YeniSatir {
        let y = |tur: i32, metin: String, alt: String, secili: bool| YeniSatir {
            tur,
            metin: metin.into(),
            alt: alt.into(),
            secili,
        };
        match s {
            YeniSatirTuru::Baslik(b) => y(0, b.clone(), String::new(), false),
            YeniSatirTuru::Bilgi(b) => y(5, b.clone(), String::new(), false),
            YeniSatirTuru::DosyaEkle => y(1, "+ Dosya ekle…".into(), String::new(), false),
            YeniSatirTuru::KlasorEkle => y(1, "+ Klasör ekle…".into(), String::new(), false),
            YeniSatirTuru::Dosya(i) => {
                let k = &self.secilenler[*i];
                let secili = self.yeni_satirlar.get(self.yeni_secim) == Some(s);
                let alt = if secili { "Enter: listeden çıkar".to_string() } else { boyut_yaz(k.boyut) };
                y(2, k.ad.clone(), alt, false)
            }
            YeniSatirTuru::Kisi(id) => {
                let (ad, cevrimici) = self
                    .alicilar
                    .iter()
                    .find(|(a, ..)| a == id)
                    .map(|(_, ad, c)| (ad.clone(), *c))
                    .unwrap_or_default();
                let alt = if cevrimici { "çevrimiçi" } else { "çevrimdışı · bağlanınca denenir" };
                y(3, ad, alt.into(), self.secili_alicilar.contains(id))
            }
            YeniSatirTuru::Gonder => {
                let hazir = !self.secilenler.is_empty() && !self.secili_alicilar.is_empty();
                let metin = if hazir {
                    format!("GÖNDER → {} kişi", self.secili_alicilar.len())
                } else {
                    "GÖNDER (önce dosya ve kişi seç)".into()
                };
                y(4, metin, String::new(), false)
            }
        }
    }
}

fn secilebilir(s: &Satir) -> bool {
    !matches!(s, Satir::Baslik(_) | Satir::Bilgi(_))
}

fn yeni_secilebilir(s: &YeniSatirTuru) -> bool {
    !matches!(s, YeniSatirTuru::Baslik(_) | YeniSatirTuru::Bilgi(_))
}

fn sonuc_metni(s: &AktarimSonucu) -> String {
    match s {
        AktarimSonucu::Tamam => "Bitti".into(),
        AktarimSonucu::Iptal => "İptal edildi".into(),
        AktarimSonucu::Reddedildi(r) => format!("Reddedildi: {r}"),
        AktarimSonucu::Hata(e) => format!("Hata: {e}"),
    }
}

/// Liste satırındaki kısa sonuç yazısı ve renk kodu.
fn sonuc_yazisi(s: &AktarimSonucu, tamam: usize, basarisiz: usize, toplam: usize) -> (String, i32) {
    match s {
        AktarimSonucu::Tamam if basarisiz == 0 => (format!("Bitti · {tamam}/{toplam} doğrulandı"), 2),
        AktarimSonucu::Tamam => (format!("Kısmen · {basarisiz} dosya başarısız"), 5),
        AktarimSonucu::Iptal => ("İptal edildi".into(), 3),
        AktarimSonucu::Reddedildi(_) => ("Reddedildi".into(), 3),
        AktarimSonucu::Hata(_) => ("Hata · ayrıntı için seç".into(), 3),
    }
}

fn sonuc_adi(s: &str) -> &str {
    match s {
        "tamam" => "Bitti",
        "kısmen" => "Kısmen",
        "iptal" => "İptal edildi",
        "reddedildi" => "Reddedildi",
        _ => "Hata",
    }
}

fn gecmis_kaydi(a: &Aktarim) -> GecmisKaydi {
    let (_, atlandi, hatali) = a.sayim();
    let (sonuc, aciklama) = match a.durum.clone() {
        Durum::Bitti(AktarimSonucu::Tamam) if atlandi + hatali == 0 => ("tamam", String::new()),
        Durum::Bitti(AktarimSonucu::Tamam) => ("kısmen", format!("{} dosya başarısız", atlandi + hatali)),
        Durum::Bitti(AktarimSonucu::Iptal) => ("iptal", String::new()),
        Durum::Bitti(AktarimSonucu::Reddedildi(r)) => ("reddedildi", r),
        Durum::Bitti(AktarimSonucu::Hata(e)) => ("hata", e),
        _ => ("hata", String::new()),
    };
    let dosyalar = a
        .dosyalar
        .iter()
        .zip(&a.sonuclar)
        .enumerate()
        .take(KAYIT_DOSYA_SINIRI)
        .map(|(i, (d, s))| {
            let (sonuc, yol) = match s {
                Some(DosyaSonucu::Tamam { yol }) => ("tamam".to_string(), yol.as_ref().map(|y| y.display().to_string())),
                Some(DosyaSonucu::Atlandi(e)) => (format!("atlandı: {e}"), None),
                Some(DosyaSonucu::Hatali(e)) => (format!("hatalı: {e}"), None),
                None => ("yarım".to_string(), None),
            };
            GecmisDosya {
                ad: d.ad.clone(),
                boyut: d.boyut,
                sonuc,
                yol,
                kaynak: a.kaynaklar.get(i).map(|k| k.yol.display().to_string()),
            }
        })
        .collect();
    GecmisKaydi {
        zaman_ms: a.baslangic_ms,
        yon: if a.yon == Yon::Giden { "giden" } else { "gelen" }.into(),
        karsi_id: a.karsi.to_string(),
        karsi_ad: a.karsi_ad.clone(),
        dosya_sayisi: a.dosyalar.len(),
        toplam: a.toplam,
        aktarilan: a.aktarilan,
        sure_ms: a.bitis.map(|b| b.duration_since(a.veri_baslangic.unwrap_or(a.baslangic)).as_millis() as u64).unwrap_or(0),
        sonuc: sonuc.into(),
        aciklama,
        dosyalar,
    }
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn boyut_ve_sure_yazimi() {
        assert_eq!(boyut_yaz(0), "0 B");
        assert_eq!(boyut_yaz(1023), "1023 B");
        assert_eq!(boyut_yaz(1536), "1,5 KB");
        assert_eq!(boyut_yaz(5 * 1024 * 1024 * 1024), "5,0 GB");
        assert_eq!(sure_yaz(12), "12 sn");
        assert_eq!(sure_yaz(125), "2 dk 5 sn");
        assert_eq!(sure_yaz(3725), "1 sa 2 dk");
    }

    #[test]
    fn gecmis_dosyasi_gidis_donus() {
        let k = GecmisKaydi {
            zaman_ms: 1,
            yon: "giden".into(),
            karsi_id: "abc".into(),
            karsi_ad: "Ahmet".into(),
            dosya_sayisi: 1,
            toplam: 10,
            aktarilan: 10,
            sure_ms: 5,
            sonuc: "tamam".into(),
            aciklama: String::new(),
            dosyalar: vec![GecmisDosya { ad: "a.txt".into(), boyut: 10, sonuc: "tamam".into(), yol: None, kaynak: Some("C:\\a.txt".into()) }],
        };
        let m = toml::to_string_pretty(&GecmisDosyasi { kayitlar: vec![k] }).unwrap();
        let g: GecmisDosyasi = toml::from_str(&m).unwrap();
        assert_eq!(g.kayitlar.len(), 1);
        assert_eq!(g.kayitlar[0].dosyalar[0].kaynak.as_deref(), Some("C:\\a.txt"));
    }
}
