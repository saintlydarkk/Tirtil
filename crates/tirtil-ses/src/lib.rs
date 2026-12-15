//! tirtil-ses — Tırtıl'ın arayüz sesleri.
//!
//! Hiçbir hazır ses dosyası yok: her şey burada, sayılardan üretilir (sentez).
//! - [`acilis_muzigi`]: açılış animasyonunun olaylarından müzik üretir.
//! - [`Calici`] (`cikis` özelliği): üretilen sesi hoparlöre çalar, animasyonla senkron kalır.

mod efekt;
mod sentez;

#[cfg(feature = "cikis")]
mod calici;
#[cfg(feature = "cikis")]
mod efekt_calici;

pub use efekt::{efekt_uret, paket_efekti, wav_oku, Efekt, Paket};
pub use sentez::{acilis_muzigi, wav_yaz, Olay};

#[cfg(feature = "cikis")]
pub use calici::Calici;
#[cfg(feature = "cikis")]
pub use efekt_calici::EfektCalici;
