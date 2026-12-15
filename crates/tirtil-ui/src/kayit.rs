//! Program içi kayıt defteri: uyarılar ve hatalar hem konsola hem buraya yazılır,
//! Geliştirici ekranında son 300 satır görünür ve dosyaya kaydedilebilir.

use std::collections::VecDeque;
use std::sync::Mutex;

const SINIR: usize = 300;

static KAYITLAR: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
/// Kayıtların ayrıca yazıldığı günlük dosyası (sorun bildirmek için; her açılışta baştan).
static DOSYA: Mutex<Option<std::fs::File>> = Mutex::new(None);

/// Günlük dosyasını açar (veri klasöründe `tirtil-gunluk.txt`, her açılışta sıfırlanır).
pub fn dosyaya_yaz(yol: &std::path::Path) {
    if let Some(k) = yol.parent() {
        let _ = std::fs::create_dir_all(k);
    }
    if let (Ok(f), Ok(mut d)) = (std::fs::File::create(yol), DOSYA.lock()) {
        *d = Some(f);
    }
    // Açılıştan önce yazılmış satırları da dosyaya aktar.
    for satir in hepsi() {
        dosyaya(&satir);
    }
}

fn dosyaya(satir: &str) {
    use std::io::Write;
    if let Ok(mut d) = DOSYA.lock() {
        if let Some(f) = d.as_mut() {
            let _ = writeln!(f, "{satir}");
        }
    }
}

/// Bir satır yazar (herhangi bir iş parçacığından).
pub fn yaz(metin: String) {
    eprintln!("{metin}");
    let saat = {
        let sn = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // Yerel saat dilimi bilinmeden UTC gösterilir.
        format!("{:02}:{:02}:{:02} UTC", (sn / 3600) % 24, (sn / 60) % 60, sn % 60)
    };
    let satir = format!("[{saat}] {metin}");
    dosyaya(&satir);
    if let Ok(mut k) = KAYITLAR.lock() {
        k.push_back(satir);
        while k.len() > SINIR {
            k.pop_front();
        }
    }
}

/// Bütün kayıtlar (eskiden yeniye).
pub fn hepsi() -> Vec<String> {
    KAYITLAR.lock().map(|k| k.iter().cloned().collect()).unwrap_or_default()
}

pub fn temizle() {
    if let Ok(mut k) = KAYITLAR.lock() {
        k.clear();
    }
}

/// `kayit!("biçim {}", x)`: konsola ve kayıt defterine yazar.
#[macro_export]
macro_rules! kayit {
    ($($t:tt)*) => { $crate::kayit::yaz(format!($($t)*)) };
}
