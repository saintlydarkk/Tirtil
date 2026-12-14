//! Tırtıl — çalıştırılabilir program.
//!
//! v1 bu aşamada:
//! - ayarları yükler, Win98 temalı ana pencereyi açar
//! - ev ağındaki Tırtıl cihazlarını mDNS ile bulup listede gösterir
//! - listeden seçilen cihaza şifreli QUIC üzerinden mesaj gönderir, gelen mesajları gösterir
//!
//! Arayüz ana iş parçacığında (Slint), ağ ise ayrı bir tokio çalışma ortamında döner.
//! İkisi arasında köprü: `upgrade_in_event_loop` (ağ → arayüz) ve `rt.spawn` (arayüz → ağ).

use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use slint::{Model, ModelRc, SharedString, VecModel};
use tirtil_net::{Dugum, EndpointId, Mesaj, Olay, SecretKey};
use tirtil_settings::Ayarlar;
use tokio::sync::mpsc;

slint::include_modules!();

const VERI_KLASORU: &str = "veri";
const ANAHTAR_DOSYASI: &str = "veri/anahtar.bin";

/// Ağda bulunan cihazların adları (id → görünen ad). Ağ ve arayüz tarafı paylaşır.
type CihazTablosu = Arc<Mutex<BTreeMap<String, String>>>;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (ayarlar, uyari) = Ayarlar::yukle_veya_varsayilan(Path::new("ayarlar.toml"));
    if let Some(u) = uyari {
        eprintln!("Uyarı: {u} — varsayılan ayarlarla devam ediliyor.");
    }
    let benim_adim = ayarlar.genel.ad.clone();

    // Ağ katmanı: ayrı tokio çalışma ortamı.
    let rt = tokio::runtime::Runtime::new()?;
    let (olay_tx, mut olay_rx) = mpsc::channel::<Olay>(64);
    let dugum = rt.block_on(Dugum::baslat(anahtari_yukle(), ayarlar.ag.lan_kesfi, olay_tx))?;
    anahtari_kaydet(dugum.gizli_anahtar());

    let pencere = AnaPencere::new()?;
    let liste = Rc::new(VecModel::<ListeOgesi>::default());
    pencere.set_liste(ModelRc::from(liste.clone()));
    let cihazlar: CihazTablosu = Arc::default();
    listeyi_yenile(&pencere, &cihazlar);

    pencere.set_sohbet(format!("Tırtıl'a hoş geldin, {benim_adim}.").into());
    pencere.set_durum_cubugu(
        format!("Bu cihaz: {}  -  Ev ağı (doğrudan)", dugum.id().fmt_short()).into(),
    );

    // Arayüz → ağ: mesaj gönder.
    {
        let zayif = pencere.as_weak();
        let dugum = dugum.clone();
        let handle = rt.handle().clone();
        let benim_adim = benim_adim.clone();
        pencere.on_gonder(move |metin| {
            let Some(p) = zayif.upgrade() else { return };
            let metin = metin.trim().to_string();
            if metin.is_empty() {
                return;
            }
            let secili = p.get_secili_id().to_string();
            let Ok(hedef) = secili.parse::<EndpointId>() else {
                sohbete_ekle(&p, "*** Önce soldaki listeden bir cihaz seç. ***");
                return;
            };
            sohbete_ekle(&p, &format!("Sen: {metin}"));
            p.set_taslak("".into());

            let dugum = dugum.clone();
            let mesaj = Mesaj::yeni(benim_adim.clone(), metin);
            let zayif = p.as_weak();
            handle.spawn(async move {
                if let Err(e) = dugum.gonder(hedef, &mesaj).await {
                    let hata = format!("*** Gönderilemedi: {e:#} ***");
                    let _ = zayif.upgrade_in_event_loop(move |p| sohbete_ekle(&p, &hata));
                }
            });
        });
    }

    // Ağ → arayüz: olayları işle.
    {
        let zayif = pencere.as_weak();
        let cihazlar = cihazlar.clone();
        rt.spawn(async move {
            while let Some(olay) = olay_rx.recv().await {
                let cihazlar = cihazlar.clone();
                let devam = zayif
                    .upgrade_in_event_loop(move |p| olayi_isle(&p, &cihazlar, olay))
                    .is_ok();
                if !devam {
                    break;
                }
            }
        });
    }

    pencere.on_arkadas_ekle(|| println!("Arkadaş ekleme — sonraki adımda."));
    pencere.on_cihaz_bagla(|| println!("Cihaz eşleştirme — sonraki adımda."));
    pencere.on_dosya_gonder(|| println!("Dosya gönderme — sonraki adımda."));

    pencere.run()?;
    rt.block_on(dugum.kapat());
    Ok(())
}

fn olayi_isle(p: &AnaPencere, cihazlar: &CihazTablosu, olay: Olay) {
    match olay {
        Olay::CihazBulundu { id } => {
            cihazlar
                .lock()
                .unwrap()
                .entry(id.to_string())
                .or_insert_with(|| format!("Cihaz {}", id.fmt_short()));
            listeyi_yenile(p, cihazlar);
        }
        Olay::CihazKayboldu { id } => {
            cihazlar.lock().unwrap().remove(&id.to_string());
            listeyi_yenile(p, cihazlar);
        }
        Olay::MesajGeldi { kimden, mesaj } => {
            // Gönderenin adını öğrendik: listede de güncelle.
            cihazlar.lock().unwrap().insert(kimden.to_string(), mesaj.gonderen_adi.clone());
            listeyi_yenile(p, cihazlar);
            sohbete_ekle(p, &format!("{}: {}", mesaj.gonderen_adi, mesaj.metin));
        }
        Olay::Hata(e) => eprintln!("Ağ hatası: {e}"),
    }
}

fn listeyi_yenile(p: &AnaPencere, cihazlar: &CihazTablosu) {
    let model = p.get_liste();
    let Some(liste) = model.as_any().downcast_ref::<VecModel<ListeOgesi>>() else { return };
    let mut yeni = vec![ListeOgesi {
        id: SharedString::new(),
        ad: "Ev ağındaki cihazlar".into(),
        durum: 0,
        baslik: true,
    }];
    let tablo = cihazlar.lock().unwrap();
    if tablo.is_empty() {
        yeni.push(ListeOgesi { id: "".into(), ad: "(aranıyor...)".into(), durum: 2, baslik: true });
    }
    for (id, ad) in tablo.iter() {
        yeni.push(ListeOgesi { id: id.into(), ad: ad.into(), durum: 0, baslik: false });
    }
    liste.set_vec(yeni);
    let _ = model.row_count();
}

fn sohbete_ekle(p: &AnaPencere, satir: &str) {
    p.set_sohbet(format!("{}\n{}", p.get_sohbet(), satir).into());
}

/// Cihazın kalıcı kimliğini okur. Yoksa `None` döner ve yenisi üretilir.
/// Not: v1 geliştirme sürümünde düz dosyada; sonraki adımda işletim sisteminin anahtar kasasına taşınacak.
fn anahtari_yukle() -> Option<SecretKey> {
    let baytlar = std::fs::read(ANAHTAR_DOSYASI).ok()?;
    let dizi: [u8; 32] = baytlar.try_into().ok()?;
    Some(SecretKey::from_bytes(&dizi))
}

fn anahtari_kaydet(anahtar: &SecretKey) {
    if Path::new(ANAHTAR_DOSYASI).exists() {
        return;
    }
    if std::fs::create_dir_all(VERI_KLASORU).is_ok() {
        if let Err(e) = std::fs::write(ANAHTAR_DOSYASI, anahtar.to_bytes()) {
            eprintln!("Uyarı: cihaz kimliği kaydedilemedi: {e}");
        }
    }
}
