// Yayın sürümünde Windows'ta arkada siyah konsol penceresi açılmasın.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Tırtıl — çalıştırılabilir program.
//!
//! - Ana ekran: 3D cam küp menü (tirtil-kup, wgpu). Yön tuşları, A/Enter, B/Esc.
//! - Ev ağındaki Tırtıl cihazlarını mDNS ile bulur, şifreli QUIC üzerinden mesajlaşır.
//!
//! Arayüz ana iş parçacığında (Slint, wgpu ile çizim), ağ ise ayrı bir tokio çalışma ortamında döner.
//! İkisi arasında köprü: `upgrade_in_event_loop` (ağ → arayüz) ve `rt.spawn` (arayüz → ağ).

mod kup_menu;
mod kup_sahnesi;
mod yay;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use slint::{Model, ModelRc, SharedString, VecModel};
use tirtil_net::{Dugum, EndpointId, Mesaj, Olay, SecretKey};
use tirtil_settings::Ayarlar;
use tokio::sync::mpsc;

slint::include_modules!();

/// Ayarların ve cihaz kimliğinin durduğu klasör.
///
/// - Bulunulan klasörde `ayarlar.toml` varsa (geliştirme: `cargo run`) orası kullanılır.
/// - Yoksa işletim sisteminin kullanıcı veri klasörü:
///   Windows `%APPDATA%\\Tirtil`, Mac `~/Library/Application Support/Tirtil`, Linux `~/.local/share/Tirtil`.
fn veri_klasoru() -> PathBuf {
    if Path::new("ayarlar.toml").exists() {
        return PathBuf::from(".");
    }
    dirs::data_dir().map(|d| d.join("Tirtil")).unwrap_or_else(|| PathBuf::from("."))
}

fn anahtar_dosyasi() -> PathBuf {
    veri_klasoru().join("veri").join("anahtar.bin")
}

/// Ağda bulunan cihazların adları (id → görünen ad). Ağ ve arayüz tarafı paylaşır.
type CihazTablosu = Arc<Mutex<BTreeMap<String, String>>>;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (ayarlar, uyari) = Ayarlar::yukle_veya_varsayilan(&veri_klasoru().join("ayarlar.toml"));
    if let Some(u) = uyari {
        eprintln!("Uyarı: {u} — varsayılan ayarlarla devam ediliyor.");
    }
    let benim_adim = ayarlar.genel.ad.clone();

    // 3D küp için Slint'in wgpu ile çizmesi gerekir.
    // Ekran kartıyla açılamazsa (sürücü sorunu vb.) "uyumlu mod": pencere normal çizilir,
    // küp ayrı bir wgpu cihazında (gerekirse işlemciyle) çizilip resim olarak gösterilir.
    let wgpu_sec = || {
        slint::BackendSelector::new()
            .require_wgpu_30(slint::wgpu_30::WGPUConfiguration::default())
            .select()
    };
    let dogrudan = match wgpu_sec() {
        Ok(()) => true,
        Err(e) => {
            eprintln!("Uyarı: ekran kartıyla pencere açılamadı ({e}); uyumlu moda geçiliyor.");
            false
        }
    };

    // Ağ katmanı: ayrı tokio çalışma ortamı.
    let rt = tokio::runtime::Runtime::new()?;
    let (olay_tx, mut olay_rx) = mpsc::channel::<Olay>(64);
    let dugum = rt.block_on(Dugum::baslat(anahtari_yukle(), ayarlar.ag.lan_kesfi, olay_tx))?;
    anahtari_kaydet(dugum.gizli_anahtar());

    let pencere = AnaPencere::new()?;
    // Geliştirici: TIRTIL_TEST_TUSLAR verilmişse açılış atlanır (testler menüden başlar).
    let test_modu = std::env::var("TIRTIL_TEST_TUSLAR").is_ok();
    let acilis_ayari = kup_sahnesi::AcilisAyari {
        animasyon: ayarlar.acilis.animasyon && !test_modu,
        muzik: ayarlar.acilis.muzik,
        ses_duzeyi: ayarlar.acilis.ses_duzeyi,
    };
    let sahne = kup_sahnesi::KupSahnesi::kur(&pencere, dogrudan, acilis_ayari);
    {
        let zayif = pencere.as_weak();
        let sahne = sahne.clone();
        pencere.on_atla(move || {
            if let Some(p) = zayif.upgrade() {
                kup_sahnesi::atla(&p, &sahne);
            }
        });
    }
    let liste = Rc::new(VecModel::<ListeOgesi>::default());
    pencere.set_liste(ModelRc::from(liste.clone()));
    let cihazlar: CihazTablosu = Arc::default();
    listeyi_yenile(&pencere, &cihazlar);

    pencere.set_sohbet(format!("Tırtıl'a hoş geldin, {benim_adim}.").into());
    let kendi_id = dugum.id().fmt_short().to_string();
    pencere.set_durum_yazisi(format!("Bu cihaz: {kendi_id} · Ev ağı").into());

    // Klavye → küp menü
    {
        let zayif = pencere.as_weak();
        let sahne = sahne.clone();
        pencere.on_tus(move |metin| {
            let Some(p) = zayif.upgrade() else { return };
            if let Some(t) = kup_sahnesi::tus_cevir(&metin) {
                kup_sahnesi::tusa_bas(&p, &sahne, t);
            }
        });
    }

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

    pencere.invoke_menu_odak();

    // Geliştirici aracı: TIRTIL_TEST_TUSLAR="sag,onay,asagi,onay" — açılışta tuşları sırayla uygular
    // (otomatik görsel testler için). Her tuş arasında 700 ms beklenir.
    if let Ok(dizi) = std::env::var("TIRTIL_TEST_TUSLAR") {
        use kup_sahnesi::tusa_bas;
        use kup_menu::Tus;
        for (i, ad) in dizi.split(',').enumerate() {
            let t = match ad.trim() {
                "yukari" => Tus::Yukari,
                "asagi" => Tus::Asagi,
                "sol" => Tus::Sol,
                "sag" => Tus::Sag,
                "onay" => Tus::Onay,
                "geri" => Tus::Geri,
                _ => continue,
            };
            let zayif = pencere.as_weak();
            let sahne = sahne.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(1500 + 700 * i as u64), move || {
                if let Some(p) = zayif.upgrade() {
                    tusa_bas(&p, &sahne, t);
                }
            });
        }
    }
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
}

/// Sohbet alanında tutulacak en fazla satır. Eski satırlar ekrandan düşer
/// (kalıcı geçmiş, şifreli veritabanı adımında gelecek).
const EN_FAZLA_SATIR: usize = 500;

fn sohbete_ekle(p: &AnaPencere, satir: &str) {
    let mevcut = p.get_sohbet();
    let mut satirlar: Vec<&str> = mevcut.lines().collect();
    satirlar.push(satir);
    let bas = satirlar.len().saturating_sub(EN_FAZLA_SATIR);
    p.set_sohbet(satirlar[bas..].join("\n").into());
}

/// Cihazın kalıcı kimliğini okur. Yoksa `None` döner ve yenisi üretilir.
/// Not: v1 geliştirme sürümünde düz dosyada; sonraki adımda işletim sisteminin anahtar kasasına taşınacak.
fn anahtari_yukle() -> Option<SecretKey> {
    let baytlar = std::fs::read(anahtar_dosyasi()).ok()?;
    let dizi: [u8; 32] = baytlar.try_into().ok()?;
    Some(SecretKey::from_bytes(&dizi))
}

fn anahtari_kaydet(anahtar: &SecretKey) {
    let dosya = anahtar_dosyasi();
    if dosya.exists() {
        return;
    }
    if let Some(klasor) = dosya.parent() {
        let _ = std::fs::create_dir_all(klasor);
    }
    {
        if let Err(e) = std::fs::write(&dosya, anahtar.to_bytes()) {
            eprintln!("Uyarı: cihaz kimliği kaydedilemedi: {e}");
            return;
        }
        // Mac/Linux: kimlik dosyasını sadece bu kullanıcı okuyabilsin.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&dosya, std::fs::Permissions::from_mode(0o600));
        }
    }
}
