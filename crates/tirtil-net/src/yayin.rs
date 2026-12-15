//! Ev ağında ikinci bulma yolu: sabit UDP portundan (47474) kısa duyurular.
//!
//! mDNS bazı ağlarda ve Windows kurulumlarında engellenebiliyor. Bu yüzden her cihaz ayrıca
//! 3 sn'de bir ağa "ben buradayım" (kimlik, ad, QUIC portu) yayını yapar ve aynı porttan dinler.
//! Ayrıca IP adresi bilinen bir cihaza doğrudan "kimsin?" sorulabilir (elle ekleme).
//!
//! Güvenlik: Duyurular yalnızca ipucudur. Bağlantıların hepsi QUIC/TLS ile karşı tarafın açık
//! anahtarına göre doğrulanır; sahte bir duyuru en fazla başarısız bir bağlantı denemesine yol açar.
//! Görünmez durumda duyuru yapılmaz ve sorulara yanıt verilmez.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use tokio::net::UdpSocket;

use crate::{Dugum, EndpointAddr, EndpointId, Olay};

pub const YAYIN_PORTU: u16 = 47474;
const IMZA: &[u8; 5] = b"TRTL1";
const ARALIK: Duration = Duration::from_secs(3);
/// Bu kadar süre duyuru gelmezse cihaz kaybolmuş sayılır.
const ZAMAN_ASIMI: Duration = Duration::from_secs(15);
const EN_UZUN: usize = 512;

#[derive(Debug, Serialize, Deserialize)]
struct Duyuru {
    id: [u8; 32],
    ad: String,
    /// Gönderenin QUIC portu.
    port: u16,
    /// true: "kimsin?" sorusu (yanıt beklenir).
    soru: bool,
}

#[derive(Default)]
pub(crate) struct YayinDurumu {
    pub gorunur: AtomicBool,
    /// Elle sorulan adreslerin bekleyen yanıtları.
    sorular: std::sync::Mutex<HashMap<IpAddr, tokio::sync::oneshot::Sender<(EndpointId, String)>>>,
    soket: std::sync::Mutex<Option<Arc<UdpSocket>>>,
}

fn soket_ac() -> Result<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    s.set_reuse_address(true)?;
    #[cfg(all(unix, not(target_os = "solaris")))]
    s.set_reuse_port(true)?;
    s.set_broadcast(true)?;
    s.set_nonblocking(true)?;
    s.bind(&SocketAddr::new(Ipv4Addr::UNSPECIFIED.into(), YAYIN_PORTU).into())
        .with_context(|| format!("UDP {YAYIN_PORTU} açılamadı"))?;
    Ok(UdpSocket::from_std(s.into())?)
}

/// Bu cihazın ev ağındaki IPv4 adresi (paket göndermeden, yönlendirme tablosundan bulunur).
pub fn yerel_ip() -> Option<Ipv4Addr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.168.255.255:9").or_else(|_| s.connect("10.255.255.255:9")).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

impl Dugum {
    fn quic_portu(&self) -> u16 {
        self.ic.endpoint.bound_sockets().iter().find(|s| s.is_ipv4()).map(|s| s.port()).unwrap_or(0)
    }

    fn duyuru(&self, soru: bool) -> Vec<u8> {
        let d = Duyuru { id: *self.id().as_bytes(), ad: self.ad(), port: self.quic_portu(), soru };
        let mut v = IMZA.to_vec();
        v.extend(postcard::to_stdvec(&d).unwrap_or_default());
        v
    }

    /// Duyuru kanalını başlatır (açılamazsa uyarı verir, program mDNS ile devam eder).
    pub(crate) fn yayin_baslat(&self, gorunur: bool) {
        self.ic.yayin.gorunur.store(gorunur, Ordering::Relaxed);
        let soket = match soket_ac() {
            Ok(s) => Arc::new(s),
            Err(e) => {
                let d = self.clone();
                tokio::spawn(async move { d.olay(Olay::Hata(format!("ikinci bulma yolu kapalı: {e:#}"))).await });
                return;
            }
        };
        *self.ic.yayin.soket.lock().expect("kilit") = Some(soket.clone());

        // Duyur
        let d = self.clone();
        let s = soket.clone();
        tokio::spawn(async move {
            let hedef = SocketAddr::new(Ipv4Addr::BROADCAST.into(), YAYIN_PORTU);
            let mut hata_bildirildi = false;
            loop {
                if d.ic.yayin.gorunur.load(Ordering::Relaxed) {
                    // Genel yayın (255.255.255.255) bazı Linux / SteamOS ağlarında dışarı çıkmaz;
                    // bu ağın kendi yayın adresine (ör. 192.168.1.255) de gönder.
                    let mut hedefler = vec![hedef];
                    if let Some(ip) = yerel_ip() {
                        let o = ip.octets();
                        hedefler.push(SocketAddr::new(Ipv4Addr::new(o[0], o[1], o[2], 255).into(), YAYIN_PORTU));
                    }
                    for h in hedefler {
                        if let Err(e) = s.send_to(&d.duyuru(false), h).await {
                            if !hata_bildirildi {
                                hata_bildirildi = true;
                                d.olay(Olay::Hata(format!("ev ağı duyurusu gönderilemedi ({h}): {e}"))).await;
                            }
                        }
                    }
                }
                tokio::time::sleep(ARALIK).await;
            }
        });

        // Dinle
        let d = self.clone();
        tokio::spawn(async move {
            let mut son: HashMap<EndpointId, Instant> = HashMap::new();
            let mut tampon = [0u8; EN_UZUN];
            let mut temizlik = tokio::time::interval(ARALIK);
            loop {
                tokio::select! {
                    alinan = soket.recv_from(&mut tampon) => {
                        let Ok((n, kimden)) = alinan else { continue };
                        let Some(govde) = tampon[..n].strip_prefix(IMZA.as_slice()) else { continue };
                        let Ok(duyuru) = postcard::from_bytes::<Duyuru>(govde) else { continue };
                        let Ok(id) = EndpointId::from_bytes(&duyuru.id) else { continue };
                        if id == d.id() {
                            continue;
                        }
                        if duyuru.soru {
                            if d.ic.yayin.gorunur.load(Ordering::Relaxed) {
                                let _ = soket.send_to(&d.duyuru(false), kimden).await;
                            }
                            continue;
                        }
                        let adres = SocketAddr::new(kimden.ip(), duyuru.port);
                        d.ic.bellek.add_endpoint_info(EndpointAddr::new(id).with_ip_addr(adres));
                        let ad: String = duyuru.ad.chars().take(crate::EN_UZUN_AD).collect();
                        if let Some(t) = d.ic.yayin.sorular.lock().expect("kilit").remove(&kimden.ip()) {
                            let _ = t.send((id, ad.clone()));
                        }
                        let yeni = son.insert(id, Instant::now()).is_none();
                        if yeni {
                            d.olay(Olay::CihazBulundu { id, ad: Some(ad).filter(|a| !a.is_empty()) }).await;
                        }
                    }
                    _ = temizlik.tick() => {
                        let eskiler: Vec<EndpointId> =
                            son.iter().filter(|(_, t)| t.elapsed() > ZAMAN_ASIMI).map(|(i, _)| *i).collect();
                        for id in eskiler {
                            son.remove(&id);
                            d.olay(Olay::CihazKayboldu { id }).await;
                        }
                    }
                }
            }
        });
    }

    /// IP adresi bilinen bir Tırtıl'a "kimsin?" diye sorar (elle ekleme). Bulunursa kimliği ve adı döner,
    /// cihaz ayrıca `CihazBulundu` olarak da bildirilir.
    pub async fn adresle_bul(&self, ip: IpAddr) -> Result<(EndpointId, String)> {
        let soket = self.ic.yayin.soket.lock().expect("kilit").clone().context("ikinci bulma yolu kapalı")?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.ic.yayin.sorular.lock().expect("kilit").insert(ip, tx);
        let soru = self.duyuru(true);
        let mut rx = rx;
        let mut sonuc = None;
        // Paket kaybolabilir: 3 kez sor, her seferinde 1 sn bekle.
        for _ in 0..3 {
            soket.send_to(&soru, SocketAddr::new(ip, YAYIN_PORTU)).await.context("gönderilemedi")?;
            if let Ok(Ok(s)) = tokio::time::timeout(Duration::from_secs(1), &mut rx).await {
                sonuc = Some(s);
                break;
            }
        }
        self.ic.yayin.sorular.lock().expect("kilit").remove(&ip);
        match sonuc {
            Some(s) => Ok(s),
            None => anyhow::bail!(
                "{ip} yanıt vermedi. O cihazda Tırtıl açık mı, Görünmez değil mi, güvenlik duvarı izin veriyor mu?"
            ),
        }
    }
}

#[cfg(test)]
mod testler {
    use super::*;
    use crate::Mesaj;
    use tokio::sync::mpsc;

    #[tokio::test(flavor = "multi_thread")]
    async fn duyuru_ile_bulunur_ve_soruya_yanit_verilir() {
        let (tx_a, mut rx_a) = mpsc::channel(64);
        let (tx_b, _rx_b) = mpsc::channel(64);
        // A ev ağı bulmasını açık başlatır (UDP 47474 dinler); B kapalı.
        let a = Dugum::baslat(None, true, true, "Masaüstü".into(), tx_a).await.unwrap();
        let b = Dugum::baslat(None, false, true, "Dizüstü".into(), tx_b).await.unwrap();
        a.izin(b.id(), true);
        b.izin(a.id(), true);

        // 1) "Kimsin?" sorusuna A yanıt verir.
        let istemci = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let soru = Duyuru { id: *b.id().as_bytes(), ad: "Dizüstü".into(), port: 1, soru: true };
        let mut paket = IMZA.to_vec();
        paket.extend(postcard::to_stdvec(&soru).unwrap());
        istemci.send_to(&paket, ("127.0.0.1", YAYIN_PORTU)).await.unwrap();
        let mut t = [0u8; EN_UZUN];
        let (n, _) = tokio::time::timeout(Duration::from_secs(3), istemci.recv_from(&mut t)).await.unwrap().unwrap();
        let yanit: Duyuru = postcard::from_bytes(t[..n].strip_prefix(IMZA.as_slice()).unwrap()).unwrap();
        assert_eq!(yanit.id, *a.id().as_bytes());
        assert_eq!(yanit.ad, "Masaüstü");
        assert!(!yanit.soru);

        // 2) B'nin duyurusu gelince A onu bulur ve yalnızca kimliğiyle bağlanabilir (mDNS olmadan).
        let duyuru = Duyuru { id: *b.id().as_bytes(), ad: "Dizüstü".into(), port: b.quic_portu(), soru: false };
        let mut paket = IMZA.to_vec();
        paket.extend(postcard::to_stdvec(&duyuru).unwrap());
        istemci.send_to(&paket, ("127.0.0.1", YAYIN_PORTU)).await.unwrap();
        loop {
            let o = tokio::time::timeout(Duration::from_secs(5), rx_a.recv()).await.unwrap().unwrap();
            if let Olay::CihazBulundu { id, ad } = o {
                if id == b.id() {
                    assert_eq!(ad.as_deref(), Some("Dizüstü"));
                    break;
                }
            }
        }
        a.gonder(b.id(), &Mesaj::yeni("Masaüstü", "duyuruyla buldum")).await.unwrap();
        a.kapat().await;
        b.kapat().await;
    }
}
