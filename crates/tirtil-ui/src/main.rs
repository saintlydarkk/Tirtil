// Yayın sürümünde Windows'ta arkada siyah konsol penceresi açılmasın.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Tırtıl — çalıştırılabilir program.
//!
//! - Ana ekran: 3D cam küp menü (tirtil-kup, wgpu). Yön tuşları, A/Enter, B/Esc.
//! - Ev ağındaki Tırtıl cihazlarını mDNS ile bulur, şifreli QUIC üzerinden mesajlaşır.
//!
//! Arayüz ana iş parçacığında (Slint, wgpu ile çizim), ağ ise ayrı bir tokio çalışma ortamında döner.
//! İkisi arasında köprü: `upgrade_in_event_loop` (ağ → arayüz) ve `rt.spawn` (arayüz → ağ).

#[macro_use]
mod kayit;
mod ag;
mod ayar_ekrani;
mod aktarimlar;
mod bildirim;
mod cihazlar;
mod gamepad;
mod kup_menu;
mod kup_sahnesi;
mod nokta_yazi;
mod yay;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use slint::{ComponentHandle, ModelRc, VecModel};
use tirtil_contacts::{Durum, Rehber};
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

/// Gelen dosyalar: ayardaki klasör, boşsa İndirilenler/Tırtıl.
fn indirme_klasoru(ayarlar: &Ayarlar) -> PathBuf {
    if ayarlar.aktarim.indirme_klasoru.trim().is_empty() {
        dirs::download_dir().unwrap_or_else(|| veri_klasoru().join("Gelen")).join("Tırtıl")
    } else {
        PathBuf::from(ayarlar.aktarim.indirme_klasoru.trim())
    }
}

/// Ayarlardaki kuyruk seçimine göre aynı anda en fazla kaç giden aktarım.
fn aktarim_siniri(ayarlar: &Ayarlar) -> usize {
    if ayarlar.aktarim.sirali_kuyruk {
        1
    } else {
        ayarlar.aktarim.eszamanli_aktarim.max(1) as usize
    }
}

fn anahtar_dosyasi() -> PathBuf {
    veri_klasoru().join("veri").join("anahtar.bin")
}

/// Diğer cihazlarda görünecek ad: ayardaki ad ve bilgisayarın adı ("Faruk · MASAUSTU").
/// Ayarda ad değiştirilmemişse sadece bilgisayarın adı.
fn cihaz_adi(ayardaki: &str) -> String {
    let bilgisayar = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let ad = ayardaki.trim();
    let varsayilan = ad.is_empty() || ad == "Kullanıcı";
    match (varsayilan, bilgisayar) {
        (true, Some(b)) => b,
        (true, None) => "Tırtıl cihazı".into(),
        (false, Some(b)) => format!("{ad} · {b}"),
        (false, None) => ad.to_string(),
    }
}

thread_local! {
    /// Arkadaşlar ve cihazlar denetçisi (yalnızca arayüz iş parçacığında).
    static CIHAZLAR: RefCell<Option<cihazlar::Paylasimli>> = const { RefCell::new(None) };
}

fn cihazlarla<R>(f: impl FnOnce(&mut cihazlar::Cihazlar) -> R) -> Option<R> {
    CIHAZLAR.with(|c| c.borrow().as_ref().map(|c| f(&mut c.borrow_mut())))
}

thread_local! {
    /// Dosya gönder / Aktarım geçmişi denetçisi (yalnızca arayüz iş parçacığında).
    static AKTARIMLAR: RefCell<Option<aktarimlar::Paylasimli>> = const { RefCell::new(None) };
}

fn aktarimlarla<R>(f: impl FnOnce(&mut aktarimlar::Aktarimlar) -> R) -> Option<R> {
    AKTARIMLAR.with(|c| c.borrow().as_ref().map(|c| f(&mut c.borrow_mut())))
}

fn agla<R>(f: impl FnOnce(&mut ag::Ag) -> R) -> Option<R> {
    ag::AG.with(|a| a.borrow().as_ref().map(|a| f(&mut a.borrow_mut())))
}

thread_local! {
    static AYAR_EKRANI: RefCell<Option<ayar_ekrani::AyarEkrani>> = const { RefCell::new(None) };
}

fn ayarlarla<R>(f: impl FnOnce(&mut ayar_ekrani::AyarEkrani) -> R) -> Option<R> {
    AYAR_EKRANI.with(|a| a.borrow_mut().as_mut().map(f))
}

fn ayar_bolumu(bolum: &str) -> bool {
    bolum == "ayarlar" || bolum == "gelistirici"
}

fn ag_bolumu(bolum: &str) -> bool {
    bolum == "ag-paneli" || bolum == "ag-testi"
}

/// Ağ panelinden bir cihazla Ağ testine geçer.
fn teste_git(p: &AnaPencere, sahne: &kup_sahnesi::Paylasimli, id: EndpointId) {
    kup_sahnesi::bolume_gec(p, sahne, kup_menu::Yon::Alt, 1);
    agla(|a| a.ac(p, true, Some(id)));
}

/// Bölüm kimliği bu denetçilerden birine mi ait?
fn aktarim_bolumu(bolum: &str) -> bool {
    bolum == "dosya-gonder" || bolum == "aktarim-gecmisi"
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (ayarlar, uyari) = Ayarlar::yukle_veya_varsayilan(&veri_klasoru().join("ayarlar.toml"));
    if let Some(u) = uyari {
        kayit!("Uyarı: {u} — varsayılan ayarlarla devam ediliyor.");
    }
    let benim_adim = cihaz_adi(&ayarlar.genel.ad);
    let kendi_durum = Durum::ayardan(&ayarlar.genel.acilis_durumu);
    let rehber_yolu = veri_klasoru().join("kisiler.toml");
    let rehber = Rehber::yukle(&rehber_yolu).unwrap_or_else(|e| {
        kayit!("Uyarı: {e} — kişiler listesi boş başlatılıyor.");
        Rehber::default()
    });

    // 3D küp için Slint'in wgpu ile çizmesi gerekir.
    // Ekran kartıyla açılamazsa (sürücü sorunu vb.) "uyumlu mod": pencere normal çizilir,
    // küp ayrı bir wgpu cihazında (gerekirse işlemciyle) çizilip resim olarak gösterilir.
    let wgpu_sec = || {
        slint::BackendSelector::new()
            .require_wgpu_30(slint::wgpu_30::WGPUConfiguration::default())
            .select()
    };
    kayit::dosyaya_yaz(&veri_klasoru().join("tirtil-gunluk.txt"));
    kayit!("Tırtıl {} başlıyor ({} / {}).", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);
    match tirtil_net::yerel_ip() {
        Some(ip) => kayit!("Ev ağındaki adresim: {ip}"),
        None => kayit!("Uyarı: ev ağı adresi bulunamadı (ağa bağlı değil mi?)"),
    }
    // Teşhis için: TIRTIL_UYUMLU=1 verilirse ekran kartı yolu denenmez, uyumlu mod kullanılır.
    let uyumlu_iste = std::env::var("TIRTIL_UYUMLU").is_ok_and(|v| v == "1");
    let dogrudan = match if uyumlu_iste { Err(slint::PlatformError::Other("TIRTIL_UYUMLU=1".into())) } else { wgpu_sec() } {
        Ok(()) => {
            kayit!("Çizim: ekran kartı (wgpu, doğrudan).");
            true
        }
        Err(e) => {
            kayit!("Uyarı: ekran kartıyla pencere açılamadı ({e}); uyumlu moda geçiliyor.");
            false
        }
    };

    // Ağ katmanı: ayrı tokio çalışma ortamı.
    let rt = tokio::runtime::Runtime::new()?;
    let (olay_tx, mut olay_rx) = mpsc::channel::<Olay>(64);
    let dugum = rt.block_on(Dugum::baslat(
        anahtari_yukle(),
        ayarlar.ag.lan_kesfi,
        kendi_durum != Durum::Gorunmez,
        benim_adim.clone(),
        olay_tx,
    ))?;
    anahtari_kaydet(dugum.gizli_anahtar());
    dugum.indirme_klasoru_ayarla(indirme_klasoru(&ayarlar));
    dugum.yeniden_deneme_ayarla(ayarlar.aktarim.yeniden_deneme);
    for k in &rehber.kisiler {
        if let Ok(id) = k.id.parse::<EndpointId>() {
            dugum.guvenilir(id, k.tur == tirtil_contacts::Tur::BenimCihazim && !k.engelli);
        }
    }
    // Sadece eşleşmiş ve engellenmemiş cihazlardan mesaj kabul edilir.
    dugum.izinleri_ayarla(rehber.izinli_idler().filter_map(|i| i.parse::<EndpointId>().ok()));
    for k in rehber.kisiler.iter().filter(|k| k.engelli) {
        if let Ok(id) = k.id.parse::<EndpointId>() {
            rt.block_on(dugum.engelle(id, true));
        }
    }

    let pencere = AnaPencere::new()?;
    // Geliştirici: TIRTIL_TEST_TUSLAR verilmişse açılış atlanır (testler menüden başlar).
    let test_modu = std::env::var("TIRTIL_TEST_TUSLAR").is_ok();
    let muzik_dosyasi = ayarlar.ses.acilis_muzigi_dosyasi.trim();
    let acilis_ayari = kup_sahnesi::AcilisAyari {
        animasyon: ayarlar.acilis.animasyon && !test_modu,
        muzik: ayarlar.acilis.muzik,
        ses_duzeyi: ayarlar.acilis.ses_duzeyi as f32,
        muzik_dosyasi: (!muzik_dosyasi.is_empty()).then(|| std::path::PathBuf::from(muzik_dosyasi)),
    };
    let sahne = kup_sahnesi::KupSahnesi::kur(&pencere, dogrudan, acilis_ayari);
    pencere.global::<Tema>().set_yazi_tipi(ayarlar.gorunum.yazi_tipi.as_str().into());
    bildirim::kur(&pencere, &ayarlar.bildirim, &ayarlar.gorunum.yazi_tipi);
    for h in kup_sahnesi::sesleri_uygula(&ayarlar.ses) {
        kayit!("Uyarı: ses dosyası okunamadı — {h}");
    }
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
    cihazlar::PENCERE.with(|w| *w.borrow_mut() = Some(pencere.as_weak()));
    let denetci = cihazlar::Cihazlar::yeni(
        &pencere,
        rehber,
        rehber_yolu,
        dugum.clone(),
        rt.handle().clone(),
        ayarlar.ag.lan_kesfi,
        kendi_durum,
    );
    CIHAZLAR.with(|c| *c.borrow_mut() = Some(denetci));
    cihazlar_baglan(&pencere, &sahne);
    let sinir = aktarim_siniri(&ayarlar);
    let aktarim = aktarimlar::Aktarimlar::yeni(
        &pencere,
        dugum.clone(),
        veri_klasoru().join("aktarimlar.toml"),
        sinir,
        Box::new(|id| cihazlarla(|c| c.gorunen_ad(id)).flatten()),
        Box::new(|| cihazlarla(|c| c.alicilar()).unwrap_or_default()),
    );
    AKTARIMLAR.with(|c| *c.borrow_mut() = Some(aktarim));
    aktarimlar_baglan(&pencere);
    AYAR_EKRANI.with(|a| {
        *a.borrow_mut() =
            Some(ayar_ekrani::AyarEkrani::yeni(ayarlar.clone(), veri_klasoru().join("ayarlar.toml"), dugum.clone()))
    });
    {
        let v = pencere.global::<AyarVeri>();
        let z = pencere.as_weak();
        v.on_satir_tikla(move |i| {
            if let Some(p) = z.upgrade() {
                ayarlarla(|a| a.satir_tikla(&p, i.max(0) as usize));
            }
        });
        let z = pencere.as_weak();
        v.on_ok_tikla(move |i, yon| {
            if let Some(p) = z.upgrade() {
                ayarlarla(|a| a.ok_tikla(&p, i.max(0) as usize, yon));
            }
        });
        let z = pencere.as_weak();
        v.on_secenek_tikla(move |i| {
            if let Some(p) = z.upgrade() {
                ayarlarla(|a| a.secenek_tikla(&p, i.max(0) as usize));
            }
        });
        let z = pencere.as_weak();
        v.on_metin_bitti(move |m| {
            if let Some(p) = z.upgrade() {
                ayarlarla(|a| a.metin_bitti(&p, &m));
            }
        });
    }
    ag::Ag::kur(
        dugum.clone(),
        rt.handle().clone(),
        veri_klasoru().join("ag_testleri.toml"),
        Box::new(|| cihazlarla(|c| c.ag_ozeti()).unwrap_or((Durum::Cevrimici, false, Vec::new()))),
        Box::new(|| aktarimlarla(|a| a.ozet()).unwrap_or((0, 0.0))),
    );
    {
        let v = pencere.global::<AgVeri>();
        let z = pencere.as_weak();
        v.on_satir_tikla(move |i| {
            if let Some(p) = z.upgrade() {
                agla(|a| a.satir_tikla(&p, i.max(0) as usize));
            }
        });
        let z = pencere.as_weak();
        let sahne = sahne.clone();
        v.on_eylem_tikla(move |i| {
            let Some(p) = z.upgrade() else { return };
            if let Some(ag::Sonuc::TesteGit(id)) = agla(|a| a.eylem_tikla(&p, i.max(0) as usize)) {
                teste_git(&p, &sahne, id);
            }
        });
    }

    pencere.set_sohbet(format!("Tırtıl'a hoş geldin, {benim_adim}.").into());
    let kendi_id = dugum.id().fmt_short().to_string();
    pencere.set_durum_yazisi(format!("Bu cihaz: {kendi_id} · Ev ağı").into());

    // Klavye → küp menü
    {
        let zayif = pencere.as_weak();
        let sahne_fare = sahne.clone();
        let sahne = sahne.clone();
        pencere.on_tus(move |metin| tus_isle(&zayif, &sahne, &metin));
        {
            let zayif = pencere.as_weak();
            let sahne = sahne_fare.clone();
            pencere.on_onizleme_tikla(move |i| {
                // Seç, sonra Enter'ı klavyeyle aynı yoldan işle: bölümün denetçisi de kurulur.
                if kup_sahnesi::onizleme_sec(&sahne, i.max(0) as usize) {
                    tus_isle(&zayif, &sahne, &char::from(slint::platform::Key::Return).to_string());
                }
            });
        }
        // Ekrandaki A/B simgelerine tıklama = o tuşa basma.
        {
            let zayif = pencere.as_weak();
            let sahne = sahne_fare.clone();
            pencere.global::<Tuslar>().on_bas(move |metin| tus_isle(&zayif, &sahne, &metin));
        }
        // Gamepad: her tuş klavyedeki karşılığı gibi işlenir; simgeler takılı kumandaya göre değişir.
        {
            let zayif = pencere.as_weak();
            let sahne = sahne_fare.clone();
            let zayif2 = pencere.as_weak();
            gamepad::ayarla(&ayarlar.gamepad);
            gamepad::baslat(
                move |metin| tus_isle(&zayif, &sahne, metin),
                move |tur| {
                    if let Some(p) = zayif2.upgrade() {
                        let t = p.global::<Tema>();
                        let renk = |r, g, b| slint::Color::from_rgb_u8(r, g, b);
                        match tur {
                            gamepad::Tur::Xbox => {
                                t.set_onay_simge("A".into());
                                t.set_geri_simge("B".into());
                                t.set_a_tusu(renk(0x2F, 0xA8, 0x4F));
                                t.set_b_tusu(renk(0xC8, 0x37, 0x4A));
                            }
                            gamepad::Tur::PlayStation => {
                                t.set_onay_simge("✕".into());
                                t.set_geri_simge("○".into());
                                t.set_a_tusu(renk(0x4F, 0x74, 0xD0));
                                t.set_b_tusu(renk(0xD0, 0x45, 0x5A));
                            }
                            gamepad::Tur::Nintendo => {
                                t.set_onay_simge("A".into());
                                t.set_geri_simge("B".into());
                                t.set_a_tusu(renk(0x5A, 0x5A, 0x66));
                                t.set_b_tusu(renk(0x5A, 0x5A, 0x66));
                            }
                        }
                    }
                },
            );
        }
        // Farenin yan tuşları: geri / ileri (bütün programda, tarayıcıdaki gibi).
        {
            use slint::winit_030::{winit, EventResult, WinitWindowAccessor};
            let zayif = pencere.as_weak();
            let sahne = sahne_fare.clone();
            pencere.window().on_winit_window_event(move |_, olay| {
                if let winit::event::WindowEvent::MouseInput {
                    state: winit::event::ElementState::Pressed,
                    button,
                    ..
                } = olay
                {
                    let geri = matches!(button, winit::event::MouseButton::Back);
                    let ileri = matches!(button, winit::event::MouseButton::Forward);
                    if geri || ileri {
                        let zayif = zayif.clone();
                        let sahne = sahne.clone();
                        // Olay döngüsünden çıkıp işle (iç içe çağrı olmasın).
                        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
                            if geri {
                                tus_isle(&zayif, &sahne, &char::from(slint::platform::Key::Escape).to_string());
                            } else if let Some(p) = zayif.upgrade() {
                                kup_sahnesi::ileri(&p, &sahne);
                                bolum_denetcisini_ac(&p);
                            }
                        });
                        return EventResult::PreventDefault;
                    }
                }
                EventResult::Propagate
            });
        }
        {
            let zayif = pencere.as_weak();
            let sahne = sahne_fare;
            pencere.on_fare(move |tur, x, y| {
                if let Some(p) = zayif.upgrade() {
                    kup_sahnesi::fare(&p, &sahne, tur, x, y);
                }
            });
        }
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
                sohbete_ekle(&p, "*** Önce soldaki listeden bir kişi seç. ***");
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
        rt.spawn(async move {
            while let Some(olay) = olay_rx.recv().await {
                let devam = zayif.upgrade_in_event_loop(move |p| olayi_isle(&p, olay)).is_ok();
                if !devam {
                    break;
                }
            }
        });
    }

    pencere.invoke_menu_odak();

    // Geliştirici aracı: TIRTIL_TEST_TUSLAR="sag,onay,asagi,onay" — açılışta tuşları sırayla uygular
    // (otomatik görsel testler için). Her tuş arasında 700 ms beklenir. Tuşlar klavyeyle aynı
    // yoldan geçer. Rakamlar ("4") ve "sil" de kullanılabilir; "yaz=Metin" açık takma ad kutusuna
    // metni yazıp Enter'a basar.
    if let Ok(dizi) = std::env::var("TIRTIL_TEST_TUSLAR") {
        use slint::platform::Key;
        for (i, ad) in dizi.split(',').enumerate() {
            let metin: String = match ad.trim() {
                "yukari" => char::from(Key::UpArrow).into(),
                "asagi" => char::from(Key::DownArrow).into(),
                "sol" => char::from(Key::LeftArrow).into(),
                "sag" => char::from(Key::RightArrow).into(),
                "onay" => char::from(Key::Return).into(),
                "geri" => char::from(Key::Escape).into(),
                "sil" => char::from(Key::Backspace).into(),
                r if r.len() == 1 && r.chars().all(|c| c.is_ascii_digit()) => r.into(),
                r if r.starts_with("dosya=") => {
                    let yol = PathBuf::from(&r["dosya=".len()..]);
                    let zayif = pencere.as_weak();
                    slint::Timer::single_shot(std::time::Duration::from_millis(1500 + 700 * i as u64), move || {
                        if let Some(p) = zayif.upgrade() {
                            aktarimlarla(|a| a.ekle(&p, vec![yol]));
                        }
                    });
                    continue;
                }
                r if r.starts_with("yaz=") => {
                    let metin = r["yaz=".len()..].to_string();
                    let zayif = pencere.as_weak();
                    slint::Timer::single_shot(std::time::Duration::from_millis(1500 + 700 * i as u64), move || {
                        if let Some(p) = zayif.upgrade() {
                            let v = p.global::<CihazVeri>();
                            v.set_takma_ad(metin.as_str().into());
                            v.invoke_takma_ad_bitti(metin.as_str().into());
                        }
                    });
                    continue;
                }
                _ => continue,
            };
            let zayif = pencere.as_weak();
            let sahne = sahne.clone();
            slint::Timer::single_shot(std::time::Duration::from_millis(1500 + 700 * i as u64), move || {
                tus_isle(&zayif, &sahne, &metin);
            });
        }
    }
    pencere.run()?;
    rt.block_on(dugum.kapat());
    Ok(())
}

/// Klavyeden (ya da test aracından) gelen bir tuş.
/// "Arkadaşlar ve cihazlar" açıksa önce o bölüm işler; bölüm "menüye dön" derse küp menüye geçer.
/// Açık bölümün denetçisini kurar (klavye dışındaki yollarla bölüme girilince).
fn bolum_denetcisini_ac(p: &AnaPencere) {
    if p.get_ekran() != 2 {
        return;
    }
    let bolum = p.get_bolum();
    if bolum == "cihazlar" {
        cihazlarla(|c| c.ac(p));
    } else if aktarim_bolumu(&bolum) {
        aktarimlarla(|a| a.ac(p, bolum == "aktarim-gecmisi"));
    } else if ayar_bolumu(&bolum) {
        ayarlarla(|a| a.ac(p, bolum == "gelistirici"));
    } else if ag_bolumu(&bolum) {
        agla(|a| a.ac(p, bolum == "ag-testi", None));
    }
}

fn tus_isle(zayif: &slint::Weak<AnaPencere>, sahne: &kup_sahnesi::Paylasimli, metin: &str) {
    let Some(p) = zayif.upgrade() else { return };
    // Gelen dosya teklifi açıksa tuşlar önce ona gider.
    if aktarimlarla(|a| a.teklif_acik()).unwrap_or(false) {
        aktarimlarla(|a| a.teklif_tus(&p, metin));
        return;
    }
    let onceki_bolum = p.get_bolum();
    let aktarimda = p.get_ekran() == 2 && aktarim_bolumu(&onceki_bolum) && !p.get_acilis_acik();
    if aktarimda && aktarimlarla(|a| a.tus(&p, metin)).unwrap_or(false) {
        return;
    }
    let ayarda = p.get_ekran() == 2 && ayar_bolumu(&onceki_bolum) && !p.get_acilis_acik();
    if ayarda && ayarlarla(|a| a.tus(&p, metin)).unwrap_or(false) {
        return;
    }
    let agda = p.get_ekran() == 2 && ag_bolumu(&onceki_bolum) && !p.get_acilis_acik();
    if agda {
        match agla(|a| a.tus(&p, metin)) {
            Some(ag::Sonuc::Islendi) => return,
            Some(ag::Sonuc::TesteGit(id)) => {
                teste_git(&p, sahne, id);
                return;
            }
            Some(ag::Sonuc::MenuyeDon) | None => {}
        }
    }
    let bolumde = p.get_ekran() == 2 && onceki_bolum == "cihazlar" && !p.get_acilis_acik();
    if bolumde {
        match cihazlarla(|c| c.tus(&p, metin)) {
            Some(cihazlar::Sonuc::Islendi) => return,
            Some(cihazlar::Sonuc::SohbeteGit(id)) => {
                sohbete_git(&p, sahne, id);
                return;
            }
            Some(cihazlar::Sonuc::MenuyeDon) | None => {}
        }
    }
    if let Some(t) = kup_sahnesi::tus_cevir(metin) {
        kup_sahnesi::tusa_bas(&p, sahne, t);
    }
    if p.get_ekran() == 2 && p.get_bolum() == "cihazlar" && !bolumde {
        cihazlarla(|c| c.ac(&p));
    }
    let bolum = p.get_bolum();
    if p.get_ekran() == 2 && aktarim_bolumu(&bolum) && (!aktarimda || bolum != onceki_bolum) {
        aktarimlarla(|a| a.ac(&p, bolum == "aktarim-gecmisi"));
    }
    if p.get_ekran() == 2 && ayar_bolumu(&bolum) && (!ayarda || bolum != onceki_bolum) {
        ayarlarla(|a| a.ac(&p, bolum == "gelistirici"));
    }
    if p.get_ekran() == 2 && ag_bolumu(&bolum) && (!agda || bolum != onceki_bolum) {
        agla(|a| a.ac(&p, bolum == "ag-testi", None));
    }
}

fn sohbete_git(p: &AnaPencere, sahne: &kup_sahnesi::Paylasimli, id: String) {
    p.set_secili_id(id.into());
    kup_sahnesi::bolume_gec(p, sahne, kup_menu::Yon::Ust, 0);
}

/// Bölümdeki fare tıklamalarını denetçiye bağlar.
fn cihazlar_baglan(p: &AnaPencere, sahne: &kup_sahnesi::Paylasimli) {
    let v = p.global::<CihazVeri>();
    {
        let zayif = p.as_weak();
        v.on_satir_tikla(move |i| {
            if let Some(p) = zayif.upgrade() {
                cihazlarla(|c| c.satir_tikla(&p, i.max(0) as usize));
            }
        });
    }
    {
        let zayif = p.as_weak();
        let sahne = sahne.clone();
        v.on_eylem_tikla(move |i| {
            let Some(p) = zayif.upgrade() else { return };
            if let Some(cihazlar::Sonuc::SohbeteGit(id)) = cihazlarla(|c| c.eylem_tikla(&p, i.max(0) as usize)) {
                sohbete_git(&p, &sahne, id);
            }
        });
    }
    {
        let zayif = p.as_weak();
        v.on_secenek_tikla(move |i| {
            if let Some(p) = zayif.upgrade() {
                cihazlarla(|c| c.secenek_tikla(&p, i.max(0) as usize));
            }
        });
    }
    {
        let zayif = p.as_weak();
        v.on_hane_tikla(move |i| {
            if let Some(p) = zayif.upgrade() {
                cihazlarla(|c| c.hane_tikla(&p, i.max(0) as usize));
            }
        });
    }
    {
        let zayif = p.as_weak();
        v.on_takma_ad_bitti(move |metin| {
            if let Some(p) = zayif.upgrade() {
                cihazlarla(|c| c.takma_ad_bitti(&p, &metin));
            }
        });
    }
}

/// Dosya gönder / geçmiş bölümündeki ve teklif penceresindeki fare tıklamaları.
fn aktarimlar_baglan(p: &AnaPencere) {
    let v = p.global::<AktarimVeri>();
    let z = p.as_weak();
    v.on_satir_tikla(move |i| {
        if let Some(p) = z.upgrade() {
            aktarimlarla(|a| a.satir_tikla(&p, i.max(0) as usize));
        }
    });
    let z = p.as_weak();
    v.on_eylem_tikla(move |i| {
        if let Some(p) = z.upgrade() {
            aktarimlarla(|a| a.eylem_tikla(&p, i.max(0) as usize));
        }
    });
    let z = p.as_weak();
    v.on_yeni_tikla(move |i| {
        if let Some(p) = z.upgrade() {
            aktarimlarla(|a| a.yeni_tikla(&p, i.max(0) as usize));
        }
    });
    let z = p.as_weak();
    v.on_secenek_tikla(move |i| {
        if let Some(p) = z.upgrade() {
            aktarimlarla(|a| a.secenek_tikla(&p, i.max(0) as usize));
        }
    });
    let z = p.as_weak();
    p.global::<TeklifVeri>().on_tikla(move |i| {
        if let Some(p) = z.upgrade() {
            aktarimlarla(|a| a.teklif_tikla(&p, i.max(0) as usize));
        }
    });
}

fn olayi_isle(p: &AnaPencere, olay: Olay) {
    match &olay {
        Olay::MesajGeldi { kimden, mesaj } => {
            let ad = cihazlarla(|c| c.gorunen_ad(kimden)).flatten().unwrap_or_else(|| mesaj.gonderen_adi.clone());
            sohbete_ekle(p, &format!("{ad}: {}", mesaj.metin));
            let onizleme = bildirim::mesaj_onizleme();
            bildirim::goster(bildirim::Tur::Mesaj, &ad, if onizleme { &mesaj.metin } else { "Yeni mesaj" });
        }
        Olay::EslesmemisReddedildi { id } => {
            kayit!("Eşleşmemiş cihazdan gelen bağlantı reddedildi: {}", id.fmt_short());
        }
        Olay::Hata(e) => kayit!("Ağ hatası: {e}"),
        _ => {}
    }
    cihazlarla(|c| c.olay(p, &olay));
    aktarimlarla(|a| a.olay(p, &olay));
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
/// Ayarlardaki yazı tipini arayüze uygular.
pub fn yazi_tipini_uygula(ayarlar: &Ayarlar) {
    cihazlar::PENCERE.with(|w| {
        if let Some(p) = w.borrow().as_ref().and_then(|z| z.upgrade()) {
            p.global::<Tema>().set_yazi_tipi(ayarlar.gorunum.yazi_tipi.as_str().into());
        }
    });
}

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
            kayit!("Uyarı: cihaz kimliği kaydedilemedi: {e}");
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
