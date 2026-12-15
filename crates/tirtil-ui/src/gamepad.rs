//! Gamepad (oyun kumandası) desteği: Xbox, PlayStation, Nintendo Switch Pro ve diğerleri.
//!
//! Ayrı bir iş parçacığında gamepad olayları dinlenir; her basış, klavyedeki karşılığı
//! (yön okları, Enter, Esc) olarak arayüz iş parçacığına gönderilir. Böylece programın her
//! yeri gamepad'le klavyeyle olduğu gibi kullanılır.
//!
//! Tür (Xbox / PlayStation / Nintendo) otomatik tanınır; ayarlardan elle de seçilebilir.
//! Türe göre ekrandaki tuş simgeleri değişir ve Nintendo'da onay/geri tuşlarının yeri
//! (A sağda, B altta) doğru eşlenir.

use std::cell::RefCell;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gilrs::{Axis, Button, EventType, Gilrs};

/// Gamepad ailesi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tur {
    Xbox,
    PlayStation,
    Nintendo,
}

impl Tur {
    pub fn ad(self) -> &'static str {
        match self {
            Tur::Xbox => "Xbox",
            Tur::PlayStation => "PlayStation",
            Tur::Nintendo => "Nintendo",
        }
    }

    pub fn ayardan(s: &str) -> Option<Tur> {
        match s {
            "xbox" => Some(Tur::Xbox),
            "playstation" => Some(Tur::PlayStation),
            "nintendo" => Some(Tur::Nintendo),
            _ => None,
        }
    }
}

/// Üretici kimliği ve addan gamepad ailesini tahmin eder.
pub fn tur_bul(ad: &str, uretici: Option<u16>) -> Tur {
    match uretici {
        Some(0x054c) => return Tur::PlayStation, // Sony
        Some(0x057e) => return Tur::Nintendo,    // Nintendo
        Some(0x045e) => return Tur::Xbox,        // Microsoft
        _ => {}
    }
    let a = ad.to_lowercase();
    if ["dualsense", "dualshock", "playstation", "ps4", "ps5", "wireless controller"].iter().any(|k| a.contains(k)) {
        Tur::PlayStation
    } else if ["nintendo", "switch", "pro controller", "joy-con"].iter().any(|k| a.contains(k)) {
        Tur::Nintendo
    } else {
        Tur::Xbox
    }
}

/// Programın gördüğü gamepad ayarları (ayar ekranı değiştirince güncellenir).
#[derive(Debug, Clone)]
pub struct Ayar {
    pub acik: bool,
    /// `None`: otomatik.
    pub tur: Option<Tur>,
    pub olu_bolge: f32,
}

static AYAR: Mutex<Option<Ayar>> = Mutex::new(None);
/// Şu an bağlı gamepad: adı ve tanınan ailesi.
static BAGLI: Mutex<Option<(String, Tur)>> = Mutex::new(None);

pub fn ayarla(a: &tirtil_settings::Gamepad) {
    if let Ok(mut x) = AYAR.lock() {
        *x = Some(Ayar { acik: a.acik, tur: Tur::ayardan(&a.tur), olu_bolge: a.olu_bolge.clamp(0.1, 0.6) as f32 });
    }
    simgeleri_guncelle();
}

fn ayar() -> Ayar {
    AYAR.lock().ok().and_then(|a| a.clone()).unwrap_or(Ayar { acik: true, tur: None, olu_bolge: 0.35 })
}

/// Bağlı gamepad'in adı ve ailesi (ayarlarda göstermek için).
pub fn bagli() -> Option<(String, Tur)> {
    BAGLI.lock().ok().and_then(|b| b.clone())
}

/// Geçerli aile: ayarda seçiliyse o, değilse bağlı gamepad'inki, o da yoksa Xbox.
pub fn gecerli_tur() -> Tur {
    ayar().tur.or_else(|| bagli().map(|(_, t)| t)).unwrap_or(Tur::Xbox)
}

type TusIsleyici = Option<Box<dyn Fn(&str)>>;
type SimgeIsleyici = Option<Box<dyn Fn(Tur)>>;

thread_local! {
    /// Arayüz iş parçacığında tuşu işleyen fonksiyon (main kurar).
    static ISLEYICI: RefCell<TusIsleyici> = const { RefCell::new(None) };
    /// Tuş simgelerini güncelleyen fonksiyon (main kurar).
    static SIMGELER: RefCell<SimgeIsleyici> = const { RefCell::new(None) };
}

/// Arayüz tarafını bağlar ve dinleyici iş parçacığını başlatır.
pub fn baslat(isleyici: impl Fn(&str) + 'static, simgeler: impl Fn(Tur) + 'static) {
    ISLEYICI.with(|i| *i.borrow_mut() = Some(Box::new(isleyici)));
    SIMGELER.with(|i| *i.borrow_mut() = Some(Box::new(simgeler)));
    simgeleri_guncelle();
    let _ = std::thread::Builder::new().name("tirtil-gamepad".into()).spawn(dinle);
}

fn simgeleri_guncelle() {
    let tur = gecerli_tur();
    // Arayüz iş parçacığında değilsek oraya gönder.
    let _ = slint::invoke_from_event_loop(move || {
        SIMGELER.with(|s| {
            if let Some(f) = s.borrow().as_ref() {
                f(tur)
            }
        })
    });
}

fn gonder(tus: String) {
    let _ = slint::invoke_from_event_loop(move || {
        ISLEYICI.with(|i| {
            if let Some(f) = i.borrow().as_ref() {
                f(&tus)
            }
        })
    });
}

fn tus_metni(k: slint::platform::Key) -> String {
    char::from(k).to_string()
}

/// Basılı tutulan bir yönün tekrar zamanlaması (ilk tekrar 0,4 sn, sonra 0,13 sn'de bir).
struct Tekrar {
    yon: Option<slint::platform::Key>,
    sonraki: Instant,
}

impl Tekrar {
    fn bas(&mut self, yon: Option<slint::platform::Key>) {
        if yon == self.yon {
            return;
        }
        self.yon = yon;
        if let Some(y) = yon {
            gonder(tus_metni(y));
            self.sonraki = Instant::now() + Duration::from_millis(400);
        }
    }

    fn zaman(&mut self) {
        if let Some(y) = self.yon {
            if Instant::now() >= self.sonraki {
                gonder(tus_metni(y));
                self.sonraki = Instant::now() + Duration::from_millis(130);
            }
        }
    }
}

/// Analog çubuk konumundan yön (ölü bölge dışındaysa).
pub fn cubuk_yonu(x: f32, y: f32, olu: f32) -> Option<slint::platform::Key> {
    use slint::platform::Key;
    if x.abs() < olu && y.abs() < olu {
        return None;
    }
    Some(if x.abs() > y.abs() {
        if x > 0.0 { Key::RightArrow } else { Key::LeftArrow }
    } else if y > 0.0 {
        Key::UpArrow
    } else {
        Key::DownArrow
    })
}

/// Hangi tuşun onay, hangisinin geri olduğu (Nintendo'da yerleri farklıdır).
pub fn eylem(tus: Button, tur: Tur) -> Option<slint::platform::Key> {
    use slint::platform::Key;
    let (onay, geri) = match tur {
        Tur::Nintendo => (Button::East, Button::South),
        _ => (Button::South, Button::East),
    };
    Some(match tus {
        t if t == onay => Key::Return,
        t if t == geri => Key::Escape,
        Button::Start => Key::Return,
        Button::Select => Key::Escape,
        _ => return None,
    })
}

fn dinle() {
    let mut g = match Gilrs::new() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("Gamepad başlatılamadı: {e}");
            return;
        }
    };
    let bagliyi_bul = |g: &Gilrs| {
        let ilk = g.gamepads().next().map(|(_, p)| (p.name().to_string(), tur_bul(p.name(), p.vendor_id())));
        if let Ok(mut b) = BAGLI.lock() {
            *b = ilk;
        }
        simgeleri_guncelle();
    };
    bagliyi_bul(&g);
    let mut dpad = Tekrar { yon: None, sonraki: Instant::now() };
    let mut cubuk = Tekrar { yon: None, sonraki: Instant::now() };
    let (mut x, mut y) = (0.0f32, 0.0f32);
    loop {
        while let Some(olay) = g.next_event() {
            let a = ayar();
            if !a.acik {
                continue;
            }
            use slint::platform::Key;
            match olay.event {
                EventType::Connected | EventType::Disconnected => bagliyi_bul(&g),
                EventType::ButtonPressed(b, _) => match b {
                    Button::DPadUp => dpad.bas(Some(Key::UpArrow)),
                    Button::DPadDown => dpad.bas(Some(Key::DownArrow)),
                    Button::DPadLeft => dpad.bas(Some(Key::LeftArrow)),
                    Button::DPadRight => dpad.bas(Some(Key::RightArrow)),
                    _ => {
                        let tur = a.tur.unwrap_or_else(|| {
                            let p = g.gamepad(olay.id);
                            tur_bul(p.name(), p.vendor_id())
                        });
                        if let Some(k) = eylem(b, tur) {
                            gonder(tus_metni(k));
                        }
                    }
                },
                EventType::ButtonReleased(b, _) => {
                    if matches!(b, Button::DPadUp | Button::DPadDown | Button::DPadLeft | Button::DPadRight) {
                        dpad.bas(None);
                    }
                }
                EventType::AxisChanged(ax, v, _) => {
                    match ax {
                        Axis::LeftStickX => x = v,
                        Axis::LeftStickY => y = v,
                        _ => continue,
                    }
                    cubuk.bas(cubuk_yonu(x, y, a.olu_bolge));
                }
                _ => {}
            }
        }
        dpad.zaman();
        cubuk.zaman();
        std::thread::sleep(Duration::from_millis(8));
    }
}

#[cfg(test)]
mod testler {
    use super::*;
    use slint::platform::Key;

    #[test]
    fn aile_tanima() {
        assert_eq!(tur_bul("Xbox Wireless Controller", Some(0x045e)), Tur::Xbox);
        assert_eq!(tur_bul("DualSense Wireless Controller", Some(0x054c)), Tur::PlayStation);
        assert_eq!(tur_bul("Pro Controller", Some(0x057e)), Tur::Nintendo);
        assert_eq!(tur_bul("Wireless Controller", None), Tur::PlayStation);
        assert_eq!(tur_bul("Nintendo Switch Pro Controller", None), Tur::Nintendo);
        assert_eq!(tur_bul("Bilinmeyen kumanda", None), Tur::Xbox);
    }

    #[test]
    fn nintendo_onay_geri_yer_degistirir() {
        assert_eq!(eylem(Button::South, Tur::Xbox), Some(Key::Return));
        assert_eq!(eylem(Button::East, Tur::Xbox), Some(Key::Escape));
        assert_eq!(eylem(Button::East, Tur::Nintendo), Some(Key::Return));
        assert_eq!(eylem(Button::South, Tur::Nintendo), Some(Key::Escape));
        assert_eq!(eylem(Button::South, Tur::PlayStation), Some(Key::Return));
    }

    #[test]
    fn cubuk_olu_bolge() {
        assert_eq!(cubuk_yonu(0.2, 0.1, 0.35), None);
        assert_eq!(cubuk_yonu(0.9, 0.2, 0.35), Some(Key::RightArrow));
        assert_eq!(cubuk_yonu(-0.1, -0.8, 0.35), Some(Key::DownArrow));
        assert_eq!(cubuk_yonu(0.0, 0.7, 0.35), Some(Key::UpArrow));
    }
}
