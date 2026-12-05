//! Arayüz, ağ ve ses iş parçacıklarının paylaştığı durum.

use crate::ses::{Cozucu, KARE};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Instant;

pub const KENDIN_NO: u16 = 0xFFFF; // "kendini duy" testi
pub const ZIL_NO: u16 = 0xFFFE; // giriş/çıkış sesleri
/// Sohbette sistem satırı (oturum başladı/bitti); geçmiş dosyasında saklanır.
pub const SISTEM_NO: u16 = 0xFFFD;
/// Kurucu sohbeti herkesten sildi (bu numaralı mesaj gelince sohbet temizlenir).
pub const SILME_NO: u16 = 0xFFFC;
/// Odadaki ses kanalları. Ses yalnızca aynı kanaldakilere gider; yazılı sohbet ortaktır.
pub const KANALLAR: [&str; 6] = ["Genel", "Oyun 1", "Oyun 2", "Sohbet", "Müzik", "AFK"];
/// Sunucudayım ama hiçbir ses kanalında değilim (ses gitmez, gelmez).
pub const KANAL_YOK: u8 = 255;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rol {
    Sunucu,
    Istemci,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Asama {
    Bosta,
    Baglaniyor(String),
    Odada,
    Hata(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Uye {
    pub no: u16,
    pub ad: String,
    pub sus: bool,
    pub sagir: bool,
    #[serde(default)]
    pub ping: Option<u32>,
    /// Kurucu kalıcı olarak susturdu: sesi kimseye iletilmez.
    #[serde(default)]
    pub susturuldu: bool,
    /// 0: baş harf, 1..=255: hazır avatar, diğer: özel resmin özeti (bayt kurucudan istenir).
    #[serde(default)]
    pub avatar: u32,
    /// Bulunduğu ses kanalı (KANALLAR içinde sıra).
    #[serde(default)]
    pub kanal: u8,
    /// Ekran paylaşıyor.
    #[serde(default)]
    pub yayinda: bool,
    /// Seçilen isim rengi (0: varsayılan, diğer: 0x01RRGGBB).
    #[serde(default)]
    pub renk: u32,
    /// Yalnızca kurucunun kaydında: sunucunun adı.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sunucu_adi: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Mesaj {
    pub no: u16,
    pub ad: String,
    pub metin: String,
    #[serde(default)]
    pub saat: String,
    /// Dosya paylaşımı mesajıysa dosya numarası (kart olarak çizilir).
    #[serde(default)]
    pub dosya: Option<u32>,
    /// Gün (05.12.2026); eski mesajlarda gün ayracı çizilir.
    #[serde(default)]
    pub tarih: String,
    /// Sesli mesaj: (veri özeti, süre ms). Veri avatar gibi kurucudan parça parça alınır.
    #[serde(default)]
    pub ses: Option<(u32, u32)>,
}

pub struct Durum {
    pub asama: Asama,
    pub rol: Option<Rol>,
    pub kod: String,
    pub benim_no: u16,
    pub uyeler: Vec<Uye>,
    pub konusma: HashMap<u16, Instant>,
    pub ping_ms: Option<u32>,
    /// Some(true): IP gizli (aktarıcı), Some(false): doğrudan (IP görünür).
    pub ip_gizli: Option<bool>,
    pub gunluk: VecDeque<String>,
    pub ses_hatasi: Option<String>,
    pub sohbet: VecDeque<Mesaj>,
    pub okunmamis: usize,
    /// Odadaki dosya kayıtları (kurucunun yayınladığı).
    pub dosyalar: Vec<crate::dosya::DosyaKaydi>,
    /// Sohbette gösterilecek resimler (yalnızca RAM).
    pub resimler: HashMap<u32, Arc<Vec<u8>>>,
    /// Süren indirmeler: fno -> (alınan, toplam).
    pub ilerleme: HashMap<u32, (u64, u64)>,
    /// Tamamlanan indirmeler: fno -> kaydedildiği yer.
    pub indirilen: HashMap<u32, std::path::PathBuf>,
    pub dosya_uyari: Option<String>,
    /// Kurucunun kara listesi: (sıra, ad). IP adresleri arayüze hiç verilmez.
    pub yasaklar: Vec<(u32, String)>,
    /// Kurucunun kalıcı susturma listesi: (sıra, ad).
    pub susturulanlar: Vec<(u32, String)>,
    /// Özel avatar baytları (özet -> resim dosyası).
    pub avatarlar: HashMap<u32, Arc<Vec<u8>>>,
    /// Odada gelen arkadaşlık davetleri: (arkadaş kodu, gönderenin adı). Arayüz alır.
    pub oda_davetleri: Vec<(String, String)>,
}

impl Durum {
    pub fn yaz(&mut self, s: impl Into<String>) {
        let s = s.into();
        self.gunluk.push_back(format!("{}  {s}", saat()));
        while self.gunluk.len() > 200 {
            self.gunluk.pop_front();
        }
    }
    pub fn mesaj_ekle(&mut self, mut m: Mesaj) {
        if m.saat.is_empty() {
            m.saat = saat()[..5].to_string();
        }
        if m.tarih.is_empty() {
            m.tarih = crate::gecmis::tarih_saat()[..10].to_string();
        }
        if m.no == SILME_NO {
            self.sohbet.clear();
            self.okunmamis = 0;
            self.sohbet.push_back(Mesaj { no: SISTEM_NO, metin: "Kurucu sohbet geçmişini herkesten sildi.".into(), ..m });
            return;
        }
        self.sohbet.push_back(m);
        self.okunmamis += 1;
        while self.sohbet.len() > 300 {
            self.sohbet.pop_front();
        }
    }
}

/// Odanın görünen adı: kurucuysam sunucu adı, değilsem "<kurucu> odası".
pub fn oda_adi(_d: &Durum, kurucu: &str) -> String {
    if kurucu.is_empty() {
        "Oda".into()
    } else {
        format!("{kurucu} odası")
    }
}

pub fn saat() -> String {
    // Yerel saat (Türkiye, UTC+3), Windows API'siz.
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) + 3 * 3600;
    format!("{:02}:{:02}:{:02}", (s / 3600) % 24, (s / 60) % 60, s % 60)
}

/// Ağ iş parçacığına giden komutlar.
pub enum Komut {
    Ses(Vec<u8>),
    Durum { sus: bool, sagir: bool },
    Sohbet(String),
    At(u16),
    DosyaGonder(std::path::PathBuf),
    /// Kurucu: onay (sakla = kurucuda şifreli saklansın) ya da ret.
    DosyaKarar { fno: u32, onay: bool, sakla: bool },
    DosyaIndir(u32),
    /// Kurucu: kişiyi yasakla (kimliği + IP adresi kara listeye girer).
    Yasakla(u16),
    YasakKaldir(u32),
    /// Kurucu: kişiyi kalıcı sustur (true) ya da susturmayı kaldır (false).
    Sustur(u16, bool),
    /// Kurucu: kişiyi başka ses kanalına taşı (KANAL_YOK: sesten çıkar).
    Tasi(u16, u8),
    SusturKaldir(u32),
    /// Kurucu: sohbet geçmişini herkesten ve kendi kaydından sil.
    SohbetSil,
    /// Sesli mesaj gönder (ses::sesli_kodla çıktısı).
    SesliMesaj(Vec<u8>),
    /// Odadaki birine arkadaşlık daveti (arkadaş kodu) gönder.
    ArkadasDavet { hedef: u16, kod: String },
    /// Yayıncı: kodlanmış ekran karesi.
    YayinKare { anahtar: bool, veri: Vec<u8>, kodlama_ms: u8 },
    /// Yayıncı: sistem sesi (Opus).
    YayinSes(Vec<u8>),
    /// İzleyici: bu kişinin yayınını izlemeye başla/bırak.
    Izle(u16, bool),
}

/// Ses ayarları: arayüz değiştirir, ses iş parçacıkları her karede okur.
#[derive(Clone)]
pub struct CanliAyar {
    pub sus: bool,
    pub sagir: bool,
    pub gurultu: bool,
    pub yanki: bool,
    pub esik_db: f32,
    pub giris_kazanc: f32,
    pub cikis_ses: f32,
    pub kendini_duy: bool,
    pub bas_konus: bool,
    pub bas_konus_tus: i32,
    pub kisi_ses: HashMap<u16, f32>,
    pub dosya_izin: bool,
    pub azami_dosya_mb: u64,
}

/// Bir konuşanın titreme tamponu: paketler sıra numarasıyla dizilir, çalma anında çözülür.
/// Geç gelen paket yerine oturur, kayıp paket FEC (yedek veri) ya da tahminle (PLC) doldurulur.
pub struct Konusan {
    paketler: BTreeMap<u64, Vec<u8>>,
    cozucu: Cozucu,
    cikti: VecDeque<f32>,
    sonraki: u64,
    son_genis: Option<u64>,
    basladi: bool,
    bos_kare: u32,
    son_gelis: Option<Instant>,
    titreme_ms: f32,
}

impl Konusan {
    fn yeni() -> Self {
        Konusan { paketler: BTreeMap::new(), cozucu: Cozucu::yeni(), cikti: VecDeque::new(), sonraki: 0, son_genis: None, basladi: false, bos_kare: 0, son_gelis: None, titreme_ms: 10.0 }
    }

    /// 16 bitlik sıra numarasını taşmasız 64 bite çevirir.
    fn genislet(&mut self, sira: u16) -> u64 {
        let g = match self.son_genis {
            None => 1 << 32 | sira as u64,
            Some(son) => {
                let fark = sira.wrapping_sub(son as u16) as i16 as i64;
                (son as i64 + fark) as u64
            }
        };
        if self.son_genis.is_none_or(|s| g > s) {
            self.son_genis = Some(g);
        }
        g
    }

    /// Hedef gecikme (kare): ölçülen titremeye göre 2..10 kare (40..200 ms).
    fn hedef(&self) -> usize {
        (2.0 + (self.titreme_ms * 2.5 / 20.0).ceil()).clamp(2.0, 10.0) as usize
    }

    fn paket(&mut self, sira: u16, veri: Vec<u8>) {
        let simdi = Instant::now();
        if let Some(t) = self.son_gelis {
            let ara = simdi.duration_since(t).as_secs_f32() * 1000.0;
            // Konuşma arası sessizlik titreme değildir: yalnızca konuşma içindeki aralıklar ölçülür.
            if ara < 200.0 {
                let sapma = (ara - 20.0).abs();
                self.titreme_ms += (sapma - self.titreme_ms) * if sapma > self.titreme_ms { 0.1 } else { 0.01 };
            }
        }
        self.son_gelis = Some(simdi);
        let g = self.genislet(sira);
        if self.basladi && g < self.sonraki {
            ISTATISTIK.gec.fetch_add(1, Ordering::Relaxed);
            return;
        }
        self.paketler.insert(g, veri);
        // Gecikme çok birikirse (ör. bağlantı takılıp toplu geldi) eski kareleri atla.
        let azami = self.hedef() + 8;
        while self.paketler.len() > azami {
            let (k, _) = self.paketler.pop_first().unwrap();
            if self.basladi {
                self.sonraki = k + 1;
            }
            ISTATISTIK.atlanan.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Bir sonraki 20 ms'lik kareyi üretir. Konuşma bittiyse false.
    fn kare_uret(&mut self) -> bool {
        if !self.basladi {
            if self.paketler.len() < self.hedef() {
                return false;
            }
            self.basladi = true;
            self.sonraki = *self.paketler.keys().next().unwrap();
            self.bos_kare = 0;
        }
        if let Some(v) = self.paketler.remove(&self.sonraki) {
            self.cikti.extend(self.cozucu.coz(Some(&v), false));
            ISTATISTIK.normal.fetch_add(1, Ordering::Relaxed);
            self.bos_kare = 0;
        } else if self.paketler.is_empty() {
            // Tampon boş: konuşma bitti ya da paketler gecikti. 2 kare tahmin, yumuşakça sıfıra inerek
            // (yarıda kesilen sesin tahmini "brrt" diye patlamasın), sonra çözücü sıfırlanıp yeniden tamponlanır.
            self.bos_kare += 1;
            if self.bos_kare > 2 {
                self.basladi = false;
                self.cozucu = Cozucu::yeni();
                return false;
            }
            // Tahmin (PLC) burada kullanılmaz: konuşma sonunda Opus'un tahmini asıl sesten yüksek bir patlama üretiyor
            // (ölçüldü: 0,5'lik sesten sonra 0,78). Sessizlik çalınır; paket geç geldiyse kısa bir boşluk olur.
            self.cikti.extend(std::iter::repeat_n(0.0, crate::ses::KARE));
            ISTATISTIK.bos.fetch_add(1, Ordering::Relaxed);
        } else if let Some(v) = self.paketler.get(&(self.sonraki + 1)) {
            let v = v.clone();
            self.cikti.extend(self.cozucu.coz(Some(&v), true));
            ISTATISTIK.fec.fetch_add(1, Ordering::Relaxed);
        } else {
            self.cikti.extend(self.cozucu.coz(None, false));
            ISTATISTIK.plc.fetch_add(1, Ordering::Relaxed);
        }
        self.sonraki += 1;
        true
    }

    fn ornek(&mut self) -> Option<f32> {
        if self.cikti.is_empty() && !self.kare_uret() {
            return None;
        }
        self.cikti.pop_front()
    }
}

/// Testler ve göstergeler için ses sayaçları (kare cinsinden).
pub struct Istatistik {
    pub normal: AtomicU64,
    pub fec: AtomicU64,
    pub plc: AtomicU64,
    pub bos: AtomicU64,
    pub gec: AtomicU64,
    pub atlanan: AtomicU64,
}
pub static ISTATISTIK: Istatistik = Istatistik { normal: AtomicU64::new(0), fec: AtomicU64::new(0), plc: AtomicU64::new(0), bos: AtomicU64::new(0), gec: AtomicU64::new(0), atlanan: AtomicU64::new(0) };

#[derive(Default)]
pub struct Karistirici {
    pub konusanlar: HashMap<u16, Konusan>,
    /// Yerel sesler (zil, kendini duy): doğrudan örnek kuyruğu.
    pub yerel: HashMap<u16, VecDeque<f32>>,
}

impl Karistirici {
    pub fn paket(&mut self, no: u16, sira: u16, veri: Vec<u8>) {
        self.konusanlar.entry(no).or_insert_with(Konusan::yeni).paket(sira, veri);
    }

    pub fn it(&mut self, no: u16, ornek: &[f32]) {
        let k = self.yerel.entry(no).or_default();
        k.extend(ornek.iter().copied());
        if k.len() > 48000 / 2 {
            let at = k.len() - KARE * 3;
            k.drain(..at);
        }
    }

    pub fn kaldir(&mut self, no: u16) {
        self.konusanlar.remove(&no);
        self.yerel.remove(&no);
    }

    pub fn temizle(&mut self) {
        self.konusanlar.clear();
        self.yerel.retain(|n, _| *n == ZIL_NO);
    }

    pub fn bir_ornek(&mut self, ayar: &CanliAyar) -> f32 {
        let mut t = 0.0;
        for (no, k) in self.konusanlar.iter_mut() {
            if let Some(x) = k.ornek() {
                t += x * ayar.kisi_ses.get(no).copied().unwrap_or(1.0);
            }
        }
        if ayar.sagir {
            t = 0.0;
        }
        for k in self.yerel.values_mut() {
            if let Some(x) = k.pop_front() {
                t += x;
            }
        }
        (t * ayar.cikis_ses).clamp(-1.0, 1.0)
    }
}

pub struct Ortak {
    pub durum: Mutex<Durum>,
    pub ayar: Mutex<CanliAyar>,
    pub karistirici: Mutex<Karistirici>,
    /// Kulaklığa/hoparlöre çalınan ses (48 kHz mono): yankı engelleyicinin referansı.
    pub calinan: Mutex<VecDeque<f32>>,
    pub giden: Mutex<Option<Sender<Komut>>>,
    seviye: AtomicU32,
    pub konusuyor: AtomicBool,
    /// Mikrofondan 2 saniyedir tam sıfır geliyor (donanımdan kapalı).
    pub sifir_sinyal: AtomicBool,
    /// Test: gelen paketlere kayıp/titreme/kesinti uygular.
    /// Oturum başlarken okunur: IP adresini aktarıcı (Cloudflare) ile gizle.
    pub ip_gizle: AtomicBool,
    /// Sohbet geçmişi bu bilgisayara (oda koduyla şifreli) kaydedilsin mi.
    pub sohbet_kaydet: AtomicBool,
    /// Bulunduğum ses kanalı.
    pub kanal: AtomicU8,
    /// Ses efektleri (katılma, susturma, kanal) çalınsın.
    pub efektler: AtomicBool,
    /// Test: kurucu "odayı kapattım" demeden düşsün (elektrik kesilmiş gibi).
    pub sessiz_kapat: AtomicBool,
    /// Ekran paylaşıyorum.
    pub yayinda: AtomicBool,
    /// İsim rengi (0: varsayılan, diğer: 0x01RRGGBB).
    pub renk: std::sync::atomic::AtomicU32,
    /// Bir izleyici tam kare (anahtar kare) istedi.
    pub anahtar_iste: AtomicBool,
    /// Yayın sırasında çalınan sesin kopyası (sistem sesinden arkadaş seslerini çıkarmak için).
    pub calinan_yayin: Mutex<VecDeque<f32>>,
    /// İzlediğim yayın (parçaları birleştirir, çözer).
    pub izleyici: Mutex<Option<crate::ekran::Izleyici>>,
    /// Benim avatarım: (değer, özel resmin baytları).
    pub avatar: Mutex<(u32, Option<Arc<Vec<u8>>>)>,
    pub gecmis: Mutex<Option<crate::gecmis::Gecmis>>,
    /// Kurucu: şu an açık olan kalıcı sunucu (geçmiş dosyası, paylaşma ayarı).
    pub sunucu: Mutex<Option<crate::sunucular::Sunucu>>,
    /// Kurucu: dosyadan yüklenen, katılanlara gönderilecek eski mesajlar.
    pub paylasilacak: Mutex<Vec<Mesaj>>,
    /// Sesli mesaj kaydı sürüyorsa örnekler (48 kHz).
    pub kayit: Mutex<Option<Vec<f32>>>,
    /// Şu an çalan sesli mesaj (0: yok).
    pub calan_sesli: AtomicU32,
    /// Denenmiş son kurucu duyurusu (aynı eski duyuruyla tekrar tekrar gönderim yapılmasın).
    pub son_duyuru: Mutex<Option<u64>>,
    /// Yeniden bağlanırken eski duyuru bir kez denendi mi (kopan biz miydik, kurucu mu?).
    pub eski_denendi: Mutex<Option<u64>>,
    pub bozucu: Mutex<Bozucu>,
}

#[derive(Default, Clone)]
pub struct Bozucu {
    pub kayip: f64,
    pub titreme_ms: u64,
    pub kesik: bool,
}

impl Ortak {
    pub fn yeni(ayar: CanliAyar) -> Ortak {
        Ortak {
            durum: Mutex::new(Durum {
                asama: Asama::Bosta,
                rol: None,
                kod: String::new(),
                benim_no: 0,
                uyeler: Vec::new(),
                konusma: HashMap::new(),
                ping_ms: None,
                ip_gizli: None,
                gunluk: VecDeque::new(),
                ses_hatasi: None,
                sohbet: VecDeque::new(),
                okunmamis: 0,
                dosyalar: Vec::new(),
                resimler: HashMap::new(),
                ilerleme: HashMap::new(),
                indirilen: HashMap::new(),
                dosya_uyari: None,
                yasaklar: Vec::new(),
                susturulanlar: Vec::new(),
                avatarlar: HashMap::new(),
                oda_davetleri: Vec::new(),
            }),
            ayar: Mutex::new(ayar),
            karistirici: Mutex::new(Karistirici::default()),
            calinan: Mutex::new(VecDeque::new()),
            giden: Mutex::new(None),
            seviye: AtomicU32::new((-90.0f32).to_bits()),
            konusuyor: AtomicBool::new(false),
            ip_gizle: AtomicBool::new(true),
            sohbet_kaydet: AtomicBool::new(false),
            kanal: AtomicU8::new(0),
            efektler: AtomicBool::new(true),
            sessiz_kapat: AtomicBool::new(false),
            yayinda: AtomicBool::new(false),
            renk: std::sync::atomic::AtomicU32::new(0),
            anahtar_iste: AtomicBool::new(false),
            calinan_yayin: Mutex::new(VecDeque::new()),
            izleyici: Mutex::new(None),
            avatar: Mutex::new((0, None)),
            gecmis: Mutex::new(None),
            sunucu: Mutex::new(None),
            paylasilacak: Mutex::new(Vec::new()),
            kayit: Mutex::new(None),
            calan_sesli: AtomicU32::new(0),
            son_duyuru: Mutex::new(None),
            eski_denendi: Mutex::new(None),
            sifir_sinyal: AtomicBool::new(false),
            bozucu: Mutex::new(Bozucu::default()),
        }
    }
    pub fn seviye(&self) -> f32 {
        f32::from_bits(self.seviye.load(Ordering::Relaxed))
    }
    pub fn seviye_yaz(&self, db: f32) {
        self.seviye.store(db.to_bits(), Ordering::Relaxed);
    }
    /// Sohbete mesaj ekler; geçmiş açıksa şifreli dosyaya da yazar.
    pub fn mesaj_ekle(&self, m: Mesaj) {
        let mut m = m;
        if m.saat.is_empty() {
            m.saat = saat()[..5].to_string();
        }
        if m.tarih.is_empty() {
            m.tarih = crate::gecmis::tarih_saat()[..10].to_string();
        }
        if let Some(g) = self.gecmis.lock().as_mut() {
            if !g.ekle(&m) {
                return; // geçmişten yüklenmiş aynı mesaj (yeniden katılınca kurucu tekrar gönderir)
            }
        }
        self.durum.lock().mesaj_ekle(m);
    }

    pub fn gonder(&self, k: Komut) {
        if let Some(t) = self.giden.lock().as_ref() {
            let _ = t.send(k);
        }
    }

    /// Yumuşak iki notalı zil: katılınca yukarı, ayrılınca aşağı.
    pub fn zil(&self, yukari: bool) {
        let notalar: &[f32] = if yukari { &[783.99, 1174.66] } else { &[1174.66, 783.99] };
        self.tonlar(notalar, 0.11, 0.16);
    }

    /// Mikrofon açma/kapama "tık" sesi.
    pub fn tik(&self, acik: bool) {
        self.tonlar(if acik { &[880.0, 1318.5] } else { &[659.25, 440.0] }, 0.05, 0.10);
    }

    /// Yeni yazılı mesaj sesi.
    pub fn mesaj_sesi(&self) {
        self.tonlar(&[1046.5], 0.06, 0.08);
    }

    /// Ses kapatma/açma (sağırlaştırma): iki alçak nota.
    pub fn sagir_sesi(&self, kapali: bool) {
        self.tonlar(if kapali { &[523.25, 392.0, 261.63] } else { &[261.63, 392.0, 523.25] }, 0.06, 0.11);
    }

    /// Gelen arama zili (efektler kapalı olsa da çalar).
    pub fn zil_cal(&self) {
        let notalar = [880.0f32, 1108.73, 1318.51, 1108.73, 880.0, 1108.73, 1318.51, 1108.73];
        let n = (48000.0 * 0.09) as usize;
        let mut v = vec![0f32; n * notalar.len() + n * 3];
        for (k, f) in notalar.iter().enumerate() {
            for i in 0..n * 3 {
                let t = i as f32 / 48000.0;
                let zarf = (i as f32 / 240.0).min(1.0) * (-t * 14.0).exp();
                let w = t * f * std::f32::consts::TAU;
                if let Some(o) = v.get_mut(k * n + i) {
                    *o += (w.sin() + 0.3 * (2.0 * w).sin()) * zarf * 0.16;
                }
            }
        }
        self.karistirici.lock().it(ZIL_NO, &v);
    }

    /// Kanal değiştirme sesi.
    pub fn kanal_sesi(&self) {
        self.tonlar(&[659.25, 987.77], 0.07, 0.12);
    }

    fn tonlar(&self, notalar: &[f32], sure: f32, guc: f32) {
        if !self.efektler.load(Ordering::Relaxed) {
            return;
        }
        let n = (48000.0 * sure) as usize;
        let mut v = vec![0f32; n * notalar.len() + n * 3];
        for (k, f) in notalar.iter().enumerate() {
            let bas = k * n;
            for i in 0..n * 4 {
                let t = i as f32 / 48000.0;
                let atak = (i as f32 / 240.0).min(1.0);
                let zarf = atak * (-t * 18.0).exp();
                let w = t * f * std::f32::consts::TAU;
                let s = w.sin() + 0.25 * (2.0 * w).sin() + 0.08 * (3.0 * w).sin();
                if let Some(o) = v.get_mut(bas + i) {
                    *o += s * zarf * guc;
                }
            }
        }
        self.karistirici.lock().it(ZIL_NO, &v);
    }

    /// Mikrofonu / sesi kapatıp açar ve sunucuya bildirir. Ses kapatılınca mikrofon da kapanır.
    pub fn sus_ayarla(&self, sus: Option<bool>, sagir: Option<bool>) {
        let (s, g, onceki, onceki_sagir) = {
            let mut c = self.ayar.lock();
            let onceki = c.sus;
            let onceki_sagir = c.sagir;
            if let Some(g) = sagir {
                c.sagir = g;
                c.sus = g;
            }
            if let Some(s) = sus {
                c.sus = s;
                if !s {
                    c.sagir = false;
                }
            }
            (c.sus, c.sagir, onceki, onceki_sagir)
        };
        if onceki_sagir != g {
            self.sagir_sesi(g);
        } else if onceki != s {
            self.tik(!s);
        }
        self.gonder(Komut::Durum { sus: s, sagir: g });
    }
}

#[cfg(test)]
mod patlama_olcum {
    use super::*;
    use crate::ses::{Kodlayici, KARE};

    /// Konuşma–sessizlik–konuşma: alıcıdan çıkan seste en büyük ani sıçrama ve sessizlikteki artık ses.
    fn olc(yumusak: bool) -> (f32, f32) {
        let mut k = Kodlayici::yeni();
        let mut alici = Konusan::yeni();
        let mut sira: u16 = 0;
        let mut cikti: Vec<f32> = Vec::new();
        let mut faz = 0.37f32;
        for parca in 0..3 {
            // 300 ms konuşma (dalganın ortasından başlar, ortasında biter)
            let n = 15;
            for f in 0..n {
                let mut kare: Vec<f32> = (0..KARE).map(|_| { faz += 220.0 / 48000.0 * std::f32::consts::TAU; faz.sin() * 0.5 }).collect();
                if yumusak && f == 0 {
                    for (i, x) in kare.iter_mut().take(240).enumerate() { *x *= i as f32 / 240.0; }
                }
                if yumusak && f == n - 1 {
                    let m = kare.len() as f32;
                    for (i, x) in kare.iter_mut().enumerate() { *x *= 1.0 - i as f32 / m; }
                }
                let p = k.kodla(&kare).unwrap();
                alici.paket(sira, p);
                sira = sira.wrapping_add(1);
                for _ in 0..KARE { if let Some(x) = alici.ornek() { cikti.push(x) } }
            }
            if yumusak {
                let p = k.kodla(&vec![0.0; KARE]).unwrap();
                alici.paket(sira, p);
                sira = sira.wrapping_add(1);
            }
            // 400 ms sessizlik: paket yok, alıcı çalmaya devam eder
            for _ in 0..20 * KARE { cikti.push(alici.ornek().unwrap_or(0.0)); }
            let _ = parca;
        }
        let (yer, sicrama) = cikti.windows(2).map(|w| (w[1] - w[0]).abs()).enumerate().fold((0, 0.0f32), |a, (i, x)| if x > a.1 { (i, x) } else { a });
        println!("  en büyük sıçrama {:.0} ms'de: {:?}", yer as f32 / 48.0, &cikti[yer.saturating_sub(3)..yer + 4].iter().map(|x| (x * 1000.0).round() / 1000.0).collect::<Vec<_>>());
        // sessizliğin son 300 ms'sindeki en yüksek artık ses
        let artik = cikti.iter().rev().take(9600).map(|x| x.abs()).fold(0.0, f32::max);
        (sicrama, artik)
    }

    #[test]
    fn patlama_olc() {
        let (s0, a0) = olc(false);
        let (s1, a1) = olc(true);
        println!("yumuşatmasız: en büyük sıçrama {s0:.3}, sessizlikte artık {a0:.3}");
        println!("yumuşatmalı : en büyük sıçrama {s1:.3}, sessizlikte artık {a1:.3}");
        assert!(a1 < 0.01, "sessizlikte ses kalıyor");
    }
}
