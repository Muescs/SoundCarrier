//! Ekran paylaşımı.
//!
//! Yayıncı: Windows Graphics Capture ile ekranı yakalar -> hedef çözünürlüğe küçültüp I420'ye çevirir ->
//! OpenH264 ile kodlar -> kareyi ağ iş parçacığına verir (parçalanıp kurucu üzerinden izleyenlere gider).
//! Ekranda değişiklik yoksa saniyede bir aynı kare yeniden kodlanır (izleyici "görüntü geliyor" bilsin).
//! İzleyici: parçaları birleştirir, eksik kare olursa tam kare (anahtar kare) ister, ayrı iş parçacığında çözer.
//! Sistem sesi: varsayılan hoparlörün "loopback" kaydı; bizim çaldığımız arkadaş sesleri yankı engelleyiciyle
//! çıkarılır (yoksa izleyenler kendi seslerini geri duyar). Opus 64 kbps.

use crate::ortak::{Komut, Ortak};
use openh264::decoder::Decoder;
use openh264::encoder::{BitRate, Complexity, Encoder, EncoderConfig, FrameRate, FrameType, RateControlMode, UsageType};
use openh264::formats::{YUVSlices, YUVSource};
use openh264::OpenH264API;
use parking_lot::{Condvar, Mutex};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::*;

pub const PARCA: usize = 1100;

/// (ad, yükseklik, kare hızı, bit hızı kbps)
pub const KALITELER: [(&str, u32, u32, u32); 6] = [
    ("1080p 30 fps", 1080, 30, 6000),
    ("1080p 60 fps", 1080, 60, 9000),
    ("720p 30 fps", 720, 30, 3000),
    ("720p 60 fps", 720, 60, 4500),
    ("480p 30 fps (zayıf internet)", 480, 30, 1200),
    ("360p 30 fps (çok zayıf internet)", 360, 30, 700),
];

pub fn ekranlar() -> Vec<String> {
    Monitor::enumerate()
        .map(|v| {
            v.iter()
                .enumerate()
                .map(|(i, m)| format!("Ekran {} ({}x{})", i + 1, m.width().unwrap_or(0), m.height().unwrap_or(0)))
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------- Yayıncı

#[derive(Default, Clone)]
pub struct YayinIst {
    pub fps: f32,
    pub kbps: f32,
    pub kodlama_ms: f32,
    pub cozunurluk: (u32, u32),
    pub hata: Option<String>,
    pub ses: bool,
}

struct Kare {
    bgra: Vec<u8>,
    w: usize,
    h: usize,
}

type Yuva = Arc<(Mutex<Option<Kare>>, Condvar)>;

struct Yakalayici {
    yuva: Yuva,
    aralik: Duration,
    son: Instant,
    dur: Arc<AtomicBool>,
    tmp: Vec<u8>,
}

impl GraphicsCaptureApiHandler for Yakalayici {
    type Flags = (Yuva, u32, Arc<AtomicBool>);
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let (yuva, fps, dur) = ctx.flags;
        Ok(Yakalayici { yuva, aralik: Duration::from_micros(1_000_000 / fps.max(1) as u64), son: Instant::now() - Duration::from_secs(1), dur, tmp: Vec::new() })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, kontrol: InternalCaptureControl) -> Result<(), Self::Error> {
        if self.dur.load(Ordering::Relaxed) {
            kontrol.stop();
            return Ok(());
        }
        // Hedef kare hızından sık gelen kareleri atla.
        if self.son.elapsed() + Duration::from_millis(2) < self.aralik {
            return Ok(());
        }
        self.son = Instant::now();
        let (w, h) = (frame.width() as usize, frame.height() as usize);
        let mut b = frame.buffer()?;
        let veri = b.as_nopadding_buffer(&mut self.tmp).to_vec();
        let (kilit, cv) = &*self.yuva;
        *kilit.lock() = Some(Kare { bgra: veri, w, h });
        cv.notify_one();
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        self.dur.store(true, Ordering::Relaxed);
        Ok(())
    }
}

/// BGRA -> I420; hedef boyuta küçültür (en yakın komşu, yatayda iki örnek ortalaması).
pub fn donustur(bgra: &[u8], w: usize, h: usize, tw: usize, th: usize, y: &mut [u8], u: &mut [u8], v: &mut [u8]) {
    let sx = (w << 16) / tw;
    let sy = (h << 16) / th;
    let cw = tw / 2;
    for ty in 0..th {
        let ky = ((ty * sy) >> 16).min(h - 1);
        let satir = &bgra[ky * w * 4..(ky + 1) * w * 4];
        let ys = &mut y[ty * tw..(ty + 1) * tw];
        for (tx, cikis) in ys.iter_mut().enumerate() {
            let k = ((tx * sx) >> 16).min(w - 1) * 4;
            let (b, g, r) = (satir[k] as i32, satir[k + 1] as i32, satir[k + 2] as i32);
            *cikis = (((66 * r + 129 * g + 25 * b + 128) >> 8) + 16) as u8;
        }
        if ty % 2 == 0 {
            let ci = (ty / 2) * cw;
            for cx in 0..cw {
                let k = (((cx * 2) * sx) >> 16).min(w - 1) * 4;
                let (b, g, r) = (satir[k] as i32, satir[k + 1] as i32, satir[k + 2] as i32);
                u[ci + cx] = (((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128).clamp(0, 255) as u8;
                v[ci + cx] = (((112 * r - 94 * g - 18 * b + 128) >> 8) + 128).clamp(0, 255) as u8;
            }
        }
    }
}

pub struct Yayin {
    dur: Arc<AtomicBool>,
    kontrol: Option<CaptureControl<Yakalayici, Box<dyn std::error::Error + Send + Sync>>>,
    pub ist: Arc<Mutex<YayinIst>>,
    _ses: Option<SistemSesi>,
}

impl Drop for Yayin {
    fn drop(&mut self) {
        self.dur.store(true, Ordering::Relaxed);
        if let Some(k) = self.kontrol.take() {
            let _ = k.stop();
        }
    }
}

impl Yayin {
    pub fn baslat(ortak: Arc<Ortak>, ekran: usize, kalite: usize, sistem_sesi: bool) -> Result<Yayin, String> {
        let (_, hedef_h, fps, kbps) = KALITELER[kalite.min(KALITELER.len() - 1)];
        let monitor = Monitor::from_index(ekran + 1).or_else(|_| Monitor::primary()).map_err(|e| format!("Ekran bulunamadı: {e}"))?;
        let dur = Arc::new(AtomicBool::new(false));
        let yuva: Yuva = Arc::new((Mutex::new(None), Condvar::new()));
        let ist = Arc::new(Mutex::new(YayinIst::default()));
        let ayar = Settings::new(
            monitor,
            CursorCaptureSettings::WithCursor,
            DrawBorderSettings::WithoutBorder,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Default,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            (yuva.clone(), fps, dur.clone()),
        );
        let kontrol = Yakalayici::start_free_threaded(ayar).map_err(|e| format!("Ekran yakalanamadı: {e}"))?;
        // Kodlayıcı iş parçacığı
        {
            let (dur, ist, ortak) = (dur.clone(), ist.clone(), ortak.clone());
            std::thread::spawn(move || kodlayici(ortak, yuva, dur, ist, hedef_h, fps, kbps));
        }
        let ses = if sistem_sesi {
            match SistemSesi::baslat(ortak.clone()) {
                Ok(s) => {
                    ist.lock().ses = true;
                    Some(s)
                }
                Err(e) => {
                    ist.lock().hata = Some(format!("Sistem sesi alınamadı: {e}"));
                    None
                }
            }
        } else {
            None
        };
        ortak.yayinda.store(true, Ordering::Relaxed);
        Ok(Yayin { dur, kontrol: Some(kontrol), ist, _ses: ses })
    }
}

fn kodlayici(ortak: Arc<Ortak>, yuva: Yuva, dur: Arc<AtomicBool>, ist: Arc<Mutex<YayinIst>>, hedef_h: u32, fps: u32, kbps: u32) {
    let ayar = EncoderConfig::new()
        .usage_type(UsageType::CameraVideoRealTime)
        .complexity(Complexity::Low)
        .num_threads(4)
        .bitrate(BitRate::from_bps(kbps * 1000))
        .max_frame_rate(FrameRate::from_hz(fps as f32))
        .rate_control_mode(RateControlMode::Bitrate)
        .skip_frames(true);
    let mut enc = match Encoder::with_api_config(OpenH264API::from_source(), ayar) {
        Ok(e) => e,
        Err(e) => {
            ist.lock().hata = Some(format!("Kodlayıcı açılamadı: {e}"));
            return;
        }
    };
    let mut son_kare: Option<Kare> = None;
    let mut boyut = (0usize, 0usize);
    let (mut y, mut u, mut v) = (Vec::new(), Vec::new(), Vec::new());
    let mut sayac = (0u32, 0usize, 0f32, Instant::now()); // kare, bayt, toplam kodlama ms, başlangıç
    let mut son_anahtar = Instant::now() - Duration::from_secs(10);
    while !dur.load(Ordering::Relaxed) {
        // Yeni kare bekle (en fazla 1 sn; gelmezse son kare yeniden kodlanır)
        let yeni = {
            let (kilit, cv) = &*yuva;
            let mut g = kilit.lock();
            if g.is_none() {
                cv.wait_for(&mut g, Duration::from_millis(1000));
            }
            g.take()
        };
        if let Some(k) = yeni {
            son_kare = Some(k);
        }
        let Some(k) = &son_kare else { continue };
        let bas = Instant::now();
        // Hedef boyut: yükseklik en fazla hedef, en-boy oranı korunur, çift sayı
        let th = (hedef_h as usize).min(k.h) & !1;
        let tw = ((k.w * th / k.h.max(1)) & !1).max(2);
        if boyut != (tw, th) {
            boyut = (tw, th);
            y = vec![0u8; tw * th];
            u = vec![128u8; tw * th / 4];
            v = vec![128u8; tw * th / 4];
            enc.force_intra_frame();
            ist.lock().cozunurluk = (tw as u32, th as u32);
        }
        donustur(&k.bgra, k.w, k.h, tw, th, &mut y, &mut u, &mut v);
        if ortak.anahtar_iste.swap(false, Ordering::Relaxed) && son_anahtar.elapsed() > Duration::from_millis(500) {
            enc.force_intra_frame();
            son_anahtar = Instant::now();
        }
        let kaynak = YUVSlices::new((&y, &u, &v), (tw, th), (tw, tw / 2, tw / 2));
        let (veri, anahtar) = match enc.encode(&kaynak) {
            Ok(bs) => (bs.to_vec(), matches!(bs.frame_type(), FrameType::IDR | FrameType::I)),
            Err(e) => {
                ist.lock().hata = Some(format!("Kodlama hatası: {e}"));
                continue;
            }
        };
        let ms = bas.elapsed().as_secs_f32() * 1000.0;
        if veri.is_empty() {
            continue; // bit hızı için atlanan kare
        }
        sayac.0 += 1;
        sayac.1 += veri.len();
        sayac.2 += ms;
        ortak.gonder(Komut::YayinKare { anahtar, veri, kodlama_ms: ms.min(255.0) as u8 });
        if sayac.3.elapsed() >= Duration::from_secs(1) {
            let sn = sayac.3.elapsed().as_secs_f32();
            let mut i = ist.lock();
            i.fps = sayac.0 as f32 / sn;
            i.kbps = sayac.1 as f32 * 8.0 / 1000.0 / sn;
            i.kodlama_ms = sayac.2 / sayac.0.max(1) as f32;
            if i.kodlama_ms > 1000.0 / fps as f32 * 0.9 {
                i.hata = Some(format!("E3 Bilgisayarın bu kaliteye yetişemiyor (kare başı {:.0} ms). Daha düşük kalite seç.", i.kodlama_ms));
            } else if i.hata.as_deref().is_some_and(|h| h.starts_with("E3")) {
                i.hata = None;
            }
            sayac = (0, 0, 0.0, Instant::now());
        }
    }
    ortak.yayinda.store(false, Ordering::Relaxed);
}

/// Kodlanmış kareyi ağ paketlerine böler: [kare u32][p u16][toplam u16][bayrak u8][kodlama ms u8][veri]
pub fn parcala(kare_no: u32, anahtar: bool, kodlama_ms: u8, veri: &[u8]) -> Vec<Vec<u8>> {
    let parcalar: Vec<&[u8]> = veri.chunks(PARCA).collect();
    let toplam = parcalar.len() as u16;
    parcalar
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut v = Vec::with_capacity(c.len() + 10);
            v.extend_from_slice(&kare_no.to_be_bytes());
            v.extend_from_slice(&(i as u16).to_be_bytes());
            v.extend_from_slice(&toplam.to_be_bytes());
            v.push(anahtar as u8);
            v.push(kodlama_ms);
            v.extend_from_slice(c);
            v
        })
        .collect()
}

// ---------------------------------------------------------------- Sistem sesi

pub struct SistemSesi {
    _akis: cpal::Stream,
    dur: Arc<AtomicBool>,
}

impl Drop for SistemSesi {
    fn drop(&mut self) {
        self.dur.store(true, Ordering::Relaxed);
    }
}

impl SistemSesi {
    fn baslat(ortak: Arc<Ortak>) -> Result<SistemSesi, String> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let cihaz = cpal::default_host().default_output_device().ok_or("hoparlör yok")?;
        let cfg = cihaz.default_output_config().map_err(|e| e.to_string())?;
        let kanal = cfg.channels() as usize;
        let hiz = cfg.sample_rate().0;
        let (tx, rx) = sync_channel::<Vec<f32>>(64);
        let gonder = move |d: &[f32]| {
            let mono: Vec<f32> = d.chunks(kanal).map(|c| c.iter().sum::<f32>() / kanal as f32).collect();
            let _ = tx.try_send(mono);
        };
        let hata = |e| eprintln!("sistem sesi: {e}");
        let akis = match cfg.sample_format() {
            cpal::SampleFormat::F32 => cihaz.build_input_stream(&cfg.config(), move |d: &[f32], _| gonder(d), hata, None),
            cpal::SampleFormat::I16 => {
                let mut g = gonder;
                cihaz.build_input_stream(&cfg.config(), move |d: &[i16], _| g(&d.iter().map(|&x| x as f32 / 32768.0).collect::<Vec<_>>()), hata, None)
            }
            f => return Err(format!("desteklenmeyen biçim {f:?}")),
        }
        .map_err(|e| e.to_string())?;
        akis.play().map_err(|e| e.to_string())?;
        let dur = Arc::new(AtomicBool::new(false));
        let d2 = dur.clone();
        std::thread::spawn(move || sistem_sesi_dongusu(ortak, rx, hiz, d2));
        Ok(SistemSesi { _akis: akis, dur })
    }
}

fn sistem_sesi_dongusu(ortak: Arc<Ortak>, rx: Receiver<Vec<f32>>, hiz: u32, dur: Arc<AtomicBool>) {
    let mut donus = crate::ses::Donusturucu::yeni(hiz, 48000);
    let mut tampon: Vec<f32> = Vec::new();
    let mut kod = crate::ses::Kodlayici::muzik();
    // Bizim çaldığımız arkadaş seslerini (yankı engelleyiciyle) çıkar.
    let mut yanki = crate::ses::YankiEngelleyici::yeni().ok();
    let mut referans: VecDeque<f32> = VecDeque::new();
    while !dur.load(Ordering::Relaxed) {
        let Ok(parca) = rx.recv_timeout(Duration::from_millis(200)) else { continue };
        for x in parca {
            donus.it(x, &mut |o| tampon.push(o));
        }
        // Çalınan sesin kopyası (ses motoru ortak.calinan_yayin'a da yazar)
        referans.extend(ortak.calinan_yayin.lock().drain(..));
        while tampon.len() >= 960 {
            let mut kare: Vec<f32> = tampon.drain(..960).collect();
            if let Some(y) = yanki.as_mut() {
                let n = (referans.len() / 480 * 480).min(960 * 4);
                let r: Vec<f32> = referans.drain(..n).collect();
                if y.isle(&r, &mut kare).is_err() {
                    yanki = None;
                }
            }
            if referans.len() > 48000 {
                let fazla = referans.len() - 4800;
                referans.drain(..fazla);
            }
            if let Some(p) = kod.kodla(&kare) {
                ortak.gonder(Komut::YayinSes(p));
            }
        }
    }
}

// ---------------------------------------------------------------- İzleyici

#[derive(Default, Clone)]
pub struct IzlemeIst {
    pub fps: f32,
    pub kbps: f32,
    pub kayip: u32,
    pub cozunurluk: (u32, u32),
    pub kodlama_ms: u8,
    pub cozme_ms: f32,
    pub son_kare: Option<Instant>,
    /// Çözücü hata verdi: tam kare istenmeli.
    pub anahtar_gerek: bool,
    /// (saat, mesaj) — en yeni sonda
    pub hatalar: VecDeque<(String, String)>,
}

impl IzlemeIst {
    fn hata(&mut self, s: String) {
        if self.hatalar.back().is_some_and(|h| h.1 == s) {
            return;
        }
        self.hatalar.push_back((crate::ortak::saat(), s));
        while self.hatalar.len() > 8 {
            self.hatalar.pop_front();
        }
    }
}

pub struct Goruntu {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    pub sayac: u64,
}

struct Parcali {
    parcalar: Vec<Option<Vec<u8>>>,
    gelen: usize,
    anahtar: bool,
    kms: u8,
}

pub struct Izleyici {
    pub yayinci: u16,
    acilis: Instant,
    kareler: BTreeMap<u32, Parcali>,
    son_tamam: Option<u32>,
    bekle_anahtar: bool,
    son_istek: Instant,
    tx: SyncSender<Vec<u8>>,
    pub ist: Arc<Mutex<IzlemeIst>>,
    pub goruntu: Arc<Mutex<Option<Goruntu>>>,
    bayt: (usize, Instant),
}

impl Izleyici {
    pub fn yeni(yayinci: u16) -> Izleyici {
        let (tx, rx) = sync_channel::<Vec<u8>>(8);
        let ist = Arc::new(Mutex::new(IzlemeIst::default()));
        let goruntu = Arc::new(Mutex::new(None));
        {
            let (ist, goruntu) = (ist.clone(), goruntu.clone());
            std::thread::spawn(move || cozucu(rx, ist, goruntu));
        }
        Izleyici { yayinci, kareler: BTreeMap::new(), son_tamam: None, bekle_anahtar: true, son_istek: Instant::now() - Duration::from_secs(5), tx, ist, goruntu, bayt: (0, Instant::now()), acilis: Instant::now() }
    }

    /// Bir parça işler. Anahtar kare istenmesi gerekiyorsa true döner.
    pub fn parca(&mut self, g: &[u8]) -> bool {
        if g.len() < 10 {
            return false;
        }
        let no = u32::from_be_bytes(g[0..4].try_into().unwrap());
        let p = u16::from_be_bytes([g[4], g[5]]) as usize;
        let toplam = u16::from_be_bytes([g[6], g[7]]) as usize;
        let anahtar = g[8] & 1 != 0;
        let kms = g[9];
        let veri = &g[10..];
        self.bayt.0 += g.len();
        if toplam == 0 || toplam > 4000 || p >= toplam || self.son_tamam.is_some_and(|s| no <= s) {
            return false;
        }
        let k = self.kareler.entry(no).or_insert_with(|| Parcali { parcalar: vec![None; toplam], gelen: 0, anahtar, kms });
        if k.parcalar.len() != toplam || k.parcalar[p].is_some() {
            return false;
        }
        k.parcalar[p] = Some(veri.to_vec());
        k.gelen += 1;
        let mut iste = false;
        if k.gelen == toplam {
            let k = self.kareler.remove(&no).unwrap();
            // Bundan eski bitmemiş kareler kayıp sayılır.
            let eksik: Vec<u32> = self.kareler.range(..no).map(|(n, _)| *n).collect();
            let kayip = !eksik.is_empty() || self.son_tamam.is_some_and(|s| no != s + 1);
            for n in eksik {
                self.kareler.remove(&n);
            }
            {
                let mut i = self.ist.lock();
                i.kodlama_ms = k.kms;
                if kayip {
                    i.kayip += 1;
                }
            }
            if kayip && !k.anahtar {
                self.bekle_anahtar = true;
                self.ist.lock().hata("E1 Paket kaybı: kare eksik geldi, yayıncıdan tam kare istendi.".into());
            }
            self.son_tamam = Some(no);
            if k.anahtar {
                self.bekle_anahtar = false;
            }
            if !self.bekle_anahtar {
                let veri: Vec<u8> = k.parcalar.into_iter().flatten().flatten().collect();
                match self.tx.try_send(veri) {
                    Ok(()) => {}
                    Err(TrySendError::Full(_)) => {
                        self.bekle_anahtar = true;
                        self.ist.lock().hata("E2 Bilgisayarın görüntüyü çözmeye yetişemiyor; kare atlandı.".into());
                    }
                    Err(TrySendError::Disconnected(_)) => {}
                }
            }
        }
        // Çok birikirse (bağlantı takıldı) eskileri at.
        while self.kareler.len() > 30 {
            self.kareler.pop_first();
            self.bekle_anahtar = true;
        }
        if self.bekle_anahtar && self.son_istek.elapsed() > Duration::from_millis(800) {
            self.son_istek = Instant::now();
            iste = true;
        }
        if self.bayt.1.elapsed() >= Duration::from_secs(1) {
            self.ist.lock().kbps = self.bayt.0 as f32 * 8.0 / 1000.0 / self.bayt.1.elapsed().as_secs_f32();
            self.bayt = (0, Instant::now());
        }
        iste
    }

    /// İzlemeye başlarken / uzun süre görüntü gelmezse anahtar kare istensin mi.
    pub fn tik(&mut self) -> bool {
        if std::mem::take(&mut self.ist.lock().anahtar_gerek) {
            self.bekle_anahtar = true;
            if self.son_istek.elapsed() > Duration::from_millis(500) {
                self.son_istek = Instant::now();
                return true;
            }
        }
        let son = self.ist.lock().son_kare;
        let gec = son.map(|t| t.elapsed() > Duration::from_secs(3)).unwrap_or(self.acilis.elapsed() > Duration::from_secs(3));
        if gec {
            self.ist.lock().hata("E5 Yayıncıdan 3 saniyedir görüntü gelmiyor (bağlantı ya da yayıncı sorunu).".into());
            if self.son_istek.elapsed() > Duration::from_secs(2) {
                self.son_istek = Instant::now();
                self.bekle_anahtar = true;
                return true;
            }
        }
        false
    }
}

fn cozucu(rx: Receiver<Vec<u8>>, ist: Arc<Mutex<IzlemeIst>>, goruntu: Arc<Mutex<Option<Goruntu>>>) {
    let Ok(mut dec) = Decoder::new() else {
        ist.lock().hata("E2 Kod çözücü açılamadı.".into());
        return;
    };
    let mut sayac = 0u64;
    let mut fps = (0u32, Instant::now());
    while let Ok(veri) = rx.recv() {
        let bas = Instant::now();
        match dec.decode(&veri) {
            Ok(Some(yuv)) => {
                let (w, h) = yuv.dimensions();
                let mut rgba = vec![0u8; w * h * 4];
                yuv.write_rgba8(&mut rgba);
                sayac += 1;
                *goruntu.lock() = Some(Goruntu { w, h, rgba, sayac });
                fps.0 += 1;
                let mut i = ist.lock();
                i.cozunurluk = (w as u32, h as u32);
                i.cozme_ms = bas.elapsed().as_secs_f32() * 1000.0;
                i.son_kare = Some(Instant::now());
                if fps.1.elapsed() >= Duration::from_secs(1) {
                    i.fps = fps.0 as f32 / fps.1.elapsed().as_secs_f32();
                    fps = (0, Instant::now());
                }
            }
            Ok(None) => {}
            Err(e) => {
                let mut i = ist.lock();
                i.hata(format!("E2 Kod çözme hatası ({e}); tam kare istendi."));
                i.anahtar_gerek = true;
            }
        }
    }
}
