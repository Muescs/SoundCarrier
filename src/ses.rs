//! Ses: mikrofon -> gürültü engelleme (RNNoise) -> konuşma algılama -> Opus -> ağ
//! ve ağ -> Opus çözme (ag.rs) -> karıştırıcı -> kulaklık.

use crate::ortak::{Komut, Ortak, KENDIN_NO};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::Duration;
use unsafe_libopus as opus;

pub const ORNEK_HIZI: u32 = 48000;
pub const KARE: usize = 960; // 20 ms
/// Çıkış ses sınırlayıcısının eşiği (doğrusal genlik, f32 bitleri). 0: kapalı.
pub static SINIR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Sesli mesaj en fazla bu kadar saniye.
pub const SESLI_AZAMI_SN: usize = 60;
/// Sesli mesajın karıştırıcıdaki numarası.
pub const SESLI_NO: u16 = 0xFFFA;

/// Kaydı Opus'a çevirir: [süre ms u32][[uzunluk u16][paket]]...
pub fn sesli_kodla(ornek: &[f32]) -> Vec<u8> {
    let mut k = Kodlayici::sabit(24000);
    let ms = (ornek.len() * 1000 / ORNEK_HIZI as usize) as u32;
    let mut v = ms.to_be_bytes().to_vec();
    for kare in ornek.chunks_exact(KARE) {
        if let Some(p) = k.kodla(kare) {
            v.extend_from_slice(&(p.len() as u16).to_be_bytes());
            v.extend(p);
        }
    }
    v
}

pub fn sesli_sure(v: &[u8]) -> u32 {
    v.get(0..4).map(|b| u32::from_be_bytes(b.try_into().unwrap())).unwrap_or(0)
}

/// Sesli mesajı çalar (ayrı iş parçacığında, 20 ms'lik karelerle). Aynı anda bir tane çalar.
pub fn sesli_cal(ortak: std::sync::Arc<Ortak>, deger: u32, v: std::sync::Arc<Vec<u8>>) {
    ortak.calan_sesli.store(deger, Ordering::Relaxed);
    std::thread::spawn(move || {
        let mut c = Cozucu::yeni();
        let mut i = 4;
        let bas = std::time::Instant::now();
        let mut n = 0u32;
        while i + 2 <= v.len() {
            if ortak.calan_sesli.load(Ordering::Relaxed) != deger {
                return;
            }
            let l = u16::from_be_bytes([v[i], v[i + 1]]) as usize;
            i += 2;
            if i + l > v.len() {
                break;
            }
            let kare = c.coz(Some(&v[i..i + l]), false);
            i += l;
            ortak.karistirici.lock().it(SESLI_NO, &kare);
            n += 1;
            // Önde ~60 ms tampon tut.
            let hedef = bas + std::time::Duration::from_millis((n as u64).saturating_sub(3) * 20);
            if let Some(d) = hedef.checked_duration_since(std::time::Instant::now()) {
                std::thread::sleep(d);
            }
        }
        let _ = ortak.calan_sesli.compare_exchange(deger, 0, Ordering::Relaxed, Ordering::Relaxed);
    });
}

/// Basit doğrusal örnek hızı dönüştürücü.
pub struct Donusturucu {
    oran: f64,
    t: f64,
    onceki: f32,
}

impl Donusturucu {
    pub fn yeni(giris_hizi: u32, cikis_hizi: u32) -> Self {
        Donusturucu { oran: giris_hizi as f64 / cikis_hizi as f64, t: 0.0, onceki: 0.0 }
    }
    pub fn it(&mut self, x: f32, cikti: &mut impl FnMut(f32)) {
        while self.t <= 1.0 {
            cikti(self.onceki + (x - self.onceki) * self.t as f32);
            self.t += self.oran;
        }
        self.t -= 1.0;
        self.onceki = x;
    }
}

pub fn cihazlar() -> (Vec<String>, Vec<String>) {
    let host = cpal::default_host();
    let g = host.input_devices().map(|it| it.filter_map(|d| d.name().ok()).collect()).unwrap_or_default();
    let c = host.output_devices().map(|it| it.filter_map(|d| d.name().ok()).collect()).unwrap_or_default();
    (g, c)
}

pub fn varsayilanlar() -> (String, String) {
    let host = cpal::default_host();
    (
        host.default_input_device().and_then(|d| d.name().ok()).unwrap_or_default(),
        host.default_output_device().and_then(|d| d.name().ok()).unwrap_or_default(),
    )
}

fn cihaz_bul(giris: bool, ad: &str) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if !ad.is_empty() {
        let liste = if giris { host.input_devices().ok() } else { host.output_devices().ok() };
        if let Some(mut it) = liste {
            if let Some(d) = it.find(|d| d.name().map(|n| n == ad).unwrap_or(false)) {
                return Some(d);
            }
        }
    }
    if giris { host.default_input_device() } else { host.default_output_device() }
}

/// Mikrofonu ve kulaklığı açık tutan iş parçacığı. Düşürülünce (drop) kapanır.
pub struct SesMotoru {
    dur: Arc<AtomicBool>,
}

impl Drop for SesMotoru {
    fn drop(&mut self) {
        self.dur.store(true, Ordering::Relaxed);
    }
}

impl SesMotoru {
    pub fn baslat(ortak: Arc<Ortak>, giris_adi: String, cikis_adi: String) -> SesMotoru {
        let dur = Arc::new(AtomicBool::new(false));
        let d2 = dur.clone();
        std::thread::spawn(move || {
            let sonuc = akislari_ac(&ortak, &giris_adi, &cikis_adi, &d2);
            if let Err(e) = sonuc {
                let mut s = ortak.durum.lock();
                s.yaz(format!("Ses hatası: {e}"));
                s.ses_hatasi = Some(e);
            }
        });
        SesMotoru { dur }
    }
}

fn akislari_ac(ortak: &Arc<Ortak>, giris_adi: &str, cikis_adi: &str, dur: &Arc<AtomicBool>) -> Result<(), String> {
    ortak.durum.lock().ses_hatasi = None;
    // --- Kulaklık ---
    let cikis = cihaz_bul(false, cikis_adi).ok_or("kulaklık/hoparlör bulunamadı")?;
    let cikis_ayar = cikis.default_output_config().map_err(|e| format!("kulaklık ayarı: {e}"))?;
    let kanal = cikis_ayar.channels() as usize;
    let cikis_hizi = cikis_ayar.sample_rate().0;
    let o2 = ortak.clone();
    let mut donus = Donusturucu::yeni(ORNEK_HIZI, cikis_hizi);
    let mut bekleyen: std::collections::VecDeque<f32> = Default::default();
    // Ses sınırlayıcı: ani yüksek sesler (bağırma, cızırtı, efekt) eşiği aşamaz. Anında kısar, ~50 ms'de geri açar.
    let mut kazanc = 1.0f32;
    let mut zarf = 0.0f32;
    let mut doldur = move |veri: &mut dyn FnMut(usize, f32), kare_sayisi: usize| {
        let ayar = o2.ayar.lock().clone();
        let yayinda = o2.yayinda.load(std::sync::atomic::Ordering::Relaxed);
        let mut yayin_ref: Vec<f32> = Vec::new();
        let mut k = o2.karistirici.lock();
        let mut calinan = o2.calinan.lock();
        let esik = f32::from_bits(SINIR.load(Ordering::Relaxed));
        while bekleyen.len() < kare_sayisi {
            let mut x = k.bir_ornek(&ayar);
            if esik > 0.0 {
                // Yumuşak sınırlayıcı: zarf (tepe izleyici) hızlı yükselir (~1 ms), yavaş iner (~150 ms);
                // kazanç zarftan hesaplanır ve yavaşça değişir: dalga biçimi kesilmez, cızırtı/patlama olmaz.
                let a = x.abs();
                zarf = if a > zarf { zarf + (a - zarf) * 0.5 } else { zarf * 0.99986 };
                let hedef = if zarf > esik { esik / zarf } else { 1.0 };
                kazanc += (hedef - kazanc) * if hedef < kazanc { 0.02 } else { 0.0003 };
                x *= kazanc;
            }
            x = x.clamp(-1.0, 1.0);
            if ayar.yanki {
                calinan.push_back(x);
            }
            if yayinda {
                yayin_ref.push(x);
            }
            donus.it(x, &mut |y| bekleyen.push_back(y));
        }
        if calinan.len() > ORNEK_HIZI as usize {
            let fazla = calinan.len() - ORNEK_HIZI as usize / 2;
            calinan.drain(..fazla);
        }
        drop(calinan);
        drop(k);
        if yayinda {
            let mut r = o2.calinan_yayin.lock();
            r.extend(yayin_ref);
            if r.len() > 96000 {
                let fazla = r.len() - 48000;
                r.drain(..fazla);
            }
        }
        for i in 0..kare_sayisi {
            veri(i, bekleyen.pop_front().unwrap_or(0.0));
        }
    };
    let hata_o = ortak.clone();
    let hata = move |e: cpal::StreamError| hata_o.durum.lock().yaz(format!("Kulaklık akışı: {e}"));
    let cfg: cpal::StreamConfig = cikis_ayar.clone().into();
    let cikis_akis = match cikis_ayar.sample_format() {
        cpal::SampleFormat::F32 => cikis.build_output_stream(
            &cfg,
            move |d: &mut [f32], _| {
                let n = d.len() / kanal;
                doldur(&mut |i, x| d[i * kanal..(i + 1) * kanal].fill(x), n);
            },
            hata,
            None,
        ),
        cpal::SampleFormat::I16 => cikis.build_output_stream(
            &cfg,
            move |d: &mut [i16], _| {
                let n = d.len() / kanal;
                doldur(&mut |i, x| d[i * kanal..(i + 1) * kanal].fill((x * 32767.0) as i16), n);
            },
            hata,
            None,
        ),
        f => return Err(format!("desteklenmeyen kulaklık biçimi {f:?}")),
    }
    .map_err(|e| format!("kulaklık açılamadı: {e}"))?;
    cikis_akis.play().map_err(|e| format!("kulaklık başlatılamadı: {e}"))?;

    // --- Mikrofon ---
    let giris = cihaz_bul(true, giris_adi).ok_or("mikrofon bulunamadı")?;
    let giris_ayar = giris.default_input_config().map_err(|e| format!("mikrofon ayarı: {e}"))?;
    let gkanal = giris_ayar.channels() as usize;
    let giris_hizi = giris_ayar.sample_rate().0;
    let (tx, rx) = channel::<Vec<f32>>();
    let mut gdonus = Donusturucu::yeni(giris_hizi, ORNEK_HIZI);
    let mut isle = move |ornekler: &mut dyn Iterator<Item = f32>| {
        let mut v = Vec::with_capacity(1024);
        let mut toplam = 0.0;
        let mut say = 0;
        for x in ornekler {
            toplam += x;
            say += 1;
            if say == gkanal {
                gdonus.it(toplam / gkanal as f32, &mut |y| v.push(y));
                toplam = 0.0;
                say = 0;
            }
        }
        let _ = tx.send(v);
    };
    let hata_o = ortak.clone();
    let hata = move |e: cpal::StreamError| hata_o.durum.lock().yaz(format!("Mikrofon akışı: {e}"));
    let gcfg: cpal::StreamConfig = giris_ayar.clone().into();
    let giris_akis = match giris_ayar.sample_format() {
        cpal::SampleFormat::F32 => giris.build_input_stream(&gcfg, move |d: &[f32], _| isle(&mut d.iter().copied()), hata, None),
        cpal::SampleFormat::I16 => giris.build_input_stream(&gcfg, move |d: &[i16], _| isle(&mut d.iter().map(|&x| x as f32 / 32768.0)), hata, None),
        f => return Err(format!("desteklenmeyen mikrofon biçimi {f:?}")),
    }
    .map_err(|e| format!("mikrofon açılamadı: {e}"))?;
    giris_akis.play().map_err(|e| format!("mikrofon başlatılamadı: {e}"))?;

    {
        let mut s = ortak.durum.lock();
        s.yaz(format!(
            "Ses açıldı. Mikrofon: {} ({} Hz), kulaklık: {} ({} Hz)",
            giris.name().unwrap_or_default(),
            giris_hizi,
            cikis.name().unwrap_or_default(),
            cikis_hizi
        ));
    }
    let o3 = ortak.clone();
    let d3 = dur.clone();
    let isleyici = std::thread::spawn(move || mikrofon_dongusu(o3, rx, d3));
    while !dur.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
    }
    drop(giris_akis);
    drop(cikis_akis);
    let _ = isleyici.join();
    Ok(())
}

pub struct Kodlayici(*mut opus::OpusEncoder, i32, bool);

/// Opus bit hızı (bit/s); ayarlardan değişir, kodlayıcı her karede bakar.
pub static BIT_HIZI: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(40000);
unsafe impl Send for Kodlayici {}
impl Drop for Kodlayici {
    fn drop(&mut self) {
        unsafe { opus::opus_encoder_destroy(self.0) }
    }
}
impl Kodlayici {
    pub fn yeni() -> Kodlayici {
        unsafe {
            let mut h = 0;
            let e = opus::opus_encoder_create(ORNEK_HIZI as i32, 1, opus::OPUS_APPLICATION_VOIP, &mut h);
            assert!(h == opus::OPUS_OK && !e.is_null(), "opus kodlayıcı açılamadı");
            let hiz = BIT_HIZI.load(std::sync::atomic::Ordering::Relaxed);
            opus::opus_encoder_ctl!(e, opus::OPUS_SET_BITRATE_REQUEST, hiz);
            opus::opus_encoder_ctl!(e, opus::OPUS_SET_COMPLEXITY_REQUEST, 8);
            opus::opus_encoder_ctl!(e, opus::OPUS_SET_INBAND_FEC_REQUEST, 1);
            opus::opus_encoder_ctl!(e, opus::OPUS_SET_PACKET_LOSS_PERC_REQUEST, 8);
            opus::opus_encoder_ctl!(e, opus::OPUS_SET_SIGNAL_REQUEST, opus::OPUS_SIGNAL_VOICE);
            Kodlayici(e, hiz, false)
        }
    }
    /// Sabit hızlı konuşma kodlayıcısı (sesli mesaj).
    pub fn sabit(bps: i32) -> Kodlayici {
        unsafe {
            let mut h = 0;
            let e = opus::opus_encoder_create(ORNEK_HIZI as i32, 1, opus::OPUS_APPLICATION_VOIP, &mut h);
            assert!(h == opus::OPUS_OK && !e.is_null(), "opus kodlayıcı açılamadı");
            opus::opus_encoder_ctl!(e, opus::OPUS_SET_BITRATE_REQUEST, bps);
            opus::opus_encoder_ctl!(e, opus::OPUS_SET_SIGNAL_REQUEST, opus::OPUS_SIGNAL_VOICE);
            Kodlayici(e, bps, true)
        }
    }
    /// Sistem sesi (müzik/oyun) için: 64 kbps, ses ayarından etkilenmez.
    pub fn muzik() -> Kodlayici {
        unsafe {
            let mut h = 0;
            let e = opus::opus_encoder_create(ORNEK_HIZI as i32, 1, opus::OPUS_APPLICATION_AUDIO, &mut h);
            assert!(h == opus::OPUS_OK && !e.is_null(), "opus kodlayıcı açılamadı");
            opus::opus_encoder_ctl!(e, opus::OPUS_SET_BITRATE_REQUEST, 64000);
            opus::opus_encoder_ctl!(e, opus::OPUS_SET_INBAND_FEC_REQUEST, 1);
            opus::opus_encoder_ctl!(e, opus::OPUS_SET_PACKET_LOSS_PERC_REQUEST, 5);
            Kodlayici(e, 64000, true)
        }
    }

    pub fn kodla(&mut self, kare: &[f32]) -> Option<Vec<u8>> {
        let hiz = BIT_HIZI.load(std::sync::atomic::Ordering::Relaxed);
        if !self.2 && hiz != self.1 {
            self.1 = hiz;
            unsafe { opus::opus_encoder_ctl!(self.0, opus::OPUS_SET_BITRATE_REQUEST, hiz) };
        }
        let mut out = vec![0u8; 1275];
        let n = unsafe { opus::opus_encode_float(self.0, kare.as_ptr(), kare.len() as i32, out.as_mut_ptr(), out.len() as i32) };
        if n <= 0 {
            return None;
        }
        out.truncate(n as usize);
        Some(out)
    }
}

pub struct Cozucu {
    d: *mut opus::OpusDecoder,
}
unsafe impl Send for Cozucu {}
impl Drop for Cozucu {
    fn drop(&mut self) {
        unsafe { opus::opus_decoder_destroy(self.d) }
    }
}
impl Cozucu {
    pub fn yeni() -> Cozucu {
        unsafe {
            let mut h = 0;
            let d = opus::opus_decoder_create(ORNEK_HIZI as i32, 1, &mut h);
            assert!(h == opus::OPUS_OK && !d.is_null(), "opus çözücü açılamadı");
            Cozucu { d }
        }
    }
    /// `veri` None: kayıp kare, Opus tahmin eder (PLC).
    /// `fec` true: `veri` bir SONRAKİ paket; içindeki yedek veriden bu kare kurtarılır.
    pub fn coz(&mut self, veri: Option<&[u8]>, fec: bool) -> Vec<f32> {
        let mut b = vec![0f32; KARE * 6];
        let n = unsafe {
            match veri {
                Some(v) => opus::opus_decode_float(self.d, v.as_ptr(), v.len() as i32, b.as_mut_ptr(), if fec { KARE as i32 } else { b.len() as i32 }, fec as i32),
                None => opus::opus_decode_float(self.d, std::ptr::null(), 0, b.as_mut_ptr(), KARE as i32, 0),
            }
        };
        b.truncate(n.max(0) as usize);
        b
    }
}
#[cfg(test)]
pub fn gecikme_olc(referans: &[f32], mik: &[f32], azami: usize) -> Option<(usize, f32)> {
    use rustfft::{num_complex::Complex, FftPlanner};
    let n = referans.len().min(mik.len());
    let boy = (n + azami).next_power_of_two();
    let mut p = FftPlanner::<f32>::new();
    let ileri = p.plan_fft_forward(boy);
    let geri = p.plan_fft_inverse(boy);
    let mut a: Vec<Complex<f32>> = (0..boy).map(|i| Complex::new(if i < n { referans[i] } else { 0.0 }, 0.0)).collect();
    let mut b: Vec<Complex<f32>> = (0..boy).map(|i| Complex::new(if i < n { mik[i] } else { 0.0 }, 0.0)).collect();
    ileri.process(&mut a);
    ileri.process(&mut b);
    // Faz dönüşümü (PHAT): yalnızca faz bilgisini tut, keskin tepe verir.
    let mut c: Vec<Complex<f32>> = a.iter().zip(&b).map(|(x, y)| { let z = x.conj() * y; z / (z.norm() + 1e-9) }).collect();
    geri.process(&mut c);
    let deger: Vec<f32> = c[..azami.min(boy)].iter().map(|z| z.re).collect();
    let (g, tepe) = deger.iter().enumerate().fold((0, f32::MIN), |e, (i, v)| if *v > e.1 { (i, *v) } else { e });
    let ort = deger.iter().map(|v| v.abs()).sum::<f32>() / deger.len() as f32;
    let oran = tepe / (ort + 1e-12);
    if std::env::var_os("SC_KAYIT").is_some() { println!("gcc tepe: {g} örnek ({} ms), oran {oran:.1}", g / 48); }
    if oran > 8.0 { Some((g, oran)) } else { None }
}

pub struct YankiEngelleyici {
    hat: aec3::pipelines::linear::LinearPipeline,
    cikti: Vec<f32>,
}

impl YankiEngelleyici {
    pub fn yeni() -> Result<Self, String> {
        let bicim = aec3::nodes::audio::AudioFormat::ten_ms(ORNEK_HIZI as usize as _, 1);
        let hat = aec3::pipelines::linear::builder(bicim, bicim)
            .enable_noise_suppression(false)
            .enable_gain_controller2(false)
            .enable_high_pass_filter(true)
            .initial_delay_ms(60)
            .build()
            .map_err(|e| format!("{e:?}"))?;
        Ok(YankiEngelleyici { hat, cikti: vec![0.0; 480] })
    }
    /// `calinan`: son karedan beri çalınan ses (480'in katı). `kare`: mikrofon karesi, yerinde temizlenir.
    pub fn isle(&mut self, calinan: &[f32], kare: &mut [f32]) -> Result<(), String> {
        for c in calinan.chunks_exact(480) {
            self.hat.handle_render_frame(c).map_err(|e| format!("{e:?}"))?;
        }
        let uretildi = self.hat.process_capture_frame(kare, &mut self.cikti).map_err(|e| format!("{e:?}"))?;
        if uretildi {
            kare.copy_from_slice(&self.cikti);
        }
        Ok(())
    }
}

fn tus_basili(tus: i32) -> bool {
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(tus) as u16 & 0x8000 != 0 }
}

fn mikrofon_dongusu(ortak: Arc<Ortak>, rx: Receiver<Vec<f32>>, dur: Arc<AtomicBool>) {
    use nnnoiseless::DenoiseState;
    let mut temizleyici = DenoiseState::new();
    let mut kodlayici = Kodlayici::yeni();
    let mut tampon: Vec<f32> = Vec::new();
    let mut kare: Vec<f32> = Vec::with_capacity(KARE);
    let mut temiz = [0f32; DenoiseState::FRAME_SIZE];
    let mut ham = [0f32; DenoiseState::FRAME_SIZE];
    let mut uzatma = 0u32; // konuşma bitince kısa süre daha gönder (kelime sonları kesilmesin)
    let mut kare_acik = false;
    let mut onceki_acik = false;
    let mut ilk = true;
    let mut sifir_kare = 0u32;
    let mut yanki: Option<YankiEngelleyici> = None;
    let mut giris = [0f32; DenoiseState::FRAME_SIZE];
    while !dur.load(Ordering::Relaxed) {
        let Ok(v) = rx.recv_timeout(Duration::from_millis(200)) else { continue };
        tampon.extend(v);
        while tampon.len() >= DenoiseState::FRAME_SIZE {
            let ayar = ortak.ayar.lock().clone();
            let sifir = tampon[..DenoiseState::FRAME_SIZE].iter().all(|x| *x == 0.0);
            sifir_kare = if sifir { sifir_kare.saturating_add(1) } else { 0 };
            ortak.sifir_sinyal.store(sifir_kare > 200, Ordering::Relaxed);
            for (i, x) in tampon.drain(..DenoiseState::FRAME_SIZE).enumerate() {
                giris[i] = (x * ayar.giris_kazanc).clamp(-1.0, 1.0);
            }
            // Yankı engelleme: kulaklıktan/hoparlörden mikrofona geri giren karşı tarafın sesini siler.
            if ayar.yanki {
                if yanki.is_none() {
                    ortak.calinan.lock().clear();
                    yanki = YankiEngelleyici::yeni().map_err(|e| ortak.durum.lock().yaz(format!("Yankı engelleme açılamadı: {e}"))).ok();
                }
                if let Some(y) = yanki.as_mut() {
                    let calinan: Vec<f32> = {
                        let mut c = ortak.calinan.lock();
                        let n = c.len() / DenoiseState::FRAME_SIZE * DenoiseState::FRAME_SIZE;
                        c.drain(..n).collect()
                    };
                    if let Err(e) = y.isle(&calinan, &mut giris) {
                        ortak.durum.lock().yaz(format!("Yankı engelleme hatası, kapatıldı: {e}"));
                        yanki = None;
                    }
                }
            } else {
                yanki = None;
            }
            for i in 0..DenoiseState::FRAME_SIZE {
                ham[i] = giris[i] * 32768.0;
            }
            let olasilik = temizleyici.process_frame(&mut temiz, &ham);
            if ilk {
                ilk = false; // RNNoise'un ilk karesi bozuk olur
                continue;
            }
            let kaynak: &[f32] = if ayar.gurultu { &temiz } else { &ham };
            let enerji = kaynak.iter().map(|x| (x / 32768.0) * (x / 32768.0)).sum::<f32>() / kaynak.len() as f32;
            let db = 10.0 * enerji.max(1e-12).log10();
            ortak.seviye_yaz(db);
            let ses_var = db > ayar.esik_db && (!ayar.gurultu || olasilik > 0.35);
            let acik = if ayar.bas_konus {
                tus_basili(ayar.bas_konus_tus)
            } else {
                if ses_var {
                    uzatma = 30; // 300 ms
                } else if uzatma > 0 {
                    uzatma -= 1;
                }
                uzatma > 0
            };
            let gonder = acik && !ayar.sus && !ayar.sagir;
            kare_acik |= gonder;

            kare.extend(kaynak.iter().map(|x| x / 32768.0));
            if kare.len() >= KARE {
                ortak.konusuyor.store(kare_acik, Ordering::Relaxed);
                if let Some(k) = ortak.kayit.lock().as_mut() {
                    if k.len() < SESLI_AZAMI_SN * ORNEK_HIZI as usize {
                        k.extend_from_slice(&kare);
                    }
                }
                // Kapı açılırken ses yumuşakça başlar (5 ms), kapanırken bir kare boyunca sıfıra iner:
                // dalganın ortasından başlayıp kesilen ses karşı tarafta "çıt/patlama" yapar.
                if kare_acik && !onceki_acik {
                    for (i, x) in kare.iter_mut().take(240).enumerate() {
                        *x *= i as f32 / 240.0;
                    }
                } else if !kare_acik && onceki_acik && !ayar.sus && !ayar.sagir {
                    let n = kare.len() as f32;
                    for (i, x) in kare.iter_mut().enumerate() {
                        *x *= 1.0 - i as f32 / n;
                    }
                    if let Some(p) = kodlayici.kodla(&kare) {
                        ortak.gonder(Komut::Ses(p));
                    }
                    // Opus ~6,5 ms geriden gelir: sönmenin sonu da karşıya ulaşsın diye bir sessiz kare.
                    if let Some(p) = kodlayici.kodla(&vec![0.0; KARE]) {
                        ortak.gonder(Komut::Ses(p));
                    }
                }
                onceki_acik = kare_acik;
                if kare_acik {
                    if ayar.kendini_duy {
                        ortak.karistirici.lock().it(KENDIN_NO, &kare);
                    }
                    if let Some(p) = kodlayici.kodla(&kare) {
                        ortak.gonder(Komut::Ses(p));
                    }
                }
                kare.clear();
                kare_acik = false;
            }
        }
    }
    ortak.konusuyor.store(false, Ordering::Relaxed);
}

#[cfg(test)]
mod test {
    use super::*;
    #[test]
    fn opus_gidis_donus() {
        let mut k = Kodlayici::yeni();
        let mut c = Cozucu::yeni();
        let mut toplam = 0;
        for s in 0..10u16 {
            let kare: Vec<f32> = (0..KARE).map(|i| ((i + s as usize * KARE) as f32 * 440.0 / 48000.0 * std::f32::consts::TAU).sin() * 0.3).collect();
            let p = k.kodla(&kare).unwrap();
            assert!(p.len() < 400);
            toplam += c.coz(Some(&p), false).len();
        }
        assert_eq!(toplam, KARE * 10);
        assert_eq!(c.coz(None, false).len(), KARE);
        let p = k.kodla(&vec![0.0f32; KARE]).unwrap();
        assert_eq!(c.coz(Some(&p), true).len(), KARE);
    }    #[test]
    #[ignore]
    fn canli_mikrofon() {
        use crate::ortak::CanliAyar;
        let a = CanliAyar { sus: false, sagir: false, gurultu: false, yanki: false, esik_db: -50.0, giris_kazanc: 1.0, cikis_ses: 1.0, kendini_duy: false, bas_konus: false, bas_konus_tus: 0x56, kisi_ses: Default::default(), dosya_izin: true, azami_dosya_mb: 2048 };
        let o = Arc::new(Ortak::yeni(a));
        let ad = std::env::var("SC_MIK").unwrap_or_default();
        println!("cihazlar: {:?}", cihazlar().0);
        let _m = SesMotoru::baslat(o.clone(), ad, String::new());
        for _ in 0..8 {
            std::thread::sleep(Duration::from_millis(200));
            println!("seviye {:.1} dB", o.seviye());
        }
        for s in o.durum.lock().gunluk.iter() {
            println!("{s}");
        }
    }
    #[test]
    fn yanki_siliniyor() {
        use rand::Rng;
        let mut y = YankiEngelleyici::yeni().unwrap();
        let mut r = rand::thread_rng();
        let gecikme = 480 * 4; // 40 ms
        let uzak: Vec<f32> = (0..48000 * 4).map(|_| r.gen_range(-0.3..0.3)).collect();
        let (mut giren, mut kalan) = (0.0f64, 0.0f64);
        for (i, c) in uzak.chunks_exact(480).enumerate() {
            let mut kare: Vec<f32> = (0..480).map(|j| { let n = i * 480 + j; if n >= gecikme { uzak[n - gecikme] * 0.5 } else { 0.0 } }).collect();
            let once: f64 = kare.iter().map(|x| (*x as f64).powi(2)).sum();
            y.isle(c, &mut kare).unwrap();
            if i >= 200 { // ilk 2 saniye öğrenme
                giren += once;
                kare.iter().for_each(|x| kalan += (*x as f64).powi(2));
            }
        }
        let db = 10.0 * (kalan / giren).log10();
        println!("yankı bastırma: {db:.1} dB");
        assert!(db < -15.0, "yankı yeterince silinmedi: {db:.1} dB");
    }
    /// Gerçek hoparlör + mikrofon: hoparlörden konuşmaya benzer ses çalar, mikrofonu kaydeder,
    /// sonra yankı engelleyiciden geçirip ne kadar yankı kaldığını ölçer.
    #[test]
    #[ignore]
    fn canli_hoparlor_yanki() {
        use rand::Rng;
        use std::sync::Mutex;
        let host = cpal::default_host();
        let ara = std::env::var("SC_HOPARLOR").unwrap_or_else(|_| "Hoparlör".into());
        let cikis = host.output_devices().unwrap().find(|d| d.name().map(|n| n.contains(&ara)).unwrap_or(false)).expect("hoparlör yok");
        let giris = host.default_input_device().expect("mikrofon yok");
        println!("hoparlör: {} / mikrofon: {}", cikis.name().unwrap(), giris.name().unwrap());
        // 0.7 s sessizlik + 6 s hece benzeri gürültü patlamaları
        let mut r = rand::thread_rng();
        let toplam = 48000 * 7;
        let mut uzak = vec![0f32; toplam];
        let mut f = 0.0f32;
        let mut hece = 0.0f32;
        for i in (48000 * 7 / 10)..toplam {
            let t = i as f32 / 48000.0;
            // Tekrarsız zarf: rastgele uzunlukta "heceler" (gecikme ölçümü tek bir tepe versin diye)
            if i % 2400 == 0 {
                hece = if r.gen_bool(0.7) { r.gen_range(0.3f32..1.0) } else { 0.0 };
            }
            let _ = t;
            let zarf = hece;
            f = 0.5 * f + 0.5 * r.gen_range(-1.0f32..1.0); // hafif alçak geçiren
            uzak[i] = f * zarf * 0.9;
        }
        let ccfg = cikis.default_output_config().unwrap();
        let (ck, chz) = (ccfg.channels() as usize, ccfg.sample_rate().0);
        let gcfg = giris.default_input_config().unwrap();
        let (gk, ghz) = (gcfg.channels() as usize, gcfg.sample_rate().0);
        assert_eq!(ccfg.sample_format(), cpal::SampleFormat::F32);
        assert_eq!(gcfg.sample_format(), cpal::SampleFormat::F32);
        let caldir: Arc<Mutex<(Vec<f32>, usize, Donusturucu, std::collections::VecDeque<f32>)>> =
            Arc::new(Mutex::new((uzak.clone(), 0, Donusturucu::yeni(48000, chz), Default::default())));
        let kayit: Arc<Mutex<(Vec<f32>, Donusturucu)>> = Arc::new(Mutex::new((Vec::new(), Donusturucu::yeni(ghz, 48000))));
        let c2 = caldir.clone();
        let ca = cikis
            .build_output_stream(
                &ccfg.into(),
                move |d: &mut [f32], _| {
                    let mut g = c2.lock().unwrap();
                    let (ses, konum, don, bek) = &mut *g;
                    let n = d.len() / ck;
                    while bek.len() < n {
                        let x = ses.get(*konum).copied().unwrap_or(0.0);
                        *konum += 1;
                        don.it(x, &mut |y| bek.push_back(y));
                    }
                    for i in 0..n {
                        let v = bek.pop_front().unwrap_or(0.0);
                        d[i * ck..(i + 1) * ck].fill(v);
                    }
                },
                |e| println!("çıkış hatası {e}"),
                None,
            )
            .unwrap();
        let k2 = kayit.clone();
        let ga = giris
            .build_input_stream(
                &gcfg.into(),
                move |d: &[f32], _| {
                    let mut g = k2.lock().unwrap();
                    let (v, don) = &mut *g;
                    for c in d.chunks_exact(gk) {
                        don.it(c.iter().sum::<f32>() / gk as f32, &mut |y| v.push(y));
                    }
                },
                |e| println!("giriş hatası {e}"),
                None,
            )
            .unwrap();
        ga.play().unwrap();
        ca.play().unwrap();
        std::thread::sleep(Duration::from_millis(7400));
        drop(ca);
        drop(ga);
        let mik = kayit.lock().unwrap().0.clone();
        if let Ok(yol) = std::env::var("SC_KAYIT") {
            let b: Vec<u8> = uzak.iter().chain(mik.iter()).flat_map(|x| x.to_le_bytes()).collect();
            std::fs::write(&yol, [&(uzak.len() as u64).to_le_bytes()[..], &b].concat()).unwrap();
        }
        let n = mik.len().min(uzak.len()) / 480 * 480;
        let guc = |s: &[f32]| s.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / s.len().max(1) as f64;
        let db = |p: f64| 10.0 * p.max(1e-14).log10();
        let sessiz = guc(&mik[4800..48000 * 6 / 10]);
        let yanki_bolge = 48000 * 2..n;
        let yanki = guc(&mik[yanki_bolge.clone()]);
        println!("mikrofon gürültü tabanı: {:.1} dBFS, hoparlör sesi çalarken: {:.1} dBFS", db(sessiz), db(yanki));
        let mut y = YankiEngelleyici::yeni().unwrap();
        let mut cikan = vec![0f32; n];
        for i in (0..n).step_by(480) {
            let mut kare = mik[i..i + 480].to_vec();
            y.isle(&uzak[i..i + 480], &mut kare).unwrap();
            cikan[i..i + 480].copy_from_slice(&kare);
        }
        let kalan = guc(&cikan[yanki_bolge]);
        println!("yankı engelleme sonrası: {:.1} dBFS", db(kalan));
        println!("yankı payı (gürültü tabanı üstü): {:.1} dB, silinen: {:.1} dB", db(yanki) - db(sessiz), db(yanki) - db(kalan));
    }    /// canli_hoparlor_yanki'nin kaydettiği dosyayı (SC_KAYIT) çözümler: gecikme + farklı ayarlarla yankı engelleme.
    #[test]
    #[ignore]
    fn kayit_cozumle() {
        let b = std::fs::read(std::env::var("SC_KAYIT").unwrap()).unwrap();
        let nu = u64::from_le_bytes(b[0..8].try_into().unwrap()) as usize;
        let ornek: Vec<f32> = b[8..].chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        let (uzak, mik) = ornek.split_at(nu);
        let n = mik.len().min(uzak.len()) / 480 * 480;
        for (a, b) in [(48000 * 1, 48000 * 3), (48000 * 3, 48000 * 5), (48000 * 5, n)] { gecikme_olc(&uzak[a..b], &mik[a..b], 48000 * 2); }
        let en = (gecikme_olc(&uzak[..n], &mik[..n], 48000 * 3).map(|x| x.0).unwrap_or(0) / 48, 0.0);
        println!("ölçülen gecikme: {} ms", en.0);
        let guc = |s: &[f32]| s.iter().map(|x| (*x as f64).powi(2)).sum::<f64>() / s.len().max(1) as f64;
        let db = |p: f64| 10.0 * p.max(1e-14).log10();
        let bolge = 48000 * 2..n;
        let once = db(guc(&mik[bolge.clone()]));
        for kaydir in [0usize, en.0 * 48 / 480 * 480, en.0.saturating_sub(20) * 48 / 480 * 480, en.0.saturating_sub(60) * 48 / 480 * 480] {
            let mut y = YankiEngelleyici::yeni().unwrap();
            let mut cikan = vec![0f32; n];
            for i in (0..n).step_by(480) {
                let mut kare = mik[i..i + 480].to_vec();
                let r: Vec<f32> = if i >= kaydir { uzak[i - kaydir..i - kaydir + 480].to_vec() } else { vec![0.0; 480] };
                y.isle(&r, &mut kare).unwrap();
                cikan[i..i + 480].copy_from_slice(&kare);
            }
            println!("referans {} ms kaydırılınca: silinen {:.1} dB", kaydir / 48, once - db(guc(&cikan[bolge.clone()])));
        }
    }    #[test]
    fn donusturucu_orani() {
        let mut d = Donusturucu::yeni(44100, 48000);
        let mut n = 0;
        for _ in 0..44100 {
            d.it(0.5, &mut |_| n += 1);
        }
        assert!((n as i32 - 48000).abs() < 3, "{n}");
    }
}
