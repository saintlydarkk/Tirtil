//! Yay (spring) animasyonu: değerler hedefe hafifçe sekerek yerleşir.
//! GameCube menüsündeki "esnek" hissi veren şey budur.

#[derive(Debug, Clone, Copy)]
pub struct Yay {
    pub deger: f32,
    pub hiz: f32,
    pub hedef: f32,
    /// Sertlik: büyüdükçe hızlı gider.
    pub sertlik: f32,
    /// Sönüm: küçüldükçe daha çok seker.
    pub sonum: f32,
}

impl Yay {
    pub fn yeni(deger: f32, sertlik: f32, sonum: f32) -> Self {
        Self { deger, hiz: 0.0, hedef: deger, sertlik, sonum }
    }

    /// `dt` saniye ilerletir. Kararlı olması için büyük adımları bölerek uygular.
    pub fn ilerle(&mut self, dt: f32) {
        let adimlar = (dt / (1.0 / 240.0)).ceil().clamp(1.0, 32.0) as u32;
        let h = dt / adimlar as f32;
        for _ in 0..adimlar {
            let kuvvet = (self.hedef - self.deger) * self.sertlik - self.hiz * self.sonum;
            self.hiz += kuvvet * h;
            self.deger += self.hiz * h;
        }
    }

    /// Hedefe yerleşti mi?
    pub fn durdu(&self) -> bool {
        (self.hedef - self.deger).abs() < 0.0005 && self.hiz.abs() < 0.001
    }

    /// Hedefe hemen atla (animasyonsuz).
    pub fn ayarla(&mut self, deger: f32) {
        self.deger = deger;
        self.hedef = deger;
        self.hiz = 0.0;
    }
}

#[cfg(test)]
mod testler {
    use super::*;

    #[test]
    fn hedefe_yerlesir() {
        let mut y = Yay::yeni(0.0, 170.0, 18.0);
        y.hedef = 1.0;
        let mut asti = false;
        for _ in 0..240 {
            y.ilerle(1.0 / 60.0);
            if y.deger > 1.0 {
                asti = true;
            }
        }
        assert!(y.durdu(), "4 saniyede yerleşmeli: {}", y.deger);
        assert!(asti, "hafifçe hedefi aşıp geri gelmeli (sekme hissi)");
    }
}
