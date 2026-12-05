#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ag;
mod arkadas;
mod avatar;
mod gecmis;
mod ayar;
mod dosya;
mod ekran;
mod ortak;
mod ses;
mod sifre;
mod sinyal;
mod stun;
mod indirilenler;
mod sunucular;
mod tepsi;
mod nat;

use ayar::Ayarlar;
use eframe::egui::{self, vec2, Align2, Color32, FontId, RichText, Sense, Stroke};
use ortak::{Asama, CanliAyar, Ortak, Rol, KANALLAR, KANAL_YOK};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};


/// Tema: false = koyu, true = açık (beyaz mod).
static ACIK_TEMA: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn acik() -> bool {
    ACIK_TEMA.load(Ordering::Relaxed)
}
fn sec(koyu: (u8, u8, u8), beyaz: (u8, u8, u8)) -> Color32 {
    let (r, g, b) = if acik() { beyaz } else { koyu };
    Color32::from_rgb(r, g, b)
}
fn arka() -> Color32 { sec((17, 18, 22), (236, 238, 243)) }
fn panel() -> Color32 { sec((27, 29, 35), (250, 250, 252)) }
fn kart_r() -> Color32 { sec((37, 40, 48), (229, 232, 238)) }
fn kart2() -> Color32 { sec((47, 51, 61), (214, 218, 226)) }
fn yazi() -> Color32 { sec((226, 228, 233), (24, 26, 32)) }
fn soluk() -> Color32 { sec((140, 146, 158), (96, 102, 116)) }
fn giris_zemin() -> Color32 { sec((12, 13, 16), (255, 255, 255)) }
/// Uyarı kutuları: (zemin, yazı)
fn uyari_renk() -> (Color32, Color32) {
    if acik() { (Color32::from_rgb(254, 226, 226), Color32::from_rgb(153, 27, 27)) } else { (Color32::from_rgb(69, 26, 26), Color32::from_rgb(254, 202, 202)) }
}
fn sari_kutu() -> (Color32, Color32) {
    if acik() { (Color32::from_rgb(254, 243, 199), Color32::from_rgb(120, 80, 0)) } else { (Color32::from_rgb(56, 46, 12), Color32::from_rgb(254, 240, 138)) }
}

fn tema_uygula(ctx: &egui::Context) {
    let mut v = if acik() { egui::Visuals::light() } else { egui::Visuals::dark() };
    v.panel_fill = arka();
    v.window_fill = panel();
    v.extreme_bg_color = giris_zemin();
    v.widgets.inactive.bg_fill = kart2();
    v.widgets.inactive.weak_bg_fill = kart2();
    v.widgets.hovered.weak_bg_fill = sec((60, 65, 78), (200, 205, 216));
    v.widgets.active.weak_bg_fill = vurgu();
    v.selection.bg_fill = vurgu();
    v.override_text_color = Some(yazi());
    v.widgets.inactive.fg_stroke.color = yazi();
    v.widgets.hovered.fg_stroke.color = yazi();
    v.widgets.noninteractive.fg_stroke.color = yazi();
    v.window_corner_radius = 12.into();
    ctx.set_visuals(v);
}

static VURGU_RGB: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x6366F1);
fn vurgu() -> Color32 {
    let v = VURGU_RGB.load(Ordering::Relaxed);
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
fn vurgu_kodu(c: [u8; 3]) -> u32 {
    (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32
}
/// Hazır vurgu renkleri.
const RENKLER: [(&str, [u8; 3]); 8] = [
    ("Mor", [99, 102, 241]),
    ("Mavi", [37, 99, 235]),
    ("Turkuaz", [8, 145, 178]),
    ("Yeşil", [22, 163, 74]),
    ("Turuncu", [234, 88, 12]),
    ("Kırmızı", [220, 38, 38]),
    ("Pembe", [219, 39, 119]),
    ("Gri", [82, 82, 91]),
];
const YESIL: Color32 = Color32::from_rgb(34, 197, 94);
const KIRMIZI: Color32 = Color32::from_rgb(239, 68, 68);
const SARI: Color32 = Color32::from_rgb(234, 179, 8);
const SIFIR_UYARI: &str = "⚠ Mikrofondan hiç ses gelmiyor (tam sessizlik). Kulaklığın mikrofonu donanımdan kapalı olabilir: mikrofon çubuğunu aşağı indir ya da kulaklıktaki sessiz düğmesine bas. Başka bir mikrofon kullanıyorsan Ayarlar'dan seç.";
const AVATAR: [Color32; 8] = [
    Color32::from_rgb(99, 102, 241),
    Color32::from_rgb(236, 72, 153),
    Color32::from_rgb(20, 184, 166),
    Color32::from_rgb(245, 158, 11),
    Color32::from_rgb(139, 92, 246),
    Color32::from_rgb(14, 165, 233),
    Color32::from_rgb(239, 68, 68),
    Color32::from_rgb(132, 204, 22),
];

struct Uygulama {
    ortak: Arc<Ortak>,
    ayar: Ayarlar,
    motor: Option<ses::SesMotoru>,
    oturum: Option<ag::Oturum>,
    kod_giris: String,
    kod_goster: bool,
    ip_bilgi: bool,
    /// Sohbetteki resimlerin GPU dokuları (fno -> doku).
    dokular: HashMap<u32, egui::TextureHandle>,
    ayarlar_acik: bool,
    profil_acik: bool,
    gunluk_acik: bool,
    cihazlar: (Vec<String>, Vec<String>),
    varsayilan: (String, String),
    kopyalandi: Option<Instant>,
    uyari: Option<String>,
    kapaniyor: bool,
    balon_gosterildi: bool,
    sohbet_girdi: String,
    atilacak: Option<(u16, String)>,
    ayar_sekme: u8,
    oda_ayar_acik: bool,
    /// Avatar kareleri (değer -> (doku, süre ms)).
    avatar_dokulari: HashMap<u32, Vec<(egui::TextureHandle, u32)>>,
    avatar_hata: Option<String>,
    /// Profil resmi kırpma ekranı (dosya seçilince açılır).
    kirpici: Option<Kirpici>,
    ctrl_v_onceki: bool,
    devam_zaman: Instant,
    sohbet_renkleri: HashMap<(u16, String), Color32>,
    ark: Arc<arkadas::Yonetici>,
    ark_acik: bool,
    ark_kod_giris: String,
    ark_uretilen: Option<String>,
    ark_hata: Option<String>,
    ark_silinecek: Option<(String, String)>,
    /// Açık özel mesaj penceresi (arkadaş kodu).
    dm_acik: Option<String>,
    dm_giris: String,
    dm_hata: Option<String>,
    pp_zaman: Instant,
    /// Aramayı açınca: eski odadan çıkıp biraz sonra bu koda katıl.
    bekleyen_katil: Option<(String, Instant)>,
    /// "Son odamı yeniden aç": bir sonraki Sunucu Kur bu kodu kullanır.
    ayni_kod: Option<String>,
    /// Ekran paylaşımı
    yayin: Option<ekran::Yayin>,
    yayin_secim_acik: bool,
    yayin_ekran: usize,
    yayin_kalite: usize,
    yayin_ses: bool,
    yayin_hata: Option<String>,
    izleme_doku: Option<(egui::TextureHandle, u64)>,
    izleme_buyuk: bool,
    /// Kalıcı sunucular ve katıldığım odalar
    sunucular: sunucular::Liste,
    /// Açılacak sunucu: (id, geçmişi paylaş, yeni kod)
    sunucu_ac: Option<(String, bool, bool)>,
    sunucu_silinecek: Option<String>,
    sunucu_adi_duzenle: Option<(String, String)>,
    katilim_kayitli: bool,
    herkesten_sil_onay: bool,
    kapat_onay: bool,
    /// Tuş atama bekleniyor: 0 = mikrofon, 1 = sağırlaştır (atama başladığında basılı tuşlar bırakılana kadar beklenir).
    tus_atama: Option<(u8, bool)>,
    /// Sohbete eklenmiş, gönderilmeyi bekleyen dosyalar ve sesli mesaj.
    ekler: Vec<std::path::PathBuf>,
    bekleyen_sesli: Option<(Vec<u8>, u32)>,
    /// İndirilenler penceresi
    ind_acik: bool,
    ind_sekme: u8,
    ind_secili: Option<std::path::PathBuf>,
    ind_dokular: HashMap<std::path::PathBuf, Option<egui::TextureHandle>>,
    ind_liste: Option<(Instant, Vec<(indirilenler::Kayit, u64, dosya::Tur)>)>,
}

fn canli(a: &Ayarlar) -> CanliAyar {
    CanliAyar {
        sus: false,
        sagir: false,
        gurultu: a.gurultu,
        yanki: a.yanki,
        esik_db: a.esik_db,
        giris_kazanc: a.giris_kazanc,
        cikis_ses: a.cikis_ses,
        kendini_duy: false,
        bas_konus: a.bas_konus,
        bas_konus_tus: a.bas_konus_tus,
        kisi_ses: HashMap::new(),
        dosya_izin: a.dosya_izin,
        azami_dosya_mb: a.azami_dosya_mb,
    }
}

impl Uygulama {
    fn yeni(cc: &eframe::CreationContext) -> Self {
        // Hazır avatarlardaki hayvan/simge emojileri egui'nin yazı tipinde yok: Windows'un emoji yazı tipini yedek olarak ekle.
        if let Ok(b) = std::fs::read(r"C:\Windows\Fonts\seguiemj.ttf") {
            let mut f = egui::FontDefinitions::default();
            f.font_data.insert("emoji_win".into(), Arc::new(egui::FontData::from_owned(b)));
            for aile in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                f.families.entry(aile).or_default().push("emoji_win".into());
            }
            cc.egui_ctx.set_fonts(f);
        }
        ACIK_TEMA.store(Ayarlar::yukle().acik_tema, Ordering::Relaxed);
        tema_uygula(&cc.egui_ctx);
        cc.egui_ctx.style_mut(|s| {
            s.spacing.item_spacing = vec2(8.0, 8.0);
            s.spacing.button_padding = vec2(12.0, 6.0);
            s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(15.0));
            s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(15.0));
        });
        let ayar = Ayarlar::yukle();
        let ortak = Arc::new(Ortak::yeni(canli(&ayar)));
        let _ = tepsi::CTX.set(cc.egui_ctx.clone());
        tepsi::olustur(ortak.clone());
        let ark = arkadas::Yonetici::yeni(ortak.clone(), ayar.ad.clone());
        tepsi::kisayollari_dinle(ortak.clone());
        // ntfy gönderim hakkını arada bir sunucudan oku (okumak gönderim saymaz).
        std::thread::spawn(|| loop {
            sinyal::kota_sorgula();
            std::thread::sleep(Duration::from_secs(90));
        });
        let motor = Some(ses::SesMotoru::baslat(ortak.clone(), ayar.mikrofon.clone(), ayar.kulaklik.clone()));
        let mut u = Uygulama {
            ortak,
            kod_giris: ayar.son_kod.clone(),
            ayar,
            motor,
            oturum: None,
            kod_goster: false,
            ip_bilgi: false,
            dokular: HashMap::new(),
            ayarlar_acik: false,
            profil_acik: false,
            gunluk_acik: false,
            cihazlar: ses::cihazlar(),
            varsayilan: ses::varsayilanlar(),
            kopyalandi: None,
            uyari: None,
            kapaniyor: false,
            balon_gosterildi: false,
            sohbet_girdi: String::new(),
            atilacak: None,
            ayar_sekme: 0,
            oda_ayar_acik: false,
            avatar_dokulari: HashMap::new(),
            avatar_hata: None,
            kirpici: None,
            ctrl_v_onceki: false,
            devam_zaman: Instant::now().checked_sub(Duration::from_secs(60)).unwrap_or_else(Instant::now),
            sohbet_renkleri: HashMap::new(),
            ark,
            ark_acik: false,
            ark_kod_giris: String::new(),
            ark_uretilen: None,
            ark_hata: None,
            ark_silinecek: None,
            dm_acik: None,
            dm_giris: String::new(),
            dm_hata: None,
            pp_zaman: Instant::now(),
            bekleyen_katil: None,
            yayin: None,
            yayin_secim_acik: false,
            yayin_ekran: 0,
            yayin_kalite: 2,
            yayin_ses: true,
            yayin_hata: None,
            izleme_doku: None,
            izleme_buyuk: false,
            sunucular: sunucular::Liste::yukle(),
            sunucu_ac: None,
            sunucu_silinecek: None,
            sunucu_adi_duzenle: None,
            katilim_kayitli: false,
            herkesten_sil_onay: false,
            kapat_onay: false,
            tus_atama: None,
            ekler: Vec::new(),
            bekleyen_sesli: None,
            ind_acik: false,
            ind_sekme: 0,
            ind_secili: None,
            ind_dokular: HashMap::new(),
            ind_liste: None,
            ayni_kod: None,
        };
        u.ortak.renk.store(u.ayar.isim_renk, Ordering::Relaxed);
        // Kayıtlı avatar
        if avatar::ozel_mi(u.ayar.avatar) {
            if let Some(b) = avatar::kayitli().filter(|b| avatar::ozet(b) == u.ayar.avatar) {
                let b = Arc::new(b);
                u.ortak.durum.lock().avatarlar.insert(u.ayar.avatar, b.clone());
                *u.ortak.avatar.lock() = (u.ayar.avatar, Some(b));
            }
        } else {
            *u.ortak.avatar.lock() = (u.ayar.avatar, None);
        }
        // Arkadaşların hatırlanan avatarları
        let pp: Vec<u32> = u.ark.durum.lock().kayit.pp.values().copied().filter(|d| avatar::ozel_mi(*d)).collect();
        for d in pp {
            if let Ok(b) = std::fs::read(pp_dosyasi(d)) {
                if avatar::ozet(&b) == d {
                    u.ortak.durum.lock().avatarlar.entry(d).or_insert_with(|| Arc::new(b));
                }
            }
        }
        // Geliştirme denemesi: SC_TEST=sunucu|istemci, SC_KOD, SC_AD
        if let Ok(t) = std::env::var("SC_TEST") {
            u.ayar.ad = std::env::var("SC_AD").unwrap_or_else(|_| "Deneme".into());
            u.kod_giris = std::env::var("SC_KOD").unwrap_or_default();
            u.baslat(if t == "sunucu" { Rol::Sunucu } else { Rol::Istemci });
        } else if let Some(d) = u.ayar.devam.clone().filter(|d| arkadas::simdi().saturating_sub(d.zaman) < 600) {
            // Program odadayken kapandı (güncelleme, çökme): aynı odaya, aynı kanala geri dön.
            // Kendi sunucum mu? (kimlikle ya da oda koduyla bulunur)
            let benim = d.sunucu_id.clone().filter(|id| u.sunucular.bul(id).is_some()).or_else(|| u.sunucular.sunucular.iter().find(|s| s.kod == d.kod).map(|s| s.id.clone()));
            match benim {
                Some(id) => {
                    let paylas = u.sunucular.bul(&id).map(|s| s.paylas).unwrap_or(false);
                    u.sunucuyu_ac(&id, paylas, false);
                }
                None if d.sunucu_id.is_none() => {
                    u.kod_giris = d.kod.clone();
                    u.baslat(Rol::Istemci);
                }
                None => {}
            }
            if u.oturum.is_some() {
                u.ortak.kanal.store(d.kanal, Ordering::Relaxed);
                u.ortak.durum.lock().yaz("Program yeniden başladı: odaya geri dönülüyor.");
            }
        }
        u
    }

    /// Odadayken nerede olduğumu arada bir kaydet (yeniden başlatınca geri dönebilmek için).
    fn devam_kaydet(&mut self) {
        if self.devam_zaman.elapsed() < Duration::from_secs(20) {
            return;
        }
        self.devam_zaman = Instant::now();
        let (kod, rol, odada) = {
            let d = self.ortak.durum.lock();
            (d.kod.clone(), d.rol, matches!(d.asama, Asama::Odada))
        };
        if self.oturum.is_none() || !odada || kod.is_empty() {
            return;
        }
        let sunucu_id = if rol == Some(Rol::Sunucu) { self.ortak.sunucu.lock().as_ref().map(|s| s.id.clone()) } else { None };
        if rol == Some(Rol::Sunucu) && sunucu_id.is_none() {
            return; // geçici arama odası: geri açılmaz
        }
        self.ayar.devam = Some(ayar::Devam { sunucu_id, kod, kanal: self.ortak.kanal.load(Ordering::Relaxed), zaman: arkadas::simdi() });
        self.ayar.kaydet();
    }

    fn sesi_yeniden_baslat(&mut self) {
        self.motor = None;
        std::thread::sleep(Duration::from_millis(250));
        self.motor = Some(ses::SesMotoru::baslat(self.ortak.clone(), self.ayar.mikrofon.clone(), self.ayar.kulaklik.clone()));
    }

    fn canli_esitle(&self) {
        let mut c = self.ortak.ayar.lock();
        c.gurultu = self.ayar.gurultu;
        c.yanki = self.ayar.yanki;
        c.esik_db = self.ayar.esik_db;
        c.giris_kazanc = self.ayar.giris_kazanc;
        c.cikis_ses = self.ayar.cikis_ses;
        c.bas_konus = self.ayar.bas_konus;
        c.bas_konus_tus = self.ayar.bas_konus_tus;
        c.dosya_izin = self.ayar.dosya_izin;
        c.azami_dosya_mb = self.ayar.azami_dosya_mb;
        drop(c);
        self.ortak.efektler.store(self.ayar.efektler, Ordering::Relaxed);
        ses::BIT_HIZI.store(self.ayar.bit_hizi as i32 * 1000, Ordering::Relaxed);
        ses::SINIR.store(self.ayar.ses_siniri.map(|db| 10f32.powf(db / 20.0)).unwrap_or(0.0).to_bits(), Ordering::Relaxed);
        tepsi::KISAYOL_SUS.store(if self.tus_atama.is_some() { 0 } else { self.ayar.sus_kisayol }, Ordering::Relaxed);
        tepsi::KISAYOL_SAGIR.store(if self.tus_atama.is_some() { 0 } else { self.ayar.sagir_kisayol }, Ordering::Relaxed);
    }

    fn baslat(&mut self, rol: Rol) {
        let ad = self.ayar.ad.trim().to_string();
        if ad.is_empty() {
            self.uyari = Some("Önce adını yaz.".into());
            return;
        }
        let kod = match rol {
            Rol::Sunucu => std::env::var("SC_KOD").ok().and_then(|k| sifre::duzelt(&k)).or_else(|| self.ayni_kod.take()).unwrap_or_else(sifre::yeni_kod),
            Rol::Istemci => match sifre::duzelt(&self.kod_giris) {
                Some(k) => k,
                None => {
                    self.uyari = Some("Oda kodu 16 karakter olmalı (örnek: K7F3-Q9ZM-2XWA-H8PD).".into());
                    return;
                }
            },
        };
        self.uyari = None;
        if rol == Rol::Istemci {
            *self.ortak.sunucu.lock() = None;
        }
        self.katilim_kayitli = false;
        if rol == Rol::Istemci {
            self.ayar.son_kod = kod.clone();
            self.kod_giris = kod.clone();
        } else {
            self.ayar.son_oda = kod.clone();
        }
        self.ayar.kaydet();
        self.kod_goster = false;
        self.ortak.ip_gizle.store(std::env::var("SC_IP_GIZLE").map(|v| v == "1").unwrap_or(self.ayar.ip_gizle), Ordering::Relaxed);
        let kayit = self.ayar.sohbet_kaydet && !self.ayar.kayit_kapali.contains(&gecmis::oda_kimligi(&kod));
        self.ortak.sohbet_kaydet.store(kayit, Ordering::Relaxed);
        self.ortak.kanal.store(if self.ayar.sese_katil { 0 } else { KANAL_YOK }, Ordering::Relaxed);
        self.oturum = Some(ag::baslat(self.ortak.clone(), rol, kod, ad, self.ayar.azami_kisi));
    }

    fn ayril(&mut self) {
        if self.ayar.devam.take().is_some() {
            self.ayar.kaydet();
        }
        self.yayin = None;
        *self.ortak.izleyici.lock() = None;
        self.izleme_doku = None;
        if let Some(o) = self.oturum.take() {
            o.kapat();
        }
        let mut d = self.ortak.durum.lock();
        d.asama = Asama::Bosta;
        d.uyeler.clear();
    }

    fn sus_degistir(&mut self, sus: Option<bool>, sagir: Option<bool>) {
        self.ortak.sus_ayarla(sus, sagir);
    }
}

// ---------- Küçük çizim yardımcıları ----------

fn sure_kisa(ms: u32) -> String {
    let sn = ms / 1000;
    format!("{}:{:02}", sn / 60, sn % 60)
}

/// İndirilenler için küçük resim (en fazla 30 MB'lık dosyalar).
fn kucuk_resim(yol: &std::path::Path) -> Option<egui::ColorImage> {
    if std::fs::metadata(yol).ok()?.len() > 30 * 1024 * 1024 {
        return None;
    }
    let img = image::open(yol).ok()?.thumbnail(240, 240).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
}

/// CGNAT bilgisini küçük bir rozet olarak gösterir (bilinmiyorsa hiçbir şey göstermez).
fn nat_rozeti(ui: &mut egui::Ui) {
    match nat::SONUC.get() {
        Some(nat::NatDurum::Cgnat) => {
            ui.label(RichText::new("· 🛡 CGNAT").color(YESIL)).on_hover_text(
                "Operatörün CGNAT kullanıyor: dış IP adresin başka abonelerle ortak, doğrudan sana işaret etmiyor.
                 Dışarıdan gelen istenmeyen bağlantılar (port taraması, modeme saldırı) operatörde engellenir.
                 Sohbet sırasında bağlantını boğmaya yönelik saldırılara karşı tam koruma değildir.",
            );
        }
        Some(nat::NatDurum::Dogrudan) => {
            ui.label(RichText::new("· IP doğrudan modemde").color(SARI)).on_hover_text(
                "IP adresin doğrudan senin modemine ait (CGNAT yok).
                 Bu adresi bilen biri modemine doğrudan ulaşabilir: modem şifreni değiştir, yazılımını güncel tut,
                 kullanmadığın port yönlendirmelerini kapat.",
            );
        }
        _ => {}
    }
}

/// Kanal adı (sesten ayrılmışsa "Seste değil").
fn kanal_adi(k: u8) -> String {
    match KANALLAR.get(k as usize) {
        Some(a) => format!("🔊 {a}"),
        None => "📴 Seste değil".into(),
    }
}

/// Seçilen isim rengi (0: varsayılan).
fn isim_rengi(renk: u32) -> Option<Color32> {
    (renk >> 24 == 1).then(|| Color32::from_rgb((renk >> 16) as u8, (renk >> 8) as u8, renk as u8))
}

const ISIM_RENKLERI: [[u8; 3]; 12] = [
    [239, 68, 68], [249, 115, 22], [234, 179, 8], [132, 204, 22], [34, 197, 94], [20, 184, 166],
    [6, 182, 212], [59, 130, 246], [139, 92, 246], [217, 70, 239], [236, 72, 153], [250, 250, 250],
];

/// Sunucunun görünen adı: verilmişse o, yoksa "<kurucu> sunucusu".
fn sunucu_gorunen_adi(uyeler: &[ortak::Uye]) -> String {
    match uyeler.iter().find(|u| u.no == 0) {
        Some(k) if !k.sunucu_adi.trim().is_empty() => k.sunucu_adi.clone(),
        Some(k) => format!("{} sunucusu", k.ad),
        None => "Sunucu".into(),
    }
}

/// Saydam kenar listesi için gölgeli yazı (zemin kutusu olmadan her oyunda okunur).
fn golgeli_yazi(ui: &mut egui::Ui, metin: &str, boyut: f32, renk: Color32) {
    let galeri = ui.painter().layout_no_wrap(metin.to_string(), FontId::proportional(boyut), renk);
    let (r, _) = ui.allocate_exact_size(galeri.size() + vec2(3.0, 3.0), Sense::hover());
    let golge = Color32::from_rgb(14, 14, 17);
    let k = (boyut / 14.0).max(1.0);
    for d in [vec2(-1.0, -1.0), vec2(0.0, -1.0), vec2(1.0, -1.0), vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(-1.0, 1.0), vec2(0.0, 1.0), vec2(1.0, 1.0), vec2(1.5, 1.5)] {
        let d = d * k;
        ui.painter().text(r.min + vec2(1.0, 1.0) + d, Align2::LEFT_TOP, metin, FontId::proportional(boyut), golge);
    }
    ui.painter().galley(r.min + vec2(1.0, 1.0), galeri, renk);
}

/// Bu bilgisayar oda kurmaya ne kadar uygun (NAT testi sonucu).
fn kurucu_uygunlugu(ui: &mut egui::Ui) {
    let r = nat::rapor();
    if !r.olculdu {
        ui.label(RichText::new("⏳ Ağ test ediliyor…").size(12.5).color(soluk()));
        return;
    }
    let (yazi, renk, aciklama) = if r.upnp == Some(true) {
        ("✅ Modemin port açmayı destekliyor", YESIL, "Odayı sen kurunca port otomatik açılır (oda kapanınca kapanır): arkadaşların hangi ağda olursa olsun doğrudan bağlanabilir.")
    } else if r.ipv6 {
        ("✅ Bu bilgisayar kurucu için çok uygun (IPv6)", YESIL, "IPv6 bağlantın var: IPv6'sı olan arkadaşların NAT'a takılmadan bağlanır. IPv6'sı olmayanlar için normal yol denenir.")
    } else if r.simetrik == Some(false) {
        ("✅ Bu bilgisayar kurucu için uygun", YESIL, "Ağın delik açmaya uygun: ev internetlerinden ve çoğu mobil hattan bağlanılabilir. Arkadaşının ağı çok kısıtlıysa (yurt, şirket) odayı \"port açmayı destekliyor\" yazan biri kursun.")
    } else if r.simetrik == Some(true) {
        ("⚠ Ağın kısıtlı (simetrik NAT)", SARI, "Senin kurduğun odaya bazı arkadaşların bağlanamayabilir. Mümkünse odayı ekranında ✅ yazan bir arkadaşın kursun; sen onun odasına rahatça katılırsın.")
    } else {
        ("Ağ testi tamamlanamadı", soluk(), "STUN sunucularına ulaşılamadı; internet bağlantını kontrol et.")
    };
    ui.label(RichText::new(yazi).size(12.5).color(renk).strong()).on_hover_text(aciklama);
    if r.upnp == Some(true) || r.ipv6 {
        ui.label(RichText::new("İnternet hızın iyiyse, herkesin doğrudan bağlanabilmesi için odayı senin açmanı öneririz.").size(12.0).color(YESIL));
    }
}

fn kart<R>(ui: &mut egui::Ui, renk: Color32, icerik: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new().fill(renk).corner_radius(14.0).inner_margin(18.0).show(ui, icerik).inner
}

fn buyuk_dugme(ui: &mut egui::Ui, yazi: &str, renk: Color32, genislik: f32) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(yazi).size(16.0).strong().color(Color32::WHITE)).fill(renk).corner_radius(10.0).min_size(vec2(genislik, 44.0)))
}

/// Küçük, kapatılabilir bilgi notu. ✖'e basılınca true döner.
fn bilgi_notu(ui: &mut egui::Ui, metin: &str) -> bool {
    let mut kapat = false;
    egui::Frame::new().fill(kart_r()).corner_radius(8.0).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            let w = (ui.available_width() - 26.0).max(50.0);
            ui.allocate_ui(vec2(w, 0.0), |ui| {
                ui.add(egui::Label::new(RichText::new(format!("ℹ {metin}")).size(12.0).color(soluk())).wrap());
            });
            if ui.add(egui::Button::new(RichText::new("✖").size(11.0)).frame(false)).on_hover_text("Kapat").clicked() {
                kapat = true;
            }
        });
    });
    kapat
}

/// Unix zamanını "05.12 21:14" biçiminde yazar (Türkiye saati).
fn zaman_yazi(t: u64) -> String {
    let s = t + 3 * 3600;
    let gun = (s / 86400) as i64;
    let z = gun + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{d:02}.{m:02} {:02}:{:02}", (s % 86400) / 3600, (s / 60) % 60)
}

fn kisalt(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        s.chars().take(n - 1).collect::<String>() + "…"
    } else {
        s.to_string()
    }
}

fn avatar_rengi(ad: &str) -> Color32 {
    let h = ad.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    AVATAR[(h % AVATAR.len() as u32) as usize]
}

fn bas_harf(ad: &str) -> String {
    ad.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into())
}

/// Discord tarzı seviye çubuğu: yeşil kısım ses, sarı çizgi eşik. Tıklayıp sürükleyince eşik değişir.
fn seviye_cubugu(ui: &mut egui::Ui, db: f32, esik: &mut f32, genislik: f32) -> bool {
    let (r, cevap) = ui.allocate_exact_size(vec2(genislik, 14.0), Sense::click_and_drag());
    let p = ui.painter();
    let oran = |d: f32| ((d + 95.0) / 90.0).clamp(0.0, 1.0);
    p.rect_filled(r, 7.0, giris_zemin());
    let dolu = egui::Rect::from_min_size(r.min, vec2(r.width() * oran(db), r.height()));
    p.rect_filled(dolu, 7.0, if db > *esik { YESIL } else { sec((90, 96, 110), (170, 176, 188)) });
    let x = r.left() + r.width() * oran(*esik);
    p.line_segment([egui::pos2(x, r.top() - 3.0), egui::pos2(x, r.bottom() + 3.0)], Stroke::new(2.5f32, SARI));
    let mut degisti = false;
    if let Some(pos) = cevap.interact_pointer_pos() {
        if cevap.dragged() || cevap.clicked() {
            *esik = (((pos.x - r.left()) / r.width()) * 90.0 - 95.0).clamp(-95.0, -5.0);
            degisti = true;
        }
    }
    cevap.on_hover_text("Sarı çizgi: konuşma eşiği. Sesin çizgiyi geçince karşıya gider. Sürükleyerek ayarla.");
    degisti
}

/// Yuvarlak renkli zemin üstünde beyaz ses dalgası (RGBA, yukarıdan aşağı).
pub fn ikon_rgba(n: usize, renk: [u8; 3]) -> Vec<u8> {
    let mut rgba = vec![0u8; n * n * 4];
    let o = n as f32 / 64.0;
    for y in 0..n {
        for x in 0..n {
            let (fx, fy) = ((x as f32 + 0.5) / o - 32.0, (y as f32 + 0.5) / o - 32.0);
            let r = (fx * fx + fy * fy).sqrt();
            let i = (y * n + x) * 4;
            if r < 31.5 {
                let mut c = [renk[0], renk[1], renk[2], 255];
                for (cx, h) in [(-15.0f32, 8.0f32), (-7.5, 16.0), (0.0, 22.0), (7.5, 14.0), (15.0, 9.0)] {
                    if (fx - cx).abs() < 3.0 && fy.abs() < h {
                        c = [255, 255, 255, 255];
                    }
                }
                rgba[i..i + 4].copy_from_slice(&c);
            }
        }
    }
    rgba
}

fn uygulama_ikonu() -> egui::IconData {
    egui::IconData { rgba: ikon_rgba(64, [99, 102, 241]), width: 64, height: 64 }
}
// ---------- Ekranlar ----------

impl Uygulama {
    fn ust_cubuk(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 14.0, vurgu());
            for (i, h) in [4.0f32, 8.0, 11.0, 7.0, 4.5].iter().enumerate() {
                let x = r.center().x - 8.0 + i as f32 * 4.0;
                ui.painter().line_segment([egui::pos2(x, r.center().y - h * 0.8), egui::pos2(x, r.center().y + h * 0.8)], Stroke::new(2.0f32, Color32::WHITE));
            }
            ui.label(RichText::new("SoundCarrier").size(20.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new(RichText::new("⚙ Ayarlar").size(14.0)).corner_radius(8.0)).clicked() {
                    self.ayarlar_acik = !self.ayarlar_acik;
                    if self.ayarlar_acik {
                        self.cihazlar = ses::cihazlar();
                        self.varsayilan = ses::varsayilanlar();
                    }
                }
                let rozet = {
                    let d = self.ark.durum.lock();
                    d.istekler.len() + d.kayit.cevapsiz.len()
                };
                let k = sinyal::KOTA.lock().clone();
                let renk = if k.kalan < 50 { KIRMIZI } else if k.kalan < 120 { SARI } else { soluk() };
                ui.label(RichText::new(format!("📨 {}/{}", k.kullanilan, k.sinir)).size(12.5).color(renk)).on_hover_text(format!(
                    "Zil kutusu (ntfy.sh) gönderimleri: bugün {} kullanıldı, {} kaldı{}.
ntfy.sh IP adresi başına günde {} gönderime izin veriyor; aynı internetteki başka kişiler ya da ntfy kullanan başka programlar da bu haktan yer.
Bu program bugün {} gönderim yaptı. Odaya bağlandıktan sonra ses ve sohbet gönderim harcamaz; yalnızca oda açma, katılma, arama ve doğrudan mesaj harcar.{}",
                    k.kullanilan,
                    k.kalan,
                    if k.bilinen { "" } else { " (tahmini)" },
                    k.sinir,
                    k.benim,
                    if k.kalan < 50 { "
⚠ 50'nin altında: doğrudan mesajlaşma kapalı, yalnızca arama ve katılma çalışır." } else { "" }
                ));
                let ark_yazi = if rozet > 0 { format!("👥 Arkadaşlar ({rozet})") } else { "👥 Arkadaşlar".to_string() };
                if ui.add(egui::Button::new({
                    let t = RichText::new(ark_yazi).size(14.0);
                    if rozet > 0 { t.color(KIRMIZI) } else { t }
                }).corner_radius(8.0)).clicked() {
                    self.ark_acik = !self.ark_acik;
                }
                let ad = if self.ayar.ad.trim().is_empty() { "Profil".to_string() } else { self.ayar.ad.clone() };
                let mut t = RichText::new(&ad).size(14.0);
                if let Some(c) = isim_rengi(self.ayar.isim_renk) {
                    t = t.color(c).strong();
                }
                if ui.add(egui::Button::new(t).corner_radius(8.0)).on_hover_text("Profil: ad, isim rengi, profil resmi").clicked() {
                    self.profil_acik = !self.profil_acik;
                }
                // Profil resmi (GIF ise konuşurken oynar)
                let (r, c) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                let konusuyor = self.ortak.konusuyor.load(Ordering::Relaxed) || c.hovered();
                self.avatar_ciz(ui, r.center(), 13.0, &ad, self.ayar.avatar, konusuyor);
                if c.clicked() {
                    self.profil_acik = !self.profil_acik;
                }
                let d = self.ortak.durum.lock();
                let (yazi, renk) = match &d.asama {
                    Asama::Odada => ("● Odada", YESIL),
                    Asama::Baglaniyor(_) => ("● Bağlanıyor", SARI),
                    Asama::Hata(_) => ("● Bağlantı yok", KIRMIZI),
                    Asama::Bosta => ("● Hazır", soluk()),
                };
                ui.label(RichText::new(yazi).color(renk).size(14.0));
            });
        });
    }

    fn ana_ekran(&mut self, ui: &mut egui::Ui) {
        let hata = match &self.ortak.durum.lock().asama {
            Asama::Hata(e) => Some(e.clone()),
            _ => None,
        };
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Arkadaşlarınla şifreli, doğrudan sesli sohbet").size(15.0).color(soluk()));
        });
        ui.add_space(4.0);
        if let Some(e) = self.uyari.clone().or(hata) {
            egui::Frame::new().fill(uyari_renk().0).corner_radius(10.0).inner_margin(12.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(format!("⚠ {e}")).color(uyari_renk().1));
            });
            ui.add_space(4.0);
        }
        if self.ayar.ad.trim().is_empty() {
            kart(ui, panel(), |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("👤 Henüz kullanıcı adın yok.").strong());
                    if ui.button("Profil oluştur").clicked() {
                        self.profil_acik = true;
                    }
                });
            });
        }
        ui.add_space(4.0);
        ui.columns(2, |c| {
            kart(&mut c[0], panel(), |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(190.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("🖥  Sunucu Kur").size(19.0).strong());
                    if ui.add(egui::Button::new(RichText::new("ℹ").strong()).fill(kart2()).corner_radius(12.0)).on_hover_text("IP adresi kimde görünür?").clicked() {
                        self.ip_bilgi = true;
                    }
                });
                ui.label(RichText::new("Oda senin bilgisayarında açılır ve bir oda kodu üretilir. Kodu arkadaşlarına gönderirsin. Port açmak ya da ayar yapmak gerekmez.").color(soluk()));
                egui::Frame::new().fill(sari_kutu().0).corner_radius(8.0).inner_margin(8.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("⚠ Bağlanan kişiler senin IP adresini görebilir, sen de onlarınkini görebilirsin. Kurucu dışındaki kullanıcılar birbirinin IP adresini göremez.").size(12.5).color(sari_kutu().1));
                });
                kurucu_uygunlugu(ui);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("En fazla").color(soluk()));
                    ui.add(egui::DragValue::new(&mut self.ayar.azami_kisi).range(2..=32).suffix(" kişi"));
                });
                if buyuk_dugme(ui, "YENİ SUNUCU KUR", vurgu(), ui.available_width()).clicked() {
                    if self.ayar.ad.trim().is_empty() {
                        self.uyari = Some("Önce adını yaz.".into());
                    } else {
                        let n = self.sunucular.sunucular.len() + 1;
                        let ad = if n == 1 { format!("{} sunucusu", self.ayar.ad.trim()) } else { format!("{} sunucusu {n}", self.ayar.ad.trim()) };
                        let s = sunucular::Sunucu::yeni(ad);
                        let id = s.id.clone();
                        self.sunucular.sunucular.insert(0, s);
                        self.sunucular.kaydet();
                        self.sunucuyu_ac(&id, true, false);
                    }
                }
                ui.label(RichText::new("Sunucuların kaydedilir: sohbet geçmişi yalnızca senin bilgisayarında tutulur, aşağıdan istediğin zaman yeniden açarsın.").size(12.0).color(soluk()));
            });
            kart(&mut c[1], panel(), |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(190.0);
                ui.label(RichText::new("🔑  Odaya Katıl").size(19.0).strong());
                ui.label(RichText::new("Arkadaşının gönderdiği oda kodunu yapıştır.").color(soluk()));
                if ui.link(RichText::new("ℹ Katılınca IP adresin yalnızca kurucuyla paylaşılmak zorundadır; diğer kullanıcılar göremez.").size(12.5).color(soluk())).clicked() {
                    self.ip_bilgi = true;
                }
                let r = ui.add(
                    egui::TextEdit::singleline(&mut self.kod_giris)
                        .hint_text("XXXX-XXXX-XXXX-XXXX").background_color(giris_zemin())
                        .font(FontId::monospace(18.0))
                        .desired_width(f32::INFINITY)
                        .password(!self.kod_goster),
                );
                ui.checkbox(&mut self.kod_goster, "Kodu göster");
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if buyuk_dugme(ui, "KATIL", YESIL, ui.available_width()).clicked() || enter {
                    self.baslat(Rol::Istemci);
                }
            });
        });
        ui.add_space(4.0);
        self.arkadas_karti(ui);
        self.sunucu_listesi(ui);
        self.ses_karti(ui);
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new("📥 İndirilenler").size(14.0)).fill(kart2()).corner_radius(8.0).min_size(vec2(150.0, 32.0))).on_hover_text("Fotoğraflar, videolar, sohbet kayıtları: ne indirdiğini gör, istediğini sil").clicked() {
                self.ind_acik = true;
                self.ind_liste = None;
            }
        });
    }

    fn indirilenler_penceresi(&mut self, ctx: &egui::Context) {
        if !self.ind_acik {
            return;
        }
        if self.ind_liste.as_ref().is_none_or(|(t, _)| t.elapsed() > Duration::from_secs(5)) {
            self.ind_liste = Some((Instant::now(), indirilenler::liste()));
        }
        let liste = self.ind_liste.as_ref().unwrap().1.clone();
        let mut acik = true;
        let mut yenile = false;
        egui::Window::new("📥 İndirilenler").collapsible(false).resizable(true).default_size(vec2(640.0, 460.0)).open(&mut acik).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
            let say = |t: dosya::Tur| liste.iter().filter(|x| x.2 == t).count();
            let sohbet_say = self.sunucular.sunucular.iter().filter(|s| s.gecmis_boyutu() > 0).count();
            ui.horizontal(|ui| {
                for (i, ad) in [format!("🖼 Fotoğraflar ({})", say(dosya::Tur::Resim)), format!("🎬 Videolar ({})", say(dosya::Tur::Video)), format!("🗜 Arşivler ({})", say(dosya::Tur::Arsiv)), format!("💬 Sohbet kayıtları ({sohbet_say})")].iter().enumerate() {
                    if ui.selectable_value(&mut self.ind_sekme, i as u8, RichText::new(ad).size(14.0)).clicked() {
                        self.ind_secili = None;
                    }
                }
            });
            ui.separator();
            if self.ind_sekme == 3 {
                ui.label(RichText::new("Sunucularının sohbet geçmişi (yalnızca sende, şifreli).").size(12.5).color(soluk()));
                for s in self.sunucular.sunucular.clone() {
                    let b = s.gecmis_boyutu();
                    if b == 0 {
                        continue;
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&s.ad).strong());
                        ui.label(RichText::new(format!("{} · son açılış {}", dosya::boyut_yazi(b), s.son_acilis)).size(12.5).color(soluk()));
                        let acik_bu = self.ortak.sunucu.lock().as_ref().is_some_and(|a| a.id == s.id) && self.oturum.is_some();
                        if !acik_bu && ui.small_button("🗑 Geçmişi sil").clicked() {
                            s.gecmisi_sil();
                        }
                    });
                }
                let eski: Vec<_> = std::fs::read_dir(gecmis::klasor()).map(|r| r.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with("s-")).collect()).unwrap_or_default();
                if !eski.is_empty() {
                    ui.separator();
                    let top: u64 = eski.iter().filter_map(|e| e.metadata().ok()).map(|m| m.len()).sum();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Eski sürümden kalan oda kayıtları: {} dosya · {}", eski.len(), dosya::boyut_yazi(top))).size(12.5));
                        if ui.small_button("🗑 Hepsini sil").clicked() {
                            for e in &eski {
                                let _ = std::fs::remove_file(e.path());
                            }
                        }
                    });
                }
                return;
            }
            let tur = [dosya::Tur::Resim, dosya::Tur::Video, dosya::Tur::Arsiv][self.ind_sekme as usize];
            let ogeler: Vec<_> = liste.iter().filter(|x| x.2 == tur).cloned().collect();
            if ogeler.is_empty() {
                ui.label(RichText::new("Burada henüz bir şey yok.").color(soluk()));
            }
            let toplam: u64 = ogeler.iter().map(|x| x.1).sum();
            ui.label(RichText::new(format!("{} dosya · {} · {}", ogeler.len(), dosya::boyut_yazi(toplam), dosya::indirme_klasoru().display())).size(12.0).color(soluk()));
            // Seçili dosyanın ayrıntısı
            if let Some(sec) = self.ind_secili.clone() {
                if let Some((k, b, _)) = ogeler.iter().find(|x| x.0.yol == sec) {
                    egui::Frame::new().fill(kart2()).corner_radius(8.0).inner_margin(8.0).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if let Some(Some(d)) = self.ind_dokular.get(&sec) {
                                let [w, h] = d.size();
                                let o = (160.0 / w as f32).min(120.0 / h as f32);
                                ui.add(egui::Image::new((d.id(), vec2(w as f32 * o, h as f32 * o))));
                            }
                            ui.vertical(|ui| {
                                ui.label(RichText::new(sec.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).strong());
                                ui.label(format!("Boyut: {}", dosya::boyut_yazi(*b)));
                                ui.label(format!("Sohbet: {}", if k.oda.is_empty() { "bilinmiyor".into() } else { k.oda.clone() }));
                                ui.label(format!("Gönderen: {}", if k.kimden.is_empty() { "bilinmiyor".into() } else { k.kimden.clone() }));
                                ui.label(format!("İndirildi: {}", if k.tarih.is_empty() { "bilinmiyor".into() } else { k.tarih.clone() }));
                                ui.horizontal(|ui| {
                                    if ui.button("📂 Aç").clicked() {
                                        let _ = std::process::Command::new("explorer.exe").arg(&sec).spawn();
                                    }
                                    if ui.button("Klasörde göster").clicked() {
                                        let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", sec.display())).spawn();
                                    }
                                    if ui.add(egui::Button::new(RichText::new("🗑 Sil").color(Color32::WHITE)).fill(KIRMIZI)).on_hover_text("Dosyayı bilgisayarından siler (Geri Dönüşüm Kutusuna gitmez)").clicked() {
                                        indirilenler::sil(&sec);
                                        self.ind_dokular.remove(&sec);
                                        self.ind_secili = None;
                                        yenile = true;
                                    }
                                });
                            });
                        });
                    });
                }
            }
            let mut yuklenen = 0;
            egui::ScrollArea::vertical().id_salt("ind").auto_shrink([false, false]).show(ui, |ui| {
                if tur == dosya::Tur::Resim {
                    let sutun = ((ui.available_width()) / 128.0).floor().max(1.0) as usize;
                    for satir in ogeler.chunks(sutun) {
                        ui.horizontal(|ui| {
                            for (k, _, _) in satir {
                                if !self.ind_dokular.contains_key(&k.yol) && yuklenen < 3 {
                                    yuklenen += 1;
                                    let doku = kucuk_resim(&k.yol).map(|img| ui.ctx().load_texture(k.yol.to_string_lossy(), img, egui::TextureOptions::LINEAR));
                                    self.ind_dokular.insert(k.yol.clone(), doku);
                                }
                                let (r, resp) = ui.allocate_exact_size(vec2(120.0, 120.0), Sense::click());
                                ui.painter().rect_filled(r, 6.0, kart2());
                                if let Some(Some(d)) = self.ind_dokular.get(&k.yol) {
                                    let [w, h] = d.size();
                                    let o = (116.0 / w as f32).min(116.0 / h as f32);
                                    let rr = egui::Rect::from_center_size(r.center(), vec2(w as f32 * o, h as f32 * o));
                                    ui.painter().image(d.id(), rr, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                                }
                                if self.ind_secili.as_ref() == Some(&k.yol) {
                                    ui.painter().rect_stroke(r, 6.0, Stroke::new(2.0f32, vurgu()), egui::StrokeKind::Inside);
                                }
                                if resp.on_hover_text(k.yol.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).clicked() {
                                    self.ind_secili = Some(k.yol.clone());
                                }
                            }
                        });
                    }
                } else {
                    for (k, b, t) in &ogeler {
                        let ad = k.yol.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                        let secili = self.ind_secili.as_ref() == Some(&k.yol);
                        if ui.selectable_label(secili, format!("{} {}  ·  {}  ·  {}", t.simge(), ad, dosya::boyut_yazi(*b), if k.oda.is_empty() { "?" } else { &k.oda })).clicked() {
                            self.ind_secili = Some(k.yol.clone());
                        }
                    }
                }
            });
            if yuklenen > 0 {
                ui.ctx().request_repaint();
            }
        });
        if yenile {
            self.ind_liste = None;
        }
        if !acik {
            self.ind_acik = false;
            self.ind_dokular.clear();
        }
    }

    /// Kalıcı sunucuyu açar: geçmiş dosyası bağlanır, aynı ya da yeni kodla oda kurulur.
    fn sunucuyu_ac(&mut self, id: &str, paylas: bool, yeni_kod: bool) {
        let Some(s) = self.sunucular.bul(id) else { return };
        if yeni_kod {
            s.kod = sifre::yeni_kod();
        }
        s.paylas = paylas;
        s.son_acilis = gecmis::tarih_saat();
        s.acilis_sayisi += 1;
        let s = s.clone();
        self.sunucular.kaydet();
        *self.ortak.sunucu.lock() = Some(s.clone());
        self.ayni_kod = Some(s.kod.clone());
        self.baslat(Rol::Sunucu);
        if self.oturum.is_none() {
            *self.ortak.sunucu.lock() = None;
        }
    }

    fn sunucu_listesi(&mut self, ui: &mut egui::Ui) {
        if self.sunucular.sunucular.is_empty() && self.sunucular.katildiklarim.is_empty() {
            return;
        }
        ui.columns(2, |c| {
            kart(&mut c[0], panel(), |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("🗂 Sunucularım").size(16.0).strong());
                if self.sunucular.sunucular.is_empty() {
                    ui.label(RichText::new("Henüz sunucun yok.").size(13.0).color(soluk()));
                }
                egui::ScrollArea::vertical().id_salt("sunucularim").max_height(170.0).auto_shrink([false, true]).show(ui, |ui| {
                    for s in self.sunucular.sunucular.clone() {
                        egui::Frame::new().fill(kart_r()).corner_radius(8.0).inner_margin(6.0).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&s.ad).strong());
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("🗑").on_hover_text("Sunucuyu ve sohbet geçmişini kalıcı sil").clicked() {
                                        self.sunucu_silinecek = Some(s.id.clone());
                                    }
                                    if ui.small_button("✏").on_hover_text("Adını değiştir").clicked() {
                                        self.sunucu_adi_duzenle = Some((s.id.clone(), s.ad.clone()));
                                    }
                                    if ui.add(egui::Button::new(RichText::new("▶ Aç").color(Color32::WHITE)).fill(vurgu()).corner_radius(6.0)).clicked() {
                                        if s.gecmis_boyutu() > 0 {
                                            self.sunucu_ac = Some((s.id.clone(), s.paylas, false));
                                        } else {
                                            self.sunucuyu_ac(&s.id, s.paylas, false);
                                        }
                                    }
                                });
                            });
                            let gb = s.gecmis_boyutu();
                            ui.label(
                                RichText::new(format!(
                                    "Kuruldu {} · son açılış {} · {} kez açıldı{}",
                                    &s.olusturma[..10.min(s.olusturma.len())],
                                    s.son_acilis,
                                    s.acilis_sayisi,
                                    if gb > 0 { format!(" · geçmiş {}", dosya::boyut_yazi(gb)) } else { String::new() }
                                ))
                                .size(11.5)
                                .color(soluk()),
                            );
                        });
                    }
                });
            });
            kart(&mut c[1], panel(), |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("🕘 Katıldığım odalar").size(16.0).strong());
                if self.sunucular.katildiklarim.is_empty() {
                    ui.label(RichText::new("Bir odaya katılınca burada görünür.").size(13.0).color(soluk()));
                }
                let mut sil = None;
                egui::ScrollArea::vertical().id_salt("katildiklarim").max_height(170.0).auto_shrink([false, true]).show(ui, |ui| {
                    for (i, k) in self.sunucular.katildiklarim.clone().into_iter().enumerate() {
                        egui::Frame::new().fill(kart_r()).corner_radius(8.0).inner_margin(6.0).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let ad = if k.kurucu.is_empty() { "Oda".to_string() } else { format!("{} odası", k.kurucu) };
                                ui.label(RichText::new(ad).strong());
                                ui.label(RichText::new(format!("{}-••••", &k.kod[..4.min(k.kod.len())])).font(FontId::monospace(12.0)).color(soluk()));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("✖").on_hover_text("Listeden çıkar").clicked() {
                                        sil = Some(i);
                                    }
                                    if ui.add(egui::Button::new(RichText::new("Katıl").color(Color32::WHITE)).fill(YESIL.gamma_multiply(0.85)).corner_radius(6.0)).clicked() {
                                        self.kod_giris = k.kod.clone();
                                        self.baslat(Rol::Istemci);
                                    }
                                });
                            });
                            ui.label(RichText::new(format!("İlk giriş {} · son giriş {} · {} kez", k.ilk_giris, k.son_giris, k.giris_sayisi)).size(11.5).color(soluk()));
                        });
                    }
                });
                if let Some(i) = sil {
                    self.sunucular.katildiklarim.remove(i);
                    self.sunucular.kaydet();
                }
            });
        });
    }

    /// Odaya katılınca "Katıldığım odalar" listesine yaz (kurucunun adıyla).
    fn katilimi_kaydet(&mut self) {
        if self.katilim_kayitli {
            return;
        }
        let (kod, rol, asama_odada, kurucu) = {
            let d = self.ortak.durum.lock();
            (d.kod.clone(), d.rol, matches!(d.asama, Asama::Odada), d.uyeler.iter().find(|u| u.no == 0).map(|u| u.ad.clone()))
        };
        if rol == Some(Rol::Istemci) && asama_odada {
            if let Some(k) = kurucu {
                self.sunucular.katildim(&kod, &k);
                self.katilim_kayitli = true;
            }
        }
    }

    fn sunucu_pencereleri(&mut self, ctx: &egui::Context) {
        if let Some((id, mut paylas, mut yeni)) = self.sunucu_ac.clone() {
            let ad = self.sunucular.sunucular.iter().find(|s| s.id == id).map(|s| s.ad.clone()).unwrap_or_default();
            let mut kapat = false;
            egui::Window::new(format!("▶ {ad}")).collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
                ui.set_width(380.0);
                ui.label(RichText::new("Sohbet geçmişini katılanlarla paylaşmak ister misin?").strong());
                ui.radio_value(&mut paylas, true, "Evet, katılanlar eski mesajları görsün (son 300)");
                ui.radio_value(&mut paylas, false, "Hayır, eski mesajları yalnızca ben göreyim");
                ui.add_space(4.0);
                ui.checkbox(&mut yeni, "Yeni oda koduyla aç").on_hover_text("Eski kodu bilen kimse giremez; geçmiş yine bu sunucuda kalır. Yeni kodu yeni kişilere verirsin.");
                ui.label(RichText::new("Geçmiş yalnızca senin bilgisayarında, bu sunucuya özel anahtarla şifreli tutulur.").size(12.0).color(soluk()));
                ui.horizontal(|ui| {
                    if buyuk_dugme(ui, "▶ Aç", vurgu(), 140.0).clicked() {
                        self.sunucuyu_ac(&id, paylas, yeni);
                        kapat = true;
                    }
                    if ui.button("Vazgeç").clicked() {
                        kapat = true;
                    }
                });
            });
            self.sunucu_ac = if kapat { None } else { Some((id, paylas, yeni)) };
        }
        if let Some(id) = self.sunucu_silinecek.clone() {
            let ad = self.sunucular.sunucular.iter().find(|s| s.id == id).map(|s| s.ad.clone()).unwrap_or_default();
            egui::Window::new("Sunucuyu sil").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
                ui.label(format!("\"{ad}\" ve tüm sohbet geçmişi kalıcı olarak silinsin mi? Geri alınamaz."));
                ui.label(RichText::new("Geçmiş yalnızca sende tutulduğu için herkesten silinmiş olur.").size(12.0).color(soluk()));
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("Kalıcı sil").color(Color32::WHITE)).fill(KIRMIZI)).clicked() {
                        self.sunucular.sil(&id);
                        self.sunucu_silinecek = None;
                    }
                    if ui.button("Vazgeç").clicked() {
                        self.sunucu_silinecek = None;
                    }
                });
            });
        }
        if let Some((id, mut ad)) = self.sunucu_adi_duzenle.clone() {
            let mut kapat = false;
            egui::Window::new("Sunucu adı").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
                let r = ui.add(egui::TextEdit::singleline(&mut ad).char_limit(40).desired_width(260.0));
                ui.horizontal(|ui| {
                    if (ui.button("Kaydet").clicked() || r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))) && !ad.trim().is_empty() {
                        if let Some(s) = self.sunucular.bul(&id) {
                            s.ad = ad.trim().to_string();
                        }
                        self.sunucular.kaydet();
                        kapat = true;
                    }
                    if ui.button("Vazgeç").clicked() {
                        kapat = true;
                    }
                });
            });
            self.sunucu_adi_duzenle = if kapat { None } else { Some((id, ad)) };
        }
    }

    fn ses_karti(&mut self, ui: &mut egui::Ui) {
        kart(ui, panel(), |ui| {
            ui.set_width(ui.available_width());
            let mik = if self.ayar.mikrofon.is_empty() { format!("Varsayılan ({})", self.varsayilan.0) } else { self.ayar.mikrofon.clone() };
            let kul = if self.ayar.kulaklik.is_empty() { format!("Varsayılan ({})", self.varsayilan.1) } else { self.ayar.kulaklik.clone() };
            ui.horizontal(|ui| {
                ui.label(RichText::new("🎤").size(18.0));
                ui.label(RichText::new(mik).strong());
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("🎧").size(18.0));
                ui.label(RichText::new(kul).strong());
            });
            ui.horizontal(|ui| {
                ui.label(RichText::new("Mikrofon seviyesi").color(soluk()));
                let mut esik = self.ayar.esik_db;
                if seviye_cubugu(ui, self.ortak.seviye(), &mut esik, (ui.available_width() - 120.0).max(100.0)) {
                    self.ayar.esik_db = esik;
                }
                let mut kd = self.ortak.ayar.lock().kendini_duy;
                if ui.toggle_value(&mut kd, "Kendini duy").on_hover_text("Mikrofonunu kendi kulaklığında dinle (deneme için)").changed() {
                    self.ortak.ayar.lock().kendini_duy = kd;
                    self.ortak.karistirici.lock().yerel.remove(&ortak::KENDIN_NO);
                }
            });
            if self.ortak.sifir_sinyal.load(Ordering::Relaxed) {
                ui.label(RichText::new(SIFIR_UYARI).color(SARI));
            }
            if let Some(e) = self.ortak.durum.lock().ses_hatasi.clone() {
                ui.label(RichText::new(format!("⚠ {e}  —  Ayarlar'dan başka bir cihaz seç.")).color(KIRMIZI));
            }
        });
    }

    fn baglaniyor_ekrani(&mut self, ui: &mut egui::Ui, mesaj: &str) {
        ui.add_space(ui.available_height() * 0.3);
        ui.vertical_centered(|ui| {
            ui.add(egui::Spinner::new().size(48.0).color(vurgu()));
            ui.add_space(10.0);
            ui.label(RichText::new(mesaj).size(20.0));
            if let Some(s) = self.ortak.durum.lock().gunluk.back() {
                ui.label(RichText::new(s).color(soluk()));
            }
            ui.add_space(10.0);
            if ui.add(egui::Button::new("İptal").corner_radius(8.0).min_size(vec2(120.0, 34.0))).clicked() {
                self.ayril();
            }
        });
    }

    fn oda_ekrani(&mut self, ui: &mut egui::Ui) {
        let (kod, rol, uyeler, benim_no, ping, konusma) = {
            let d = self.ortak.durum.lock();
            (d.kod.clone(), d.rol, d.uyeler.clone(), d.benim_no, d.ping_ms, d.konusma.clone())
        };
        let benim_kanal = self.ortak.kanal.load(Ordering::Relaxed);
        let kanal_of = |u: &ortak::Uye| if u.no == benim_no { benim_kanal } else { u.kanal };
        kart(ui, panel(), |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Oda kodu").color(soluk()));
                let gorunen = if self.kod_goster { kod.clone() } else { "••••-••••-••••-••••".into() };
                ui.label(RichText::new(gorunen).font(FontId::monospace(20.0)).strong());
                if ui.add(egui::Button::new(if self.kod_goster { "Gizle" } else { "👁 Göster" }).fill(kart2()).corner_radius(6.0)).clicked() {
                    self.kod_goster = !self.kod_goster;
                }
                let kopya = if self.kopyalandi.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) { "✔ Kopyalandı" } else { "📋 Kopyala" };
                if ui.add(egui::Button::new(RichText::new(kopya).color(Color32::WHITE)).fill(vurgu()).corner_radius(6.0)).clicked() {
                    ui.ctx().copy_text(kod.clone());
                    self.kopyalandi = Some(Instant::now());
                }
            });
            ui.label(RichText::new(sunucu_gorunen_adi(&uyeler)).size(16.0).strong());
            ui.horizontal(|ui| {
                if rol == Some(Rol::Sunucu) {
                    ui.label(RichText::new("👑 Sunucu sensin").color(SARI));
                    let r = ui.label(RichText::new(format!("· {} / {} kişi", uyeler.len(), self.ayar.azami_kisi)).color(soluk()));
                    self.katilimci_listesi(r, &uyeler, benim_no);
                } else {
                    let r = ui.label(RichText::new(format!("{} kişi", uyeler.len())).color(soluk()));
                    self.katilimci_listesi(r, &uyeler, benim_no);
                    if let Some(p) = ping {
                        let renk = if p < 80 { YESIL } else if p < 160 { SARI } else { KIRMIZI };
                        ui.label(RichText::new(format!("· 📶 {p} ms")).color(renk));
                    }
                }
                match self.ortak.durum.lock().ip_gizli {
                    Some(true) => {
                        ui.label(RichText::new("· 🛡 IP gizli").color(YESIL)).on_hover_text("Bağlantın aktarıcıdan geçiyor; odadakiler senin IP adresini göremez.");
                    }
                    Some(false) => {
                        ui.label(RichText::new("· ⚠ IP görünür").color(SARI)).on_hover_text("Doğrudan bağlısın: kurucu IP adresini görebilir.");
                    }
                    None => {}
                }
                nat_rozeti(ui);
            });
        });
        if self.ortak.sifir_sinyal.load(Ordering::Relaxed) {
            egui::Frame::new().fill(sari_kutu().0).corner_radius(10.0).inner_margin(10.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(SIFIR_UYARI).color(sari_kutu().1));
            });
        }
        if !self.ayar.ip_notu_kapali {
            let metin = if rol == Some(Rol::Sunucu) {
                "IP adresini yalnızca bağlanan kişiler görebilir (sen de onlarınkini). Kurucu dışındakiler birbirinin IP adresini göremez."
            } else {
                "IP adresin yalnızca kurucuyla paylaşılır; odadaki diğer kişiler göremez. Ses ve mesajlar oda koduyla şifrelidir."
            };
            if bilgi_notu(ui, metin) {
                self.ayar.ip_notu_kapali = true;
                self.ayar.kaydet();
            }
        }
        ui.add_space(4.0);

        let ust_yukseklik = (ui.available_height() - if self.gunluk_acik { 140.0 } else { 34.0 }).max(150.0);
        ui.horizontal_top(|ui| {
            // Kanal listesi (Discord gibi): tıklayınca o kanala geçilir.
            egui::Frame::new().fill(panel()).corner_radius(12.0).inner_margin(8.0).show(ui, |ui| {
                ui.set_width(186.0);
                ui.set_min_height(ust_yukseklik - 16.0);
                egui::ScrollArea::vertical().id_salt("kanallar").max_height(ust_yukseklik - 16.0).auto_shrink([false, true]).show(ui, |ui| ui.vertical(|ui| {
                    ui.label(RichText::new("SES KANALLARI").size(11.5).strong().color(soluk()));
                    for (i, kad) in KANALLAR.iter().enumerate() {
                        let i = i as u8;
                        let secili = i == benim_kanal;
                        let dugme = egui::Button::new(RichText::new(format!("🔊 {kad}")).size(14.0).strong())
                            .fill(if secili { kart2() } else { Color32::TRANSPARENT })
                            .min_size(vec2(170.0, 28.0))
                            .corner_radius(6.0);
                        if ui.add(dugme).on_hover_text(if secili { "Bu kanaldasın" } else { "Bu kanala geç" }).clicked() && !secili {
                            self.kanal_degistir(i);
                        }
                        for u in uyeler.iter().filter(|u| kanal_of(u) == i) {
                            ui.horizontal(|ui| {
                                ui.add_space(12.0);
                                let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                                let ben = u.no == benim_no;
                                let konusuyor = if ben { self.ortak.konusuyor.load(Ordering::Relaxed) } else { konusma.get(&u.no).is_some_and(|t| t.elapsed() < Duration::from_millis(300)) };
                                if konusuyor {
                                    ui.painter().circle_stroke(r.center(), 11.0, Stroke::new(2.0f32, YESIL));
                                }
                                self.avatar_ciz(ui, r.center(), 9.0, &u.ad, u.avatar, konusuyor);
                                let ad = if u.no == 0 { format!("👑 {}", kisalt(&u.ad, 12)) } else { kisalt(&u.ad, 13) };
                                let mut t = RichText::new(ad).size(13.0);
                                if let Some(r) = isim_rengi(u.renk) {
                                    t = t.color(r);
                                }
                                if ben {
                                    t = t.strong();
                                }
                                let etiket = ui.add(egui::Label::new(t).sense(Sense::click()));
                                if rol == Some(Rol::Sunucu) && !ben {
                                    let ad = u.ad.clone();
                                    let no = u.no;
                                    etiket.on_hover_text("Sağ tık: başka kanala taşı").context_menu(|ui| self.tasi_menusu(ui, no, &ad, i));
                                }
                                if u.yayinda {
                                    ui.label(RichText::new("CANLI").size(9.5).strong().color(Color32::WHITE).background_color(KIRMIZI)).on_hover_text("Ekran paylaşıyor");
                                }
                                if u.susturuldu {
                                    ui.label(RichText::new("🔇").size(11.0).color(KIRMIZI)).on_hover_text("Kurucu susturdu");
                                } else if u.sagir {
                                    ui.label(RichText::new("🎧").size(11.0).color(KIRMIZI));
                                } else if u.sus {
                                    ui.label(RichText::new("🎤").size(11.0).color(KIRMIZI));
                                }
                            });
                        }
                    }
                    ui.add_space(8.0);
                    let disarda: Vec<ortak::Uye> = uyeler.iter().filter(|u| kanal_of(u) == KANAL_YOK).cloned().collect();
                    if !disarda.is_empty() {
                        ui.label(RichText::new("SESTE DEĞİL").size(11.5).strong().color(soluk()));
                        for u in &disarda {
                            ui.horizontal(|ui| {
                                ui.add_space(12.0);
                                let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                                self.avatar_ciz(ui, r.center(), 9.0, &u.ad, u.avatar, false);
                                let ad = if u.no == 0 { format!("👑 {}", kisalt(&u.ad, 12)) } else { kisalt(&u.ad, 13) };
                                let t = RichText::new(ad).size(13.0).color(isim_rengi(u.renk).unwrap_or(soluk()).gamma_multiply(0.8));
                                let etiket = ui.add(egui::Label::new(t).sense(Sense::click()));
                                if rol == Some(Rol::Sunucu) && u.no != benim_no {
                                    let ad = u.ad.clone();
                                    let no = u.no;
                                    etiket.context_menu(|ui| self.tasi_menusu(ui, no, &ad, KANAL_YOK));
                                }
                            });
                        }
                        ui.add_space(6.0);
                    }
                    if benim_kanal == KANAL_YOK {
                        ui.label(RichText::new("Sesten ayrıldın. Bir kanala tıklayarak sese katıl.").size(12.0).color(soluk()));
                    } else if ui.add(egui::Button::new(RichText::new("📴 Sesten ayrıl").size(13.0)).fill(kart2()).min_size(vec2(170.0, 26.0)).corner_radius(6.0)).on_hover_text("Sunucuda kalırsın, sohbeti görürsün ama sesli kanalda olmazsın: kimse seni duymaz, sen de kimseyi duymazsın.").clicked() {
                        self.kanal_degistir(KANAL_YOK);
                    }
                }));
            });
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(kanal_adi(benim_kanal)).size(17.0).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.ayar.kenar_listesi {
                            let r = ui.add(egui::Slider::new(&mut self.ayar.kenar_olcek, 0.6..=2.5).show_value(false)).on_hover_text("Oyun içi kenar listesinin büyüklüğü");
                            if r.drag_stopped() {
                                self.ayar.kaydet();
                            }
                        }
                        let mut acik = self.ayar.kenar_listesi;
                        if ui.checkbox(&mut acik, "Oyun içi liste").changed() {
                            self.ayar.kenar_listesi = acik;
                            self.ayar.kaydet();
                        }
                    });
                });
                if benim_kanal != 0 && !self.ayar.kanal_notu_kapali && bilgi_notu(ui, "Alt kanallarda da ses kurucunun bilgisayarı üzerinden geçer; kurucunun seni duyma ihtimali vardır.") {
                    self.ayar.kanal_notu_kapali = true;
                    self.ayar.kaydet();
                }
                let izleme_h = self.izleme_paneli(ui, &uyeler, ping, ust_yukseklik - 30.0);
                self.yayin_durumu(ui);
                egui::ScrollArea::vertical().id_salt("kartlar").max_height((ust_yukseklik - 30.0 - izleme_h).max(60.0)).auto_shrink([false, false]).show(ui, |ui| {
                    let kart_gen = 168.0;
                    let sutun = ((ui.available_width() + 8.0) / (kart_gen + 8.0)).floor().max(1.0) as usize;
                    let ben_konusuyor = self.ortak.konusuyor.load(Ordering::Relaxed);
                    let kanaldakiler: Vec<&ortak::Uye> = uyeler.iter().filter(|u| kanal_of(u) == benim_kanal).collect();
                    for satir in kanaldakiler.chunks(sutun) {
                        ui.horizontal(|ui| {
                            for u in satir {
                                let ben = u.no == benim_no;
                                let konusuyor = if ben { ben_konusuyor } else { konusma.get(&u.no).is_some_and(|t| t.elapsed() < Duration::from_millis(300)) };
                                self.uye_karti(ui, u, ben, konusuyor, kart_gen, rol == Some(Rol::Sunucu));
                            }
                        });
                    }
                });
            });
        });

        let (yasaklar, susturulanlar) = {
            let d = self.ortak.durum.lock();
            (d.yasaklar.clone(), d.susturulanlar.clone())
        };
        if rol == Some(Rol::Sunucu) && !susturulanlar.is_empty() {
            ui.collapsing(RichText::new(format!("🔇 Susturulanlar ({})", susturulanlar.len())).color(soluk()).size(13.0), |ui| {
                for (sira, ad) in susturulanlar {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&ad).size(13.0));
                        if ui.small_button("Susturmayı kaldır").clicked() {
                            self.ortak.gonder(ortak::Komut::SusturKaldir(sira));
                        }
                    });
                }
            });
        }
        if rol == Some(Rol::Sunucu) && !yasaklar.is_empty() {
            ui.collapsing(RichText::new(format!("🚫 Kara liste ({})", yasaklar.len())).color(soluk()).size(13.0), |ui| {
                for (sira, ad) in yasaklar {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&ad).size(13.0));
                        if ui.small_button("Yasağı kaldır").clicked() {
                            self.ortak.gonder(ortak::Komut::YasakKaldir(sira));
                        }
                    });
                }
            });
        }
        let baslik = if self.gunluk_acik { "▼ Olaylar" } else { "▶ Olaylar" };
        if ui.add(egui::Label::new(RichText::new(baslik).color(soluk()).size(13.0)).sense(Sense::click())).clicked() {
            self.gunluk_acik = !self.gunluk_acik;
        }
        if self.gunluk_acik {
            egui::Frame::new().fill(panel()).corner_radius(8.0).inner_margin(8.0).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("olaylar").max_height(90.0).stick_to_bottom(true).auto_shrink([false, true]).show(ui, |ui| {
                    for s in self.ortak.durum.lock().gunluk.iter() {
                        ui.label(RichText::new(s).size(12.0).color(soluk()));
                    }
                });
            });
        }
    }

    /// Discord'daki gibi: ekranın kenarında sesteki kişiler. Tıklamaları geçirir, odak çalmaz.
    fn kenar_listesi(&mut self, ctx: &egui::Context) {
        if !self.ayar.kenar_listesi || self.oturum.is_none() {
            return;
        }
        let (uyeler, benim_no, konusma, odada) = {
            let d = self.ortak.durum.lock();
            (d.uyeler.clone(), d.benim_no, d.konusma.clone(), matches!(d.asama, Asama::Odada))
        };
        let benim_kanal = self.ortak.kanal.load(Ordering::Relaxed);
        if !odada || benim_kanal == KANAL_YOK {
            return; // seste değilken kenar listesi gösterilmez
        }
        let uyeler_tum = uyeler.clone();
        let mut kisiler: Vec<ortak::Uye> = uyeler.into_iter().filter(|u| if u.no == benim_no { true } else { u.kanal == benim_kanal }).collect();
        kisiler.sort_by_key(|u| u.no != 0); // sunucu sahibi en üstte
        let ben_konusuyor = self.ortak.konusuyor.load(Ordering::Relaxed);
        let o = self.ayar.kenar_olcek.clamp(0.6, 2.5);
        let h = (32.0 + kisiler.len() as f32 * 30.0) * o;
        let ekran = ctx.input(|i| i.viewport().monitor_size).unwrap_or(vec2(1920.0, 1080.0));
        let w = 230.0 * o;
        let konum = match self.ayar.kenar_konum {
            1 => egui::pos2(ekran.x - w - 8.0, 8.0),
            2 => egui::pos2(8.0, (ekran.y - h) / 2.0),
            3 => egui::pos2(ekran.x - w - 8.0, (ekran.y - h) / 2.0),
            _ => egui::pos2(8.0, 8.0),
        };
        let kurulum = egui::ViewportBuilder::default()
            .with_title("SoundCarrier · kenar")
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_mouse_passthrough(true)
            .with_taskbar(false)
            .with_active(false)
            .with_resizable(false)
            .with_position(konum)
            .with_inner_size([w, h]);
        let kanal_adi = kanal_adi(benim_kanal);
        let baslik = if benim_kanal == 0 { sunucu_gorunen_adi(&uyeler_tum) } else { format!("{} · {}", sunucu_gorunen_adi(&uyeler_tum), kanal_adi.trim_start_matches("🔊 ")) };
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("kenar_listesi"), kurulum, |ctx, _| {
            // Tam siyah = görünmez (Windows renk anahtarı); yazıların zemini koyu gri.
            tepsi::saydam_yap("SoundCarrier · kenar");
            egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK)).show(ctx, |ui| {
                egui::Frame::new().fill(Color32::BLACK).inner_margin(6.0 * o).show(ui, |ui| {
                    ui.set_width(w - 12.0 * o);
                    ui.spacing_mut().item_spacing = vec2(5.0 * o, 4.0 * o);
                    golgeli_yazi(ui, &kisalt(&baslik, 26), 13.0 * o, Color32::from_gray(235));
                    // Renk anahtarında yumuşak kenar olmaz: kenarlar koyu bir halkaya karışsın ki tırtıklı görünmesin.
                    let koyu = Color32::from_rgb(16, 16, 19);
                    for u in &kisiler {
                        let konusuyor = if u.no == benim_no { ben_konusuyor } else { konusma.get(&u.no).is_some_and(|t| t.elapsed() < Duration::from_millis(300)) };
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(26.0 * o, 26.0 * o), Sense::hover());
                            let c = r.center();
                            let ya = 10.5 * o;
                            ui.painter().circle_filled(c, ya + 4.5 * o, koyu);
                            if konusuyor {
                                ui.painter().circle_stroke(c, ya + 2.2 * o, Stroke::new(2.4 * o, YESIL));
                            }
                            self.avatar_ciz(ui, c, ya, &u.ad, u.avatar, konusuyor);
                            let renk = isim_rengi(u.renk).unwrap_or(Color32::WHITE);
                            let renk = if konusuyor { renk } else { renk.gamma_multiply(0.88) };
                            let ad = if u.no == 0 { format!("👑 {}", kisalt(&u.ad, 15)) } else { kisalt(&u.ad, 16) };
                            golgeli_yazi(ui, &ad, 15.0 * o, renk);
                            if u.susturuldu || u.sus || u.sagir {
                                golgeli_yazi(ui, if u.sagir { "🎧" } else { "🎤" }, 11.0 * o, KIRMIZI);
                            }
                            if u.yayinda {
                                golgeli_yazi(ui, "CANLI", 10.0 * o, KIRMIZI);
                            }
                        });
                    }
                });
            });
        });
    }

    /// Kişi sayısının üzerine gelince: katılımcılar (sahip en üstte 👑), seste olanlar yeşil.
    fn katilimci_listesi(&mut self, r: egui::Response, uyeler: &[ortak::Uye], benim_no: u16) {
        let benim_kanal = self.ortak.kanal.load(Ordering::Relaxed);
        let mut liste: Vec<ortak::Uye> = uyeler.to_vec();
        liste.sort_by_key(|u| (u.no != 0, u.ad.to_lowercase()));
        let afk = KANALLAR.len() as u8 - 1;
        r.on_hover_ui(|ui| {
            ui.set_min_width(220.0);
            ui.label(RichText::new(format!("Katılımcılar ({})", liste.len())).strong());
            ui.separator();
            for u in &liste {
                let kanal = if u.no == benim_no { benim_kanal } else { u.kanal };
                let seste = kanal != afk && kanal != KANAL_YOK && !u.sagir;
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                    self.avatar_ciz(ui, r.center(), 12.0, &u.ad, u.avatar, false);
                    ui.painter().circle_filled(r.right_bottom() - vec2(4.0, 4.0), 4.5, if seste { YESIL } else { Color32::from_gray(110) });
                    ui.painter().circle_stroke(r.right_bottom() - vec2(4.0, 4.0), 4.5, Stroke::new(1.5f32, panel()));
                    let ad = if u.no == 0 { format!("👑 {}", u.ad) } else { u.ad.clone() };
                    let mut t = RichText::new(ad).strong();
                    if let Some(c) = isim_rengi(u.renk) {
                        t = t.color(c);
                    }
                    ui.label(t);
                    ui.label(RichText::new(kanal_adi(kanal)).size(11.5).color(if seste { YESIL } else { soluk() }));
                });
            }
        });
    }

    /// Sohbetteki sesli mesaj kartı: oynat/durdur, süre.
    fn sesli_karti(&mut self, ui: &mut egui::Ui, deger: u32, ms: u32) {
        let veri = self.ortak.durum.lock().avatarlar.get(&deger).cloned();
        let caliyor = self.ortak.calan_sesli.load(Ordering::Relaxed) == deger;
        egui::Frame::new().fill(kart2()).corner_radius(16.0).inner_margin(egui::Margin::symmetric(10, 4)).show(ui, |ui| {
            ui.horizontal(|ui| {
                match veri {
                    Some(v) => {
                        if ui.add(egui::Button::new(RichText::new(if caliyor { "⏹" } else { "▶" }).size(15.0)).fill(vurgu()).corner_radius(12.0)).clicked() {
                            if caliyor {
                                self.ortak.calan_sesli.store(0, Ordering::Relaxed);
                            } else {
                                ses::sesli_cal(self.ortak.clone(), deger, v);
                            }
                        }
                    }
                    None => {
                        ui.add(egui::Spinner::new().size(14.0));
                    }
                }
                // Basit dalga görüntüsü
                let (r, _) = ui.allocate_exact_size(vec2(110.0, 18.0), Sense::hover());
                for i in 0..22 {
                    let h = 4.0 + ((deger.wrapping_mul(i * 2654435761u32.wrapping_add(i)) >> 27) as f32);
                    let x = r.left() + i as f32 * 5.0 + 2.0;
                    ui.painter().line_segment([egui::pos2(x, r.center().y - h / 2.0), egui::pos2(x, r.center().y + h / 2.0)], Stroke::new(2.5f32, if caliyor { YESIL } else { soluk() }));
                }
                ui.label(RichText::new(sure_kisa(ms)).size(12.5).color(soluk()));
                if caliyor {
                    ui.ctx().request_repaint_after(Duration::from_millis(200));
                }
            });
        });
    }

    /// İzlemeye başla (Some) ya da bırak (None).
    fn izle(&mut self, yayinci: Option<u16>) {
        let eski = self.ortak.izleyici.lock().take().map(|i| i.yayinci);
        if let Some(e) = eski {
            self.ortak.gonder(ortak::Komut::Izle(e, false));
            self.ortak.karistirici.lock().yerel.remove(&(e + ag::YAYIN_SES_NO));
        }
        self.izleme_doku = None;
        if let Some(y) = yayinci {
            *self.ortak.izleyici.lock() = Some(ekran::Izleyici::yeni(y));
            self.ortak.gonder(ortak::Komut::Izle(y, true));
        } else {
            self.izleme_buyuk = false;
        }
    }

    /// İzlenen yayını çizer; kapladığı yüksekliği döndürür.
    fn izleme_paneli(&mut self, ui: &mut egui::Ui, uyeler: &[ortak::Uye], ping: Option<u32>, azami_h: f32) -> f32 {
        let (yayinci, ist, goruntu) = match self.ortak.izleyici.lock().as_ref() {
            Some(i) => (i.yayinci, i.ist.clone(), i.goruntu.clone()),
            None => return 0.0,
        };
        let Some(y) = uyeler.iter().find(|u| u.no == yayinci).cloned() else {
            self.izle(None);
            return 0.0;
        };
        if !y.yayinda {
            self.izle(None);
            self.ark.durum.lock().bildirim = Some((format!("{} ekran paylaşımını bitirdi.", y.ad), Instant::now()));
            return 0.0;
        }
        ui.ctx().request_repaint_after(Duration::from_millis(15));
        if let Some(g) = goruntu.lock().as_ref() {
            if self.izleme_doku.as_ref().is_none_or(|(_, s)| *s != g.sayac) {
                let img = egui::ColorImage::from_rgba_unmultiplied([g.w, g.h], &g.rgba);
                match &mut self.izleme_doku {
                    Some((d, s)) => {
                        d.set(img, egui::TextureOptions::LINEAR);
                        *s = g.sayac;
                    }
                    None => self.izleme_doku = Some((ui.ctx().load_texture("yayin", img, egui::TextureOptions::LINEAR), g.sayac)),
                }
            }
        }
        let bas = ui.cursor().top();
        let ist = ist.lock().clone();
        egui::Frame::new().fill(Color32::BLACK).corner_radius(10.0).inner_margin(4.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let alan_w = ui.available_width();
            let alan_h = if self.izleme_buyuk { azami_h - 70.0 } else { (azami_h * 0.62).min(alan_w * 9.0 / 16.0) }.max(120.0);
            match &self.izleme_doku {
                Some((d, _)) => {
                    let [w, h] = d.size();
                    let olcek = (alan_w / w as f32).min(alan_h / h as f32);
                    ui.vertical_centered(|ui| {
                        let r = ui.add(egui::Image::new((d.id(), vec2(w as f32 * olcek, h as f32 * olcek))).sense(Sense::click()));
                        if r.double_clicked() {
                            self.izleme_buyuk = !self.izleme_buyuk;
                        }
                        let bayat = ist.son_kare.is_none_or(|t| t.elapsed() > Duration::from_secs(2));
                        if bayat {
                            ui.painter().text(r.rect.center(), Align2::CENTER_CENTER, "⏳ Görüntü bekleniyor…", FontId::proportional(18.0), Color32::WHITE);
                        }
                    });
                }
                None => {
                    ui.allocate_ui(vec2(alan_w, alan_h.min(200.0)), |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.label(RichText::new(format!("⏳ {} yayınına bağlanılıyor…", y.ad)).color(Color32::WHITE).size(16.0));
                        });
                    });
                }
            }
        });
        // İstatistik satırı
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(format!("📺 {}", y.ad)).strong());
            let (w, h) = ist.cozunurluk;
            // Gecikme tahmini: kodlama + ağ (ping'in yarısı, kurucu üzerinden iki ayak) + çözme
            let ag_ms = ping.unwrap_or(0) / 2 + y.ping.unwrap_or(0) / 2;
            let gecikme = ist.kodlama_ms as f32 + ist.cozme_ms + ag_ms as f32;
            let renk = if ist.fps < 10.0 || gecikme > 250.0 { KIRMIZI } else if ist.fps < 24.0 || gecikme > 120.0 { SARI } else { YESIL };
            ui.label(RichText::new(format!("{w}×{h} · {:.0} fps · {:.1} Mbps · ≈{:.0} ms", ist.fps, ist.kbps / 1000.0, gecikme)).color(renk).size(13.0))
                .on_hover_text(format!("Kodlama {} ms · çözme {:.1} ms · ağ ≈{ag_ms} ms · kayıp kare {}", ist.kodlama_ms, ist.cozme_ms, ist.kayip));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("✖ Kapat").clicked() {
                    self.izle(None);
                }
                if ui.small_button(if self.izleme_buyuk { "🗗 Küçült" } else { "⛶ Büyüt" }).on_hover_text("Görüntüye çift tıklamak da olur").clicked() {
                    self.izleme_buyuk = !self.izleme_buyuk;
                }
            });
        });
        if let Some((saat, son)) = ist.hatalar.back() {
            let taze = ist.son_kare.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) || ist.hatalar.len() > 0;
            if taze {
                ui.collapsing(RichText::new(format!("⚠ {saat} {son}")).size(12.0).color(SARI), |ui| {
                    for (s, h) in ist.hatalar.iter().rev() {
                        ui.label(RichText::new(format!("{s}  {h}")).size(12.0).color(soluk()));
                    }
                });
            }
        }
        ui.cursor().top() - bas
    }

    /// Yayın yapıyorsam küçük durum satırı.
    fn yayin_durumu(&mut self, ui: &mut egui::Ui) {
        let Some(y) = &self.yayin else { return };
        let i = y.ist.lock().clone();
        egui::Frame::new().fill(sec((60, 20, 24), (254, 226, 226))).corner_radius(8.0).inner_margin(6.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("🔴 Ekranını paylaşıyorsun").strong().color(KIRMIZI));
                let (w, h) = i.cozunurluk;
                ui.label(RichText::new(format!("{w}×{h} · {:.0} fps · {:.1} Mbps · kodlama {:.0} ms{}", i.fps, i.kbps / 1000.0, i.kodlama_ms, if i.ses { " · 🔊 sistem sesi" } else { "" })).size(13.0));
                if ui.small_button("⏹ Durdur").clicked() {
                    self.yayin = None;
                }
            });
            if let Some(h) = &i.hata {
                ui.label(RichText::new(format!("⚠ {h}")).size(12.5).color(SARI));
            }
        });
    }

    fn yayin_penceresi(&mut self, ctx: &egui::Context) {
        if !self.yayin_secim_acik {
            return;
        }
        let mut acik = true;
        let ekranlar = ekran::ekranlar();
        egui::Window::new("🖥 Ekran paylaş").collapsible(false).resizable(false).open(&mut acik).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_width(380.0);
            ui.horizontal(|ui| {
                ui.label("Ekran");
                let secili = ekranlar.get(self.yayin_ekran).cloned().unwrap_or_else(|| "Ana ekran".into());
                egui::ComboBox::from_id_salt("yekran").selected_text(secili).width(260.0).show_ui(ui, |ui| {
                    for (i, e) in ekranlar.iter().enumerate() {
                        ui.selectable_value(&mut self.yayin_ekran, i, e);
                    }
                });
            });
            ui.horizontal(|ui| {
                ui.label("Kalite");
                egui::ComboBox::from_id_salt("ykalite").selected_text(ekran::KALITELER[self.yayin_kalite].0).width(260.0).show_ui(ui, |ui| {
                    for (i, k) in ekran::KALITELER.iter().enumerate() {
                        ui.selectable_value(&mut self.yayin_kalite, i, format!("{} · ~{:.1} Mbps", k.0, k.3 as f32 / 1000.0));
                    }
                });
            });
            ui.checkbox(&mut self.yayin_ses, "Bilgisayarın sesini de paylaş (oyun, video)");
            let kbps = ekran::KALITELER[self.yayin_kalite].3 as f32;
            let rol = self.ortak.durum.lock().rol;
            let not = if rol == Some(Rol::Sunucu) {
                format!("Her izleyici için yükleme hızından ~{:.1} Mbps gider. 50 Mbps yüklemede bu kalitede en fazla ~{} kişi rahat izler.", kbps / 1000.0, (40_000.0 / kbps) as u32)
            } else {
                format!("Görüntü kurucu üzerinden dağıtılır: kurucunun yüklemesinden izleyici başına ~{:.1} Mbps gider.", kbps / 1000.0)
            };
            ui.label(RichText::new(not).size(12.0).color(soluk()));
            if let Some(h) = &self.yayin_hata {
                ui.label(RichText::new(format!("⚠ {h}")).color(KIRMIZI).size(12.5));
            }
            ui.add_space(4.0);
            if buyuk_dugme(ui, "▶ Paylaşmaya başla", YESIL, 200.0).clicked() {
                match ekran::Yayin::baslat(self.ortak.clone(), self.yayin_ekran, self.yayin_kalite, self.yayin_ses) {
                    Ok(y) => {
                        self.yayin = Some(y);
                        self.yayin_secim_acik = false;
                    }
                    Err(e) => self.yayin_hata = Some(format!("E4 Ekran yakalanamadı: {e}")),
                }
            }
        });
        if !acik {
            self.yayin_secim_acik = false;
        }
    }

    /// Arkadaşı arar: odada değilsem oda açarım, odadaysam bulunduğum odaya çağırırım.
    fn arkadasi_ara(&mut self, kod: &str) {
        if self.oturum.is_none() {
            self.baslat(Rol::Sunucu);
            if self.oturum.is_none() {
                return; // ad yok vb. (uyarı gösterildi)
            }
        }
        let oda = self.ortak.durum.lock().kod.clone();
        self.ark.ara(kod, &oda);
    }

    fn aramayi_ac(&mut self) {
        let Some(oda) = self.ark.aramayi_ac() else { return };
        if self.oturum.is_some() {
            self.ayril();
            self.bekleyen_katil = Some((oda, Instant::now()));
        } else {
            self.kod_giris = oda;
            self.baslat(Rol::Istemci);
        }
    }

    /// Ana ekrandaki arkadaş listesi: avatar, ara, mesaj.
    fn arkadas_karti(&mut self, ui: &mut egui::Ui) {
        let (arkadaslar, pp, okunmamis, son_duyma, istek) = {
            let d = self.ark.durum.lock();
            (d.kayit.arkadaslar.clone(), d.kayit.pp.clone(), d.kayit.okunmamis.clone(), d.kayit.son_duyma.clone(), d.istekler.len())
        };
        kart(ui, panel(), |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("👥  Arkadaşlar").size(17.0).strong());
                if istek > 0 {
                    ui.label(RichText::new(format!("➕ {istek} yeni istek")).color(sari_kutu().1).strong());
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add_sized([150.0, 28.0], egui::Button::new("➕ Arkadaş ekle").fill(kart2())).clicked() {
                        self.ark_acik = true;
                    }
                });
            });
            if arkadaslar.is_empty() {
                ui.label(RichText::new("Henüz arkadaşın yok. \"➕ Arkadaş ekle\" ile davet kodu oluştur.").size(13.0).color(soluk()));
                return;
            }
            let s = arkadas::simdi();
            egui::ScrollArea::vertical().id_salt("ana_ark").max_height(180.0).show(ui, |ui| {
                for a in &arkadaslar {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                        let deger = pp.get(&a.kod).copied().unwrap_or(0);
                        self.avatar_ciz(ui, r.center(), 16.0, &a.ad, deger, false);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(&a.ad).strong());
                            let son = son_duyma.get(&a.kod).copied().unwrap_or(0);
                            let yazi = if son == 0 { "—".to_string() } else if s.saturating_sub(son) < 600 { "● az önce aktifti".to_string() } else { format!("son haber: {}", zaman_yazi(son)) };
                            ui.label(RichText::new(yazi).size(11.5).color(soluk()));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let n = okunmamis.get(&a.kod).copied().unwrap_or(0);
                            let mesaj = if n > 0 { format!("💬 Mesaj ({n})") } else { "💬 Mesaj".to_string() };
                            if ui.add_sized([120.0, 28.0], egui::Button::new(mesaj).fill(if n > 0 { vurgu().gamma_multiply(0.7) } else { kart2() })).clicked() {
                                self.dm_acik = Some(a.kod.clone());
                                self.dm_hata = None;
                                self.ark.okundu(&a.kod);
                            }
                            let yazi = if self.oturum.is_some() { "📞 Odaya çağır" } else { "📞 Ara" };
                            if ui.add_sized([130.0, 28.0], egui::Button::new(RichText::new(yazi).color(Color32::WHITE)).fill(YESIL.gamma_multiply(0.8))).on_hover_text("Programı açıksa 3 dakika çalar. Kapalıysa açınca cevapsız arama olarak görür.").clicked() {
                                self.arkadasi_ara(&a.kod);
                            }
                        });
                    });
                }
            });
        });
        ui.add_space(4.0);
    }

    fn dm_penceresi(&mut self, ctx: &egui::Context) {
        let Some(kod) = self.dm_acik.clone() else { return };
        let (ad, mesajlar) = {
            let d = self.ark.durum.lock();
            let Some(a) = d.kayit.arkadaslar.iter().find(|a| a.kod == kod) else {
                drop(d);
                self.dm_acik = None;
                return;
            };
            (a.ad.clone(), d.kayit.mesajlar.get(&kod).cloned().unwrap_or_default())
        };
        if self.ark.durum.lock().kayit.okunmamis.contains_key(&kod) {
            self.ark.okundu(&kod);
        }
        let engel = self.ark.dm_engeli();
        let bugun = self.ark.dm_bugun();
        let mut acik = true;
        egui::Window::new(format!("💬 {ad}")).id(egui::Id::new("dm_pencere")).collapsible(false).resizable(false).open(&mut acik).default_pos(ctx.screen_rect().center() - vec2(210.0, 230.0)).show(ctx, |ui| {
            ui.set_width(420.0);
            egui::ScrollArea::vertical().id_salt("dm_liste").max_height(320.0).min_scrolled_height(320.0).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                if mesajlar.is_empty() {
                    ui.label(RichText::new("Henüz mesaj yok. Mesajlar uçtan uca şifrelenir; arkadaşın programı kapalıysa açınca (12 saat içinde) alır.").size(12.5).color(soluk()));
                }
                for m in &mesajlar {
                    let hiza = if m.ben { egui::Layout::right_to_left(egui::Align::TOP) } else { egui::Layout::left_to_right(egui::Align::TOP) };
                    ui.with_layout(hiza, |ui| {
                        egui::Frame::new().fill(if m.ben { vurgu().gamma_multiply(0.45) } else { kart2() }).corner_radius(10.0).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                            ui.set_max_width(300.0);
                            ui.vertical(|ui| {
                                ui.add(egui::Label::new(RichText::new(&m.metin)).wrap());
                                ui.label(RichText::new(zaman_yazi(m.zaman)).size(10.5).color(soluk()));
                            });
                        });
                    });
                    ui.add_space(2.0);
                }
            });
            ui.separator();
            if let Some(e) = &engel {
                ui.label(RichText::new(format!("⚠ {e}")).color(KIRMIZI).size(12.5));
            }
            if let Some(e) = &self.dm_hata {
                ui.label(RichText::new(format!("⚠ {e}")).color(KIRMIZI).size(12.5));
            }
            ui.add_enabled_ui(engel.is_none(), |ui| {
                ui.horizontal(|ui| {
                    let r = ui.add_sized([320.0, 28.0], egui::TextEdit::singleline(&mut self.dm_giris).hint_text("Mesaj yaz…").background_color(giris_zemin()));
                    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.add_sized([80.0, 28.0], egui::Button::new("Gönder")).clicked() || enter {
                        let metin = std::mem::take(&mut self.dm_giris);
                        match self.ark.mesaj_yaz(&kod, &metin) {
                            Ok(()) => self.dm_hata = None,
                            Err(e) => {
                                self.dm_hata = Some(e);
                                self.dm_giris = metin;
                            }
                        }
                        r.request_focus();
                    }
                });
            });
            ui.label(RichText::new(format!("Bugün {bugun}/{} mesaj gönderimi · peş peşe yazılanlar tek gönderimde gider", arkadas::DM_GUNLUK)).size(11.0).color(soluk()));
        });
        if !acik {
            self.dm_acik = None;
        }
    }

    /// Odadaki arkadaşların avatarını hatırla (birkaç saniyede bir).
    fn pp_esitle(&mut self) {
        if self.oturum.is_none() || self.pp_zaman.elapsed() < Duration::from_secs(4) {
            return;
        }
        self.pp_zaman = Instant::now();
        let uyeler: Vec<(String, u32, Option<Arc<Vec<u8>>>)> = {
            let d = self.ortak.durum.lock();
            d.uyeler.iter().map(|u| (u.ad.clone(), u.avatar, d.avatarlar.get(&u.avatar).cloned())).collect()
        };
        for (ad, deger, bayt) in uyeler {
            if ad == self.ayar.ad {
                continue;
            }
            if avatar::ozel_mi(deger) {
                let Some(b) = bayt else { continue }; // bayt gelince kaydederiz
                let f = pp_dosyasi(deger);
                if !f.exists() {
                    let _ = std::fs::create_dir_all(f.parent().unwrap());
                    let _ = std::fs::write(&f, b.as_slice());
                }
            }
            self.ark.pp_guncelle(&ad, deger);
        }
    }

    fn arkadas_penceresi(&mut self, ctx: &egui::Context) {
        if !self.ark_acik {
            return;
        }
        let (arkadaslar, istekler, cevapsiz, bekleyen, baglanti) = {
            let d = self.ark.durum.lock();
            (d.kayit.arkadaslar.clone(), d.istekler.clone(), d.kayit.cevapsiz.clone(), d.kayit.bekleyen.len(), d.baglanti)
        };
        let mut acik = true;
        egui::Window::new("👥 Arkadaşlar").collapsible(false).resizable(false).open(&mut acik).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_width(440.0);
            for i in &istekler {
                egui::Frame::new().fill(sari_kutu().0).corner_radius(8.0).inner_margin(8.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("➕ {} seni arkadaş olarak eklemek istiyor.", i.ad)).color(sari_kutu().1));
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(RichText::new("✔ Kabul et").color(Color32::WHITE)).fill(Color32::from_rgb(22, 101, 52))).clicked() {
                            self.ark.istek_kabul(&i.kod);
                        }
                        if ui.button("✖ Reddet").clicked() {
                            self.ark.istek_red(&i.kod);
                        }
                    });
                });
            }
            ui.label(RichText::new("Arkadaşların").strong().size(16.0));
            if arkadaslar.is_empty() {
                ui.label(RichText::new("Henüz arkadaşın yok. Aşağıdan davet kodu oluştur ya da odadayken birinin kartındaki \"➕\" ile ekle.").size(13.0).color(soluk()));
            }
            egui::ScrollArea::vertical().id_salt("ark_liste").max_height(220.0).show(ui, |ui| {
                for a in &arkadaslar {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                        let deger = self.ark.durum.lock().kayit.pp.get(&a.kod).copied().unwrap_or(0);
                        self.avatar_ciz(ui, r.center(), 13.0, &a.ad, deger, false);
                        ui.label(RichText::new(&a.ad).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("✖").on_hover_text("Arkadaşlıktan çıkar").clicked() {
                                self.ark_silinecek = Some((a.kod.clone(), a.ad.clone()));
                            }
                            let yazi = if self.oturum.is_some() { "📞 Odaya çağır" } else { "📞 Ara" };
                            if ui.add(egui::Button::new(RichText::new(yazi).color(Color32::WHITE)).fill(YESIL.gamma_multiply(0.8))).on_hover_text("Programı açıksa çalar. Kapalıysa açınca cevapsız arama olarak görür.").clicked() {
                                self.arkadasi_ara(&a.kod);
                            }
                        });
                    });
                }
            });
            if !cevapsiz.is_empty() {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("📵 Cevapsız aramalar ({})", cevapsiz.len())).strong().color(KIRMIZI));
                    if ui.small_button("Temizle").clicked() {
                        self.ark.cevapsizlari_temizle();
                    }
                });
                for c in cevapsiz.iter().rev().take(10) {
                    ui.label(RichText::new(format!("{} · {}", c.ad, zaman_yazi(c.zaman))).size(13.0));
                }
            }
            ui.separator();
            ui.label(RichText::new("➕ Arkadaş ekle").strong().size(16.0));
            ui.horizontal(|ui| {
                if ui.button("Davet kodu oluştur").on_hover_text("Kodu arkadaşına gönder; o girince sana istek düşer, sen kabul edersin. 24 saat geçerli.").clicked() {
                    self.ark_uretilen = Some(self.ark.davet_olustur());
                }
                if let Some(k) = self.ark_uretilen.clone() {
                    ui.label(RichText::new(&k).font(FontId::monospace(16.0)).strong());
                    if ui.small_button("📋").on_hover_text("Kopyala").clicked() {
                        ui.ctx().copy_text(k);
                    }
                }
            });
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.ark_kod_giris).hint_text("Arkadaşının kodu: XXXX-XXXX-XXXX-XXXX").font(FontId::monospace(14.0)).desired_width(300.0).background_color(giris_zemin()));
                if ui.button("Gönder").clicked() {
                    match self.ark.kod_gir(&self.ark_kod_giris.clone()) {
                        Ok(()) => {
                            self.ark_hata = None;
                            self.ark_kod_giris.clear();
                            self.ark.durum.lock().bildirim = Some(("İstek gönderildi; arkadaşın kabul edince listende görünür.".into(), Instant::now()));
                        }
                        Err(e) => self.ark_hata = Some(e),
                    }
                }
            });
            if let Some(e) = &self.ark_hata {
                ui.label(RichText::new(format!("⚠ {e}")).color(KIRMIZI).size(12.5));
            }
            if bekleyen > 0 {
                ui.label(RichText::new(format!("⏳ Kabul bekleyen istek: {bekleyen}")).size(12.5).color(soluk()));
            }
            ui.label(
                RichText::new(if baglanti || arkadaslar.is_empty() && istekler.is_empty() {
                    "IP adresi kaydedilmez. Arama yokken veri akışı olmaz; program yalnızca şifreli zil kutunu dinler."
                } else {
                    "Zil kutusuna bağlanılamadı; internet gelince yeniden denenecek."
                })
                .size(11.5)
                .color(soluk()),
            );
        });
        if !acik {
            self.ark_acik = false;
        }
        // Silme onayı
        if let Some((kod, ad)) = self.ark_silinecek.clone() {
            egui::Window::new("Arkadaşlıktan çıkar").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
                ui.label(format!("{ad} arkadaş listenden çıkarılsın mı? Onun listesinden de çıkarsın."));
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("Çıkar").color(Color32::WHITE)).fill(KIRMIZI)).clicked() {
                        self.ark.sil(&kod);
                        self.ark_silinecek = None;
                    }
                    if ui.button("Vazgeç").clicked() {
                        self.ark_silinecek = None;
                    }
                });
            });
        }
    }

    /// Gelen arama, aranan arkadaş ve kısa bildirimler.
    fn arama_pencereleri(&mut self, ctx: &egui::Context) {
        let (gelen, aranan, bildirim) = {
            let d = self.ark.durum.lock();
            (d.gelen.clone(), d.aranan.clone(), d.bildirim.clone())
        };
        if let Some(g) = gelen {
            egui::Window::new("📞 Gelen arama").collapsible(false).resizable(false).title_bar(false).anchor(Align2::CENTER_TOP, vec2(0.0, 80.0)).show(ctx, |ui| {
                ui.set_width(320.0);
                ui.vertical_centered(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                    let nabiz = 1.0 + 0.06 * (ui.input(|i| i.time) * 6.0).sin() as f32;
                    ui.painter().circle_stroke(r.center(), 34.0 * nabiz, Stroke::new(3.0f32, YESIL));
                    self.avatar_ciz(ui, r.center(), 30.0, &g.ad, 0, false);
                    ui.label(RichText::new(format!("{} arıyor…", g.ad)).size(18.0).strong());
                    if self.oturum.is_some() {
                        ui.label(RichText::new("Açarsan şu anki odadan çıkıp onun odasına geçersin.").size(12.0).color(soluk()));
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        if buyuk_dugme(ui, "📞 Aç", YESIL, 120.0).clicked() {
                            self.aramayi_ac();
                        }
                        if buyuk_dugme(ui, "Reddet", KIRMIZI, 120.0).clicked() {
                            self.ark.aramayi_reddet();
                        }
                    });
                });
            });
        }
        if let Some((kod, bas)) = aranan {
            let ad = self.ark.durum.lock().kayit.arkadaslar.iter().find(|a| a.kod == kod).map(|a| a.ad.clone()).unwrap_or_default();
            let geldi = self.ortak.durum.lock().uyeler.iter().any(|u| u.ad == ad);
            if geldi || bas.elapsed() > Duration::from_secs(180) {
                self.ark.durum.lock().aranan = None;
                if !geldi {
                    self.ark.durum.lock().bildirim = Some((format!("{ad} cevap vermedi."), Instant::now()));
                }
            } else {
                egui::Window::new("aranıyor").collapsible(false).resizable(false).title_bar(false).anchor(Align2::CENTER_TOP, vec2(0.0, 70.0)).show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().color(YESIL));
                        ui.label(RichText::new(format!("{ad} aranıyor…")).strong());
                        if ui.button("İptal").clicked() {
                            self.ark.aramayi_iptal();
                        }
                    });
                });
            }
        }
        if let Some((s, t)) = bildirim {
            if t.elapsed() < Duration::from_secs(5) {
                egui::Window::new("bildirim").collapsible(false).resizable(false).title_bar(false).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -80.0)).show(ctx, |ui| {
                    ui.label(RichText::new(s).strong());
                });
            } else {
                self.ark.durum.lock().bildirim = None;
            }
        }
    }

    /// Kurucu: kişiyi başka kanala taşıma menüsü.
    fn tasi_menusu(&mut self, ui: &mut egui::Ui, no: u16, ad: &str, simdiki: u8) {
        ui.label(RichText::new(format!("{ad} → taşı")).strong());
        for (i, k) in KANALLAR.iter().enumerate() {
            let i = i as u8;
            if i != simdiki && ui.button(format!("🔊 {k}")).clicked() {
                self.ortak.gonder(ortak::Komut::Tasi(no, i));
                ui.close_menu();
            }
        }
        if simdiki != KANAL_YOK && ui.button("📴 Sesten çıkar").clicked() {
            self.ortak.gonder(ortak::Komut::Tasi(no, KANAL_YOK));
            ui.close_menu();
        }
    }

    fn kanal_degistir(&mut self, kanal: u8) {
        self.ortak.kanal.store(kanal, Ordering::Relaxed);
        self.ortak.karistirici.lock().temizle();
        self.ortak.kanal_sesi();
        let (sus, sagir) = {
            let c = self.ortak.ayar.lock();
            (c.sus, c.sagir)
        };
        self.ortak.gonder(ortak::Komut::Durum { sus, sagir });
    }

    /// Avatarı çizer: özel resim/GIF (konuşurken oynar), hazır simge (konuşurken atar) ya da baş harf.
    fn avatar_ciz(&mut self, ui: &egui::Ui, merkez: egui::Pos2, yaricap: f32, ad: &str, deger: u32, konusuyor: bool) {
        let p = ui.painter().clone();
        if avatar::ozel_mi(deger) {
            if !self.avatar_dokulari.contains_key(&deger) {
                let bayt = self.ortak.durum.lock().avatarlar.get(&deger).cloned();
                if let Some(b) = bayt {
                    let v: Vec<(egui::TextureHandle, u32)> = avatar::kareler(&b)
                        .unwrap_or_default()
                        .into_iter()
                        .enumerate()
                        .map(|(i, (rgba, w, h, ms))| (ui.ctx().load_texture(format!("av-{deger}-{i}"), egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba), egui::TextureOptions::LINEAR), ms))
                        .collect();
                    self.avatar_dokulari.insert(deger, v);
                }
            }
            if let Some(v) = self.avatar_dokulari.get(&deger).filter(|v| !v.is_empty()) {
                let mut i = 0;
                if konusuyor && v.len() > 1 {
                    ui.ctx().request_repaint_after(Duration::from_millis(40));
                    let toplam: u64 = v.iter().map(|x| x.1.max(20) as u64).sum();
                    let mut t = (ui.input(|i| i.time) * 1000.0) as u64 % toplam.max(1);
                    for (j, x) in v.iter().enumerate() {
                        let d = x.1.max(20) as u64;
                        if t < d {
                            i = j;
                            break;
                        }
                        t -= d;
                    }
                }
                let r = egui::Rect::from_center_size(merkez, vec2(yaricap * 2.0, yaricap * 2.0));
                egui::Image::new(&v[i].0).corner_radius(yaricap).paint_at(ui, r);
                return;
            }
        }
        if let Some((simge, renk)) = avatar::hazir(deger) {
            let olcek = if konusuyor { 1.0 + 0.08 * (ui.input(|i| i.time) * 12.0).sin() as f32 } else { 1.0 };
            p.circle_filled(merkez, yaricap, Color32::from_rgb(renk[0], renk[1], renk[2]));
            p.text(merkez, Align2::CENTER_CENTER, simge, FontId::proportional(yaricap * 1.05 * olcek), Color32::WHITE);
            return;
        }
        p.circle_filled(merkez, yaricap, avatar_rengi(ad));
        p.text(merkez, Align2::CENTER_CENTER, bas_harf(ad), FontId::proportional(yaricap * 0.9), Color32::WHITE);
    }

    fn uye_karti(&mut self, ui: &mut egui::Ui, u: &ortak::Uye, ben: bool, konusuyor: bool, gen: f32, sunucuyum: bool) {
        egui::Frame::new().fill(if konusuyor { sec((28, 50, 38), (209, 250, 229)) } else { kart_r() }).corner_radius(14.0).inner_margin(10.0).show(ui, |ui| {
            ui.set_width(gen - 20.0);
            ui.vertical_centered(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(84.0, 84.0), Sense::hover());
                if konusuyor {
                    ui.painter().circle_stroke(r.center(), 40.0, Stroke::new(4.0f32, YESIL));
                }
                self.avatar_ciz(ui, r.center(), 35.0, &u.ad, u.avatar, konusuyor);
                let p = ui.painter();
                if u.susturuldu || u.sus || u.sagir {
                    let c = r.center() + vec2(27.0, 27.0);
                    p.circle_filled(c, 12.0, KIRMIZI);
                    let simge = if u.susturuldu { "🔇" } else if u.sagir { "🎧" } else { "🎤" };
                    p.text(c, Align2::CENTER_CENTER, simge, FontId::proportional(12.0), Color32::WHITE);
                    if !u.susturuldu {
                        p.line_segment([c + vec2(-7.0, -7.0), c + vec2(7.0, 7.0)], Stroke::new(2.0f32, Color32::WHITE));
                    }
                }
                let ad = if u.no == 0 { format!("👑 {}", kisalt(&u.ad, 15)) } else { kisalt(&u.ad, 16) };
                let mut t = RichText::new(ad).strong().size(15.0);
                if let Some(r) = isim_rengi(u.renk) {
                    t = t.color(r);
                }
                ui.label(t);
                let mut alt = Vec::new();
                if u.yayinda {
                    alt.push("🔴 CANLI".to_string());
                }
                if u.no == 0 {
                    alt.push("👑 sunucu".to_string());
                }
                if ben {
                    alt.push("sen".to_string());
                }
                if u.susturuldu {
                    alt.push("susturuldu".to_string());
                }
                if let (Some(p), false) = (u.ping, ben) {
                    alt.push(format!("{p} ms"));
                }
                ui.label(RichText::new(if alt.is_empty() { " ".into() } else { alt.join(" · ") }).size(12.0).color(soluk()));
                if !ben {
                    let mut s = self.ortak.ayar.lock().kisi_ses.get(&u.no).copied().unwrap_or(1.0);
                    ui.spacing_mut().slider_width = gen - 40.0;
                    let r = ui.add(egui::Slider::new(&mut s, 0.0..=2.0).show_value(false).trailing_fill(true)).on_hover_text(format!("{} sesi (yalnızca sende): %{:.0}", u.ad, s * 100.0));
                    if r.changed() {
                        self.ortak.ayar.lock().kisi_ses.insert(u.no, s);
                    }
                    if u.yayinda {
                        let izliyorum = self.ortak.izleyici.lock().as_ref().is_some_and(|i| i.yayinci == u.no);
                        let (yazi, renk) = if izliyorum { ("⏹ İzlemeyi bırak", kart2()) } else { ("📺 İzle", KIRMIZI) };
                        if ui.add(egui::Button::new(RichText::new(yazi).size(13.0).color(Color32::WHITE)).fill(renk).corner_radius(6.0)).clicked() {
                            self.izle(if izliyorum { None } else { Some(u.no) });
                        }
                    }
                    let zaten = self.ark.durum.lock().kayit.arkadaslar.iter().any(|a| a.ad == u.ad);
                    if !zaten && ui.add(egui::Button::new(RichText::new("➕ Arkadaş ekle").size(12.0)).fill(kart2()).corner_radius(6.0)).on_hover_text("Arkadaşlık isteği gönderir; kabul ederse birbirinizi arayabilirsiniz.").clicked() {
                        let kod = self.ark.oda_icin_davet();
                        self.ortak.gonder(ortak::Komut::ArkadasDavet { hedef: u.no, kod });
                        self.ark.durum.lock().bildirim = Some((format!("{} kişisine arkadaşlık isteği gönderildi.", u.ad), Instant::now()));
                    }
                    if sunucuyum {
                        ui.horizontal(|ui| {
                            let (yazi, ipucu) = if u.susturuldu { ("🔊 Aç", "Susturmayı kaldır: yeniden konuşabilir") } else { ("🔇 Sustur", "Kalıcı sustur: çıkıp girse de konuşamaz (sen kaldırana kadar)") };
                            if ui.add(egui::Button::new(RichText::new(yazi).size(12.0)).fill(kart2()).corner_radius(6.0)).on_hover_text(ipucu).clicked() {
                                self.ortak.gonder(ortak::Komut::Sustur(u.no, !u.susturuldu));
                            }
                            if ui.add(egui::Button::new(RichText::new("At / Yasakla").size(12.0).color(Color32::from_rgb(254, 202, 202))).fill(Color32::from_rgb(110, 34, 34)).corner_radius(6.0)).clicked() {
                                self.atilacak = Some((u.no, u.ad.clone()));
                            }
                            let (no, ad, k) = (u.no, u.ad.clone(), u.kanal);
                            ui.menu_button(RichText::new("⇄ Taşı").size(12.0), |ui| self.tasi_menusu(ui, no, &ad, k));
                        });
                    }
                } else {
                    ui.add_space(22.0);
                }
            });
        });
    }

    fn alt_cubuk(&mut self, ui: &mut egui::Ui) {
        let (sus, sagir) = {
            let c = self.ortak.ayar.lock();
            (c.sus, c.sagir)
        };
        let susturuldum = {
            let d = self.ortak.durum.lock();
            d.uyeler.iter().any(|u| u.no == d.benim_no && u.susturuldu)
        };
        ui.horizontal_centered(|ui| {
            // Gürültü engelleme: mikrofon düğmesinin hemen yanında, tek tıkla.
            let g = self.ayar.gurultu;
            if ui
                .add(egui::Button::new(RichText::new(if g { "✨" } else { "〰" }).size(17.0)).fill(if g { vurgu() } else { kart2() }).corner_radius(10.0).min_size(vec2(42.0, 42.0)))
                .on_hover_text(if g { "Gürültü engelleme AÇIK (klavye, fan sesini siler). Kapatmak için tıkla." } else { "Gürültü engelleme KAPALI. Açmak için tıkla." })
                .clicked()
            {
                self.ayar.gurultu = !g;
                self.ayar.kaydet();
            }
            if susturuldum {
                ui.add_enabled(false, egui::Button::new(RichText::new("🔇 Susturuldun").size(15.0)).fill(KIRMIZI).corner_radius(10.0).min_size(vec2(150.0, 42.0)))
                    .on_disabled_hover_text("Kurucu susturmayı kaldırana kadar sesin kimseye gitmez.");
            } else {
                let mik = egui::Button::new(RichText::new(if sus { "🎤 Mikrofon kapalı" } else { "🎤 Mikrofon açık" }).size(15.0).color(if sus { Color32::WHITE } else { yazi() }))
                    .fill(if sus { KIRMIZI } else { kart2() })
                    .corner_radius(10.0)
                    .min_size(vec2(170.0, 42.0));
                if ui.add_sized([150.0, 42.0], mik).on_hover_text("Ctrl+M").clicked() || ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::M)) {
                    self.sus_degistir(Some(!sus), None);
                }
            }
            for (ad, ipucu, gurultu) in [("〰", "Gürültü engelleme (klavye, fan, uğultu)", true), ("🔁", "Yankı engelleme (hoparlörden mikrofona dönen ses)", false)] {
                let acik = if gurultu { self.ayar.gurultu } else { self.ayar.yanki };
                let b = egui::Button::new(RichText::new(ad).size(17.0).color(if acik { Color32::WHITE } else { soluk() })).fill(if acik { vurgu() } else { kart2() }).corner_radius(10.0);
                if ui.add_sized([42.0, 42.0], b).on_hover_text(format!("{ipucu}: {}", if acik { "açık" } else { "kapalı" })).clicked() {
                    if gurultu {
                        self.ayar.gurultu = !self.ayar.gurultu;
                    } else {
                        self.ayar.yanki = !self.ayar.yanki;
                    }
                    self.ayar.kaydet();
                }
            }
            let kul = egui::Button::new(RichText::new(if sagir { "🎧 Ses kapalı" } else { "🎧 Ses açık" }).size(15.0).color(if sagir { Color32::WHITE } else { yazi() }))
                .fill(if sagir { KIRMIZI } else { kart2() })
                .corner_radius(10.0)
                .min_size(vec2(140.0, 42.0));
            if ui.add_sized([130.0, 42.0], kul).on_hover_text("Kimseyi duymazsın, mikrofonun da kapanır (Ctrl+D)").clicked() || ui.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::D)) {
                self.sus_degistir(None, Some(!sagir));
            }
            let yayinda = self.yayin.is_some();
            let ekr = egui::Button::new(RichText::new(if yayinda { "⏹ Durdur" } else { "🖥 Ekran paylaş" }).size(15.0).color(if yayinda { Color32::WHITE } else { yazi() }))
                .fill(if yayinda { KIRMIZI } else { kart2() })
                .corner_radius(10.0)
                .min_size(vec2(150.0, 42.0));
            if ui.add_sized([150.0, 42.0], ekr).on_hover_text("Ekranını odadakilere göster. Yalnızca \"İzle\" diyenlere gider.").clicked() {
                if yayinda {
                    self.yayin = None;
                } else {
                    self.yayin_secim_acik = true;
                    self.yayin_hata = None;
                }
            }
            ui.add_space(8.0);
            let mut esik = self.ayar.esik_db;
            if self.ayar.bas_konus {
                ui.label(RichText::new(format!("Konuşmak için {} tuşuna basılı tut", ayar::tus_adi(self.ayar.bas_konus_tus))).color(soluk()));
            } else if seviye_cubugu(ui, self.ortak.seviye(), &mut esik, 200.0) {
                self.ayar.esik_db = esik;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let rol = self.ortak.durum.lock().rol;
                if rol == Some(Rol::Sunucu) {
                    // Kurucu: kapatma menünün içinde ve onaylı (yanlışlıkla basılmasın).
                    ui.menu_button(RichText::new("⋯").size(20.0), |ui| {
                        ui.set_min_width(230.0);
                        if self.kapat_onay {
                            ui.label(RichText::new("Sunucu kapanınca herkes sesten düşer. Sohbet kayıtlı kalır; Sunucularım'dan açınca aynı yerden devam eder.").size(12.5));
                            if ui.add(egui::Button::new(RichText::new("⏻ Evet, sunucuyu kapat").color(Color32::WHITE)).fill(KIRMIZI)).clicked() {
                                self.kapat_onay = false;
                                ui.close_menu();
                                self.ayril();
                            }
                            if ui.button("Vazgeç").clicked() {
                                self.kapat_onay = false;
                            }
                        } else {
                            if ui.button("⚙ Bu odanın ayarları").clicked() {
                                self.oda_ayar_acik = true;
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button(RichText::new("⏻ Sunucuyu kapat…").color(KIRMIZI)).clicked() {
                                self.kapat_onay = true;
                            }
                        }
                    })
                    .response
                    .on_hover_text("Diğer seçenekler");
                } else if ui
                    .add(egui::Button::new(RichText::new("📴 Sesten çık").size(14.0)).fill(kart2()).corner_radius(10.0).min_size(vec2(120.0, 42.0)))
                    .on_hover_text("Odadan çıkarsın; yazışmalar kurucuda kalır, tekrar girince görürsün.")
                    .clicked()
                {
                    self.ayril();
                }
            });
        });
    }

    fn sohbet_paneli(&mut self, ui: &mut egui::Ui) {
        let (mesajlar, benim_no, uyari, avatarlar_no) = {
            let mut d = self.ortak.durum.lock();
            d.okunmamis = 0;
            let av: HashMap<u16, (String, u32)> = d.uyeler.iter().map(|u| (u.no, (u.ad.clone(), u.avatar))).collect();
            self.sohbet_renkleri = d.uyeler.iter().filter_map(|u| isim_rengi(u.renk).map(|r| ((u.no, u.ad.clone()), r))).collect();
            (d.sohbet.iter().cloned().collect::<Vec<_>>(), d.benim_no, d.dosya_uyari.clone(), av)
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("💬 Sohbet").size(17.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(egui::Button::new("⚙").fill(kart2()).corner_radius(6.0)).on_hover_text("Bu odanın ayarları (sohbet kaydı, kurucu ayarları)").clicked() {
                    self.oda_ayar_acik = !self.oda_ayar_acik;
                }
            });
        });
        // Pencereye sürüklenip bırakılan dosyalar: ek olarak bekler, Enter / Gönder ile gider.
        let birakilan: Vec<std::path::PathBuf> = ui.ctx().input(|i| i.raw.dropped_files.iter().filter_map(|f| f.path.clone()).collect());
        for yol in birakilan.into_iter().take(5) {
            match dosya::dosya_turu(&yol) {
                Ok(_) => self.ekler.push(yol),
                Err(e) => self.ortak.durum.lock().dosya_uyari = Some(e),
            }
        }
        if ui.ctx().input(|i| !i.raw.hovered_files.is_empty()) {
            ui.ctx().debug_painter().rect_filled(ui.max_rect(), 8.0, vurgu().gamma_multiply(0.25));
            ui.ctx().debug_painter().text(ui.max_rect().center(), Align2::CENTER_CENTER, "📎 Bırak: sohbete eklensin", FontId::proportional(20.0), Color32::WHITE);
        }
        if let Some(u) = uyari {
            egui::Frame::new().fill(uyari_renk().0).corner_radius(8.0).inner_margin(8.0).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("⚠ {u}")).size(13.0).color(uyari_renk().1));
                    if ui.small_button("✖").clicked() {
                        self.ortak.durum.lock().dosya_uyari = None;
                    }
                });
            });
        }
        ui.separator();
        let girdi_yuksekligi = 74.0;
        egui::ScrollArea::vertical().max_height(ui.available_height() - girdi_yuksekligi).stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
            if mesajlar.is_empty() {
                ui.add_space(8.0);
                ui.label(RichText::new("Henüz mesaj yok. İlk mesajı sen yaz!").color(soluk()).size(13.0));
            }
            let mut onceki: Option<u16> = None;
            let mut onceki_gun = String::new();
            for m in &mesajlar {
                if !m.tarih.is_empty() && m.tarih != onceki_gun {
                    if !onceki_gun.is_empty() || m.tarih != gecmis::tarih_saat()[..10] {
                        ui.add_space(6.0);
                        ui.vertical_centered(|ui| {
                            ui.label(RichText::new(format!("📅 {}", m.tarih)).size(11.5).strong().color(soluk()));
                        });
                        onceki = None;
                    }
                    onceki_gun = m.tarih.clone();
                }
                if m.no == ortak::SISTEM_NO && !m.ad.is_empty() {
                    // Katıldı / ayrıldı: isim kendi renginde
                    let renk = self.sohbet_renkleri.iter().find(|((_, a), _)| *a == m.ad).map(|x| *x.1).unwrap_or_else(|| avatar_rengi(&m.ad).gamma_multiply(1.3));
                    ui.add_space(3.0);
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        let girdi = m.metin == "katıldı";
                        ui.label(RichText::new(if girdi { "→" } else { "←" }).color(if girdi { YESIL } else { soluk() }));
                        ui.label(RichText::new(&m.ad).strong().color(renk));
                        ui.label(RichText::new(format!("{} · {}", if girdi { "sunucuya katıldı" } else { "ayrıldı" }, m.saat)).size(12.0).color(soluk()));
                    });
                    onceki = None;
                    continue;
                }
                if m.no == ortak::SISTEM_NO {
                    ui.add_space(4.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new(format!("— {} —", m.metin)).size(11.5).color(soluk()));
                    });
                    onceki = None;
                    continue;
                }
                if onceki != Some(m.no) {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let renk = self.sohbet_renkleri.get(&(m.no, m.ad.clone())).copied().unwrap_or_else(|| avatar_rengi(&m.ad).gamma_multiply(1.3));
                        let (r, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                        let deger = avatarlar_no.get(&m.no).filter(|(ad, _)| *ad == m.ad).map(|x| x.1).unwrap_or(0);
                        self.avatar_ciz(ui, r.center(), 11.0, &m.ad, deger, false);
                        let ad = if m.no == benim_no { format!("{} (sen)", m.ad) } else { m.ad.clone() };
                        let odada = m.no != benim_no && avatarlar_no.get(&m.no).is_some_and(|(a, _)| *a == m.ad);
                        let r = ui.add(egui::Label::new(RichText::new(ad).strong().color(renk)).sense(Sense::click()));
                        if odada {
                            let zaten = self.ark.durum.lock().kayit.arkadaslar.iter().any(|a| a.ad == m.ad);
                            r.context_menu(|ui| {
                                if zaten {
                                    ui.label("Zaten arkadaşın");
                                } else if ui.button("➕ Arkadaş ekle").clicked() {
                                    let kod = self.ark.oda_icin_davet();
                                    self.ortak.gonder(ortak::Komut::ArkadasDavet { hedef: m.no, kod });
                                    self.ark.durum.lock().bildirim = Some((format!("{} kişisine arkadaşlık isteği gönderildi.", m.ad), Instant::now()));
                                    ui.close_menu();
                                }
                            });
                            r.on_hover_text(if zaten { "Arkadaşın" } else { "Sağ tık: arkadaş olarak ekle" });
                        }
                        ui.label(RichText::new(&m.saat).size(11.0).color(soluk()));
                    });
                }
                onceki = Some(m.no);
                if let Some(fno) = m.dosya {
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        self.dosya_karti(ui, fno);
                    });
                    continue;
                }
                if let Some((deger, ms)) = m.ses {
                    ui.horizontal(|ui| {
                        ui.add_space(30.0);
                        self.sesli_karti(ui, deger, ms);
                    });
                    continue;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.add_space(30.0);
                    ui.add(egui::Label::new(RichText::new(&m.metin).size(14.5)).wrap());
                });
            }
        });
        ui.add_space(4.0);
        // Ctrl+V: panodaki resim (PrtSc) ya da kopyalanmış dosyalar ek olarak eklenir.
        // egui resim varken Ctrl+V'yi iletmediği için tuş doğrudan Windows'tan okunur (basıldığı an bir kez).
        let ctrl_v = ui.input(|i| i.focused) && tepsi::ctrl_v_basili();
        if ctrl_v && !self.ctrl_v_onceki {
            self.panodan_ekle();
        }
        self.ctrl_v_onceki = ctrl_v;
        // Bekleyen ekler: Enter / Gönder'e basınca gider.
        let mut sil_ek = None;
        if !self.ekler.is_empty() || self.bekleyen_sesli.is_some() {
            egui::Frame::new().fill(kart2()).corner_radius(8.0).inner_margin(6.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::horizontal().id_salt("ekler").show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (i, yol) in self.ekler.clone().iter().enumerate() {
                            egui::Frame::new().fill(kart_r()).corner_radius(6.0).inner_margin(4.0).show(ui, |ui| {
                                ui.set_width(96.0);
                                ui.vertical(|ui| {
                                    if !self.ind_dokular.contains_key(yol) {
                                        let d = kucuk_resim(yol).map(|img| ui.ctx().load_texture(yol.to_string_lossy(), img, egui::TextureOptions::LINEAR));
                                        self.ind_dokular.insert(yol.clone(), d);
                                    }
                                    let (r, _) = ui.allocate_exact_size(vec2(88.0, 56.0), Sense::hover());
                                    match self.ind_dokular.get(yol) {
                                        Some(Some(d)) => {
                                            let [w, h] = d.size();
                                            let o = (88.0 / w as f32).min(56.0 / h as f32);
                                            ui.painter().image(d.id(), egui::Rect::from_center_size(r.center(), vec2(w as f32 * o, h as f32 * o)), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
                                        }
                                        _ => {
                                            ui.painter().text(r.center(), Align2::CENTER_CENTER, "📄", FontId::proportional(26.0), yazi());
                                        }
                                    }
                                    ui.horizontal(|ui| {
                                        let ad = yol.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                                        ui.add(egui::Label::new(RichText::new(kisalt(&ad, 9)).size(11.0)).truncate()).on_hover_text(ad);
                                        if ui.small_button("✖").on_hover_text("Eki kaldır").clicked() {
                                            sil_ek = Some(i);
                                        }
                                    });
                                });
                            });
                        }
                        if let Some((v, deger)) = self.bekleyen_sesli.clone() {
                            egui::Frame::new().fill(kart_r()).corner_radius(6.0).inner_margin(4.0).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let caliyor = self.ortak.calan_sesli.load(Ordering::Relaxed) == deger;
                                    if ui.button(if caliyor { "⏹" } else { "▶ Dinle" }).clicked() {
                                        if caliyor {
                                            self.ortak.calan_sesli.store(0, Ordering::Relaxed);
                                        } else {
                                            ses::sesli_cal(self.ortak.clone(), deger, Arc::new(v.clone()));
                                        }
                                    }
                                    ui.label(RichText::new(format!("🎙 {}", sure_kisa(ses::sesli_sure(&v)))).size(13.0));
                                    if ui.small_button("✖").on_hover_text("Sesli mesajı sil").clicked() {
                                        self.bekleyen_sesli = None;
                                    }
                                });
                            });
                        }
                    });
                });
                ui.label(RichText::new("Enter ya da Gönder'e basınca gönderilir.").size(11.0).color(soluk()));
            });
        }
        if let Some(i) = sil_ek {
            self.ekler.remove(i);
        }
        let kayitta = self.ortak.kayit.lock().as_ref().map(|k| k.len());
        let mut gonder = false;
        ui.horizontal(|ui| {
            let etiket = match kayitta {
                Some(n) => format!("🔴 {}", sure_kisa((n / 48) as u32)),
                None => "🎙".into(),
            };
            let d = ui
                .add_sized([54.0, 28.0], egui::Button::new(RichText::new(etiket).size(13.0).color(if kayitta.is_some() { Color32::WHITE } else { yazi() })).fill(if kayitta.is_some() { KIRMIZI } else { kart2() }).corner_radius(6.0).sense(Sense::drag()))
                .on_hover_text("Sesli mesaj: basılı tutup konuş, bırakınca dinleyip gönderebilirsin (en fazla 60 sn)");
            if d.drag_started() {
                *self.ortak.kayit.lock() = Some(Vec::new());
            }
            if kayitta.is_some() {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
                if d.drag_stopped() || !ui.input(|i| i.pointer.primary_down()) {
                    let ornek = self.ortak.kayit.lock().take().unwrap_or_default();
                    if ornek.len() > 48000 / 2 {
                        let v = ses::sesli_kodla(&ornek);
                        let deger = avatar::ozet(&v);
                        self.bekleyen_sesli = Some((v, deger));
                    }
                }
            }
            if ui.add_sized([54.0, 28.0], egui::Button::new("📎").fill(kart2()).corner_radius(6.0)).on_hover_text("Dosya ekle (resim, video, arşiv). Sürükleyip bırakabilir ya da Ctrl+V ile yapıştırabilirsin.").clicked() {
                if let Some(yollar) = rfd::FileDialog::new()
                    .set_title("Eklenecek dosyalar")
                    .add_filter("Resim, video, arşiv", &["png", "jpg", "jpeg", "gif", "webp", "mp4", "webm", "mkv", "zip", "rar", "7z"])
                    .pick_files()
                {
                    self.ekler.extend(yollar.into_iter().take(5));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_sized([80.0, 28.0], egui::Button::new(RichText::new("Gönder").color(Color32::WHITE)).fill(vurgu()).corner_radius(6.0)).clicked() {
                    gonder = true;
                }
            });
        });
        let r = ui.add(
            egui::TextEdit::multiline(&mut self.sohbet_girdi)
                .hint_text("Mesaj yaz… (Enter gönderir, Shift+Enter alt satır)")
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .char_limit(500)
                .background_color(giris_zemin()),
        );
        let enter = r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
        if enter || gonder {
            // Enter'ın eklediği satır sonunu at
            while self.sohbet_girdi.ends_with('\n') {
                self.sohbet_girdi.pop();
            }
            let metin = self.sohbet_girdi.trim().to_string();
            if !metin.is_empty() {
                self.ortak.gonder(ortak::Komut::Sohbet(metin));
            }
            for yol in self.ekler.drain(..) {
                self.ortak.gonder(ortak::Komut::DosyaGonder(yol));
            }
            if let Some((v, _)) = self.bekleyen_sesli.take() {
                self.ortak.gonder(ortak::Komut::SesliMesaj(v));
            }
            self.sohbet_girdi.clear();
            r.request_focus();
        }
    }

    /// Panodan ek: kopyalanmış dosyalar ya da resim (ekran görüntüsü PNG olarak kaydedilir).
    fn panodan_ekle(&mut self) {
        let Ok(mut pano) = arboard::Clipboard::new() else { return };
        if let Ok(dosyalar) = pano.get().file_list() {
            if !dosyalar.is_empty() {
                self.ekler.extend(dosyalar.into_iter().filter(|y| dosya::dosya_turu(y).is_ok()).take(5));
                return;
            }
        }
        if let Ok(img) = pano.get_image() {
            let Some(rgba) = image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned()) else { return };
            let klasor = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("SoundCarrier").join("yapistirilan");
            let _ = std::fs::create_dir_all(&klasor);
            let ad = format!("Ekran görüntüsü {}.png", gecmis::tarih_saat().replace([':', '.'], "-"));
            let yol = dosya::bos_ad(&klasor, &ad);
            if rgba.save(&yol).is_ok() {
                self.ekler.push(yol);
            }
        }
    }

    fn resim_dokusu(&mut self, ctx: &egui::Context, fno: u32, bayt: &[u8]) -> Option<egui::TextureHandle> {
        if let Some(d) = self.dokular.get(&fno) {
            return Some(d.clone());
        }
        let r = image::load_from_memory(bayt).ok()?.thumbnail(560, 560).to_rgba8();
        let boyut = [r.width() as usize, r.height() as usize];
        let doku = ctx.load_texture(format!("dosya-{fno}"), egui::ColorImage::from_rgba_unmultiplied(boyut, &r), egui::TextureOptions::LINEAR);
        self.dokular.insert(fno, doku.clone());
        Some(doku)
    }

    fn dosya_karti(&mut self, ui: &mut egui::Ui, fno: u32) {
        use dosya::DDurum;
        let (k, resim, ilerleme, indirilen, kurucu) = {
            let d = self.ortak.durum.lock();
            (
                d.dosyalar.iter().find(|k| k.fno == fno).cloned(),
                d.resimler.get(&fno).cloned(),
                d.ilerleme.get(&fno).copied(),
                d.indirilen.get(&fno).cloned(),
                d.rol == Some(Rol::Sunucu),
            )
        };
        let Some(k) = k else {
            ui.label(RichText::new("📎 dosya bilgisi bekleniyor…").color(soluk()).size(13.0));
            return;
        };
        // Kart sohbet paneline sığsın: genişlik panele göre, en fazla 300.
        let gen = (ui.available_width() - 4.0).clamp(140.0, 300.0);
        let resim_gen = gen - 20.0;
        egui::Frame::new().fill(kart2()).corner_radius(10.0).inner_margin(10.0).show(ui, |ui| ui.vertical(|ui| {
            ui.set_width(gen - 20.0);
            ui.add(egui::Label::new(RichText::new(format!("{} {}", k.tur.simge(), k.ad)).strong()).truncate()).on_hover_text(&k.ad);
            ui.label(RichText::new(dosya::boyut_yazi(k.boyut)).size(12.0).color(soluk()));
            let resmi_goster = |s: &mut Self, ui: &mut egui::Ui| {
                if let Some(b) = &resim {
                    if let Some(doku) = s.resim_dokusu(ui.ctx(), fno, b) {
                        let o = doku.size_vec2();
                        let olcek = (resim_gen / o.x).min(280.0 / o.y).min(1.0);
                        ui.add(egui::Image::new(&doku).fit_to_exact_size(o * olcek).corner_radius(6.0));
                    }
                }
            };
            match k.durum {
                DDurum::Bekliyor => {
                    ui.label(RichText::new("⏳ Kurucu onayı bekleniyor").color(SARI).size(13.0));
                    if kurucu {
                        resmi_goster(self, ui);
                        if resim.is_none() && k.tur == dosya::Tur::Resim && k.boyut <= dosya::OTOMATIK_RESIM {
                            ui.label(RichText::new("Önizleme yükleniyor (yalnızca RAM'de)…").size(12.0).color(soluk()));
                        }
                        ui.horizontal_wrapped(|ui| {
                            if ui.add(egui::Button::new("✔ Onayla · bende saklansın").fill(Color32::from_rgb(22, 101, 52))).on_hover_text("Dosya senin bilgisayarına şifreli iner; gönderen çıksa da odada kalır.").clicked() {
                                self.ortak.gonder(ortak::Komut::DosyaKarar { fno, onay: true, sakla: true });
                            }
                            if ui.add(egui::Button::new("✔ Onayla · gönderende kalsın").fill(Color32::from_rgb(22, 101, 52))).on_hover_text("Dosya gönderende kalır; isteyen indirirken senin üzerinden akar, diskine yazılmaz.").clicked() {
                                self.ortak.gonder(ortak::Komut::DosyaKarar { fno, onay: true, sakla: false });
                            }
                            if ui.add(egui::Button::new("✖ Reddet").fill(Color32::from_rgb(127, 29, 29))).on_hover_text("Dosya kimsenin bilgisayarına inmez.").clicked() {
                                self.ortak.gonder(ortak::Komut::DosyaKarar { fno, onay: false, sakla: false });
                            }
                        });
                    }
                }
                DDurum::Reddedildi => {
                    ui.label(RichText::new("✖ Kurucu reddetti; dosya kimseye inmedi.").color(KIRMIZI).size(13.0));
                }
                DDurum::Ulasilamaz => {
                    ui.label(RichText::new("Gönderen odadan çıktı; dosya artık indirilemez.").color(soluk()).size(13.0));
                }
                DDurum::Onaylandi => {
                    resmi_goster(self, ui);
                    if k.depoda {
                        ui.label(RichText::new("🔒 Kurucuda şifreli saklanıyor").size(12.0).color(soluk()));
                    }
                    if k.tur == dosya::Tur::Arsiv {
                        ui.label(RichText::new("⚠ Arşivin içindeki programları (.exe vb.) açma.").size(12.0).color(SARI));
                    }
                    if let Some(yol) = indirilen {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("✔ İndirildi").color(YESIL).size(13.0));
                            if ui.small_button("📂 Klasörde göster").clicked() {
                                let _ = std::process::Command::new("explorer.exe").arg(format!("/select,{}", yol.display())).spawn();
                            }
                        });
                    } else if let Some((a, t)) = ilerleme {
                        ui.add(egui::ProgressBar::new(a as f32 / t.max(1) as f32).text(format!("{} / {}", dosya::boyut_yazi(a), dosya::boyut_yazi(t))));
                    } else if ui.add(egui::Button::new("⬇ İndir").fill(vurgu())).on_hover_text("İndirilenler\\SoundCarrier klasörüne kaydeder").clicked() {
                        self.ortak.gonder(ortak::Komut::DosyaIndir(fno));
                    }
                }
            }
        }));
    }

    fn profil_penceresi(&mut self, ctx: &egui::Context) {
        if !self.profil_acik {
            return;
        }
        let mut acik = true;
        egui::Window::new("Profil").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).open(&mut acik).show(ctx, |ui| {
            ui.set_width(420.0);
            if self.kirpici.is_some() {
                self.kirpma_ekrani(ui);
                return;
            }
            ui.horizontal(|ui| {
                let (r, cevap) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                let konusuyor = cevap.hovered() || self.ortak.konusuyor.load(Ordering::Relaxed);
                self.avatar_ciz(ui, r.center(), 36.0, &self.ayar.ad.clone(), self.ayar.avatar, konusuyor);
                ui.vertical(|ui| {
                    ui.label(RichText::new("Kullanıcı adı").strong());
                    let r = ui.add(egui::TextEdit::singleline(&mut self.ayar.ad).hint_text("kullaniciadi").char_limit(24).background_color(giris_zemin()).desired_width(260.0).font(FontId::proportional(16.0)));
                    if r.lost_focus() {
                        self.ayar.kaydet();
                    }
                    ui.label(RichText::new("Odadakiler seni bu adla görür. Ad değişikliği bir sonraki bağlanışta geçerli olur; resim hemen değişir.").size(12.0).color(soluk()));
                });
            });
            ui.add_space(6.0);
            ui.label(RichText::new("İsim rengi").strong());
            ui.horizontal(|ui| {
                let mut yeni = None;
                let (r, c) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                ui.painter().circle_stroke(r.center(), 10.0, Stroke::new(1.5f32, soluk()));
                ui.painter().text(r.center(), Align2::CENTER_CENTER, "✖", FontId::proportional(11.0), soluk());
                if self.ayar.isim_renk == 0 {
                    ui.painter().circle_stroke(r.center(), 12.0, Stroke::new(2.0f32, vurgu()));
                }
                if c.on_hover_text("Varsayılan").clicked() {
                    yeni = Some(0);
                }
                for rgb in ISIM_RENKLERI {
                    let deger = 0x0100_0000 | (rgb[0] as u32) << 16 | (rgb[1] as u32) << 8 | rgb[2] as u32;
                    let (r, c) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                    ui.painter().circle_filled(r.center(), 10.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                    if self.ayar.isim_renk == deger {
                        ui.painter().circle_stroke(r.center(), 12.0, Stroke::new(2.0f32, yazi()));
                    }
                    if c.clicked() {
                        yeni = Some(deger);
                    }
                }
                if let Some(d) = yeni {
                    self.ayar.isim_renk = d;
                    self.ayar.kaydet();
                    self.ortak.renk.store(d, Ordering::Relaxed);
                    { let a = self.ortak.ayar.lock().clone(); self.ortak.gonder(ortak::Komut::Durum { sus: a.sus, sagir: a.sagir }); }
                }
            });
            let onizleme = RichText::new(if self.ayar.ad.trim().is_empty() { "kullaniciadi" } else { self.ayar.ad.trim() }).strong().size(15.0);
            ui.label(match isim_rengi(self.ayar.isim_renk) { Some(c) => onizleme.color(c), None => onizleme });
            ui.label(RichText::new("Sohbette, kişi listesinde ve oyun içi kenar listesinde adın bu renkte görünür.").size(12.0).color(soluk()));
            ui.add_space(6.0);
            ui.label(RichText::new("Profil resmi").strong());
            ui.label(RichText::new("GIF seçersen yalnızca konuşurken oynar. Fareyi üstteki resmin üzerine getirip deneyebilirsin.").size(12.0).color(soluk()));
            let mut secilen: Option<u32> = None;
            egui::Grid::new("hazir_avatar").spacing(vec2(6.0, 6.0)).show(ui, |ui| {
                for (i, _) in avatar::HAZIR.iter().enumerate() {
                    let deger = i as u32 + 1;
                    let (r, cevap) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::click());
                    if self.ayar.avatar == deger {
                        ui.painter().circle_stroke(r.center(), 21.5, Stroke::new(3.0f32, vurgu()));
                    }
                    self.avatar_ciz(ui, r.center(), 18.0, "", deger, cevap.hovered());
                    if cevap.clicked() {
                        secilen = Some(deger);
                    }
                    if i % 8 == 7 {
                        ui.end_row();
                    }
                }
            });
            ui.horizontal(|ui| {
                if ui.button("🖼 Kendi resmim / GIF'im…").on_hover_text("PNG, JPG, WEBP ya da GIF. Sonra hangi kısmın görüneceğini seçersin.").clicked() {
                    if let Some(yol) = rfd::FileDialog::new().set_title("Profil resmi").add_filter("Resim ya da GIF", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file() {
                        match avatar::onizleme(&yol) {
                            Ok((img, w, h)) => {
                                let doku = ui.ctx().load_texture("kirp_onizleme", egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()), egui::TextureOptions::LINEAR);
                                self.kirpici = Some(Kirpici { yol, doku, w, h, kx: 0.5, ky: 0.5, olcek: 1.0 });
                                self.avatar_hata = None;
                            }
                            Err(e) => self.avatar_hata = Some(e),
                        }
                    }
                }
                if ui.button("Baş harfim").clicked() {
                    secilen = Some(0);
                }
            });
            if let Some(e) = &self.avatar_hata {
                ui.label(RichText::new(format!("⚠ {e}")).color(KIRMIZI).size(12.5));
            }
            if let Some(d) = secilen {
                self.avatar_ayarla(d, None);
            }
            ui.add_space(4.0);
            if ui.button("Kaydet ve kapat").clicked() {
                self.ayar.kaydet();
                self.profil_acik = false;
            }
        });
        if !acik {
            self.ayar.kaydet();
            self.profil_acik = false;
        }
    }

    /// Seçilen resmin hangi kısmının profil resmi olacağını seçme: sürükle, yakınlaştır, ortala.
    fn kirpma_ekrani(&mut self, ui: &mut egui::Ui) {
        let Some(k) = self.kirpici.as_mut() else { return };
        ui.label(RichText::new("Profil resminin görünecek kısmını seç").strong());
        ui.label(RichText::new("Çerçeveyi sürükleyerek kaydır, tekerlekle ya da kaydırıcıyla yakınlaştır.").size(12.0).color(soluk()));
        let (w, h) = (k.w as f32, k.h as f32);
        let olcu = (400.0 / w).min(300.0 / h);
        let alan = vec2(w * olcu, h * olcu);
        let mut uygula = false;
        let mut vazgec = false;
        ui.horizontal(|ui| {
            let (r, cevap) = ui.allocate_exact_size(alan, Sense::click_and_drag());
            egui::Image::new(&k.doku).paint_at(ui, r);
            let kenar = k.olcek * w.min(h);
            if cevap.dragged() {
                let d = cevap.drag_delta();
                k.kx += d.x / (w * olcu);
                k.ky += d.y / (h * olcu);
            }
            if cevap.hovered() {
                let tekerlek = ui.input(|i| i.raw_scroll_delta.y);
                if tekerlek != 0.0 {
                    k.olcek = (k.olcek * if tekerlek > 0.0 { 0.92 } else { 1.087 }).clamp(0.15, 1.0);
                }
            }
            // çerçeve resmin dışına taşmasın
            let yarim = kenar / 2.0;
            k.kx = k.kx.clamp(yarim / w, 1.0 - yarim / w);
            k.ky = k.ky.clamp(yarim / h, 1.0 - yarim / h);
            let merkez = r.min + vec2(k.kx * alan.x, k.ky * alan.y);
            let kare = egui::Rect::from_center_size(merkez, vec2(kenar * olcu, kenar * olcu));
            let p = ui.painter();
            let gol = Color32::from_black_alpha(150);
            p.rect_filled(egui::Rect::from_min_max(r.min, egui::pos2(r.max.x, kare.min.y)), 0.0, gol);
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(r.min.x, kare.max.y), r.max), 0.0, gol);
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(r.min.x, kare.min.y), egui::pos2(kare.min.x, kare.max.y)), 0.0, gol);
            p.rect_filled(egui::Rect::from_min_max(egui::pos2(kare.max.x, kare.min.y), egui::pos2(r.max.x, kare.max.y)), 0.0, gol);
            p.circle_stroke(kare.center(), kare.width() / 2.0, Stroke::new(2.0f32, Color32::WHITE));
            p.rect_stroke(kare, 0.0, Stroke::new(1.0f32, Color32::from_white_alpha(120)), egui::StrokeKind::Inside);
            // küçük önizleme
            ui.vertical(|ui| {
                let uv = egui::Rect::from_min_max(egui::pos2(k.kx - yarim / w, k.ky - yarim / h), egui::pos2(k.kx + yarim / w, k.ky + yarim / h));
                let (pr, _) = ui.allocate_exact_size(vec2(72.0, 72.0), Sense::hover());
                egui::Image::new(&k.doku).uv(uv).corner_radius(36.0).paint_at(ui, pr);
                let (pr2, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                egui::Image::new(&k.doku).uv(uv).corner_radius(16.0).paint_at(ui, pr2);
            });
        });
        ui.horizontal(|ui| {
            ui.label("Yakınlaştır");
            let mut yakin = 1.0 / k.olcek;
            if ui.add(egui::Slider::new(&mut yakin, 1.0..=6.0).show_value(false)).changed() {
                k.olcek = (1.0 / yakin).clamp(0.15, 1.0);
            }
            if ui.button("⊙ Ortala").clicked() {
                k.kx = 0.5;
                k.ky = 0.5;
                k.olcek = 1.0;
            }
        });
        ui.horizontal(|ui| {
            if ui.add_sized([120.0, 30.0], egui::Button::new(RichText::new("✔ Uygula").color(Color32::WHITE)).fill(vurgu())).clicked() {
                uygula = true;
            }
            if ui.add_sized([100.0, 30.0], egui::Button::new("Vazgeç")).clicked() {
                vazgec = true;
            }
        });
        if vazgec {
            self.kirpici = None;
        } else if uygula {
            let k = self.kirpici.take().unwrap();
            let kenar = (k.olcek * k.w.min(k.h) as f32).round().max(1.0);
            let x = (k.kx * k.w as f32 - kenar / 2.0).max(0.0) as u32;
            let y = (k.ky * k.h as f32 - kenar / 2.0).max(0.0) as u32;
            match avatar::hazirla(&k.yol, Some((x, y, kenar as u32))) {
                Ok(b) => {
                    let _ = std::fs::create_dir_all(avatar::dosya_yolu().parent().unwrap());
                    let _ = std::fs::write(avatar::dosya_yolu(), &b);
                    self.avatar_hata = None;
                    self.avatar_ayarla(avatar::ozet(&b), Some(b));
                }
                Err(e) => self.avatar_hata = Some(e),
            }
        }
    }

    fn avatar_ayarla(&mut self, deger: u32, bayt: Option<Vec<u8>>) {
        self.ayar.avatar = deger;
        self.ayar.kaydet();
        let bayt = bayt.map(Arc::new);
        if let Some(b) = &bayt {
            self.ortak.durum.lock().avatarlar.insert(deger, b.clone());
        }
        *self.ortak.avatar.lock() = (deger, bayt);
    }

    /// Sohbetin üstündeki ⚙: yalnızca bu odaya ait ayarlar.
    fn oda_ayar_penceresi(&mut self, ctx: &egui::Context) {
        if !self.oda_ayar_acik {
            return;
        }
        let rol = self.ortak.durum.lock().rol;
        let sunucu = self.ortak.sunucu.lock().clone();
        let mut acik = true;
        egui::Window::new("Bu odanın ayarları").collapsible(false).resizable(false).open(&mut acik).anchor(Align2::RIGHT_TOP, vec2(-24.0, 70.0)).show(ctx, |ui| {
            ui.set_width(340.0);
            match (&rol, sunucu) {
                (Some(Rol::Sunucu), Some(mut s)) => {
                    let mut degisti = false;
                    ui.horizontal(|ui| {
                        ui.label("🗂 Sunucu adı");
                        let r = ui.add(egui::TextEdit::singleline(&mut s.ad).char_limit(32).desired_width(200.0).background_color(giris_zemin()));
                        if r.changed() {
                            degisti = true;
                        }
                    });
                    ui.label(RichText::new("Odadakiler ve oyun içi kenar listesi bu adı görür. Boş bırakırsan \"<adın> sunucusu\" yazar.").size(11.5).color(soluk()));
                    if ui.checkbox(&mut s.kaydet, "💾 Sohbeti kaydet").on_hover_text("Mesajlar yalnızca senin bilgisayarına, bu sunucuya özel anahtarla şifreli yazılır. IP adresi yok.").changed() {
                        degisti = true;
                        *self.ortak.gecmis.lock() = if s.kaydet { Some(gecmis::Gecmis::ac_yol(s.gecmis_yolu(), Arc::new(s.gecmis_anahtari())).0) } else { None };
                    }
                    if ui.checkbox(&mut s.paylas, "Yeni katılanlar eski mesajları görsün").on_hover_text("Kapalıysa sonradan gelenler yalnızca o andan sonraki mesajları görür. Bir sonraki açılışta da geçerli.").changed() {
                        degisti = true;
                    }
                    if degisti {
                        if let Some(k) = self.sunucular.bul(&s.id) {
                            k.kaydet = s.kaydet;
                            k.paylas = s.paylas;
                            k.ad = s.ad.clone();
                        }
                        self.sunucular.kaydet();
                        *self.ortak.sunucu.lock() = Some(s.clone());
                    }
                    if self.herkesten_sil_onay {
                        ui.label(RichText::new("Tüm mesajlar senden ve odadaki herkesin ekranından silinecek. Geri alınamaz.").color(KIRMIZI).size(12.5));
                        ui.horizontal(|ui| {
                            if ui.add(egui::Button::new(RichText::new("Evet, herkesten sil").color(Color32::WHITE)).fill(KIRMIZI)).clicked() {
                                self.ortak.gonder(ortak::Komut::SohbetSil);
                                self.herkesten_sil_onay = false;
                            }
                            if ui.button("Vazgeç").clicked() {
                                self.herkesten_sil_onay = false;
                            }
                        });
                    } else if ui.button("🗑 Sohbet geçmişini herkesten sil").clicked() {
                        self.herkesten_sil_onay = true;
                    }
                }
                (Some(Rol::Sunucu), None) => {
                    ui.label(RichText::new("Bu geçici bir oda (arama için açıldı): sohbet kaydedilmez.").size(12.5).color(soluk()));
                }
                _ => {
                    ui.label(RichText::new("Sohbet geçmişi yalnızca kurucunun bilgisayarında saklanır; senin bilgisayarına bir şey yazılmaz. Kurucu silerse herkesten silinir.").size(12.5).color(soluk()));
                }
            }
            if rol == Some(Rol::Sunucu) {
                ui.separator();
                ui.label(RichText::new("Kurucu ayarları").strong());
                ui.checkbox(&mut self.ayar.dosya_izin, "Odada dosya paylaşımına izin ver");
                ui.horizontal(|ui| {
                    ui.label("En büyük dosya");
                    ui.add(egui::DragValue::new(&mut self.ayar.azami_dosya_mb).range(1..=20480).suffix(" MB"));
                });
                ui.label(RichText::new("Her dosya isteği önce sana gelir; onaylamazsan kimseye inmez.").size(12.0).color(soluk()));
            }
        });
        if !acik {
            self.ayar.kaydet();
            self.oda_ayar_acik = false;
        }
    }

    fn ip_bilgi_penceresi(&mut self, ctx: &egui::Context) {
        if !self.ip_bilgi {
            return;
        }
        let mut acik = true;
        egui::Window::new("IP adresi kimde görünür?")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .open(&mut acik)
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label("Odaya bağlanınca IP adresin kurucuyla paylaşılmak zorundadır. Kurucu sen olmasan bile bu böyledir, çünkü bağlantı doğrudan ona kurulur.");
                ui.add_space(6.0);
                ui.label("Sunucuyu sen kurarsan: bağlanan kişiler senin IP adresini görebilir, sen de onlarınkini görebilirsin.");
                ui.add_space(6.0);
                ui.label(RichText::new("Kurucu dışındaki kullanıcılar birbirinin IP adresini göremez.").strong());
                ui.add_space(6.0);
                ui.label(RichText::new("Program IP adreslerini hiçbir yerde göstermez ve kaydetmez. Ses, mesaj ve dosyalar oda koduyla şifrelenir; yoldaki kimse içeriği göremez.").size(13.0).color(soluk()));
                ui.add_space(8.0);
                if ui.button("Anladım").clicked() {
                    self.ip_bilgi = false;
                }
            });
        if !acik {
            self.ip_bilgi = false;
        }
    }

    fn atma_onayi(&mut self, ctx: &egui::Context) {
        let Some((no, ad)) = self.atilacak.clone() else { return };
        let mut kapat = false;
        egui::Window::new("At ya da yasakla").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
            ui.label(format!("{ad} için ne yapılsın?"));
            ui.label(RichText::new("At: odadan çıkar, kodla yeniden girebilir.
Yasakla: kimliği ve IP adresi bu odanın kara listesine girer, geri giremez.").size(13.0).color(soluk()));
            ui.horizontal(|ui| {
                if ui.add(egui::Button::new(RichText::new("👢 At").color(Color32::WHITE)).fill(SARI.gamma_multiply(0.6))).clicked() {
                    self.ortak.gonder(ortak::Komut::At(no));
                    kapat = true;
                }
                if ui
                    .add(egui::Button::new(RichText::new("🚫 Yasakla").color(Color32::WHITE)).fill(KIRMIZI))
                    .on_hover_text("Not: CGNAT'ta aynı IP'yi paylaşan başka biri de engellenebilir; yasaklanan kişi modemini yeniden başlatıp IP değiştirirse kimlik yasağı yine geçerlidir.")
                    .clicked()
                {
                    self.ortak.gonder(ortak::Komut::Yasakla(no));
                    kapat = true;
                }
                if ui.button("Vazgeç").clicked() {
                    kapat = true;
                }
            });
        });
        if kapat {
            self.atilacak = None;
        }
    }

    fn ayarlar_penceresi(&mut self, ctx: &egui::Context) {
        let mut acik = self.ayarlar_acik;
        let mut yeniden = false;
        egui::Window::new("Ayarlar").open(&mut acik).collapsible(false).resizable(false).default_width(500.0).anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0)).show(ctx, |ui| {
            ui.set_width(500.0);
            ui.spacing_mut().item_spacing.y = 9.0;
            // ---- Temel ayarlar (her zaman üstte) ----
            egui::Grid::new("cihaz").num_columns(2).spacing(vec2(10.0, 9.0)).show(ui, |ui| {
                for (giris, etiket) in [(true, "🎤 Mikrofon"), (false, "🎧 Kulaklık")] {
                    ui.label(etiket);
                    let (liste, vars) = if giris { (&self.cihazlar.0, &self.varsayilan.0) } else { (&self.cihazlar.1, &self.varsayilan.1) };
                    let secili = if giris { &mut self.ayar.mikrofon } else { &mut self.ayar.kulaklik };
                    let gosterim = if secili.is_empty() { format!("Varsayılan ({vars})") } else { secili.clone() };
                    egui::ComboBox::from_id_salt(etiket).width(340.0).selected_text(gosterim).show_ui(ui, |ui| {
                        if ui.selectable_label(secili.is_empty(), format!("Varsayılan ({vars})")).clicked() && !secili.is_empty() {
                            secili.clear();
                            yeniden = true;
                        }
                        for c in liste {
                            if ui.selectable_label(secili == c, c).clicked() && secili != c {
                                *secili = c.clone();
                                yeniden = true;
                            }
                        }
                    });
                    ui.end_row();
                }
                ui.label("🔈 Ses seviyesi");
                ui.add(egui::Slider::new(&mut self.ayar.cikis_ses, 0.0..=2.0).custom_formatter(|v, _| format!("%{:.0}", v * 100.0)));
                ui.end_row();
                ui.label("🎚 Hassasiyet");
                let mut esik = self.ayar.esik_db;
                if seviye_cubugu(ui, self.ortak.seviye(), &mut esik, 340.0) {
                    self.ayar.esik_db = esik;
                }
                ui.end_row();
            });
            ui.horizontal(|ui| {
                if ui.small_button("↻ Cihazları yenile").clicked() {
                    self.cihazlar = ses::cihazlar();
                    self.varsayilan = ses::varsayilanlar();
                }
                ui.add_space(10.0);
                ui.toggle_value(&mut self.ayar.sohbet_kaydet, "💾 Sohbet geçmişini kaydet")
                    .on_hover_text("Açıkken odaların sohbeti bilgisayarına oda koduyla şifreli kaydedilir (IP yok). Odaya özel kapatmak için odadayken sohbetin üstündeki ⚙.");
                let tema = if self.ayar.acik_tema { "☀ Açık tema" } else { "🌙 Koyu tema" };
                if ui.button(tema).on_hover_text("Açık / koyu tema").clicked() {
                    self.ayar.acik_tema = !self.ayar.acik_tema;
                }
            });
            ui.separator();
            // ---- Sekmeler: ayrıntılar ----
            ui.horizontal(|ui| {
                for (i, ad) in ["🎤 Ses", "🖥 Görüntü", "🎨 Arayüz", "🛡 Gizlilik"].iter().enumerate() {
                    ui.selectable_value(&mut self.ayar_sekme, i as u8, RichText::new(*ad).size(15.0));
                }
            });
            ui.add_space(2.0);
            match self.ayar_sekme {
                0 => {
                    ui.checkbox(&mut self.ayar.gurultu, "Gürültü engelleme (yapay zekâ, RNNoise)").on_hover_text("Klavye, fan, arka plan sesini siler.");
                    ui.checkbox(&mut self.ayar.yanki, "Yankı engelleme (WebRTC AEC3)").on_hover_text("Hoparlörden çıkan karşı tarafın sesi mikrofonuna geri girerse siler.");
                    ui.horizontal(|ui| {
                        ui.radio_value(&mut self.ayar.bas_konus, false, "Ses etkinliği");
                        ui.radio_value(&mut self.ayar.bas_konus, true, "Bas-konuş");
                        if self.ayar.bas_konus {
                            egui::ComboBox::from_id_salt("tus").selected_text(ayar::tus_adi(self.ayar.bas_konus_tus)).show_ui(ui, |ui| {
                                for (k, a) in ayar::TUSLAR {
                                    ui.selectable_value(&mut self.ayar.bas_konus_tus, *k, *a);
                                }
                            });
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Mikrofon kazancı (giden ses)");
                        ui.add(egui::Slider::new(&mut self.ayar.giris_kazanc, 0.1..=4.0).custom_formatter(|v, _| format!("%{:.0}", v * 100.0)));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Ses kalitesi");
                        egui::ComboBox::from_id_salt("bit").selected_text(format!("{} kbps", self.ayar.bit_hizi)).show_ui(ui, |ui| {
                            for (k, a) in [(24u32, "24 kbps · zayıf internet"), (32, "32 kbps"), (40, "40 kbps · önerilen"), (64, "64 kbps · yüksek"), (96, "96 kbps · çok yüksek")] {
                                ui.selectable_value(&mut self.ayar.bit_hizi, k, a);
                            }
                        });
                    });
                    let mut kd = self.ortak.ayar.lock().kendini_duy;
                    if ui.checkbox(&mut kd, "Kendini duy (mikrofon testi)").changed() {
                        self.ortak.ayar.lock().kendini_duy = kd;
                        self.ortak.karistirici.lock().yerel.remove(&ortak::KENDIN_NO);
                    }
                    ui.checkbox(&mut self.ayar.efektler, "Ses efektleri (katılma, ayrılma, susturma, kanal değiştirme)");
                    ui.horizontal(|ui| {
                        let mut acik = self.ayar.ses_siniri.is_some();
                        if ui.checkbox(&mut acik, "🔊 Ses sınırlayıcı").on_hover_text("Kulaklığına gelen ses bu seviyeyi asla aşmaz: biri bağırsa, mikrofonu cızırdasa ya da bir efekt yüksek gelse bile kulağın korunur.").changed() {
                            self.ayar.ses_siniri = if acik { Some(-6.0) } else { None };
                        }
                        if let Some(db) = &mut self.ayar.ses_siniri {
                            ui.add_sized([180.0, 18.0], egui::Slider::new(db, -24.0..=0.0).step_by(1.0).custom_formatter(|v, _| format!("{v:.0} dB")));
                            ui.label(RichText::new("(düşük = daha sessiz tavan)").size(11.5).color(soluk()));
                        }
                    });
                    ui.label(RichText::new("Kısayol tuşları (oyundayken de çalışır)").strong());
                    for (i, ad) in [(0u8, "🎤 Mikrofonu aç / kapat"), (1u8, "🎧 Sesi aç / kapat (sağırlaştır)")] {
                        ui.horizontal(|ui| {
                            ui.add_sized([220.0, 20.0], egui::Label::new(ad));
                            let mevcut = if i == 0 { self.ayar.sus_kisayol } else { self.ayar.sagir_kisayol };
                            let bekliyor = self.tus_atama.is_some_and(|t| t.0 == i);
                            let yazi = if bekliyor { "Bir tuşa bas…".to_string() } else { tepsi::kisayol_adi(mevcut) };
                            if ui.add_sized([150.0, 24.0], egui::Button::new(yazi).fill(if bekliyor { vurgu() } else { kart2() })).on_hover_text("Tıkla, sonra atamak istediğin tuşa (istersen Ctrl / Shift / Alt ile) bas. Esc: iptal").clicked() {
                                self.tus_atama = Some((i, false));
                            }
                            if mevcut != 0 && ui.small_button("✖").on_hover_text("Kısayolu kaldır").clicked() {
                                if i == 0 {
                                    self.ayar.sus_kisayol = 0;
                                } else {
                                    self.ayar.sagir_kisayol = 0;
                                }
                            }
                        });
                    }
                    if let Some((i, serbest)) = self.tus_atama {
                        ui.ctx().request_repaint_after(Duration::from_millis(30));
                        let tus = tepsi::basilan_tus();
                        if !serbest {
                            // Tıklamadan kalan fare/tuş bırakılsın.
                            if tus.is_none() {
                                self.tus_atama = Some((i, true));
                            }
                        } else if let Some(k) = tus {
                            if k & 0xFFFF == 0x1B {
                                self.tus_atama = None;
                            } else {
                                if i == 0 {
                                    self.ayar.sus_kisayol = k;
                                } else {
                                    self.ayar.sagir_kisayol = k;
                                }
                                self.tus_atama = None;
                                self.ayar.kaydet();
                            }
                        }
                    }
                    let st = &ortak::ISTATISTIK;
                    let (n, f, p, b) = (st.normal.load(Ordering::Relaxed), st.fec.load(Ordering::Relaxed), st.plc.load(Ordering::Relaxed), st.bos.load(Ordering::Relaxed));
                    let top = (n + f + p + b).max(1) as f64;
                    ui.label(
                        RichText::new(format!(
                            "Gelen ses: %{:.1} sağlam · %{:.1} yedekten kurtarıldı · %{:.1} tahminle dolduruldu · %{:.1} boşluk",
                            n as f64 / top * 100.0,
                            f as f64 / top * 100.0,
                            p as f64 / top * 100.0,
                            b as f64 / top * 100.0
                        ))
                        .size(12.0)
                        .color(soluk()),
                    );
                }
                1 => {
                    ui.label(RichText::new("Ekran paylaşımı").strong());
                    ui.horizontal(|ui| {
                        ui.label("Varsayılan kalite");
                        egui::ComboBox::from_id_salt("ykalite2").selected_text(ekran::KALITELER[self.yayin_kalite].0).show_ui(ui, |ui| {
                            for (i, k) in ekran::KALITELER.iter().enumerate() {
                                ui.selectable_value(&mut self.yayin_kalite, i, format!("{} · ~{:.1} Mbps", k.0, k.3 as f32 / 1000.0));
                            }
                        });
                    });
                    ui.checkbox(&mut self.yayin_ses, "Paylaşırken bilgisayar sesini de gönder");
                    ui.label(RichText::new("Hata kodları").strong());
                    for (k, a) in [
                        ("E1", "Paket kaybı: bir karenin parçaları eksik geldi. Görüntü bir an donar, yayıncıdan tam kare istenir."),
                        ("E2", "Senin bilgisayarın görüntüyü çözmeye yetişemiyor ya da çözücü hata verdi; kare atlanır."),
                        ("E3", "Yayıncının bilgisayarı seçilen kaliteye yetişemiyor; daha düşük kalite seçmeli."),
                        ("E4", "Ekran yakalanamadı (ekran kapalı, Windows izni yok ya da sürücü sorunu)."),
                        ("E5", "Yayıncıdan 3 saniyedir görüntü gelmiyor: bağlantı koptu ya da yayıncının interneti yetmiyor."),
                    ] {
                        ui.label(RichText::new(format!("{k} · {a}")).size(12.5).color(soluk()));
                    }
                }
                2 => {
                    ui.horizontal(|ui| {
                        ui.label("Tema");
                        ui.radio_value(&mut self.ayar.acik_tema, false, "🌙 Koyu");
                        ui.radio_value(&mut self.ayar.acik_tema, true, "☀ Açık");
                    });
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut self.ayar.kenar_listesi, "Oyun içi kenar listesi").on_hover_text("Odadayken sesteki kişiler ekranın kenarında küçük bir listede görünür; konuşanın etrafı yanar. Tıklamaları engellemez. Tam ekran (exclusive) oyunlarda görünmez; pencereli / kenarlıksız modda görünür.");
                        egui::ComboBox::from_id_salt("kenar").selected_text(["Sol üst", "Sağ üst", "Sol orta", "Sağ orta"][self.ayar.kenar_konum.min(3) as usize]).show_ui(ui, |ui| {
                            for (i, a) in ["Sol üst", "Sağ üst", "Sol orta", "Sağ orta"].iter().enumerate() {
                                ui.selectable_value(&mut self.ayar.kenar_konum, i as u8, *a);
                            }
                        });
                    });
                    ui.horizontal(|ui| {
                        ui.label("Kenar listesi boyutu");
                        ui.add(egui::Slider::new(&mut self.ayar.kenar_olcek, 0.6..=2.5).custom_formatter(|v, _| format!("%{:.0}", v * 100.0)));
                    });
                    ui.checkbox(&mut self.ayar.sese_katil, "Odaya girince sese otomatik katıl").on_hover_text("Kapalıysa odaya girdiğinde hiçbir ses kanalında olmazsın; istediğin kanala tıklayıp katılırsın.");
                    ui.horizontal(|ui| {
                        ui.label("Vurgu rengi");
                        for (ad, c) in RENKLER {
                            let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                            ui.painter().circle_filled(r.center(), 10.0, Color32::from_rgb(c[0], c[1], c[2]));
                            if self.ayar.vurgu == c {
                                ui.painter().circle_stroke(r.center(), 11.5, Stroke::new(2.0f32, yazi()));
                            }
                            if resp.on_hover_text(ad).clicked() {
                                self.ayar.vurgu = c;
                            }
                        }
                        ui.color_edit_button_srgb(&mut self.ayar.vurgu).on_hover_text("Kendi rengini seç");
                    });
                    let mut bas = tepsi::baslangicta();
                    if ui.checkbox(&mut bas, "Windows açılınca başlat (saatin yanında, arka planda)").changed() {
                        tepsi::baslangic_ayarla(bas);
                    }
                    ui.checkbox(&mut self.ayar.efektler, "Ses efektleri");
                    if ui.button("Kapattığım bilgi notlarını yeniden göster").clicked() {
                        self.ayar.ip_notu_kapali = false;
                        self.ayar.kanal_notu_kapali = false;
                    }
                }
                _ => {
                    ui.label(RichText::new("Bağlantı tamamen doğrudan (P2P): arada sunucu yok. IP adresin yalnızca kurucuyla paylaşılır; program IP adreslerini hiçbir yerde göstermez ve kaydetmez.").size(13.0).color(soluk()));
                    ui.label(RichText::new("Sohbet geçmişi").strong());
                    ui.label(RichText::new("Yalnızca kurucunun bilgisayarında, her sunucuya özel anahtarla şifreli. İçinde IP adresi yok.").size(12.5).color(soluk()));
                    ui.horizontal(|ui| {
                        if ui.button("📂 Klasörü aç").clicked() {
                            let _ = std::fs::create_dir_all(gecmis::klasor());
                            let _ = std::process::Command::new("explorer.exe").arg(gecmis::klasor()).spawn();
                        }
                        if ui.button("🗑 Bütün geçmişi sil").on_hover_text("Bütün odaların kayıtlı sohbetleri silinir, geri alınamaz.").clicked() {
                            let acik_g = self.ortak.gecmis.lock().take().is_some();
                            gecmis::hepsini_sil();
                            let kod = self.ortak.durum.lock().kod.clone();
                            if acik_g && !kod.is_empty() {
                                *self.ortak.gecmis.lock() = Some(gecmis::Gecmis::ac(&kod, Arc::new(sifre::Anahtar::koddan(&kod))).0);
                            }
                        }
                    });
                }
            }
            ui.separator();
            ui.label(RichText::new(format!("SoundCarrier 1.2 · Opus {} kbps · ChaCha20-Poly1305 şifreleme", self.ayar.bit_hizi)).size(12.0).color(soluk()));
        });
        if yeniden {
            self.ayar.kaydet();
            self.sesi_yeniden_baslat();
        }
        if self.ayarlar_acik && !acik {
            self.ayar.kaydet();
        }
        self.ayarlar_acik = acik;
    }
}

impl eframe::App for Uygulama {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.canli_esitle();
        if self.ayar.acik_tema != acik() || vurgu_kodu(self.ayar.vurgu) != VURGU_RGB.load(Ordering::Relaxed) {
            ACIK_TEMA.store(self.ayar.acik_tema, Ordering::Relaxed);
            VURGU_RGB.store(vurgu_kodu(self.ayar.vurgu), Ordering::Relaxed);
            tema_uygula(ctx);
        }
        let tepsi_var = true;
        if tepsi_var {
            tepsi::guncelle();
        }
        // X'e basınca kapanmaz, saatin yanına iner (sohbet sürer). Çıkış tepsi menüsünden.
        if tepsi::CIKIS_ISTENDI.load(Ordering::Relaxed) {
            self.kapaniyor = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if tepsi_var && ctx.input(|i| i.viewport().close_requested()) && !self.kapaniyor {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            tepsi::pencereyi_gizle();
        }
        // Windows açılışında (--tepsi) pencere gösterilmeden saatin yanında başlar.
        if !self.balon_gosterildi {
            self.balon_gosterildi = true;
            if std::env::args().any(|a| a == "--tepsi") {
                tepsi::pencereyi_gizle();
            }
        }
        let asama = self.ortak.durum.lock().asama.clone();
        if matches!(asama, Asama::Bosta | Asama::Hata(_)) && self.oturum.is_some() {
            self.oturum = None;
        }
        egui::TopBottomPanel::top("ust").frame(egui::Frame::new().fill(panel()).inner_margin(egui::Margin::symmetric(14, 10))).show(ctx, |ui| self.ust_cubuk(ui));
        if asama == Asama::Odada {
            egui::SidePanel::right("sohbet")
                .default_width(300.0)
                .width_range(240.0..=480.0)
                .resizable(true)
                .frame(egui::Frame::new().fill(panel()).inner_margin(egui::Margin::symmetric(12, 10)))
                .show(ctx, |ui| self.sohbet_paneli(ui));
            self.atma_onayi(ctx);
            self.oda_ayar_penceresi(ctx);
        }
        self.ip_bilgi_penceresi(ctx);
        self.arkadas_penceresi(ctx);
        self.dm_penceresi(ctx);
        self.pp_esitle();
        self.arama_pencereleri(ctx);
        self.yayin_penceresi(ctx);
        self.sunucu_pencereleri(ctx);
        self.kenar_listesi(ctx);
        self.indirilenler_penceresi(ctx);
        self.katilimi_kaydet();
        self.devam_kaydet();
        // Odada gelen arkadaşlık davetleri
        let davetler = std::mem::take(&mut self.ortak.durum.lock().oda_davetleri);
        for (kod, ad) in davetler {
            self.ark.oda_daveti(kod, ad);
            self.ark_acik = true;
        }
        if *self.ark.benim_ad.lock() != self.ayar.ad {
            *self.ark.benim_ad.lock() = self.ayar.ad.clone();
        }
        if let Some((oda, t)) = self.bekleyen_katil.clone() {
            if t.elapsed() > Duration::from_millis(1500) {
                self.bekleyen_katil = None;
                self.kod_giris = oda;
                self.baslat(Rol::Istemci);
            }
        }
        self.profil_penceresi(ctx);
        if asama == Asama::Odada {
            egui::TopBottomPanel::bottom("alt").frame(egui::Frame::new().fill(panel()).inner_margin(egui::Margin::symmetric(16, 12))).show(ctx, |ui| self.alt_cubuk(ui));
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(arka()).inner_margin(egui::Margin::symmetric(18, 12))).show(ctx, |ui| match &asama {
            Asama::Odada => self.oda_ekrani(ui),
            Asama::Baglaniyor(m) => {
                let m = m.clone();
                self.baglaniyor_ekrani(ui, &m)
            }
            _ => self.ana_ekran(ui),
        });
        if self.ayarlar_acik {
            self.ayarlar_penceresi(ctx);
        }
        ctx.request_repaint_after(Duration::from_millis(33));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        tepsi::kaldir();
        self.ayar.devam = None; // bilerek kapattı: bir dahaki açılışta odaya kendiliğinden girmesin
        self.ayar.kaydet();
        if let Some(o) = self.oturum.take() {
            o.kapat();
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

fn main() -> eframe::Result<()> {
    nat::arka_planda_olc();
    let secenek = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SoundCarrier")
            .with_inner_size([920.0, 680.0])
            .with_min_inner_size([760.0, 600.0])
            .with_icon(Arc::new(uygulama_ikonu())),
        ..Default::default()
    };
    eframe::run_native("SoundCarrier", secenek, Box::new(|cc| Ok(Box::new(Uygulama::yeni(cc)))))
}

fn pp_dosyasi(deger: u32) -> std::path::PathBuf {
    std::env::var_os("APPDATA").map(std::path::PathBuf::from).unwrap_or_else(|| ".".into()).join("SoundCarrier").join("pp").join(format!("{deger:08x}.bin"))
}

struct Kirpici {
    yol: std::path::PathBuf,
    doku: egui::TextureHandle,
    w: u32,
    h: u32,
    /// Çerçeve merkezi (0..1, resmin genişlik/yüksekliğine göre)
    kx: f32,
    ky: f32,
    /// Çerçeve kenarı / resmin kısa kenarı
    olcek: f32,
}
