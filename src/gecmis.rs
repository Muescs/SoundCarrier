//! Sohbet geçmişi: her oda için ayrı dosya, oda anahtarıyla şifreli (kodu bilmeyen okuyamaz).
//! Yalnızca kullanıcı adı, saat ve metin saklanır; IP adresi hiç yazılmaz.
//! Dosya: %APPDATA%\SoundCarrier\gecmis\<koddan türetilmiş ad>.scg
//! Kayıt biçimi: [uzunluk u32][nonce 12 + şifreli JSON + etiket 16] ...

use crate::ortak::{Mesaj, SISTEM_NO};
use crate::sifre::Anahtar;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

const AZAMI_YUKLE: usize = 300;

pub struct Gecmis {
    yol: PathBuf,
    anahtar: Arc<Anahtar>,
    /// Dosyadan yüklenen mesajlar: kurucu yeniden gönderirse ikinci kez eklenmesin.
    yuklenen: HashMap<String, u32>,
    pub bas: Instant,
}

pub fn klasor() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join("SoundCarrier").join("gecmis")
}

pub fn hepsini_sil() {
    let _ = std::fs::remove_dir_all(klasor());
}

/// Odanın kimliği (koddan türetilir, koddan geri hesaplanamaz): ayarlarda ve dosya adında kullanılır.
pub fn oda_kimligi(kod: &str) -> String {
    let h = Sha256::digest(format!("soundcarrier-gecmis-v1:{kod}").as_bytes());
    h.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

fn dosya(kod: &str) -> PathBuf {
    klasor().join(format!("{}.scg", oda_kimligi(kod)))
}

pub fn odayi_sil(kod: &str) {
    let _ = std::fs::remove_file(dosya(kod));
}

fn imza(m: &Mesaj) -> String {
    format!("{}|{}|{}", m.ad, m.saat, m.metin)
}

/// Bugünün tarihi ve saati (Türkiye, UTC+3): "05.12.2026 21:14"
pub fn tarih_saat() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) + 3 * 3600;
    let gun = s.div_euclid(86400);
    // Howard Hinnant'ın "civil_from_days" algoritması
    let z = gun + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    let sn = s.rem_euclid(86400);
    format!("{d:02}.{m:02}.{y} {:02}:{:02}", sn / 3600, (sn / 60) % 60)
}

pub fn sure_yazi(sn: u64) -> String {
    let (sa, dk) = (sn / 3600, (sn / 60) % 60);
    if sa > 0 {
        format!("{sa} sa {dk} dk")
    } else if dk > 0 {
        format!("{dk} dk")
    } else {
        format!("{sn} sn")
    }
}

impl Gecmis {
    /// Odanın geçmişini açar ve kayıtlı mesajları (en fazla son 300) döner.
    pub fn ac(kod: &str, anahtar: Arc<Anahtar>) -> (Gecmis, Vec<Mesaj>) {
        Gecmis::ac_yol(dosya(kod), anahtar)
    }

    /// Belirli bir dosyayı açar (kalıcı sunucular: gecmis\s-<id>.scg).
    pub fn ac_yol(yol: PathBuf, anahtar: Arc<Anahtar>) -> (Gecmis, Vec<Mesaj>) {
        let mut mesajlar = Vec::new();
        if let Ok(b) = std::fs::read(&yol) {
            let mut i = 0;
            while i + 4 <= b.len() {
                let n = u32::from_be_bytes(b[i..i + 4].try_into().unwrap()) as usize;
                i += 4;
                if i + n > b.len() {
                    break;
                }
                if let Some(acik) = anahtar.ac(&b[i..i + n]) {
                    if let Ok(m) = serde_json::from_slice::<Mesaj>(&acik) {
                        mesajlar.push(m);
                    }
                }
                i += n;
            }
        }
        if mesajlar.len() > AZAMI_YUKLE {
            mesajlar.drain(..mesajlar.len() - AZAMI_YUKLE);
        }
        let mut yuklenen = HashMap::new();
        for m in mesajlar.iter().filter(|m| m.no != SISTEM_NO) {
            *yuklenen.entry(imza(m)).or_insert(0) += 1;
        }
        (Gecmis { yol, anahtar, yuklenen, bas: Instant::now() }, mesajlar)
    }

    /// Mesajı dosyaya ekler. Geçmişten zaten yüklenmiş bir mesajsa false döner (gösterilmez).
    pub fn ekle(&mut self, m: &Mesaj) -> bool {
        if m.dosya.is_some() {
            return true; // dosya kartları oturuma bağlı: gösterilir ama kaydedilmez
        }
        if m.no == crate::ortak::SILME_NO {
            return true;
        }
        if m.no != SISTEM_NO {
            if let Some(n) = self.yuklenen.get_mut(&imza(m)) {
                *n -= 1;
                if *n == 0 {
                    self.yuklenen.remove(&imza(m));
                }
                return false;
            }
        }
        let Ok(json) = serde_json::to_vec(m) else { return true };
        let kilitli = self.anahtar.kilitle(&json);
        let _ = std::fs::create_dir_all(klasor());
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&self.yol) {
            let mut v = (kilitli.len() as u32).to_be_bytes().to_vec();
            v.extend(kilitli);
            let _ = f.write_all(&v);
        }
        true
    }
}

pub fn sistem_mesaji(metin: String) -> Mesaj {
    Mesaj { no: SISTEM_NO, ad: String::new(), metin, saat: String::new(), dosya: None, tarih: String::new(), ses: None }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn gecmis_gidis_donus() {
        let tmp = std::env::temp_dir().join(format!("sc-gecmis-{}", rand::random::<u32>()));
        std::env::set_var("APPDATA", &tmp);
        let kod = crate::sifre::yeni_kod();
        let a = Arc::new(Anahtar::koddan(&kod));
        let (mut g, eski) = Gecmis::ac(&kod, a.clone());
        assert!(eski.is_empty());
        let m = Mesaj { no: 3, ad: "Ali".into(), metin: "selam".into(), saat: "21:00".into(), dosya: None, tarih: String::new(), ses: None };
        assert!(g.ekle(&m));
        assert!(g.ekle(&sistem_mesaji("oturum".into())));
        let ham = std::fs::read(&g.yol).unwrap();
        assert!(!String::from_utf8_lossy(&ham).contains("selam"), "dosya şifreli olmalı");
        let (mut g2, eski) = Gecmis::ac(&kod, a);
        assert_eq!(eski.len(), 2);
        assert!(!g2.ekle(&m), "kurucunun yeniden gönderdiği mesaj tekrar eklenmemeli");
        assert!(g2.ekle(&m), "aynı mesaj yeniden yazılırsa eklenir");
        // Başka kodla açılamaz
        let k2 = crate::sifre::yeni_kod();
        let (_, yok) = Gecmis::ac(&k2, Arc::new(Anahtar::koddan(&k2)));
        assert!(yok.is_empty());
        let _ = std::fs::remove_dir_all(tmp);
        assert!(tarih_saat().len() == 16);
    }
}
