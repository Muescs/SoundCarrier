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
    /// "katil" (katılmak isteyen) ya da "ev" (sunucunun cevabı)
    pub t: String,
    pub id: u64,
    pub aday: Vec<String>,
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
    ajan()
        .post(&format!("{PANO}/{}", a.konu))
        .timeout(Duration::from_secs(10))
        .send_string(&govde)
        .map(|_| ())
        .map_err(|e| format!("pano: {e}"))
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
