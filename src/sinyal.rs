//! Buluşma panosu: ntfy.sh (ücretsiz, hesap gerektirmez).
//! Panoya yalnızca şifreli mesaj yazılır; kodu bilmeyen biri IP adreslerini göremez.
//! Ses bu panodan geçmez, yalnızca ilk tanışma için kullanılır.

use crate::sifre::Anahtar;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const PANO: &str = "https://ntfy.sh";

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Davet {
    /// "acildi" (kurucunun duyurusu), "katil" (katılmak isteyen) ya da "ev" (kurucunun cevabı)
    pub t: String,
    pub id: u64,
    pub aday: Vec<String>,
    /// Katılan, kurucunun "acildi" duyurusunu gördü: kurucu ayrıca "ev" cevabı göndermez (gönderim tasarrufu).
    #[serde(default)]
    pub duyuru_gordum: bool,
}

/// ntfy.sh gönderim hakkı (IP başına, günlük). Sunucunun söylediği gerçek değerler.
#[derive(Clone, Copy, Default, Debug)]
pub struct Kota {
    pub kullanilan: u32,
    pub kalan: u32,
    pub sinir: u32,
    /// Bu programın bugün yaptığı gönderim.
    pub benim: u32,
    pub bilinen: bool,
}

pub static KOTA: parking_lot::Mutex<Kota> = parking_lot::Mutex::new(Kota { kullanilan: 0, kalan: 250, sinir: 250, benim: 0, bilinen: false });

fn sayac_dosyasi() -> std::path::PathBuf {
    std::env::var_os("APPDATA").map(std::path::PathBuf::from).unwrap_or_else(|| ".".into()).join("SoundCarrier").join("gonderim.txt")
}

fn bugun() -> String {
    crate::gecmis::tarih_saat()[..10].to_string()
}

/// Bu programın bugünkü gönderim sayısı (dosyada: "gün sayı").
fn benim_sayim() -> u32 {
    let s = std::fs::read_to_string(sayac_dosyasi()).unwrap_or_default();
    match s.split_once(' ') {
        Some((g, n)) if g == bugun() => n.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

/// Bu süreçte yapılan gönderim (testler ölçer).
pub static SUREC_GONDERIM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn say() {
    SUREC_GONDERIM.fetch_add(1, Ordering::Relaxed);
    let n = benim_sayim() + 1;
    let y = sayac_dosyasi();
    let _ = std::fs::create_dir_all(y.parent().unwrap());
    let _ = std::fs::write(y, format!("{} {n}", bugun()));
    let mut k = KOTA.lock();
    k.benim = n;
    k.kullanilan += 1;
    k.kalan = k.kalan.saturating_sub(1);
}

/// Sunucudan gerçek kalan hakkı okur (gönderim saymaz).
pub fn kota_sorgula() {
    let benim = benim_sayim();
    let sonuc = ajan().get(&format!("{PANO}/v1/account")).timeout(Duration::from_secs(8)).call().ok().and_then(|r| r.into_json::<serde_json::Value>().ok());
    let mut k = KOTA.lock();
    k.benim = benim;
    if let Some(v) = sonuc {
        if let (Some(m), Some(r)) = (v["stats"]["messages"].as_u64(), v["stats"]["messages_remaining"].as_u64()) {
            k.kullanilan = m as u32;
            k.kalan = r as u32;
            k.sinir = v["limits"]["messages"].as_u64().unwrap_or(250) as u32;
            k.bilinen = true;
        }
    }
}

/// Panoya tek gönderim. Bütün ntfy gönderimleri buradan geçer (sayılır).
pub fn yaz(konu: &str, govde: &str) -> Result<(), String> {
    say();
    match ajan().post(&format!("{PANO}/{konu}")).timeout(Duration::from_secs(10)).send_string(govde) {
        Ok(_) => Ok(()),
        Err(ureq::Error::Status(429, _)) => {
            KOTA.lock().kalan = 0;
            Err("Zil kutusunun (ntfy.sh) bugünkü gönderim hakkı doldu (IP başına günde 250). Yarın sıfırlanır; açık odalar çalışmaya devam eder.".into())
        }
        Err(e) => Err(format!("pano: {e}")),
    }
}

/// Panoda son 12 saatte kalan (şifreli) mesajları bir kerede okur (gönderim saymaz).
pub fn eski_mesajlar(a: &Anahtar) -> Vec<Davet> {
    let Ok(c) = ajan().get(&format!("{PANO}/{}/json?poll=1&since=12h", a.konu)).timeout(Duration::from_secs(10)).call() else { return Vec::new() };
    let mut v = Vec::new();
    for satir in BufReader::new(c.into_reader()).lines().map_while(Result::ok) {
        let Ok(j) = serde_json::from_str::<serde_json::Value>(&satir) else { continue };
        let Some(m) = j["message"].as_str() else { continue };
        let Ok(ham) = base64::engine::general_purpose::STANDARD.decode(m.trim()) else { continue };
        if let Some(d) = a.ac(&ham).and_then(|acik| serde_json::from_slice::<Davet>(&acik).ok()) {
            v.push(d);
        }
    }
    v
}

pub fn ajan() -> ureq::Agent {
    let tls = native_tls::TlsConnector::new().expect("tls");
    ureq::AgentBuilder::new()
        .tls_connector(Arc::new(tls))
        .timeout_connect(Duration::from_secs(8))
        .timeout_read(Duration::from_secs(70))
        .user_agent("SoundCarrier")
        .build()
}

pub fn gonder(a: &Anahtar, d: &Davet) -> Result<(), String> {
    let govde = base64::engine::general_purpose::STANDARD.encode(a.kilitle(&serde_json::to_vec(d).unwrap()));
    yaz(&a.konu, &govde)
}

/// Panoyu dinler. `acildi` bağlantı kurulunca bir kez çağrılır, her çözülebilen davet için `f` çağrılır.
/// `dur` true olunca ya da bağlantı kopunca döner.
pub fn dinle(a: &Anahtar, dur: &AtomicBool, acildi: &mut dyn FnMut(), f: &mut dyn FnMut(Davet)) -> Result<(), String> {
    let cevap = ajan().get(&format!("{PANO}/{}/json", a.konu)).call().map_err(|e| format!("pano: {e}"))?;
    let okuyucu = BufReader::new(cevap.into_reader());
    for satir in okuyucu.lines() {
        if dur.load(Ordering::Relaxed) {
            return Ok(());
        }
        let satir = satir.map_err(|e| format!("pano: {e}"))?;
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&satir) else { continue };
        match v["event"].as_str() {
            Some("open") => acildi(),
            Some("message") => {
                let Some(m) = v["message"].as_str() else { continue };
                let Ok(ham) = base64::engine::general_purpose::STANDARD.decode(m.trim()) else { continue };
                let Some(acik) = a.ac(&ham) else { continue };
                if let Ok(d) = serde_json::from_slice::<Davet>(&acik) {
                    f(d);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Bağlantı koparsa yeniden bağlanarak dinlemeye devam eder.
pub fn surekli_dinle(a: Arc<Anahtar>, dur: Arc<AtomicBool>, mut acildi: impl FnMut() + Send + 'static, mut f: impl FnMut(Davet) + Send + 'static, mut hata: impl FnMut(String) + Send + 'static) {
    std::thread::spawn(move || {
        let mut bekle = 1;
        while !dur.load(Ordering::Relaxed) {
            match dinle(&a, &dur, &mut acildi, &mut f) {
                Ok(()) => bekle = 1,
                Err(e) => {
                    hata(e);
                    bekle = (bekle * 2).min(30);
                }
            }
            for _ in 0..bekle * 10 {
                if dur.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    });
}
