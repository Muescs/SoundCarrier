//! İndirilen dosyaların kaydı: hangi odadan, kimden, ne zaman. (%APPDATA%\SoundCarrier\indirilenler.bin, DPAPI şifreli)

use crate::arkadas::dpapi;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Kayit {
    pub yol: PathBuf,
    pub kimden: String,
    pub oda: String,
    pub tarih: String,
}

fn dosya() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")).join("SoundCarrier").join("indirilenler.bin")
}

pub fn yukle() -> Vec<Kayit> {
    std::fs::read(dosya()).ok().and_then(|b| dpapi::coz(&b)).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

pub fn kaydet(v: &[Kayit]) {
    if let Some(k) = serde_json::to_vec(v).ok().and_then(|j| dpapi::koru(&j)) {
        let y = dosya();
        let _ = std::fs::create_dir_all(y.parent().unwrap());
        let _ = std::fs::write(y, k);
    }
}

pub fn ekle(k: Kayit) {
    let mut v = yukle();
    v.retain(|x| x.yol != k.yol);
    v.push(k);
    kaydet(&v);
}

/// Klasördeki tüm dosyalar + kayıt bilgisi (kaydı olmayanlar "bilinmiyor").
pub fn liste() -> Vec<(Kayit, u64, crate::dosya::Tur)> {
    let kayitlar = yukle();
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(crate::dosya::indirme_klasoru()) {
        for e in rd.flatten() {
            let yol = e.path();
            let Ok((tur, boyut)) = crate::dosya::dosya_turu(&yol) else { continue };
            let k = kayitlar.iter().find(|k| k.yol == yol).cloned().unwrap_or(Kayit { yol: yol.clone(), ..Default::default() });
            out.push((k, boyut, tur));
        }
    }
    out.sort_by(|a, b| b.0.tarih.cmp(&a.0.tarih));
    out
}

pub fn sil(yol: &std::path::Path) {
    let _ = std::fs::remove_file(yol);
    let mut v = yukle();
    v.retain(|x| x.yol != yol);
    kaydet(&v);
}
