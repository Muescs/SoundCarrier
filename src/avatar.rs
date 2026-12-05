//! Profil resmi: hazır avatarlar ve kullanıcının kendi resmi / GIF'i.
//! Kendi resmi kare kırpılıp küçültülür (en fazla 64 KB), odaya kurucu üzerinden dağıtılır.
//! Değer: 0 = baş harf, 1..=255 = hazır avatar, diğer = özel resmin özeti (en üst bit dolu).

use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::{AnimationDecoder, Delay, Frame, ImageFormat, RgbaImage};
use std::collections::HashMap;
use std::io::Cursor;

pub const PARCA: usize = 1000;
pub const AZAMI: usize = 256 * 1024;
/// Parça parça taşınan her veri (avatar, sesli mesaj) en fazla.
pub const BLOB_AZAMI: usize = 256 * 1024;

/// Hazır avatarlar: (simge, zemin rengi).
pub const HAZIR: [(&str, [u8; 3]); 16] = [
    ("🐱", [236, 72, 153]),
    ("🐶", [245, 158, 11]),
    ("🦊", [234, 88, 12]),
    ("🐼", [100, 116, 139]),
    ("🐸", [34, 197, 94]),
    ("🐵", [161, 98, 7]),
    ("🦁", [202, 138, 4]),
    ("🐯", [249, 115, 22]),
    ("🐺", [71, 85, 105]),
    ("🐻", [120, 53, 15]),
    ("🐷", [244, 114, 182]),
    ("🤖", [14, 165, 233]),
    ("👽", [132, 204, 22]),
    ("💀", [82, 82, 91]),
    ("🎮", [99, 102, 241]),
    ("🔥", [239, 68, 68]),
];

pub fn hazir(deger: u32) -> Option<(&'static str, [u8; 3])> {
    if (1..=HAZIR.len() as u32).contains(&deger) {
        Some(HAZIR[deger as usize - 1])
    } else {
        None
    }
}

pub fn ozel_mi(deger: u32) -> bool {
    deger & 0x8000_0000 != 0
}

/// Özel resmin özeti (FNV-1a, en üst bit 1: hazır avatarlarla karışmaz).
pub fn ozet(b: &[u8]) -> u32 {
    let mut h: u32 = 0x811c9dc5;
    for x in b {
        h ^= *x as u32;
        h = h.wrapping_mul(0x01000193);
    }
    h | 0x8000_0000
}

pub fn dosya_yolu() -> std::path::PathBuf {
    std::env::var_os("APPDATA").map(std::path::PathBuf::from).unwrap_or_else(|| ".".into()).join("SoundCarrier").join("avatar.bin")
}

/// Kaydedilmiş özel avatar (varsa).
pub fn kayitli() -> Option<Vec<u8>> {
    std::fs::read(dosya_yolu()).ok().filter(|b| b.len() <= AZAMI)
}

/// Kırpma: (x, y, kenar) kaynak pikselde. None: ortadan kare.
pub type Kirpma = Option<(u32, u32, u32)>;

fn kare_kirp(img: &RgbaImage, boyut: u32, kirpma: Kirpma) -> RgbaImage {
    let (w, h) = img.dimensions();
    let (x, y, k) = match kirpma {
        Some((x, y, k)) => {
            let k = k.clamp(1, w.min(h));
            (x.min(w - k), y.min(h - k), k)
        }
        None => {
            let k = w.min(h);
            ((w - k) / 2, (h - k) / 2, k)
        }
    };
    let kirp = image::imageops::crop_imm(img, x, y, k, k).to_image();
    image::imageops::resize(&kirp, boyut, boyut, image::imageops::FilterType::Triangle)
}

/// Resmi/GIF'i çözüp kareleri ve sürelerini (ms) döner.
fn coz(b: &[u8], azami_kare: usize) -> Result<Vec<(RgbaImage, u32)>, String> {
    let bicim = image::guess_format(b).map_err(|_| "Resim biçimi tanınmadı.".to_string())?;
    if bicim == ImageFormat::Gif {
        let d = GifDecoder::new(Cursor::new(b)).map_err(|e| format!("GIF açılamadı: {e}"))?;
        let mut v = Vec::new();
        for f in d.into_frames().take(azami_kare) {
            let f = f.map_err(|e| format!("GIF karesi okunamadı: {e}"))?;
            let (n, p) = f.delay().numer_denom_ms();
            let ms = if p == 0 { 100 } else { (n / p).max(20) };
            v.push((f.into_buffer(), ms));
        }
        if v.is_empty() {
            return Err("GIF boş.".into());
        }
        Ok(v)
    } else {
        let img = image::load_from_memory(b).map_err(|e| format!("Resim açılamadı: {e}"))?;
        Ok(vec![(img.to_rgba8(), 0)])
    }
}

/// Kırpma ekranı için ilk kare (en fazla 480 piksel) ve özgün boyut.
pub fn onizleme(yol: &std::path::Path) -> Result<(RgbaImage, u32, u32), String> {
    let b = std::fs::read(yol).map_err(|e| format!("Dosya okunamadı: {e}"))?;
    let ilk = coz(&b, 1)?.into_iter().next().ok_or("Resim boş.")?.0;
    let (w, h) = ilk.dimensions();
    let kucuk = if w.max(h) > 480 { image::imageops::resize(&ilk, w * 480 / w.max(h), h * 480 / w.max(h), image::imageops::FilterType::Triangle) } else { ilk };
    Ok((kucuk, w, h))
}

/// Seçilen dosyayı avatara çevirir: kare kırpar, küçültür, 256 KB'a sığdırır.
/// Önce kare atmadan küçültmeyi dener (GIF akıcı kalsın), en son kare atlar.
pub fn hazirla(yol: &std::path::Path, kirpma: Kirpma) -> Result<Vec<u8>, String> {
    let b = std::fs::read(yol).map_err(|e| format!("Dosya okunamadı: {e}"))?;
    if b.len() > 40 * 1024 * 1024 {
        return Err("Dosya çok büyük (en fazla 40 MB).".into());
    }
    let kareler = coz(&b, 150)?;
    let mut denemeler = Vec::new();
    for adim in [1usize, 2] {
        for boyut in [128u32, 112, 96, 80, 64] {
            denemeler.push((boyut, adim));
        }
    }
    for adim in [3usize, 4, 6] {
        for boyut in [80u32, 64, 48] {
            denemeler.push((boyut, adim));
        }
    }
    for (boyut, adim) in denemeler {
        {
            if kareler.len() == 1 && adim > 1 {
                break;
            }
            let mut secilen: Vec<(RgbaImage, u32)> = Vec::new();
            for (i, (img, ms)) in kareler.iter().enumerate() {
                if i % adim == 0 {
                    secilen.push((kare_kirp(img, boyut, kirpma), *ms));
                } else if let Some(son) = secilen.last_mut() {
                    son.1 += *ms; // atlanan karenin süresi öncekine eklenir (hız aynı kalır)
                }
            }
            let mut cikti = Vec::new();
            if secilen.len() == 1 {
                secilen[0].0.write_to(&mut Cursor::new(&mut cikti), ImageFormat::Png).map_err(|e| e.to_string())?;
            } else {
                let mut e = GifEncoder::new_with_speed(&mut cikti, 10);
                e.set_repeat(Repeat::Infinite).map_err(|e| e.to_string())?;
                e.encode_frames(secilen.into_iter().map(|(img, ms)| Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(ms, 1)))).map_err(|e| e.to_string())?;
                drop(e);
            }
            if cikti.len() <= AZAMI {
                return Ok(cikti);
            }
        }
    }
    Err("Resim küçültülemedi (çok fazla kare). Daha kısa bir GIF dene.".into())
}

/// Arayüz için kareler: (RGBA, genişlik, yükseklik, süre ms).
pub fn kareler(b: &[u8]) -> Option<Vec<(Vec<u8>, usize, usize, u32)>> {
    let v = coz(b, 200).ok()?;
    Some(v.into_iter().map(|(img, ms)| {
        let (w, h) = img.dimensions();
        (img.into_raw(), w as usize, h as usize, ms)
    }).collect())
}

/// Parça parça gelen avatarları birleştirir.
#[derive(Default)]
pub struct Birlestirici {
    parcalar: HashMap<u32, (u16, Vec<Option<Vec<u8>>>)>,
}

impl Birlestirici {
    /// Tamamlanınca (ve özet tutunca) baytları döner.
    pub fn ekle(&mut self, deger: u32, p: u16, toplam: u16, veri: &[u8]) -> Option<Vec<u8>> {
        if toplam == 0 || toplam as usize * PARCA > BLOB_AZAMI + PARCA || p >= toplam || veri.len() > PARCA {
            return None;
        }
        if self.parcalar.len() > 64 && !self.parcalar.contains_key(&deger) {
            self.parcalar.clear();
        }
        let e = self.parcalar.entry(deger).or_insert_with(|| (toplam, vec![None; toplam as usize]));
        if e.0 != toplam {
            *e = (toplam, vec![None; toplam as usize]);
        }
        e.1[p as usize] = Some(veri.to_vec());
        if e.1.iter().all(|x| x.is_some()) {
            let (_, v) = self.parcalar.remove(&deger)?;
            let b: Vec<u8> = v.into_iter().flatten().flatten().collect();
            if ozet(&b) == deger {
                return Some(b);
            }
        }
        None
    }
}

/// Avatar baytlarını gönderilecek parçalara böler: [değer 4][p 2][toplam 2][veri]
pub fn parcalar(b: &[u8]) -> Vec<Vec<u8>> {
    let deger = ozet(b);
    let parca: Vec<&[u8]> = b.chunks(PARCA).collect();
    let toplam = parca.len() as u16;
    parca
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let mut v = deger.to_be_bytes().to_vec();
            v.extend_from_slice(&(i as u16).to_be_bytes());
            v.extend_from_slice(&toplam.to_be_bytes());
            v.extend_from_slice(c);
            v
        })
        .collect()
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn gif_hazirla_ve_birlestir() {
        // 3 kareli renkli GIF üret
        let mut gif = Vec::new();
        {
            let mut e = GifEncoder::new(&mut gif);
            e.set_repeat(Repeat::Infinite).unwrap();
            let kareler = (0..3u8).map(|k| Frame::from_parts(RgbaImage::from_pixel(300, 200, image::Rgba([k * 80, 100, 200, 255])), 0, 0, Delay::from_numer_denom_ms(100, 1)));
            e.encode_frames(kareler).unwrap();
        }
        let yol = std::env::temp_dir().join(format!("sc-avatar-{}.gif", rand::random::<u32>()));
        std::fs::write(&yol, &gif).unwrap();
        let b = hazirla(&yol, None).unwrap();
        let _ = std::fs::remove_file(&yol);
        assert!(b.len() <= AZAMI);
        let k = kareler(&b).unwrap();
        assert_eq!(k.len(), 3);
        assert_eq!((k[0].1, k[0].2), (128, 128));
        let mut bir = Birlestirici::default();
        let mut sonuc = None;
        for p in parcalar(&b).iter().rev() {
            let d = u32::from_be_bytes(p[0..4].try_into().unwrap());
            let i = u16::from_be_bytes([p[4], p[5]]);
            let t = u16::from_be_bytes([p[6], p[7]]);
            sonuc = bir.ekle(d, i, t, &p[8..]).or(sonuc);
        }
        assert_eq!(sonuc.as_deref(), Some(b.as_slice()));
        assert!(ozel_mi(ozet(&b)));
    }
}

#[cfg(test)]
mod gif_hiz_test {
    #[test]
    #[ignore]
    fn gif_kare_korunur() {
        let yol = std::env::var("SC_GIF").unwrap();
        let b = super::hazirla(std::path::Path::new(&yol), None).unwrap();
        let k = super::kareler(&b).unwrap();
        let ms: u32 = k.iter().map(|x| x.3).sum();
        println!("boyut {} KB, {} kare, {}x{}, ortalama {} ms/kare", b.len() / 1024, k.len(), k[0].1, k[0].2, ms / k.len() as u32);
    }
}
