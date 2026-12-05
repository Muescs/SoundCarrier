//! Dosya paylaşımı (resim, video, arşiv). Her şey kurucu üzerinden geçer: kimse kimsenin IP'sini görmez.
//!
//! Akış:
//!  1. Gönderen kurucuya yalnızca bir İSTEK yollar (ad, boyut, tür). Dosya gönderende kalır.
//!  2. İstek sohbette herkese görünür. Resimse kurucu önizlemeyi yalnızca RAM'ine çeker.
//!  3. Kurucu reddederse önizleme silinir; dosya hiçbir diske inmemiş olur.
//!  4. Onaylarsa: "bende saklansın" -> kurucu diskine ŞİFRELİ iner; "gönderende kalsın" -> gönderende kalır.
//!  5. İsteyen "İndir" der; parçalar sahibinden kurucu üzerinden akar. Resimler sohbette kendiliğinden görünür.
//!
//! Aktarım "çekme" usulüdür: indiren eksik parçaları ister, sahip gönderir (kayıp olursa yeniden ister).
//! Bütün paketler oda anahtarıyla şifrelidir (ag.rs). Kurucunun deposu da diskte şifreli durur.

use crate::sifre::Anahtar;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const PARCA: usize = 1100;
const DEPO_KAYIT: usize = 2 + PARCA; // [uzunluk u16][veri, PARCA'ya tamamlanmış]
const PENCERE: usize = 128;
const YINELE: Duration = Duration::from_millis(700);
/// Sohbette kendiliğinden gösterilen resimlerin üst sınırı.
pub const OTOMATIK_RESIM: u64 = 15 * 1024 * 1024;

// DOSYA paket alt türleri
pub const ISTEK: u8 = 1; // katılan -> kurucu: [no 2][rid 4][json Teklif]
pub const CEVAP: u8 = 2; // kurucu -> katılan: [rid 4][kod 1][fno 4]
pub const KAYIT: u8 = 3; // kurucu -> herkes: [json DosyaKaydi]
pub const ISTE: u8 = 4; // katılan -> kurucu: [no 2][fno 4][parça 4]*  | kurucu -> sahip: [hedef 2][fno 4][parça 4]*
pub const VER: u8 = 5; // sahip -> kurucu: [no 2][hedef 2][fno 4][parça 4][veri] | kurucu -> indiren: [fno 4][parça 4][veri]

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Tur {
    Resim,
    Video,
    Arsiv,
}

impl Tur {
    pub fn simge(self) -> &'static str {
        match self {
            Tur::Resim => "🖼",
            Tur::Video => "🎞",
            Tur::Arsiv => "🗜",
        }
    }
}

/// Dosyanın gerçek türünü ilk baytlarından bulur (uzantıya güvenilmez). İzin verilmeyenler: None.
pub fn tur_bul(b: &[u8]) -> Option<Tur> {
    let bas = |s: &[u8]| b.starts_with(s);
    if bas(b"MZ") {
        return None; // exe/dll: asla
    }
    if bas(&[0x89, b'P', b'N', b'G']) || bas(&[0xFF, 0xD8, 0xFF]) || bas(b"GIF8") || (bas(b"RIFF") && b.get(8..12) == Some(b"WEBP")) {
        return Some(Tur::Resim);
    }
    if b.get(4..8) == Some(b"ftyp") || bas(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some(Tur::Video);
    }
    if bas(b"PK\x03\x04") || bas(b"Rar!\x1A\x07") || bas(&[b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C]) {
        return Some(Tur::Arsiv);
    }
    None
}

pub fn dosya_turu(yol: &Path) -> Result<(Tur, u64), String> {
    let boyut = std::fs::metadata(yol).map_err(|e| format!("dosya okunamadı: {e}"))?.len();
    if boyut == 0 {
        return Err("dosya boş".into());
    }
    let mut bas = [0u8; 16];
    let n = File::open(yol).and_then(|mut f| f.read(&mut bas)).map_err(|e| format!("dosya okunamadı: {e}"))?;
    let tur = tur_bul(&bas[..n]).ok_or("Bu dosya türü gönderilemez. Sadece resim (png, jpg, gif, webp), video (mp4, webm) ve arşiv (zip, rar, 7z) gönderilebilir.")?;
    Ok((tur, boyut))
}

pub fn boyut_yazi(b: u64) -> String {
    let b = b as f64;
    if b >= 1e9 {
        format!("{:.2} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB", b / 1e6)
    } else {
        format!("{:.0} KB", (b / 1e3).max(1.0))
    }
}

pub fn ad_temizle(ad: &str) -> String {
    let s: String = ad.chars().filter(|c| !c.is_control() && !"\\/:*?\"<>|".contains(*c)).take(80).collect();
    let s = s.trim().trim_start_matches('.').to_string();
    if s.is_empty() { "dosya".into() } else { s }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Teklif {
    pub ad: String,
    pub boyut: u64,
    pub tur: Tur,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum DDurum {
    Bekliyor,
    Onaylandi,
    Reddedildi,
    Ulasilamaz,
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct DosyaKaydi {
    pub fno: u32,
    pub gonderen: u16,
    pub gonderen_ad: String,
    pub ad: String,
    pub boyut: u64,
    pub tur: Tur,
    pub durum: DDurum,
    /// Kurucunun bilgisayarında (şifreli) saklanıyor.
    pub depoda: bool,
}

pub fn parca_sayisi(boyut: u64) -> u32 {
    boyut.div_ceil(PARCA as u64) as u32
}

fn parca_uzunlugu(boyut: u64, p: u32) -> usize {
    let bas = p as u64 * PARCA as u64;
    (boyut.saturating_sub(bas)).min(PARCA as u64) as usize
}

// ---------- Kaynak: elimizdeki dosyalardan parça okuma ----------

pub struct Kaynak {
    pub yol: PathBuf,
    pub boyut: u64,
    /// Kurucu deposu: kayıtlar şifreli.
    pub depo: bool,
    acik: Option<File>,
}

impl Kaynak {
    pub fn yeni(yol: PathBuf, boyut: u64, depo: bool) -> Kaynak {
        Kaynak { yol, boyut, depo, acik: None }
    }

    pub fn oku(&mut self, p: u32, anahtar: &Anahtar) -> Option<Vec<u8>> {
        let uz = parca_uzunlugu(self.boyut, p);
        if uz == 0 {
            return None;
        }
        if self.acik.is_none() {
            self.acik = File::open(&self.yol).ok();
        }
        let f = self.acik.as_mut()?;
        if self.depo {
            let kayit = 12 + DEPO_KAYIT + 16;
            f.seek(SeekFrom::Start(p as u64 * kayit as u64)).ok()?;
            let mut b = vec![0u8; kayit];
            f.read_exact(&mut b).ok()?;
            let d = anahtar.ac(&b)?;
            let n = u16::from_be_bytes([d[0], d[1]]) as usize;
            (n == uz).then(|| d[2..2 + n].to_vec())
        } else {
            f.seek(SeekFrom::Start(p as u64 * PARCA as u64)).ok()?;
            let mut b = vec![0u8; uz];
            f.read_exact(&mut b).ok()?;
            Some(b)
        }
    }

    /// Bütün dosyayı belleğe okur (kendi gönderdiğimiz resmi sohbette göstermek için).
    pub fn hepsi(&mut self, anahtar: &Anahtar) -> Option<Vec<u8>> {
        let mut v = Vec::with_capacity(self.boyut as usize);
        for p in 0..parca_sayisi(self.boyut) {
            v.extend(self.oku(p, anahtar)?);
        }
        Some(v)
    }
}

// ---------- İndirme ----------

pub enum Hedef {
    /// Sadece RAM (önizleme ve sohbette gösterilen resimler).
    Bellek(Vec<u8>),
    /// İndirilenler klasörüne düz dosya.
    Dosya(File, PathBuf),
    /// Kurucu deposu: şifreli kayıtlar.
    Depo(File, PathBuf),
}

pub struct Indirme {
    pub fno: u32,
    pub boyut: u64,
    sayi: u32,
    alinan: Vec<bool>,
    pub kalan: u32,
    bekleyen: HashMap<u32, Instant>,
    sonraki: u32,
    pub hedef: Hedef,
    pub son_ilerleme: Instant,
}

impl Indirme {
    pub fn yeni(fno: u32, boyut: u64, hedef: Hedef) -> Indirme {
        let sayi = parca_sayisi(boyut);
        let hedef = match hedef {
            Hedef::Bellek(_) => Hedef::Bellek(vec![0u8; boyut as usize]),
            h => h,
        };
        Indirme { fno, boyut, sayi, alinan: vec![false; sayi as usize], kalan: sayi, bekleyen: HashMap::new(), sonraki: 0, hedef, son_ilerleme: Instant::now() }
    }

    /// Şimdi istenmesi gereken parçalar (süresi dolanlar + pencerede yer varsa yenileri).
    pub fn istenecekler(&mut self) -> Vec<u32> {
        let simdi = Instant::now();
        let mut v: Vec<u32> = self.bekleyen.iter().filter(|(_, t)| simdi.duration_since(**t) > YINELE).map(|(p, _)| *p).take(64).collect();
        while v.len() < 64 && self.bekleyen.len() < PENCERE && self.sonraki < self.sayi {
            let p = self.sonraki;
            self.sonraki += 1;
            if !self.alinan[p as usize] {
                v.push(p);
            }
            self.bekleyen.insert(p, simdi);
        }
        for p in &v {
            self.bekleyen.insert(*p, simdi);
        }
        v
    }

    /// Gelen parçayı yazar. Dosya tamamlandıysa true.
    pub fn parca(&mut self, p: u32, veri: &[u8], anahtar: &Anahtar) -> bool {
        if p >= self.sayi || self.alinan[p as usize] || veri.len() != parca_uzunlugu(self.boyut, p) {
            return self.kalan == 0;
        }
        let tamam = match &mut self.hedef {
            Hedef::Bellek(b) => {
                let bas = p as usize * PARCA;
                b[bas..bas + veri.len()].copy_from_slice(veri);
                true
            }
            Hedef::Dosya(f, _) => f.seek(SeekFrom::Start(p as u64 * PARCA as u64)).and_then(|_| f.write_all(veri)).is_ok(),
            Hedef::Depo(f, _) => {
                let mut d = vec![0u8; DEPO_KAYIT];
                d[..2].copy_from_slice(&(veri.len() as u16).to_be_bytes());
                d[2..2 + veri.len()].copy_from_slice(veri);
                let kayit = 12 + DEPO_KAYIT + 16;
                let s = anahtar.kilitle(&d);
                f.seek(SeekFrom::Start(p as u64 * kayit as u64)).and_then(|_| f.write_all(&s)).is_ok()
            }
        };
        if tamam {
            self.alinan[p as usize] = true;
            self.bekleyen.remove(&p);
            self.kalan -= 1;
            self.son_ilerleme = Instant::now();
        }
        self.kalan == 0
    }

    pub fn alinan_bayt(&self) -> u64 {
        self.boyut.saturating_sub(self.kalan as u64 * PARCA as u64).min(self.boyut)
    }
}

// ---------- Klasörler ----------

/// Kullanıcının indirdiği dosyalar: İndirilenler\SoundCarrier
pub fn indirme_klasoru() -> PathBuf {
    let k = std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join("Downloads").join("SoundCarrier");
    let _ = std::fs::create_dir_all(&k);
    k
}

/// Kurucunun şifreli deposu (oturum bitince silinir).
pub fn depo_klasoru() -> PathBuf {
    let k = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join("SoundCarrier").join("depo");
    let _ = std::fs::create_dir_all(&k);
    k
}

pub fn depoyu_temizle() {
    let _ = std::fs::remove_dir_all(depo_klasoru());
}

/// Aynı adlı dosya varsa "ad (2).png" gibi yeni ad bulur.
pub fn bos_ad(klasor: &Path, ad: &str) -> PathBuf {
    let ad = ad_temizle(ad);
    let yol = klasor.join(&ad);
    if !yol.exists() {
        return yol;
    }
    let (govde, uzanti) = match ad.rfind('.') {
        Some(i) if i > 0 => (&ad[..i], &ad[i..]),
        _ => (ad.as_str(), ""),
    };
    for n in 2..1000 {
        let y = klasor.join(format!("{govde} ({n}){uzanti}"));
        if !y.exists() {
            return y;
        }
    }
    klasor.join(format!("{govde}-{}{uzanti}", rand::random::<u32>()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turler() {
        assert_eq!(tur_bul(b"\x89PNG\r\n"), Some(Tur::Resim));
        assert_eq!(tur_bul(b"\xFF\xD8\xFF\xE0"), Some(Tur::Resim));
        assert_eq!(tur_bul(b"\0\0\0\x18ftypmp42"), Some(Tur::Video));
        assert_eq!(tur_bul(b"Rar!\x1A\x07\x01\0"), Some(Tur::Arsiv));
        assert_eq!(tur_bul(b"MZ\x90\0"), None);
        assert_eq!(tur_bul(b"#!/bin/sh"), None);
    }

    #[test]
    fn depo_gidis_donus() {
        let a = Anahtar::koddan("AAAA-BBBB-CCCC-DDDD");
        let veri: Vec<u8> = (0..(PARCA * 3 + 77)).map(|i| (i * 7) as u8).collect();
        let yol = std::env::temp_dir().join(format!("sc-depo-{}.bin", rand::random::<u32>()));
        let f = File::create(&yol).unwrap();
        let mut ind = Indirme::yeni(1, veri.len() as u64, Hedef::Depo(f, yol.clone()));
        let mut bitti = false;
        while !bitti {
            for p in ind.istenecekler().into_iter().rev() {
                let b = p as usize * PARCA;
                bitti = ind.parca(p, &veri[b..(b + PARCA).min(veri.len())], &a);
            }
        }
        drop(ind);
        let mut k = Kaynak::yeni(yol.clone(), veri.len() as u64, true);
        assert_eq!(k.hepsi(&a).unwrap(), veri);
        let ham = std::fs::read(&yol).unwrap();
        assert!(!ham.windows(16).any(|w| w == &veri[100..116]), "depo şifresiz görünüyor");
        let _ = std::fs::remove_file(yol);
    }
}
