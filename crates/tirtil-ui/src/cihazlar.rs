//! "Arkadaşlar ve cihazlar" bölümü: eşleşmiş kişiler, ev ağında bulunan cihazlar ve eşleştirme.
//!
//! Bütün durum burada (Rust) tutulur; Slint tarafı (`ui/cihazlar.slint`) sadece `CihazVeri`
//! global'ini çizer ve fare tıklamalarını geri bildirir. Kişiler `kisiler.toml` dosyasına yazılır.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tirtil_contacts::{Arkadas, Durum, Rehber, Tur};
use tirtil_net::{Dugum, EndpointId, Olay, Paket, KOD_SURESI};

use crate::kup_menu::Tus;
use crate::kup_sahnesi::tus_cevir;
use crate::{AnaPencere, CihazSatiri, CihazVeri, ListeOgesi};

pub type Paylasimli = Rc<RefCell<Cihazlar>>;

/// Bir tuşun ya da tıklamanın sonucu: bazı işler bölümün dışına taşar.
#[derive(Debug, Clone, PartialEq)]
pub enum Sonuc {
    /// Bölüm içinde halledildi.
    Islendi,
    /// Bölümden çık (B/Esc listedeyken).
    MenuyeDon,
    /// "Mesaj gönder": Sohbetler'i bu kişiyle aç.
    SohbeteGit(String),
}

#[derive(Debug, Clone, PartialEq)]
enum Satir {
    Baslik(&'static str),
    KendiDurum,
    YeniEslesme,
    Kisi(String),
    Yakin(EndpointId),
    Bilgi(&'static str),
}

impl Satir {
    fn secilebilir(&self) -> bool {
        !matches!(self, Satir::Baslik(_) | Satir::Bilgi(_))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Eylem {
    MesajGonder,
    TakmaAd,
    Tur,
    Engelle,
    Kaldir,
    KoduGoster,
    KoduGir,
    /// "Yeni cihaz eşleştir"den: ev ağındaki eşleşmemiş bir cihazı seçip onun kodunu gir.
    KodGirmeyeBasla,
}

enum Katman {
    Yok,
    KodGoster { kod: String, bitis: Instant, uyari: Option<String> },
    KodGir { hedef: EndpointId, haneler: [Option<u8>; 6], konum: usize, bekliyor: bool, hata: Option<String> },
    Sonuc { id: String, ad: String, secim: usize },
    TakmaAd { id: String },
    Onay { id: String, secim: usize },
    Bilgi { baslik: String, yazi: String },
    /// Kodu girilecek cihazı seç (ev ağında birden çok eşleşmemiş cihaz varsa). Son seçenek: IP ile ekle.
    CihazSec { liste: Vec<EndpointId>, secim: usize },
    /// Ev ağında cihaz bulunamadı: kapat ya da IP adresiyle ekle.
    Bulunamadi { secim: usize },
    /// IP adresi yazılıyor; `soruluyor`: yanıt bekleniyor, `hata`: son denemenin sonucu.
    AdresGir { soruluyor: bool, hata: Option<String> },
}

pub struct Cihazlar {
    rehber: Rehber,
    rehber_yolu: PathBuf,
    dugum: Dugum,
    ag: tokio::runtime::Handle,
    lan_kesfi: bool,
    /// Ev ağında şu an görünen cihazlar ve mDNS'teki adları.
    yakindakiler: BTreeMap<EndpointId, Option<String>>,
    /// Eşleşmiş cihazların bildirdiği durumlar.
    uzak_durum: HashMap<EndpointId, Durum>,
    kendi: Durum,
    satirlar: Vec<Satir>,
    secim: usize,
    /// 0 liste, 1 ayrıntı
    odak: u8,
    eylem: usize,
    eylemler: Vec<Eylem>,
    katman: Katman,
    zamanlayici: Option<slint::Timer>,
    kendisi: Weak<RefCell<Cihazlar>>,
}

fn simdi_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// "3 dk önce" gibi göreli zaman.
pub fn once(ms: u64) -> String {
    let fark = simdi_ms().saturating_sub(ms) / 1000;
    match fark {
        0..=59 => "az önce".into(),
        60..=3599 => format!("{} dk önce", fark / 60),
        3600..=86_399 => format!("{} saat önce", fark / 3600),
        _ => format!("{} gün önce", fark / 86_400),
    }
}

fn durum_kodu(d: Durum) -> i32 {
    match d {
        Durum::Cevrimici => 0,
        Durum::Mesgul | Durum::Uzakta => 1,
        Durum::Gorunmez | Durum::Cevrimdisi => 2,
    }
}

impl Cihazlar {
    pub fn yeni(
        p: &AnaPencere,
        rehber: Rehber,
        rehber_yolu: PathBuf,
        dugum: Dugum,
        ag: tokio::runtime::Handle,
        lan_kesfi: bool,
        kendi: Durum,
    ) -> Paylasimli {
        let c = Rc::new(RefCell::new(Cihazlar {
            rehber,
            rehber_yolu,
            dugum,
            ag,
            lan_kesfi,
            yakindakiler: BTreeMap::new(),
            uzak_durum: HashMap::new(),
            kendi,
            satirlar: Vec::new(),
            secim: 0,
            odak: 0,
            eylem: 0,
            eylemler: Vec::new(),
            katman: Katman::Yok,
            zamanlayici: None,
            kendisi: Weak::new(),
        }));
        c.borrow_mut().kendisi = Rc::downgrade(&c);
        c.borrow_mut().ciz(p);
        c
    }

    /// Bölüm açılınca: listenin başına dön.
    pub fn ac(&mut self, p: &AnaPencere) {
        self.odak = 0;
        self.secim = 0;
        self.katman = Katman::Yok;
        self.ciz(p);
    }

    /// Bir kişinin listede görünen adı (sohbetler için).
    pub fn gorunen_ad(&self, id: &EndpointId) -> Option<String> {
        self.rehber.bul(&id.to_string()).map(|k| k.gorunen_ad().to_string())
    }

    /// Dosya gönderilebilecek kişiler: eşleşmiş, engellenmemiş. (kimlik, ad, çevrimiçi mi)
    pub fn alicilar(&self) -> Vec<(EndpointId, String, bool)> {
        let mut v: Vec<_> = self
            .rehber
            .kisiler
            .iter()
            .filter(|k| !k.engelli)
            .filter_map(|k| {
                let id = k.id.parse::<EndpointId>().ok()?;
                Some((id, k.gorunen_ad().to_string(), self.kisi_durumu(&id) != Durum::Cevrimdisi))
            })
            .collect();
        v.sort_by_key(|(_, ad, _)| ad.to_lowercase());
        v
    }

    /// Ağ paneli için: kendi durumun, cihaz bulma açık mı ve bilinen bütün cihazlar
    /// (kimlik, ad, eşleşmiş mi, çevrimiçi mi, engelli mi).
    pub fn ag_ozeti(&self) -> crate::ag::AgOzeti {
        let mut v: Vec<_> = self
            .rehber
            .kisiler
            .iter()
            .filter_map(|k| {
                let id = k.id.parse::<EndpointId>().ok()?;
                let cevrimici = !k.engelli && self.kisi_durumu(&id) != Durum::Cevrimdisi;
                Some((id, k.gorunen_ad().to_string(), true, cevrimici, k.engelli))
            })
            .collect();
        for id in self.yakindakiler.keys() {
            if self.rehber.bul(&id.to_string()).is_none() {
                v.push((*id, self.yakin_adi(id), false, true, false));
            }
        }
        (self.kendi, self.lan_kesfi, v)
    }

    fn kisi_durumu(&self, id: &EndpointId) -> Durum {
        match self.uzak_durum.get(id) {
            Some(Durum::Cevrimdisi) | Some(Durum::Gorunmez) => Durum::Cevrimdisi,
            Some(d) => *d,
            None if self.yakindakiler.contains_key(id) => Durum::Cevrimici,
            None => Durum::Cevrimdisi,
        }
    }

    fn kaydet(&self) {
        if let Err(e) = self.rehber.kaydet(&self.rehber_yolu) {
            kayit!("Uyarı: {e}");
        }
        // "Benim cihazım" olanlardan gelen dosyalar sorulmadan kabul edilir.
        for k in &self.rehber.kisiler {
            if let Ok(id) = k.id.parse::<EndpointId>() {
                self.dugum.guvenilir(id, k.tur == Tur::BenimCihazim && !k.engelli);
            }
        }
    }

    // ------------------------------------------------------------------ ağ

    fn durum_gonder(&self, id: EndpointId) {
        let dugum = self.dugum.clone();
        let paket = Paket::Durum { durum: self.kendi.disaridan_gorunen(), ad: dugum.ad() };
        self.ag.spawn(async move {
            let _ = dugum.gonder_paket(id, &paket).await;
        });
    }

    /// Görünen ya da durum bildirmiş bütün eşleşmiş cihazlara durumumuzu yollar.
    fn herkese_durum(&self) {
        let mut hedefler: Vec<EndpointId> = self.yakindakiler.keys().copied().collect();
        hedefler.extend(self.uzak_durum.keys().copied());
        hedefler.sort();
        hedefler.dedup();
        for id in hedefler.into_iter().filter(|i| self.dugum.izinli_mi(i)) {
            self.durum_gonder(id);
        }
    }

    fn durum_degistir(&mut self, ileri: bool) {
        let liste = Durum::SECILEBILIR;
        let i = liste.iter().position(|d| *d == self.kendi).unwrap_or(0);
        let yeni = liste[(i + if ileri { 1 } else { liste.len() - 1 }) % liste.len()];
        let eski = self.kendi;
        self.kendi = yeni;
        let dugum = self.dugum.clone();
        if yeni == Durum::Gorunmez {
            // Önce "çevrimdışı" bildir, sonra ev ağında duyurmayı kapat.
            self.herkese_durum();
            self.ag.spawn(async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                if let Err(e) = dugum.gorunurluk(false).await {
                    kayit!("Uyarı: görünürlük değiştirilemedi: {e:#}");
                }
            });
        } else if eski == Durum::Gorunmez {
            self.ag.spawn(async move {
                if let Err(e) = dugum.gorunurluk(true).await {
                    kayit!("Uyarı: görünürlük değiştirilemedi: {e:#}");
                }
            });
            self.herkese_durum();
        } else {
            self.herkese_durum();
        }
    }

    /// Ağdan gelen olayı işler. Liste değiştiyse yeniden çizer.
    pub fn olay(&mut self, p: &AnaPencere, olay: &Olay) {
        match olay {
            Olay::CihazBulundu { id, ad } => {
                crate::kayit!("Ev ağında cihaz bulundu: {} ({})", ad.as_deref().unwrap_or("adsız"), &id.to_string()[..10]);
                let yeni = !self.yakindakiler.contains_key(id);
                self.yakindakiler.insert(*id, ad.clone());
                if let (Some(k), Some(ad)) = (self.rehber.bul_mut(&id.to_string()), ad) {
                    if &k.ad != ad {
                        k.ad = ad.clone();
                        self.kaydet();
                    }
                }
                if yeni && self.dugum.izinli_mi(id) {
                    self.durum_gonder(*id);
                }
            }
            Olay::CihazKayboldu { id } => {
                self.yakindakiler.remove(id);
                self.uzak_durum.remove(id);
                if let Some(k) = self.rehber.bul_mut(&id.to_string()) {
                    k.son_gorulme_ms = Some(simdi_ms());
                    self.kaydet();
                }
            }
            Olay::DurumGeldi { kimden, durum, ad } => {
                self.uzak_durum.insert(*kimden, *durum);
                if let Some(k) = self.rehber.bul_mut(&kimden.to_string()) {
                    k.son_gorulme_ms = Some(simdi_ms());
                    if !ad.trim().is_empty() && &k.ad != ad {
                        k.ad = ad.clone();
                    }
                    self.kaydet();
                }
            }
            Olay::Eslesti { id, ad, .. } => {
                self.rehber.ekle_veya_guncelle(Arkadas::yeni(id.to_string(), ad.clone(), Tur::Arkadas, simdi_ms()));
                self.kaydet();
                self.zamanlayici = None;
                self.katman = Katman::Sonuc { id: id.to_string(), ad: ad.clone(), secim: 1 };
                self.durum_gonder(*id);
            }
            Olay::EslesmeOlmadi { hedef, sebep } => {
                if let Katman::KodGir { hedef: h, haneler, konum, bekliyor, hata } = &mut self.katman {
                    if h == hedef {
                        *bekliyor = false;
                        *hata = Some(sebep.clone());
                        *haneler = [None; 6];
                        *konum = 0;
                    }
                }
            }
            Olay::YanlisKodDenendi { kalan } => {
                if let Katman::KodGoster { uyari, .. } = &mut self.katman {
                    *uyari = Some(format!("Biri yanlış kod denedi. {kalan} deneme hakkı kaldı."));
                }
            }
            Olay::KodIptal => {
                self.zamanlayici = None;
                self.katman = Katman::Bilgi {
                    baslik: "KOD İPTAL EDİLDİ".into(),
                    yazi: "3 yanlış deneme yapıldı, kod iptal edildi. İstersen yeni bir kod gösterebilirsin.".into(),
                };
            }
            // Mesajlar ve aktarımlar başka yerde işlenir.
            _ => return,
        }
        self.ciz(p);
    }

    // ------------------------------------------------------------------ tuşlar

    pub fn tus(&mut self, p: &AnaPencere, metin: &str) -> Sonuc {
        let sonuc = self.tus_isle(p, metin);
        self.ciz(p);
        sonuc
    }

    fn tus_isle(&mut self, p: &AnaPencere, metin: &str) -> Sonuc {
        use slint::platform::Key;
        let ham = metin.chars().next();
        let silme = ham == Some(char::from(Key::Backspace));
        let rakam = ham.and_then(|c| c.to_digit(10)).map(|d| d as u8);
        let t = tus_cevir(metin);

        match &mut self.katman {
            Katman::Yok => {}
            Katman::KodGoster { .. } => {
                if t == Some(Tus::Geri) {
                    self.dugum.eslesmeyi_kapat();
                    self.zamanlayici = None;
                    self.katman = Katman::Yok;
                }
                return Sonuc::Islendi;
            }
            Katman::KodGir { hedef, haneler, konum, bekliyor, hata } => {
                if *bekliyor {
                    return Sonuc::Islendi;
                }
                if let Some(r) = rakam {
                    haneler[*konum] = Some(r);
                    *konum = (*konum + 1).min(5);
                    *hata = None;
                } else if silme {
                    if haneler[*konum].is_some() {
                        haneler[*konum] = None;
                    } else if *konum > 0 {
                        *konum -= 1;
                        haneler[*konum] = None;
                    }
                } else {
                    match t {
                        Some(Tus::Yukari) => haneler[*konum] = Some(haneler[*konum].map_or(0, |h| (h + 1) % 10)),
                        Some(Tus::Asagi) => haneler[*konum] = Some(haneler[*konum].map_or(9, |h| (h + 9) % 10)),
                        Some(Tus::Sol) => *konum = konum.saturating_sub(1),
                        Some(Tus::Sag) => *konum = (*konum + 1).min(5),
                        Some(Tus::Onay) => {
                            if haneler.iter().all(Option::is_some) {
                                let kod: String = haneler.iter().map(|h| char::from(b'0' + h.unwrap_or(0))).collect();
                                *bekliyor = true;
                                *hata = None;
                                let dugum = self.dugum.clone();
                                let hedef = *hedef;
                                self.ag.spawn(async move {
                                    // Sonuç olay olarak gelir (Eslesti / EslesmeOlmadi).
                                    let _ = dugum.eslesme_baslat(hedef, &kod).await;
                                });
                            } else {
                                *hata = Some("Önce 6 hanenin hepsini gir.".into());
                            }
                        }
                        Some(Tus::Geri) => self.katman = Katman::Yok,
                        None => {}
                    }
                }
                return Sonuc::Islendi;
            }
            Katman::Sonuc { id, secim, .. } => {
                match t {
                    Some(Tus::Sol) | Some(Tus::Sag) => *secim = 1 - *secim,
                    Some(Tus::Onay) | Some(Tus::Geri) => {
                        let id = id.clone();
                        let tur = if *secim == 0 { Tur::BenimCihazim } else { Tur::Arkadas };
                        self.sonucu_kaydet(&id, tur);
                    }
                    _ => {}
                }
                return Sonuc::Islendi;
            }
            Katman::TakmaAd { .. } => {
                if t == Some(Tus::Geri) && !silme {
                    self.katman = Katman::Yok;
                    p.invoke_menu_odak();
                }
                return Sonuc::Islendi;
            }
            Katman::Onay { id, secim } => {
                match t {
                    Some(Tus::Sol) | Some(Tus::Sag) => *secim = 1 - *secim,
                    Some(Tus::Onay) => {
                        let (id, secim) = (id.clone(), *secim);
                        self.onayla(&id, secim);
                    }
                    Some(Tus::Geri) => self.katman = Katman::Yok,
                    _ => {}
                }
                return Sonuc::Islendi;
            }
            Katman::CihazSec { liste, secim } => {
                match t {
                    Some(Tus::Yukari) => *secim = secim.saturating_sub(1),
                    // Son satır: "IP adresiyle ekle…"
                    Some(Tus::Asagi) => *secim = (*secim + 1).min(liste.len()),
                    Some(Tus::Onay) => match liste.get(*secim).copied() {
                        Some(h) => {
                            self.katman =
                                Katman::KodGir { hedef: h, haneler: [None; 6], konum: 0, bekliyor: false, hata: None };
                        }
                        None => self.adres_gir_ac(p),
                    },
                    Some(Tus::Geri) => self.katman = Katman::Yok,
                    _ => {}
                }
                return Sonuc::Islendi;
            }
            Katman::Bulunamadi { secim } => {
                match t {
                    Some(Tus::Sol) | Some(Tus::Sag) => *secim = 1 - *secim,
                    Some(Tus::Onay) if *secim == 1 => self.adres_gir_ac(p),
                    Some(Tus::Onay) | Some(Tus::Geri) => self.katman = Katman::Yok,
                    _ => {}
                }
                return Sonuc::Islendi;
            }
            Katman::AdresGir { soruluyor, .. } => {
                // Enter metin kutusunda işlenir (takma_ad_bitti); Esc buraya gelir.
                if t == Some(Tus::Geri) && !silme && !*soruluyor {
                    self.katman = Katman::Yok;
                    p.invoke_menu_odak();
                }
                return Sonuc::Islendi;
            }
            Katman::Bilgi { .. } => {
                if matches!(t, Some(Tus::Onay) | Some(Tus::Geri)) {
                    self.katman = Katman::Yok;
                }
                return Sonuc::Islendi;
            }
        }

        // Katman yok: liste ve ayrıntı.
        let Some(t) = t else { return Sonuc::Islendi };
        let satir = self.satirlar.get(self.secim).cloned();
        if self.odak == 0 {
            match t {
                Tus::Yukari => self.secimi_kaydir(-1),
                Tus::Asagi => self.secimi_kaydir(1),
                Tus::Geri => return Sonuc::MenuyeDon,
                Tus::Sol | Tus::Sag | Tus::Onay if satir == Some(Satir::KendiDurum) => {
                    self.durum_degistir(t != Tus::Sol);
                }
                Tus::Sag | Tus::Onay => {
                    if !self.eylemler.is_empty() {
                        self.odak = 1;
                        self.eylem = 0;
                    }
                }
                Tus::Sol => {}
            }
            return Sonuc::Islendi;
        }
        let eylem = self.eylemler.get(self.eylem).copied();
        match t {
            Tus::Yukari => self.eylem = self.eylem.saturating_sub(1),
            Tus::Asagi => self.eylem = (self.eylem + 1).min(self.eylemler.len().saturating_sub(1)),
            Tus::Sol | Tus::Sag if eylem == Some(Eylem::Tur) => return self.eylemi_yap(p, Eylem::Tur),
            Tus::Sol | Tus::Geri => self.odak = 0,
            Tus::Sag => {}
            Tus::Onay => {
                if let Some(e) = eylem {
                    return self.eylemi_yap(p, e);
                }
            }
        }
        Sonuc::Islendi
    }

    fn secili_kisi(&self) -> Option<String> {
        match self.satirlar.get(self.secim) {
            Some(Satir::Kisi(id)) => Some(id.clone()),
            _ => None,
        }
    }

    fn eylemi_yap(&mut self, p: &AnaPencere, e: Eylem) -> Sonuc {
        match e {
            Eylem::KoduGoster => {
                let kod = self.dugum.eslesmeye_ac();
                self.katman = Katman::KodGoster { kod, bitis: Instant::now() + KOD_SURESI, uyari: None };
                self.zamanlayici_kur();
            }
            Eylem::KoduGir => {
                if let Some(Satir::Yakin(hedef)) = self.satirlar.get(self.secim) {
                    self.katman =
                        Katman::KodGir { hedef: *hedef, haneler: [None; 6], konum: 0, bekliyor: false, hata: None };
                }
            }
            Eylem::KodGirmeyeBasla => {
                let liste: Vec<EndpointId> = self
                    .yakindakiler
                    .keys()
                    .filter(|id| self.rehber.bul(&id.to_string()).is_none())
                    .copied()
                    .collect();
                self.katman = match liste.len() {
                    0 => Katman::Bulunamadi { secim: 1 },
                    1 => Katman::KodGir { hedef: liste[0], haneler: [None; 6], konum: 0, bekliyor: false, hata: None },
                    _ => Katman::CihazSec { liste, secim: 0 },
                };
            }
            Eylem::MesajGonder => {
                if let Some(id) = self.secili_kisi() {
                    return Sonuc::SohbeteGit(id);
                }
            }
            Eylem::TakmaAd => {
                if let Some(id) = self.secili_kisi() {
                    let mevcut = self.rehber.bul(&id).and_then(|k| k.takma_ad.clone()).unwrap_or_default();
                    p.global::<CihazVeri>().set_takma_ad(mevcut.into());
                    self.katman = Katman::TakmaAd { id };
                    // Önce katman çizilsin, sonra metin kutusu odak alsın.
                    let zayif = p.as_weak();
                    slint::Timer::single_shot(Duration::from_millis(30), move || {
                        if let Some(p) = zayif.upgrade() {
                            p.invoke_takma_ad_odak();
                        }
                    });
                }
            }
            Eylem::Tur => {
                if let Some(id) = self.secili_kisi() {
                    if let Some(k) = self.rehber.bul_mut(&id) {
                        k.tur = k.tur.diger();
                    }
                    self.kaydet();
                    // Kişi diğer gruba geçti: seçim onu izlesin.
                    self.listeyi_kur();
                    self.kisiyi_sec(&id);
                    self.odak = 1;
                    self.eylemleri_kur();
                    self.eylem = self.eylemler.iter().position(|e| *e == Eylem::Tur).unwrap_or(0);
                }
            }
            Eylem::Engelle => {
                if let Some(id) = self.secili_kisi() {
                    let mut engelli = false;
                    if let Some(k) = self.rehber.bul_mut(&id) {
                        k.engelli = !k.engelli;
                        engelli = k.engelli;
                    }
                    self.kaydet();
                    if let Ok(eid) = id.parse::<EndpointId>() {
                        let dugum = self.dugum.clone();
                        self.ag.spawn(async move {
                            dugum.engelle(eid, engelli).await;
                            if !engelli {
                                dugum.izin(eid, true);
                            }
                        });
                    }
                    self.eylemleri_kur();
                    self.eylem = self.eylemler.iter().position(|e| *e == Eylem::Engelle).unwrap_or(0);
                }
            }
            Eylem::Kaldir => {
                if let Some(id) = self.secili_kisi() {
                    self.katman = Katman::Onay { id, secim: 0 };
                }
            }
        }
        Sonuc::Islendi
    }

    fn sonucu_kaydet(&mut self, id: &str, tur: Tur) {
        if let Some(k) = self.rehber.bul_mut(id) {
            k.tur = tur;
        }
        self.kaydet();
        self.katman = Katman::Yok;
        self.listeyi_kur();
        self.kisiyi_sec(id);
        self.odak = 0;
    }

    fn onayla(&mut self, id: &str, secim: usize) {
        self.katman = Katman::Yok;
        if secim != 1 {
            return;
        }
        self.rehber.kaldir(id);
        self.kaydet();
        if let Ok(eid) = id.parse::<EndpointId>() {
            self.uzak_durum.remove(&eid);
            let dugum = self.dugum.clone();
            self.ag.spawn(async move { dugum.eslesmeyi_kaldir(eid).await });
        }
        self.odak = 0;
    }

    fn zamanlayici_kur(&mut self) {
        let zayif = self.kendisi.clone();
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_millis(250), move || {
            let Some(c) = zayif.upgrade() else { return };
            let Ok(mut c) = c.try_borrow_mut() else { return };
            let Some(p) = c.pencere() else { return };
            if let Katman::KodGoster { bitis, .. } = &c.katman {
                if Instant::now() >= *bitis {
                    c.dugum.eslesmeyi_kapat();
                    c.katman = Katman::Bilgi {
                        baslik: "KODUN SÜRESİ DOLDU".into(),
                        yazi: "Kod 2 dakika geçerliydi. İstersen yeni bir kod gösterebilirsin.".into(),
                    };
                    c.zamanlayici = None;
                }
            }
            c.ciz(&p);
        });
        self.zamanlayici = Some(t);
    }

    fn pencere(&self) -> Option<AnaPencere> {
        PENCERE.with(|w| w.borrow().as_ref().and_then(|w| w.upgrade()))
    }

    // ------------------------------------------------------------------ fare

    pub fn satir_tikla(&mut self, p: &AnaPencere, i: usize) -> Sonuc {
        if !matches!(self.katman, Katman::Yok) {
            return Sonuc::Islendi;
        }
        if let Some(s) = self.satirlar.get(i) {
            if s.secilebilir() {
                let ayni = self.secim == i;
                self.secim = i;
                self.odak = 0;
                if *s == Satir::KendiDurum && ayni {
                    self.durum_degistir(true);
                }
            }
        }
        self.ciz(p);
        Sonuc::Islendi
    }

    pub fn eylem_tikla(&mut self, p: &AnaPencere, i: usize) -> Sonuc {
        if !matches!(self.katman, Katman::Yok) {
            return Sonuc::Islendi;
        }
        self.eylemleri_kur();
        let sonuc = match self.eylemler.get(i).copied() {
            Some(e) => {
                self.odak = 1;
                self.eylem = i;
                self.eylemi_yap(p, e)
            }
            None => Sonuc::Islendi,
        };
        self.ciz(p);
        sonuc
    }

    pub fn secenek_tikla(&mut self, p: &AnaPencere, i: usize) {
        match &self.katman {
            Katman::Sonuc { id, .. } => {
                let id = id.clone();
                self.sonucu_kaydet(&id, if i == 0 { Tur::BenimCihazim } else { Tur::Arkadas });
            }
            Katman::Onay { id, .. } => {
                let id = id.clone();
                self.onayla(&id, i);
            }
            Katman::Bilgi { .. } => self.katman = Katman::Yok,
            Katman::CihazSec { liste, .. } => match liste.get(i).copied() {
                Some(h) => {
                    self.katman = Katman::KodGir { hedef: h, haneler: [None; 6], konum: 0, bekliyor: false, hata: None };
                }
                None => self.adres_gir_ac(p),
            },
            Katman::Bulunamadi { .. } => {
                if i == 1 {
                    self.adres_gir_ac(p);
                } else {
                    self.katman = Katman::Yok;
                }
            }
            _ => {}
        }
        self.ciz(p);
    }

    pub fn hane_tikla(&mut self, p: &AnaPencere, i: usize) {
        if let Katman::KodGir { konum, bekliyor: false, .. } = &mut self.katman {
            *konum = i.min(5);
        }
        self.ciz(p);
    }

    fn adres_gir_ac(&mut self, p: &AnaPencere) {
        p.global::<CihazVeri>().set_takma_ad("".into());
        self.katman = Katman::AdresGir { soruluyor: false, hata: None };
        let zayif = p.as_weak();
        slint::Timer::single_shot(Duration::from_millis(30), move || {
            if let Some(p) = zayif.upgrade() {
                p.invoke_takma_ad_odak();
            }
        });
    }

    /// "IP adresiyle ekle"nin sonucu (ağ görevinden gelir).
    pub fn adres_sonucu(&mut self, p: &AnaPencere, sonuc: Result<EndpointId, String>) {
        if let Katman::AdresGir { soruluyor, hata } = &mut self.katman {
            match sonuc {
                Ok(id) => {
                    p.invoke_menu_odak();
                    self.katman =
                        if self.rehber.bul(&id.to_string()).is_some() {
                            Katman::Bilgi {
                                baslik: "ZATEN EŞLEŞMİŞ".into(),
                                yazi: format!("“{}” ile zaten eşleşmişsin.", self.yakin_adi(&id)),
                            }
                        } else {
                            Katman::KodGir { hedef: id, haneler: [None; 6], konum: 0, bekliyor: false, hata: None }
                        };
                }
                Err(e) => {
                    *soruluyor = false;
                    *hata = Some(e);
                }
            }
        }
        self.ciz(p);
    }

    pub fn takma_ad_bitti(&mut self, p: &AnaPencere, metin: &str) {
        if let Katman::AdresGir { soruluyor, hata } = &mut self.katman {
            if *soruluyor {
                return;
            }
            match metin.trim().parse::<std::net::IpAddr>() {
                Ok(ip) => {
                    *soruluyor = true;
                    *hata = None;
                    let dugum = self.dugum.clone();
                    self.ag.spawn(async move {
                        let s = dugum.adresle_bul(ip).await.map(|(id, _)| id).map_err(|e| format!("{e:#}"));
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(p) = PENCERE.with(|w| w.borrow().as_ref().and_then(|w| w.upgrade())) {
                                crate::cihazlarla(|c| c.adres_sonucu(&p, s));
                            }
                        });
                    });
                }
                Err(_) => *hata = Some("Geçerli bir IP adresi yaz (ör. 192.168.1.20).".into()),
            }
            self.ciz(p);
            return;
        }
        if let Katman::TakmaAd { id } = &self.katman {
            let id = id.clone();
            if let Some(k) = self.rehber.bul_mut(&id) {
                let t: String = metin.trim().chars().take(60).collect();
                k.takma_ad = if t.is_empty() { None } else { Some(t) };
            }
            self.kaydet();
            self.katman = Katman::Yok;
            self.listeyi_kur();
            self.kisiyi_sec(&id);
            self.odak = 1;
            p.invoke_menu_odak();
        }
        self.ciz(p);
    }

    // ------------------------------------------------------------------ liste

    fn listeyi_kur(&mut self) {
        let eski = self.satirlar.get(self.secim).cloned();
        let mut s = vec![Satir::KendiDurum, Satir::YeniEslesme];
        let mut kisiler: Vec<&Arkadas> = self.rehber.kisiler.iter().collect();
        kisiler.sort_by_key(|k| k.gorunen_ad().to_lowercase());
        for (tur, baslik) in [(Tur::BenimCihazim, "BENİM CİHAZLARIM"), (Tur::Arkadas, "ARKADAŞLAR")] {
            let grup: Vec<&&Arkadas> = kisiler.iter().filter(|k| k.tur == tur).collect();
            if !grup.is_empty() {
                s.push(Satir::Baslik(baslik));
                s.extend(grup.iter().map(|k| Satir::Kisi(k.id.clone())));
            }
        }
        s.push(Satir::Baslik("YAKINDA · EŞLEŞMEMİŞ"));
        let yakinlar: Vec<EndpointId> =
            self.yakindakiler.keys().filter(|id| self.rehber.bul(&id.to_string()).is_none()).copied().collect();
        if yakinlar.is_empty() {
            s.push(Satir::Bilgi(if self.lan_kesfi { "Ev ağında aranıyor…" } else { "Ev ağında cihaz bulma kapalı" }));
        }
        s.extend(yakinlar.into_iter().map(Satir::Yakin));
        self.satirlar = s;
        // Seçim aynı satırda kalsın; o satır gittiyse en yakın seçilebilir satıra geç.
        match eski.and_then(|e| self.satirlar.iter().position(|x| *x == e)) {
            Some(i) => self.secim = i,
            None => {
                self.secim = self.secim.min(self.satirlar.len() - 1);
                if !self.satirlar[self.secim].secilebilir() {
                    self.secimi_kaydir(-1);
                }
            }
        }
    }

    fn kisiyi_sec(&mut self, id: &str) {
        if let Some(i) = self.satirlar.iter().position(|s| *s == Satir::Kisi(id.to_string())) {
            self.secim = i;
        }
    }

    fn secimi_kaydir(&mut self, yon: i32) {
        let mut i = self.secim as i32;
        loop {
            i += yon;
            if i < 0 || i >= self.satirlar.len() as i32 {
                return;
            }
            if self.satirlar[i as usize].secilebilir() {
                self.secim = i as usize;
                self.eylem = 0;
                return;
            }
        }
    }

    fn eylemleri_kur(&mut self) {
        self.eylemler = match self.satirlar.get(self.secim) {
            Some(Satir::YeniEslesme) => vec![Eylem::KoduGoster, Eylem::KodGirmeyeBasla],
            Some(Satir::Yakin(_)) => vec![Eylem::KoduGir],
            Some(Satir::Kisi(id)) => {
                let engelli = self.rehber.bul(id).is_some_and(|k| k.engelli);
                let mut v = Vec::new();
                if !engelli {
                    v.push(Eylem::MesajGonder);
                }
                v.extend([Eylem::TakmaAd, Eylem::Tur, Eylem::Engelle, Eylem::Kaldir]);
                v
            }
            _ => Vec::new(),
        };
        if self.eylemler.is_empty() {
            self.odak = 0;
        }
        self.eylem = self.eylem.min(self.eylemler.len().saturating_sub(1));
    }

    fn yakin_adi(&self, id: &EndpointId) -> String {
        self.yakindakiler
            .get(id)
            .cloned()
            .flatten()
            .unwrap_or_else(|| format!("Cihaz {}", id.fmt_short()))
    }

    // ------------------------------------------------------------------ çizim

    pub fn ciz(&mut self, p: &AnaPencere) {
        self.listeyi_kur();
        self.eylemleri_kur();
        let v = p.global::<CihazVeri>();

        let satirlar: Vec<CihazSatiri> = self
            .satirlar
            .iter()
            .map(|s| match s {
                Satir::Baslik(b) => CihazSatiri { tur: 0, metin: (*b).into(), alt: "".into(), durum: 2 },
                Satir::Bilgi(b) => CihazSatiri { tur: 4, metin: (*b).into(), alt: "".into(), durum: 2 },
                Satir::KendiDurum => CihazSatiri { tur: 5, metin: self.kendi.ad().into(), alt: "".into(), durum: 0 },
                Satir::YeniEslesme => {
                    CihazSatiri { tur: 1, metin: "+  Yeni cihaz eşleştir".into(), alt: "".into(), durum: 0 }
                }
                Satir::Kisi(id) => {
                    let k = self.rehber.bul(id);
                    let eid = id.parse::<EndpointId>().ok();
                    let d = eid.map(|e| self.kisi_durumu(&e)).unwrap_or(Durum::Cevrimdisi);
                    let engelli = k.is_some_and(|k| k.engelli);
                    let alt = if engelli {
                        "engelli"
                    } else {
                        match d {
                            Durum::Mesgul => "meşgul",
                            Durum::Uzakta => "uzakta",
                            _ => "",
                        }
                    };
                    CihazSatiri {
                        tur: 2,
                        metin: k.map(|k| k.gorunen_ad().to_string()).unwrap_or_default().into(),
                        alt: alt.into(),
                        durum: if engelli { 3 } else { durum_kodu(d) },
                    }
                }
                Satir::Yakin(id) => {
                    CihazSatiri { tur: 3, metin: self.yakin_adi(id).into(), alt: "".into(), durum: 2 }
                }
            })
            .collect();
        v.set_satirlar(ModelRc::new(VecModel::from(satirlar)));
        v.set_secim(self.secim as i32);
        v.set_odak(self.odak as i32);

        let (baslik, bilgi) = self.ayrinti();
        v.set_detay_baslik(baslik.into());
        v.set_detay_bilgi(bilgi.into());
        let etiketler: Vec<SharedString> = self.eylemler.iter().map(|e| self.eylem_adi(*e).into()).collect();
        v.set_tehlikeli_eylem(self.eylemler.iter().position(|e| *e == Eylem::Kaldir).map_or(-1, |i| i as i32));
        v.set_eylemler(ModelRc::new(VecModel::from(etiketler)));
        v.set_eylem_secim(self.eylem as i32);

        let benim_adim = self.dugum.ad();
        match &self.katman {
            Katman::Yok => v.set_katman(0),
            Katman::KodGoster { kod, bitis, uyari } => {
                let kalan = bitis.saturating_duration_since(Instant::now());
                v.set_katman(1);
                v.set_katman_baslik("EŞLEŞTİRME KODU".into());
                let mut yazi = format!(
                    "Diğer cihazda: Mesajlar → Arkadaşlar ve cihazlar → Yeni cihaz eşleştir → “Başka cihazın kodunu gir” → “{benim_adim}”."
                );
                if let Some(ip) = tirtil_net::yerel_ip() {
                    yazi.push_str(&format!("\nBulamazsa “IP adresiyle ekle”: {ip}"));
                }
                if let Some(u) = uyari {
                    yazi = format!("{u}\n\n{yazi}");
                }
                v.set_katman_yazi(yazi.into());
                v.set_kod(kod.as_str().into());
                let h: Vec<i32> = kod.chars().map(|c| c.to_digit(10).map_or(-1, |d| d as i32)).collect();
                v.set_haneler(ModelRc::new(VecModel::from(h)));
                v.set_kod_kalan(kalan.as_secs_f32() / KOD_SURESI.as_secs_f32());
                let sn = kalan.as_secs();
                v.set_kod_sure(format!("{}:{:02}", sn / 60, sn % 60).into());
            }
            Katman::KodGir { hedef, haneler, konum, bekliyor, hata } => {
                v.set_katman(2);
                v.set_katman_baslik("KODU GİR".into());
                let yazi = match hata {
                    Some(h) => h.clone(),
                    None => format!("“{}” cihazında görünen 6 haneli kodu gir.", self.yakin_adi(hedef)),
                };
                v.set_katman_yazi(yazi.into());
                let h: Vec<i32> = haneler.iter().map(|h| h.map_or(-1, i32::from)).collect();
                v.set_haneler(ModelRc::new(VecModel::from(h)));
                v.set_hane_secim(*konum as i32);
                v.set_bekliyor(*bekliyor);
            }
            Katman::Sonuc { ad, secim, .. } => {
                v.set_katman(3);
                v.set_katman_baslik("EŞLEŞTİ ✓".into());
                v.set_katman_yazi(format!("“{ad}” ile eşleştin. Bu cihaz kimin?").into());
                v.set_secenek(*secim as i32);
            }
            Katman::TakmaAd { id } => {
                v.set_katman(4);
                v.set_katman_baslik("TAKMA AD".into());
                let ad = self.rehber.bul(id).map(|k| k.ad.clone()).unwrap_or_default();
                v.set_katman_yazi(format!("“{ad}” için listede görünecek adı yaz. Boş bırakırsan kendi adı görünür.").into());
            }
            Katman::Onay { id, secim } => {
                v.set_katman(5);
                v.set_katman_baslik("EŞLEŞMEYİ KALDIR".into());
                let ad = self.rehber.bul(id).map(|k| k.gorunen_ad().to_string()).unwrap_or_default();
                v.set_katman_yazi(
                    format!("“{ad}” ile eşleşme kaldırılsın mı? Bu cihazdan artık mesaj gelmez; tekrar konuşmak için yeniden eşleşmen gerekir.")
                        .into(),
                );
                v.set_secenek(*secim as i32);
            }
            Katman::Bilgi { baslik, yazi } => {
                v.set_katman(6);
                v.set_katman_baslik(baslik.as_str().into());
                v.set_katman_yazi(yazi.as_str().into());
            }
            Katman::Bulunamadi { secim } => {
                v.set_katman(8);
                v.set_katman_baslik("EV AĞINDA CİHAZ BULUNAMADI".into());
                let yazi = if self.lan_kesfi {
                    "Kodu gösteren cihaz burada görünmüyor. Kontrol et:\n\
                     • İki cihaz aynı ev ağında mı (misafir ağı değil)?\n\
                     • Windows: güvenlik duvarı Tırtıl'a izin veriyor mu? Ağ “Özel” olarak mı ayarlı?\n\
                     • Mac: Sistem Ayarları → Gizlilik ve Güvenlik → Yerel Ağ → Tırtıl açık mı?\n\
                     • Linux / SteamOS: güvenlik duvarı varsa UDP 47474 ve 5353 açık mı? (Steam Deck'te Masaüstü Modu)\n\
                     • Öbür cihazda Tırtıl açık ve “Görünmez” değil mi?\n\n\
                     Olmazsa öbür cihazın IP adresiyle ekleyebilirsin; adres onun kod ekranında yazar."
                } else {
                    "Ev ağında cihaz bulma kapalı. Ayarlar → Ağ'dan açıp programı yeniden başlat ya da öbür cihazı IP adresiyle ekle."
                };
                v.set_katman_yazi(yazi.into());
                v.set_secenek(*secim as i32);
            }
            Katman::AdresGir { soruluyor, hata } => {
                v.set_katman(4);
                v.set_katman_baslik("IP ADRESİYLE EKLE".into());
                let yazi = match (soruluyor, hata) {
                    (true, _) => "Soruluyor…".to_string(),
                    (false, Some(h)) => h.clone(),
                    (false, None) => "Öbür cihazın kod ekranında yazan adresi gir (ör. 192.168.1.20), Enter'a bas.".into(),
                };
                v.set_katman_yazi(yazi.into());
            }
            Katman::CihazSec { liste, secim } => {
                v.set_katman(7);
                v.set_katman_baslik("HANGİ CİHAZ?".into());
                v.set_katman_yazi("Kodu gösteren cihazı seç:".into());
                let mut adlar: Vec<SharedString> = liste.iter().map(|id| self.yakin_adi(id).into()).collect();
                adlar.push("Listede yok: IP adresiyle ekle…".into());
                v.set_secim_listesi(ModelRc::new(VecModel::from(adlar)));
                v.set_secenek(*secim as i32);
            }
        }

        self.sohbet_listesini_kur(p);
    }

    fn eylem_adi(&self, e: Eylem) -> String {
        let kisi = self.secili_kisi().and_then(|id| self.rehber.bul(&id).cloned());
        match e {
            Eylem::MesajGonder => "Mesaj gönder".into(),
            Eylem::TakmaAd => "Takma ad değiştir".into(),
            Eylem::Tur => format!("Tür:  ◀ {} ▶", kisi.map(|k| k.tur.ad()).unwrap_or("")),
            Eylem::Engelle => {
                if kisi.is_some_and(|k| k.engelli) {
                    "Engeli kaldır".into()
                } else {
                    "Engelle".into()
                }
            }
            Eylem::Kaldir => "Eşleşmeyi kaldır".into(),
            Eylem::KoduGoster => "Bu cihazda kod göster".into(),
            Eylem::KodGirmeyeBasla => "Başka cihazın kodunu gir".into(),
            Eylem::KoduGir => "Kodu gir".into(),
        }
    }

    fn ayrinti(&self) -> (String, String) {
        let benim_adim = self.dugum.ad();
        match self.satirlar.get(self.secim) {
            Some(Satir::KendiDurum) => (
                format!("Durumun: {}", self.kendi.ad()),
                "◀ ▶ ile değiştir.\n\n\
                 Çevrimiçi, Meşgul, Uzakta: eşleştiğin cihazlar durumunu görür.\n\
                 Görünmez: ev ağında kendini duyurmazsın, eşleştiğin cihazlar seni çevrimdışı görür. \
                 Açık bağlantıların sürer, mesajlar yine gelir.\n\n\
                 Program açılırken hangi durumda başlayacağın ayar dosyasındaki acilis_durumu satırından gelir."
                    .into(),
            ),
            Some(Satir::YeniEslesme) => (
                "Yeni cihaz eşleştir".into(),
                format!(
                    "İki cihazı eşleştirmek için birinde kod gösterilir, öbüründe o kod girilir.\n\n\
                     • Bu cihazda kod göster: 6 haneli kod çıkar (2 dakika geçerli).\n\
                     • Başka cihazın kodunu gir: öbür cihazda “Bu cihazda kod göster”e bastıktan sonra bunu seç, \
                     ekranındaki kodu buraya yaz.\n\n\
                     Bu cihaz diğerlerinde “{benim_adim}” adıyla görünür.\n\
                     Kod ağda hiçbir zaman açık gönderilmez. 3 yanlış denemeden sonra iptal olur."
                ),
            ),
            Some(Satir::Yakin(id)) => (
                self.yakin_adi(id),
                format!(
                    "Eşleşmemiş · ev ağında\nKimlik: {}\n\n\
                     Bu cihazla konuşmak için eşleş: o cihazda “Yeni cihaz eşleştir → Kodu göster” seç, \
                     gösterilen kodu burada gir.",
                    id.fmt_short()
                ),
            ),
            Some(Satir::Kisi(id)) => {
                let Some(k) = self.rehber.bul(id) else { return (String::new(), String::new()) };
                let eid = id.parse::<EndpointId>().ok();
                let mut satirlar = Vec::new();
                if k.takma_ad.as_deref().is_some_and(|t| !t.trim().is_empty()) {
                    satirlar.push(format!("Kendi adı: {}", k.ad));
                }
                if k.engelli {
                    satirlar.push("Engelli: mesajları ve eşleşme istekleri reddedilir.".into());
                } else {
                    let d = eid.map(|e| self.kisi_durumu(&e)).unwrap_or(Durum::Cevrimdisi);
                    satirlar.push(match d {
                        Durum::Cevrimdisi | Durum::Gorunmez => match k.son_gorulme_ms {
                            Some(ms) => format!("Çevrimdışı · son görülme {}", once(ms)),
                            None => "Çevrimdışı".into(),
                        },
                        d => format!("{} · ev ağında", d.ad()),
                    });
                }
                satirlar.push(format!("{} · eşleşme {}", k.tur.ad(), once(k.eslesme_ms)));
                if let Some(e) = eid {
                    satirlar.push(format!("Kimlik: {}", e.fmt_short()));
                }
                (k.gorunen_ad().to_string(), satirlar.join("\n"))
            }
            _ => (String::new(), String::new()),
        }
    }

    /// Sohbetler bölümündeki liste: sadece eşleşmiş, engellenmemiş kişiler.
    fn sohbet_listesini_kur(&self, p: &AnaPencere) {
        let model = p.get_liste();
        let Some(liste) = model.as_any().downcast_ref::<VecModel<ListeOgesi>>() else { return };
        let mut yeni =
            vec![ListeOgesi { id: SharedString::new(), ad: "Eşleşmiş cihazlar".into(), durum: 0, baslik: true }];
        let mut kisiler: Vec<&Arkadas> = self.rehber.kisiler.iter().filter(|k| !k.engelli).collect();
        kisiler.sort_by_key(|k| k.gorunen_ad().to_lowercase());
        if kisiler.is_empty() {
            yeni.push(ListeOgesi {
                id: "".into(),
                ad: "(henüz yok: Arkadaşlar ve cihazlar'dan eşleş)".into(),
                durum: 2,
                baslik: true,
            });
        }
        for k in kisiler {
            let d = k.id.parse::<EndpointId>().map(|e| self.kisi_durumu(&e)).unwrap_or(Durum::Cevrimdisi);
            yeni.push(ListeOgesi { id: k.id.as_str().into(), ad: k.gorunen_ad().into(), durum: durum_kodu(d), baslik: false });
        }
        // Gereksiz yeniden çizim olmasın: değişmediyse dokunma.
        if liste.row_count() == yeni.len() && liste.iter().zip(&yeni).all(|(a, b)| a == *b) {
            return;
        }
        liste.set_vec(yeni);
    }
}

thread_local! {
    /// Zamanlayıcının pencereye ulaşması için (yalnızca arayüz iş parçacığında).
    pub static PENCERE: RefCell<Option<slint::Weak<AnaPencere>>> = const { RefCell::new(None) };
}
