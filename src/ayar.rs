//! Kalıcı ayarlar: %APPDATA%\SoundCarrier\ayarlar.toml

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Ayarlar {
    pub ad: String,
    pub mikrofon: String,
    pub kulaklik: String,
    pub gurultu: bool,
    pub yanki: bool,
    pub esik_db: f32,
    pub giris_kazanc: f32,
    pub cikis_ses: f32,
    pub bas_konus: bool,
    pub bas_konus_tus: i32,
    pub azami_kisi: usize,
    pub ip_gizle: bool,
    /// Kurucuyken: odada dosya gönderilebilsin.
    pub dosya_izin: bool,
    pub azami_dosya_mb: u64,
    pub son_kod: String,
    /// Sohbet geçmişi bu bilgisayara kaydedilsin (genel varsayılan).
    pub sohbet_kaydet: bool,
    /// Kaydı kapatılmış odalar (oda kodundan türetilmiş konu adı; kodun kendisi değil).
    pub kayit_kapali: Vec<String>,
    /// Açık tema (beyaz mod).
    pub acik_tema: bool,
    /// Vurgu rengi (RGB).
    pub vurgu: [u8; 3],
    /// Oyun içi kenar listesi (sesteki kişiler, ekranın kenarında).
    pub kenar_listesi: bool,
    /// Çıkış ses sınırı (dBFS); None: kapalı.
    pub ses_siniri: Option<f32>,
    /// Genel kısayollar (tepsi::kisayol_adi biçimi), 0 = yok.
    pub sus_kisayol: u32,
    pub sagir_kisayol: u32,
    /// 0: sol üst, 1: sağ üst, 2: sol orta, 3: sağ orta
    pub kenar_konum: u8,
    /// İsim rengi (0: varsayılan, diğer: 0x01RRGGBB).
    pub isim_renk: u32,
    /// Oyun içi kenar listesinin büyüklüğü (1.0 = normal).
    pub kenar_olcek: f32,
    /// Odaya girince Genel kanalına katıl (kapalıysa seste olmadan girer).
    pub sese_katil: bool,
    /// Program kapanmadan önce bulunduğum oda: güncelleme/yeniden başlatmada otomatik geri dönmek için.
    pub devam: Option<Devam>,
    /// 0: baş harf, 1..=16 hazır, diğer: özel resim (avatar.bin).
    pub avatar: u32,
    /// Katılma, susturma, kanal sesleri.
    pub efektler: bool,
    /// Opus bit hızı (kbps).
    pub bit_hizi: u32,
    pub ip_notu_kapali: bool,
    pub kanal_notu_kapali: bool,
    /// Kurucuyken son açtığım odanın kodu: düşersem aynı kodla yeniden açabilmek için.
    pub son_oda: String,
}

impl Default for Ayarlar {
    fn default() -> Self {
        Ayarlar {
            ad: String::new(),
            mikrofon: String::new(),
            kulaklik: String::new(),
            gurultu: true,
            yanki: true,
            esik_db: -50.0,
            giris_kazanc: 1.0,
            cikis_ses: 1.0,
            bas_konus: false,
            bas_konus_tus: 0x56, // V
            azami_kisi: 12,
            ip_gizle: true,
            dosya_izin: true,
            azami_dosya_mb: 2048,
            son_kod: String::new(),
            sohbet_kaydet: true,
            kayit_kapali: Vec::new(),
            acik_tema: false,
            vurgu: [99, 102, 241],
            kenar_listesi: true,
            ses_siniri: Some(-6.0),
            sus_kisayol: 0,
            sagir_kisayol: 0,
            kenar_konum: 0,
            isim_renk: 0,
            kenar_olcek: 1.0,
            sese_katil: true,
            devam: None,
            avatar: 0,
            efektler: true,
            bit_hizi: 40,
            ip_notu_kapali: false,
            kanal_notu_kapali: false,
            son_oda: String::new(),
        }
    }
}

fn yol() -> PathBuf {
    let k = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    k.join("SoundCarrier").join("ayarlar.toml")
}

impl Ayarlar {
    pub fn yukle() -> Ayarlar {
        let mut a: Ayarlar = std::fs::read_to_string(yol()).ok().and_then(|s| toml::from_str(&s).ok()).unwrap_or_default();
        a.esik_db = a.esik_db.clamp(-70.0, -10.0);
        a.giris_kazanc = a.giris_kazanc.clamp(0.1, 4.0);
        a.cikis_ses = a.cikis_ses.clamp(0.0, 2.0);
        a.azami_kisi = a.azami_kisi.clamp(2, 32);
        a.bit_hizi = a.bit_hizi.clamp(16, 128);
        a
    }
    pub fn kaydet(&self) {
        let y = yol();
        if let Some(k) = y.parent() {
            let _ = std::fs::create_dir_all(k);
        }
        if let Ok(s) = toml::to_string_pretty(self) {
            let _ = std::fs::write(y, s);
        }
    }
}

/// Bas-konuş için seçilebilen tuşlar (Windows sanal tuş kodları).
pub const TUSLAR: &[(i32, &str)] = &[
    (0x56, "V"),
    (0x42, "B"),
    (0x43, "C"),
    (0x58, "X"),
    (0x5A, "Z"),
    (0x14, "Caps Lock"),
    (0xA4, "Sol Alt"),
    (0xA2, "Sol Ctrl"),
    (0x05, "Fare yan tuş 1"),
    (0x06, "Fare yan tuş 2"),
    (0x04, "Fare orta tuş"),
];

pub fn tus_adi(k: i32) -> &'static str {
    TUSLAR.iter().find(|(v, _)| *v == k).map(|(_, a)| *a).unwrap_or("?")
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Devam {
    /// Kurucuysam sunucunun kimliği (yoksa katılımcıyım).
    pub sunucu_id: Option<String>,
    pub kod: String,
    pub kanal: u8,
    /// Son görülme (unix sn): yalnızca kısa süre önce kapandıysa geri dönülür.
    pub zaman: u64,
}
