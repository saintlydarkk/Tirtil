//! Geliştirici aracı: ev ağındaki ilk Tırtıl cihazını bulur, gösterdiği kodla eşleşir ve
//! ona bir test mesajı gönderir.
//!
//! Kullanım:  cargo run -p tirtil-net --example test_mesaji -- 482917 "mesaj metni"
//! (İlk değer: karşı cihazda "Yeni cihaz eşleştir" ekranında görünen 6 haneli kod.)

use std::time::Duration;
use tirtil_net::{Dugum, Mesaj, Olay};
use tokio::sync::mpsc;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let kod = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("eşleştirme kodu gerekli"))?;
    let metin = std::env::args().nth(2).unwrap_or_else(|| "Test mesajı".into());
    let (tx, mut rx) = mpsc::channel(16);
    let dugum = Dugum::baslat(None, true, true, "Test aracı".into(), tx).await?;
    println!("Ev ağında Tırtıl cihazı aranıyor... (en fazla 20 sn)");

    let hedef = tokio::time::timeout(Duration::from_secs(20), async {
        while let Some(olay) = rx.recv().await {
            if let Olay::CihazBulundu { id, .. } = olay {
                return Some(id);
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
    .ok_or_else(|| anyhow::anyhow!("cihaz bulunamadı"))?;

    println!("Bulundu: {}. Eşleşiliyor...", hedef.fmt_short());
    let ad = dugum.eslesme_baslat(hedef, &kod).await.map_err(|e| anyhow::anyhow!(e))?;
    println!("Eşleşildi: {ad}");
    dugum.gonder(hedef, &Mesaj::yeni("Test aracı", metin)).await?;
    println!("Gönderildi.");
    tokio::time::sleep(Duration::from_millis(500)).await;
    dugum.kapat().await;
    Ok(())
}
