//! Arkadaşlar ve arama.
//!
//! Arkadaşlık = iki tarafın bildiği gizli bir kod (oda koduyla aynı biçim, 80 bit). IP adresi kaydedilmez.
//! Koddan bir anahtar ve ntfy'de bir "zil kutusu" (konu) türetilir; mesajlar ChaCha20-Poly1305 ile şifrelidir.
//! - Davet: A kod üretir ve B'ye verir (ya da odada B'nin kartından gönderir). B "istek" yollar, A kabul ederse ikisi de kaydeder.
//! - Arama: arayan bir oda açar (ya da bulunduğu odayı kullanır) ve oda kodunu "ara" mesajıyla gönderir. Karşı taraf
//!   açarsa o odaya katılır. Program kapalıyken gelen arama, açılınca "cevapsız arama" olarak görünür (ntfy 12 saat saklar).
//! - Arama yokken ses/veri akışı yoktur; yalnızca boşta duran bir dinleme bağlantısı vardır.
//! Liste dosyası Windows DPAPI ile şifrelenir: başka bir kullanıcı ya da bilgisayar açamaz.

use crate::ortak::Ortak;
use crate::sifre::Anahtar;
use base64::Engine;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const PANO: &str = "https://ntfy.sh";
/// Bu kadar saniyeden eski arama mesajı çaldırmaz, cevapsız sayılır.
const ARAMA_OMRU: u64 = 180;
/// Davet kodu bu kadar saat geçerli.
const DAVET_SAAT: u64 = 24;

pub fn simdi() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Arkadas {
    pub ad: String,
    pub kod: String,
    pub eklendi: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Cevapsiz {
    pub ad: String,
    pub zaman: u64,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Kayit {
    /// Bu kurulumun rastgele kimliği: kendi gönderdiğimiz mesajları tanımak için.
    pub cihaz: u64,
    pub arkadaslar: Vec<Arkadas>,
    /// Benim ürettiğim, henüz kullanılmamış davet kodları: (kod, zaman)
    pub davetlerim: Vec<(String, u64)>,
    /// Başkasının kodunu girdim, kabul bekliyorum: (kod, zaman)
    pub bekleyen: Vec<(String, u64)>,
    pub cevapsiz: Vec<Cevapsiz>,
    pub son_gorulme: u64,
    /// Özel mesaj geçmişi: arkadaş kodu -> mesajlar (en fazla DM_GECMIS).
    pub mesajlar: HashMap<String, Vec<DmMesaj>>,
    pub okunmamis: HashMap<String, u32>,
    /// Bugünkü özel mesaj gönderimi: ("gg.aa.yyyy", sayı).
    pub dm_gun: (String, u32),
    /// Arkadaşın son bilinen avatarı (odada görülünce güncellenir).
    pub pp: HashMap<String, u32>,
    /// Arkadaştan en son ne zaman bir şey duyduk (unix sn).
    pub son_duyma: HashMap<String, u64>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DmMesaj {
    pub ben: bool,
    pub metin: String,
    pub zaman: u64,
}

/// Günlük özel mesaj gönderim sınırı (ntfy hakkını korumak için).
pub const DM_GUNLUK: u32 = 100;
/// ntfy kalan hakkı bunun altına düşünce özel mesaj kapanır, yalnızca arama kalır.
pub const DM_KOTA_ALT: u32 = 50;
const DM_GECMIS: usize = 200;

pub fn bugun() -> String {
    let g = simdi() / 86400 + 719468;
    // gün sayısından tarih (UTC; yalnızca gün değişimini anlamak için)
    let era = g / 146097;
    let doe = g - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{d:02}.{m:02}.{y}")
}

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Ileti {
    /// istek, kabul, red, ara, iptal, reddet, sil
    t: String,
    ad: String,
    #[serde(default)]
    oda: String,
    kimden: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    metinler: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Istek {
    pub kod: String,
    pub ad: String,
}

#[derive(Clone, Debug)]
pub struct GelenArama {
    pub kod: String,
    pub ad: String,
    pub oda: String,
    pub bas: Instant,
}

#[derive(Default)]
pub struct ArkDurum {
    pub kayit: Kayit,
    pub istekler: Vec<Istek>,
    pub gelen: Option<GelenArama>,
    /// Arayan tarafta: aradığım arkadaşın kodu (cevap bekliyor).
    pub aranan: Option<(String, Instant)>,
    pub bildirim: Option<(String, Instant)>,
    pub baglanti: bool,
}

pub struct Yonetici {
    pub durum: Mutex<ArkDurum>,
    anahtarlar: Mutex<HashMap<String, Arc<Anahtar>>>,
    dur: Mutex<Arc<AtomicBool>>,
    ortak: Arc<Ortak>,
    pub benim_ad: Mutex<String>,
    /// Hızlı yazılan özel mesajlar tek gönderimde toplanır: kod -> metinler.
    dm_kuyruk: Mutex<HashMap<String, Vec<String>>>,
    /// false: yalnızca bellekte (testler), dosyaya yazılmaz.
    kalici: bool,
}

fn dosya() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| ".".into()).join("SoundCarrier").join("arkadaslar.bin")
}

// ---------- Windows DPAPI ----------
#[cfg(windows)]
pub mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};

    fn cagir(veri: &[u8], koru: bool) -> Option<Vec<u8>> {
        let giris = CRYPT_INTEGER_BLOB { cbData: veri.len() as u32, pbData: veri.as_ptr() as *mut u8 };
        let mut cikis = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
        let ok = unsafe {
            if koru {
                CryptProtectData(&giris, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut cikis)
            } else {
                CryptUnprotectData(&giris, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), 0, &mut cikis)
            }
        };
        if ok == 0 || cikis.pbData.is_null() {
            return None;
        }
        let v = unsafe { std::slice::from_raw_parts(cikis.pbData, cikis.cbData as usize).to_vec() };
        unsafe { LocalFree(cikis.pbData as _) };
        Some(v)
    }
    pub fn koru(v: &[u8]) -> Option<Vec<u8>> {
        cagir(v, true)
    }
    pub fn coz(v: &[u8]) -> Option<Vec<u8>> {
        cagir(v, false)
    }
}

impl Kayit {
    fn yukle() -> Kayit {
        let mut k: Kayit = std::fs::read(dosya()).ok().and_then(|b| dpapi::coz(&b)).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if k.cihaz == 0 {
            k.cihaz = rand::random();
        }
        k
    }
    fn kaydet(&self) {
        let Ok(json) = serde_json::to_vec(self) else { return };
        if let Some(b) = dpapi::koru(&json) {
            let _ = std::fs::create_dir_all(dosya().parent().unwrap());
            let _ = std::fs::write(dosya(), b);
        }
    }
}

impl Yonetici {
    pub fn yeni(ortak: Arc<Ortak>, ad: String) -> Arc<Yonetici> {
        Self::kur(ortak, ad, true)
    }

    fn kur(ortak: Arc<Ortak>, ad: String, kalici: bool) -> Arc<Yonetici> {
        let mut kayit = if kalici { Kayit::yukle() } else { Kayit { cihaz: rand::random(), ..Default::default() } };
        let s = simdi();
        kayit.davetlerim.retain(|d| s.saturating_sub(d.1) < DAVET_SAAT * 3600);
        kayit.bekleyen.retain(|d| s.saturating_sub(d.1) < DAVET_SAAT * 3600);
        let y = Arc::new(Yonetici {
            durum: Mutex::new(ArkDurum { kayit, ..Default::default() }),
            anahtarlar: Mutex::new(HashMap::new()),
            dur: Mutex::new(Arc::new(AtomicBool::new(false))),
            ortak,
            benim_ad: Mutex::new(ad),
            dm_kuyruk: Mutex::new(HashMap::new()),
            kalici,
        });
        y.clone().yeniden_dinle();
        y
    }

    fn kaydet(&self) {
        if self.kalici {
            self.durum.lock().kayit.kaydet();
        }
    }

    fn anahtar(&self, kod: &str) -> Arc<Anahtar> {
        if let Some(a) = self.anahtarlar.lock().get(kod) {
            return a.clone();
        }
        let a = Arc::new(Anahtar::koddan(&format!("arkadas-v1:{kod}")));
        self.anahtarlar.lock().insert(kod.to_string(), a.clone());
        a
    }

    fn bildir(&self, s: impl Into<String>) {
        self.durum.lock().bildirim = Some((s.into(), Instant::now()));
    }

    /// Dinlenecek bütün kodlar: arkadaşlar, davetlerim, bekleyen isteklerim.
    fn kodlar(&self) -> Vec<String> {
        let d = self.durum.lock();
        let mut v: Vec<String> = d.kayit.arkadaslar.iter().map(|a| a.kod.clone()).collect();
        v.extend(d.kayit.davetlerim.iter().map(|x| x.0.clone()));
        v.extend(d.kayit.bekleyen.iter().map(|x| x.0.clone()));
        v.sort();
        v.dedup();
        v
    }

    /// Dinleyiciyi (yeniden) başlatır: kod listesi değişince çağrılır.
    pub fn yeniden_dinle(self: Arc<Self>) {
        let yeni = Arc::new(AtomicBool::new(false));
        let eski = std::mem::replace(&mut *self.dur.lock(), yeni.clone());
        eski.store(true, Ordering::Relaxed);
        std::thread::spawn(move || {
            let mut bekle = 1u64;
            while !yeni.load(Ordering::Relaxed) {
                let kodlar = self.kodlar();
                if kodlar.is_empty() {
                    self.durum.lock().baglanti = false;
                    return;
                }
                match self.dinle(&kodlar, &yeni) {
                    Ok(()) => bekle = 1,
                    Err(_) => {
                        self.durum.lock().baglanti = false;
                        bekle = (bekle * 2).min(60);
                    }
                }
                for _ in 0..bekle * 10 {
                    if yeni.load(Ordering::Relaxed) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        });
    }

    fn dinle(self: &Arc<Self>, kodlar: &[String], dur: &AtomicBool) -> Result<(), String> {
        let mut konu_kod: HashMap<String, String> = HashMap::new();
        for k in kodlar {
            konu_kod.insert(self.anahtar(k).konu.clone(), k.clone());
        }
        let konular: Vec<&str> = konu_kod.keys().map(|s| s.as_str()).collect();
        let son = self.durum.lock().kayit.son_gorulme;
        let s = simdi();
        let since = if son > 0 && s.saturating_sub(son) < 12 * 3600 { format!("?since={}", son) } else { String::new() };
        let url = format!("{PANO}/{}/json{since}", konular.join(","));
        let cevap = crate::sinyal::ajan().get(&url).call().map_err(|e| e.to_string())?;
        let okuyucu = BufReader::new(cevap.into_reader());
        for satir in okuyucu.lines() {
            if dur.load(Ordering::Relaxed) {
                return Ok(());
            }
            let satir = satir.map_err(|e| e.to_string())?;
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&satir) else { continue };
            match v["event"].as_str() {
                Some("open") => self.durum.lock().baglanti = true,
                Some("message") => {
                    let zaman = v["time"].as_u64().unwrap_or(s);
                    let Some(kod) = v["topic"].as_str().and_then(|t| konu_kod.get(t)) else { continue };
                    let Some(m) = v["message"].as_str() else { continue };
                    let Ok(ham) = base64::engine::general_purpose::STANDARD.decode(m.trim()) else { continue };
                    let Some(acik) = self.anahtar(kod).ac(&ham) else { continue };
                    let Ok(il) = serde_json::from_slice::<Ileti>(&acik) else { continue };
                    {
                        let mut d = self.durum.lock();
                        if zaman > d.kayit.son_gorulme {
                            d.kayit.son_gorulme = zaman;
                        }
                        if il.kimden == d.kayit.cihaz {
                            continue;
                        }
                    }
                    let degisti = self.isle(kod.clone(), il, zaman);
                    self.kaydet();
                    if degisti {
                        return Ok(()); // kod listesi değişti: yeniden bağlan
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Gelen mesajı işler. Kod listesi değiştiyse true.
    fn isle(self: &Arc<Self>, kod: String, il: Ileti, zaman: u64) -> bool {
        let ad: String = il.ad.chars().filter(|c| !c.is_control()).take(24).collect();
        let yas = simdi().saturating_sub(zaman);
        let mut d = self.durum.lock();
        let arkadas = d.kayit.arkadaslar.iter().find(|a| a.kod == kod).map(|a| a.ad.clone());
        if arkadas.is_some() {
            let e = d.kayit.son_duyma.entry(kod.clone()).or_insert(0);
            *e = (*e).max(zaman);
        }
        match il.t.as_str() {
            "mesaj" => {
                let Some(ad) = arkadas else { return false };
                let liste = d.kayit.mesajlar.entry(kod.clone()).or_default();
                let mut yeni = 0;
                for m in il.metinler.iter().take(20) {
                    let metin: String = m.chars().filter(|c| !c.is_control() || *c == '\n').take(2000).collect();
                    if metin.trim().is_empty() || liste.iter().any(|x| !x.ben && x.zaman == zaman && x.metin == metin) {
                        continue;
                    }
                    liste.push(DmMesaj { ben: false, metin, zaman });
                    yeni += 1;
                }
                if liste.len() > DM_GECMIS {
                    let fazla = liste.len() - DM_GECMIS;
                    liste.drain(..fazla);
                }
                if yeni > 0 {
                    *d.kayit.okunmamis.entry(kod).or_insert(0) += yeni;
                    if yas < 120 {
                        d.bildirim = Some((format!("💬 {ad} sana mesaj gönderdi."), Instant::now()));
                        drop(d);
                        self.ortak.mesaj_sesi();
                    }
                }
                false
            }
            "istek" => {
                if d.kayit.davetlerim.iter().any(|x| x.0 == kod) && !d.istekler.iter().any(|i| i.kod == kod) {
                    d.istekler.push(Istek { kod, ad: ad.clone() });
                    drop(d);
                    self.ortak.mesaj_sesi();
                    crate::tepsi::dikkat_cek();
                }
                false
            }
            "kabul" => {
                let bekliyordu = d.kayit.bekleyen.iter().any(|x| x.0 == kod) || d.kayit.davetlerim.iter().any(|x| x.0 == kod);
                if bekliyordu && arkadas.is_none() {
                    d.kayit.bekleyen.retain(|x| x.0 != kod);
                    d.kayit.davetlerim.retain(|x| x.0 != kod);
                    d.kayit.arkadaslar.push(Arkadas { ad: ad.clone(), kod, eklendi: simdi() });
                    d.bildirim = Some((format!("{ad} arkadaşlığını kabul etti."), Instant::now()));
                }
                false
            }
            "red" => {
                if d.kayit.bekleyen.iter().any(|x| x.0 == kod) {
                    d.kayit.bekleyen.retain(|x| x.0 != kod);
                    d.bildirim = Some((format!("{ad} arkadaşlık isteğini reddetti."), Instant::now()));
                    return true;
                }
                false
            }
            "ara" => {
                let Some(ad) = arkadas else { return false };
                if yas > ARAMA_OMRU || crate::sifre::duzelt(&il.oda).is_none() {
                    d.kayit.cevapsiz.push(Cevapsiz { ad, zaman });
                    return false;
                }
                if d.gelen.is_some() {
                    return false; // zaten çalıyor
                }
                d.gelen = Some(GelenArama { kod: kod.clone(), ad, oda: il.oda, bas: Instant::now() });
                drop(d);
                self.calmaya_basla(kod);
                false
            }
            "iptal" => {
                if d.gelen.as_ref().is_some_and(|g| g.kod == kod) {
                    let g = d.gelen.take().unwrap();
                    d.kayit.cevapsiz.push(Cevapsiz { ad: g.ad, zaman });
                }
                false
            }
            "reddet" => {
                if let Some(ad) = arkadas {
                    if d.aranan.as_ref().is_some_and(|a| a.0 == kod) {
                        d.aranan = None;
                    }
                    d.bildirim = Some((format!("{ad} aramayı reddetti."), Instant::now()));
                }
                false
            }
            "sil" => {
                if arkadas.is_some() {
                    d.kayit.arkadaslar.retain(|a| a.kod != kod);
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    /// Gelen arama: 40 saniye boyunca zil çalar, pencere öne gelir. Açılmazsa cevapsız olur.
    fn calmaya_basla(self: &Arc<Self>, kod: String) {
        crate::tepsi::dikkat_cek();
        let ortak = self.ortak.clone();
        let y = self.clone();
        std::thread::spawn(move || {
            let bas = Instant::now();
            loop {
                let hala = y.durum.lock().gelen.as_ref().is_some_and(|g| g.kod == kod);
                if !hala {
                    return;
                }
                if bas.elapsed() > Duration::from_secs(ARAMA_OMRU) {
                    let mut d = y.durum.lock();
                    if let Some(g) = d.gelen.take() {
                        d.kayit.cevapsiz.push(Cevapsiz { ad: g.ad, zaman: simdi() });
                    }
                    drop(d);
                    y.kaydet();
                    return;
                }
                ortak.zil_cal();
                std::thread::sleep(Duration::from_millis(2200));
            }
        });
    }

    fn gonder(&self, kod: &str, t: &str, oda: &str) {
        self.ileti_gonder(kod, Ileti { t: t.into(), ad: self.benim_ad.lock().clone(), oda: oda.into(), kimden: self.durum.lock().kayit.cihaz, metinler: Vec::new() });
    }

    fn ileti_gonder(&self, kod: &str, il: Ileti) {
        let a = self.anahtar(kod);
        std::thread::spawn(move || {
            let govde = base64::engine::general_purpose::STANDARD.encode(a.kilitle(&serde_json::to_vec(&il).unwrap()));
            for _ in 0..2 {
                match crate::sinyal::yaz(&a.konu, &govde) {
                    Ok(()) => return,
                    Err(e) if e.contains("hakkı doldu") => return,
                    Err(_) => std::thread::sleep(Duration::from_secs(3)),
                }
            }
        });
    }

    // ---------- Arayüzden çağrılanlar ----------

    /// Yeni davet kodu üretir (24 saat geçerli).
    pub fn davet_olustur(self: &Arc<Self>) -> String {
        let kod = crate::sifre::yeni_kod();
        self.durum.lock().kayit.davetlerim.push((kod.clone(), simdi()));
        self.kaydet();
        self.clone().yeniden_dinle();
        kod
    }

    /// Arkadaşın verdiği kodu girer ve istek yollar.
    pub fn kod_gir(self: &Arc<Self>, kod: &str) -> Result<(), String> {
        let kod = crate::sifre::duzelt(kod).ok_or("Kod 16 karakter olmalı (örnek: K7F3-Q9ZM-2XWA-H8PD).")?;
        {
            let mut d = self.durum.lock();
            if d.kayit.arkadaslar.iter().any(|a| a.kod == kod) {
                return Err("Bu kişi zaten arkadaşın.".into());
            }
            if d.kayit.davetlerim.iter().any(|x| x.0 == kod) {
                return Err("Bu senin kendi davet kodun; arkadaşına gönder.".into());
            }
            d.kayit.bekleyen.retain(|x| x.0 != kod);
            d.kayit.bekleyen.push((kod.clone(), simdi()));
        }
        self.kaydet();
        self.clone().yeniden_dinle();
        // Dinleyici abone olsun diye biraz bekleyip gönder (kabul cevabı kaçmasın).
        let y = self.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            y.gonder(&kod, "istek", "");
        });
        Ok(())
    }

    /// Odadaki birinin kartından gelen davet: kabul edilirse arkadaş olunur.
    pub fn oda_daveti(&self, kod: String, ad: String) {
        let mut d = self.durum.lock();
        if crate::sifre::duzelt(&kod).as_deref() != Some(kod.as_str()) || d.istekler.iter().any(|i| i.kod == kod) || d.kayit.arkadaslar.iter().any(|a| a.kod == kod) {
            return;
        }
        d.istekler.push(Istek { kod, ad: ad.chars().take(24).collect() });
    }

    /// Odada birine davet göndermek için kod üretir (24 saat geçerli, kabulü bekler).
    pub fn oda_icin_davet(self: &Arc<Self>) -> String {
        self.davet_olustur()
    }

    pub fn istek_kabul(self: &Arc<Self>, kod: &str) {
        let Some(i) = self.durum.lock().istekler.iter().find(|i| i.kod == kod).cloned() else { return };
        {
            let mut d = self.durum.lock();
            d.istekler.retain(|x| x.kod != kod);
            d.kayit.davetlerim.retain(|x| x.0 != kod);
            if !d.kayit.arkadaslar.iter().any(|a| a.kod == kod) {
                d.kayit.arkadaslar.push(Arkadas { ad: i.ad, kod: kod.to_string(), eklendi: simdi() });
            }
        }
        self.kaydet();
        self.gonder(kod, "kabul", "");
        self.clone().yeniden_dinle();
    }

    pub fn istek_red(self: &Arc<Self>, kod: &str) {
        {
            let mut d = self.durum.lock();
            d.istekler.retain(|x| x.kod != kod);
            d.kayit.davetlerim.retain(|x| x.0 != kod);
        }
        self.kaydet();
        self.gonder(kod, "red", "");
        self.clone().yeniden_dinle();
    }

    pub fn ara(&self, kod: &str, oda: &str) {
        self.durum.lock().aranan = Some((kod.to_string(), Instant::now()));
        self.gonder(kod, "ara", oda);
    }

    pub fn aramayi_iptal(&self) {
        let aranan = self.durum.lock().aranan.take();
        if let Some((kod, _)) = aranan {
            self.gonder(&kod, "iptal", "");
        }
    }

    /// Gelen aramayı açar: katılınacak oda kodunu döner.
    pub fn aramayi_ac(&self) -> Option<String> {
        self.durum.lock().gelen.take().map(|g| g.oda)
    }

    pub fn aramayi_reddet(&self) {
        let gelen = self.durum.lock().gelen.take();
        if let Some(g) = gelen {
            self.gonder(&g.kod, "reddet", "");
        }
    }

    pub fn sil(self: &Arc<Self>, kod: &str) {
        self.gonder(kod, "sil", "");
        self.durum.lock().kayit.arkadaslar.retain(|a| a.kod != kod);
        self.kaydet();
        self.clone().yeniden_dinle();
    }

    /// Özel mesaj: hemen geçmişe yazılır, 2 saniye içinde yazılanlarla birlikte tek gönderimde yollanır.
    pub fn mesaj_yaz(self: &Arc<Self>, kod: &str, metin: &str) -> Result<(), String> {
        let metin = metin.trim();
        if metin.is_empty() {
            return Ok(());
        }
        if let Some(e) = self.dm_engeli() {
            return Err(e);
        }
        let ilk = {
            let mut q = self.dm_kuyruk.lock();
            let v = q.entry(kod.to_string()).or_default();
            v.push(metin.chars().take(2000).collect());
            v.len() == 1
        };
        {
            let mut d = self.durum.lock();
            let liste = d.kayit.mesajlar.entry(kod.to_string()).or_default();
            liste.push(DmMesaj { ben: true, metin: metin.chars().take(2000).collect(), zaman: simdi() });
            if liste.len() > DM_GECMIS {
                let fazla = liste.len() - DM_GECMIS;
                liste.drain(..fazla);
            }
        }
        self.kaydet();
        if ilk {
            let y = self.clone();
            let kod = kod.to_string();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(2));
                let metinler = y.dm_kuyruk.lock().remove(&kod).unwrap_or_default();
                if metinler.is_empty() {
                    return;
                }
                {
                    let mut d = y.durum.lock();
                    let b = bugun();
                    if d.kayit.dm_gun.0 != b {
                        d.kayit.dm_gun = (b, 0);
                    }
                    d.kayit.dm_gun.1 += 1;
                }
                y.kaydet();
                let il = Ileti { t: "mesaj".into(), ad: y.benim_ad.lock().clone(), oda: String::new(), kimden: y.durum.lock().kayit.cihaz, metinler };
                y.ileti_gonder(&kod, il);
            });
        }
        Ok(())
    }

    /// Özel mesaj neden gönderilemez (None: gönderilebilir).
    pub fn dm_engeli(&self) -> Option<String> {
        let k = crate::sinyal::KOTA.lock();
        if k.bilinen && k.kalan < DM_KOTA_ALT {
            return Some(format!("ntfy günlük hakkı azaldı ({} kaldı): mesajlaşma yarına kadar kapalı, arama çalışır.", k.kalan));
        }
        drop(k);
        let n = self.dm_bugun();
        if n >= DM_GUNLUK {
            return Some(format!("Bugünkü {DM_GUNLUK} mesaj gönderim hakkı doldu; arama çalışır."));
        }
        None
    }

    pub fn dm_bugun(&self) -> u32 {
        let d = self.durum.lock();
        if d.kayit.dm_gun.0 == bugun() { d.kayit.dm_gun.1 } else { 0 }
    }

    pub fn okundu(&self, kod: &str) {
        let degisti = self.durum.lock().kayit.okunmamis.remove(kod).is_some();
        if degisti {
            self.kaydet();
        }
    }

    /// Odada görülen arkadaşın avatarını hatırla.
    pub fn pp_guncelle(&self, ad: &str, deger: u32) {
        let mut d = self.durum.lock();
        let Some(kod) = d.kayit.arkadaslar.iter().find(|a| a.ad == ad).map(|a| a.kod.clone()) else { return };
        if d.kayit.pp.get(&kod) == Some(&deger) {
            return;
        }
        d.kayit.pp.insert(kod, deger);
        drop(d);
        self.kaydet();
    }

    pub fn cevapsizlari_temizle(&self) {
        self.durum.lock().kayit.cevapsiz.clear();
        self.kaydet();
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn bugun_tarihi() {
        let b = bugun();
        assert_eq!(b.len(), 10, "{b}");
        assert!(b.ends_with("2026") || b.ends_with("2027"), "{b}");
        println!("bugun = {b}");
    }

    #[test]
    fn dm_gelen_mesaj_kaydedilir() {
        let ortak = Arc::new(Ortak::yeni(crate::ortak::CanliAyar { sus: false, sagir: false, gurultu: false, yanki: false, esik_db: -50.0, giris_kazanc: 1.0, cikis_ses: 1.0, kendini_duy: false, bas_konus: false, bas_konus_tus: 0x56, kisi_ses: Default::default(), dosya_izin: true, azami_dosya_mb: 1 }));
        let y = Yonetici::kur(ortak, "A".into(), false);
        y.durum.lock().kayit.arkadaslar.push(Arkadas { ad: "B".into(), kod: "K".into(), eklendi: 0 });
        let il = Ileti { t: "mesaj".into(), ad: "B".into(), oda: String::new(), kimden: 7, metinler: vec!["selam".into(), "naber".into()] };
        y.isle("K".into(), il, simdi());
        let d = y.durum.lock();
        assert_eq!(d.kayit.mesajlar["K"].len(), 2);
        assert_eq!(d.kayit.okunmamis["K"], 2);
    }

    fn bekle(sn: u64, mut f: impl FnMut() -> bool) -> bool {
        let bas = Instant::now();
        while bas.elapsed() < Duration::from_secs(sn) {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    /// Gerçek ntfy üzerinden: zaten arkadaş iki taraf, hızlı yazılan 3 mesaj tek gönderimde gider.
    #[test]
    #[ignore]
    fn canli_dm() {
        let ayar = crate::ortak::CanliAyar { sus: false, sagir: false, gurultu: false, yanki: false, esik_db: -50.0, giris_kazanc: 1.0, cikis_ses: 1.0, kendini_duy: false, bas_konus: false, bas_konus_tus: 0x56, kisi_ses: Default::default(), dosya_izin: true, azami_dosya_mb: 1 };
        let kod = crate::sifre::yeni_kod();
        let a = Yonetici::kur(Arc::new(Ortak::yeni(ayar.clone())), "Ayse".into(), false);
        let b = Yonetici::kur(Arc::new(Ortak::yeni(ayar)), "Burak".into(), false);
        a.durum.lock().kayit.arkadaslar.push(Arkadas { ad: "Burak".into(), kod: kod.clone(), eklendi: 0 });
        b.durum.lock().kayit.arkadaslar.push(Arkadas { ad: "Ayse".into(), kod: kod.clone(), eklendi: 0 });
        b.clone().yeniden_dinle();
        assert!(bekle(15, || b.durum.lock().baglanti), "dinleyici bağlanmadı");
        std::thread::sleep(Duration::from_millis(800));
        let once = crate::sinyal::SUREC_GONDERIM.load(Ordering::Relaxed);
        for m in ["selam", "naber", "akşam oynuyor muyuz"] {
            a.mesaj_yaz(&kod, m).unwrap();
        }
        assert!(bekle(20, || b.durum.lock().kayit.mesajlar.get(&kod).is_some_and(|v| v.len() == 3)), "mesajlar gelmedi");
        let harcanan = crate::sinyal::SUREC_GONDERIM.load(Ordering::Relaxed) - once;
        println!("3 mesaj, {harcanan} gönderim");
        assert_eq!(harcanan, 1);
        assert_eq!(a.dm_bugun(), 1);
    }

    /// Gerçek ntfy üzerinden: davet, kabul, arama, reddetme, silme.
    #[test]
    #[ignore]
    fn canli_arkadas() {
        let ayar = crate::ortak::CanliAyar { sus: false, sagir: false, gurultu: false, yanki: false, esik_db: -50.0, giris_kazanc: 1.0, cikis_ses: 1.0, kendini_duy: false, bas_konus: false, bas_konus_tus: 0x56, kisi_ses: Default::default(), dosya_izin: true, azami_dosya_mb: 1 };
        let a = Yonetici::kur(Arc::new(Ortak::yeni(ayar.clone())), "Ayse".into(), false);
        let b = Yonetici::kur(Arc::new(Ortak::yeni(ayar)), "Burak".into(), false);
        let kod = a.davet_olustur();
        std::thread::sleep(Duration::from_secs(2));
        b.kod_gir(&kod).unwrap();
        assert!(bekle(20, || !a.durum.lock().istekler.is_empty()), "istek gelmedi");
        assert_eq!(a.durum.lock().istekler[0].ad, "Burak");
        println!("istek geldi");
        a.istek_kabul(&kod);
        assert!(bekle(20, || b.durum.lock().kayit.arkadaslar.len() == 1), "kabul gelmedi");
        assert_eq!(b.durum.lock().kayit.arkadaslar[0].ad, "Ayse");
        assert_eq!(a.durum.lock().kayit.arkadaslar[0].ad, "Burak");
        println!("arkadaş oldular");
        std::thread::sleep(Duration::from_secs(2));
        a.ara(&kod, "K7F3-Q9ZM-2XWA-H8PD");
        assert!(bekle(20, || b.durum.lock().gelen.is_some()), "arama çalmadı");
        assert_eq!(b.durum.lock().gelen.as_ref().unwrap().oda, "K7F3-Q9ZM-2XWA-H8PD");
        println!("arama çaldı");
        b.aramayi_reddet();
        assert!(bekle(20, || a.durum.lock().bildirim.as_ref().is_some_and(|x| x.0.contains("reddetti"))), "ret ulaşmadı");
        println!("reddetme ulaştı");
        a.sil(&kod);
        assert!(bekle(20, || b.durum.lock().kayit.arkadaslar.is_empty()), "silme ulaşmadı");
        println!("silindi");
    }
}
