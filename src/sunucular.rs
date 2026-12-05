//! Kalıcı sunucular (kurucu tarafı) ve katıldığım odalar listesi.
//! Dosya: %APPDATA%\SoundCarrier\sunucular.bin (Windows DPAPI ile şifreli: yalnızca bu kullanıcı açabilir).
//! Sohbet geçmişi yalnızca kurucuda tutulur: gecmis\<sunucu id>.scg, sunucuya özel rastgele anahtarla.

use crate::arkadas::dpapi;
use crate::gecmis;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Sunucu {
    pub id: String,
    pub ad: String,
    /// Şu anki oda kodu (istenirse yenilenir; geçmiş kodla değil id ile bağlı).
    pub kod: String,
    /// Geçmiş dosyasının anahtarı (hex).
    pub anahtar: String,
    pub olusturma: String,
    pub son_acilis: String,
    #[serde(default = "evet")]
    pub kaydet: bool,
    #[serde(default)]
    pub paylas: bool,
    #[serde(default)]
    pub acilis_sayisi: u32,
}

fn evet() -> bool {
    true
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Katilim {
    pub kod: String,
    /// Kurucunun adı ("Ali'nin odası" gibi gösterilir).
    pub kurucu: String,
    pub ilk_giris: String,
    pub son_giris: String,
    pub giris_sayisi: u32,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Liste {
    pub sunucular: Vec<Sunucu>,
    pub katildiklarim: Vec<Katilim>,
}

fn dosya() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join("SoundCarrier").join("sunucular.bin")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Sunucu {
    pub fn yeni(ad: String) -> Sunucu {
        let t = gecmis::tarih_saat();
        Sunucu {
            id: hex(&rand::random::<[u8; 12]>()),
            ad,
            kod: crate::sifre::yeni_kod(),
            anahtar: hex(&rand::random::<[u8; 32]>()),
            olusturma: t.clone(),
            son_acilis: t,
            kaydet: true,
            paylas: true,
            acilis_sayisi: 0,
        }
    }
    pub fn gecmis_yolu(&self) -> PathBuf {
        gecmis::klasor().join(format!("s-{}.scg", self.id))
    }
    pub fn gecmis_anahtari(&self) -> crate::sifre::Anahtar {
        crate::sifre::Anahtar::koddan(&format!("sunucu-gecmis-v1:{}", self.anahtar))
    }
    pub fn gecmis_boyutu(&self) -> u64 {
        std::fs::metadata(self.gecmis_yolu()).map(|m| m.len()).unwrap_or(0)
    }
    pub fn gecmisi_sil(&self) {
        let _ = std::fs::remove_file(self.gecmis_yolu());
        let _ = std::fs::remove_dir_all(self.ses_klasoru());
    }
    fn ses_klasoru(&self) -> PathBuf {
        gecmis::klasor().join(format!("s-{}-ses", self.id))
    }
    /// Sesli mesajı sunucunun anahtarıyla şifreleyip saklar.
    pub fn ses_yaz(&self, deger: u32, v: &[u8]) {
        let k = self.ses_klasoru();
        let _ = std::fs::create_dir_all(&k);
        let _ = std::fs::write(k.join(format!("{deger:08x}.bin")), self.gecmis_anahtari().kilitle(v));
    }
    pub fn ses_oku(&self, deger: u32) -> Option<Vec<u8>> {
        let b = std::fs::read(self.ses_klasoru().join(format!("{deger:08x}.bin"))).ok()?;
        self.gecmis_anahtari().ac(&b)
    }
}

impl Liste {
    pub fn yukle() -> Liste {
        std::fs::read(dosya()).ok().and_then(|b| dpapi::coz(&b)).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn kaydet(&self) {
        let Ok(json) = serde_json::to_vec(self) else { return };
        if let Some(k) = dpapi::koru(&json) {
            let yol = dosya();
            let _ = std::fs::create_dir_all(yol.parent().unwrap());
            let gecici = yol.with_extension("tmp");
            if std::fs::write(&gecici, k).is_ok() {
                let _ = std::fs::rename(&gecici, &yol);
            }
        }
    }
    pub fn bul(&mut self, id: &str) -> Option<&mut Sunucu> {
        self.sunucular.iter_mut().find(|s| s.id == id)
    }
    pub fn sil(&mut self, id: &str) {
        if let Some(s) = self.sunucular.iter().find(|s| s.id == id) {
            s.gecmisi_sil();
        }
        self.sunucular.retain(|s| s.id != id);
        self.kaydet();
    }
    /// Katıldığım odayı kaydeder (en yeni başta, en fazla 30).
    pub fn katildim(&mut self, kod: &str, kurucu: &str) {
        let t = gecmis::tarih_saat();
        // Kendi sunucularımdan biriyse listeye ekleme.
        if self.sunucular.iter().any(|s| s.kod == kod) {
            return;
        }
        let mut k = match self.katildiklarim.iter().position(|k| k.kod == kod) {
            Some(i) => self.katildiklarim.remove(i),
            None => Katilim { kod: kod.to_string(), ilk_giris: t.clone(), ..Default::default() },
        };
        if !kurucu.is_empty() {
            k.kurucu = kurucu.to_string();
        }
        k.son_giris = t;
        k.giris_sayisi += 1;
        self.katildiklarim.insert(0, k);
        self.katildiklarim.truncate(30);
        self.kaydet();
    }
}
