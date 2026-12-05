//! Ağ: tek UDP soketi, yıldız düzeni (herkes sunucuya bağlanır, sunucu sesi ve mesajları dağıtır).
//!
//! Bağlanma sırası:
//! 1. Herkes STUN ile dış adresini öğrenir; aday listesi = dış adres + yerel adresler (Radmin dahil).
//! 2. Katılan, şifreli "katil" davetini panoya (ntfy) yazar; sunucu "ev" cevabıyla kendi adaylarını yazar.
//! 3. İki taraf aynı anda birbirinin adaylarına paket atar; modemlerdeki kapılar açılır (UDP delik açma).
//! 4. Bundan sonra her şey doğrudan ve şifreli gider.
//! Bağlantı koparsa katılan taraf aynı kimlikle 1-4'ü tekrarlar (kendiliğinden yeniden bağlanma).
//!
//! Paket: [0x5C] [nonce 12] [şifreli: tür(1) + içerik] [etiket 16]

use crate::ortak::{Asama, Komut, Mesaj, Ortak, Rol, Uye, KANALLAR, KANAL_YOK};
use crate::sifre::Anahtar;
use crate::sinyal::{self, Davet};
use crate::stun;
use crate::dosya::{self, DDurum, DosyaKaydi, Hedef, Indirme, Kaynak, Teklif, Tur};
use rand::Rng;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SIHIR: u8 = 0x5C;
const MERHABA: u8 = 1;
const HOSGELDIN: u8 = 2;
const UYELER: u8 = 3;
const SES: u8 = 4;
const NABIZ: u8 = 5;
const NABIZ_CEVAP: u8 = 6;
const DURUM: u8 = 7;
const AYRILDI: u8 = 8;
const KAPANDI: u8 = 9;
const DELIK: u8 = 10;
const DOLU: u8 = 11;
const SOHBET: u8 = 12; // katılan -> sunucu: [no 2][id 4][metin]
const SOHBET_YAYIN: u8 = 13; // sunucu -> katılan: [mid 4][json Mesaj]
const SOHBET_ONAY: u8 = 14; // [id 4]
const ATILDI: u8 = 15;
const DOSYA: u8 = 16; // alt türler dosya.rs'de
/// Avatar parçası. Katılan -> kurucu: [no 2][id 4][parça]; kurucu -> katılan: [id 4][parça]
/// parça = [değer 4][p 2][toplam 2][veri] (güvenilir: SOHBET_ONAY ile onaylanır)
const AVATAR: u8 = 17;
/// Katılan -> kurucu: [no 2][değer 4] "bu avatarı gönder"
const AVATAR_ISTE: u8 = 18;
/// Arkadaşlık daveti. Katılan -> kurucu: [no 2][hedef 2][kod]; kurucu -> hedef: [json {kod, ad}]
const ARKADAS: u8 = 19;
/// Ekran karesi parçası: [yayıncı no 2][ekran::parcala çıktısı]
const YAYIN: u8 = 20;
/// Yayın sistem sesi: [yayıncı no 2][sıra 2][opus]
const YAYIN_SES: u8 = 21;
/// İzleyici -> kurucu: [no 2][yayıncı 2][açık 1]
const IZLE: u8 = 22;
/// Tam kare isteği. İzleyici -> kurucu: [no 2][yayıncı 2]; kurucu -> yayıncı: []
const ANAHTAR: u8 = 23;
/// Kurucu -> katılan: seni şu ses kanalına taşıdım [kanal 1].
const TASI: u8 = 24;
/// Yayın sesinin karıştırıcıdaki numarası: yayıncı no + bu.
pub const YAYIN_SES_NO: u16 = 0x2000;

/// Görüntü paketlerini belirli bir hızda gönderir (modem tamponu taşıp paket kaybolmasın).
struct Pacer {
    kuyruk: VecDeque<(SocketAddr, u8, Vec<u8>)>,
    butce: f64,
    son: Instant,
    hiz: f64,
}

impl Pacer {
    fn yeni(bayt_sn: f64) -> Pacer {
        Pacer { kuyruk: VecDeque::new(), butce: 0.0, son: Instant::now(), hiz: bayt_sn }
    }
    fn ekle(&mut self, hedef: SocketAddr, tur: u8, veri: Vec<u8>) {
        self.kuyruk.push_back((hedef, tur, veri));
        // Çok birikirse (internet yetmiyor) en eskileri at; izleyici tam kare ister.
        while self.kuyruk.len() > 3000 {
            self.kuyruk.pop_front();
        }
    }
    fn bosalt(&mut self, ag: &Ag) {
        let simdi = Instant::now();
        self.butce = (self.butce + simdi.duration_since(self.son).as_secs_f64() * self.hiz).min(self.hiz * 0.03);
        self.son = simdi;
        while self.butce > 0.0 {
            let Some((h, t, v)) = self.kuyruk.pop_front() else {
                self.butce = 0.0;
                break;
            };
            self.butce -= v.len() as f64 + 40.0;
            ag.yolla(h, t, &v);
        }
    }
}
pub const SURUM: u32 = 4;
const AZAMI_METIN: usize = 500;

enum Olay {
    Delik(Vec<SocketAddr>),
    SunucuAdaylari(Vec<SocketAddr>),
    Hata(String),
}

enum Hata {
    /// Bağlantı koptu / kurulamadı: yeniden denenebilir.
    Koptu(String),
    /// Oda kapandı, dolu, atıldın: yeniden deneme.
    Kalici(String),
}

pub struct Oturum {
    dur: Arc<AtomicBool>,
}

impl Oturum {
    pub fn kapat(&self) {
        self.dur.store(true, Ordering::Relaxed);
    }
}

impl Drop for Oturum {
    fn drop(&mut self) {
        self.kapat();
    }
}

pub fn baslat(ortak: Arc<Ortak>, rol: Rol, kod: String, ad: String, azami_kisi: usize) -> Oturum {
    let dur = Arc::new(AtomicBool::new(false));
    let (tx, rx) = channel();
    *ortak.giden.lock() = Some(tx);
    {
        let mut d = ortak.durum.lock();
        d.asama = Asama::Baglaniyor(if rol == Rol::Sunucu { "Sunucu kuruluyor…".into() } else { "Oda aranıyor…".into() });
        d.rol = Some(rol);
        d.kod = kod.clone();
        d.uyeler.clear();
        d.konusma.clear();
        d.ping_ms = None;
        d.ip_gizli = None;
        d.sohbet.clear();
        d.okunmamis = 0;
        d.dosyalar.clear();
        d.resimler.clear();
        d.ilerleme.clear();
        d.indirilen.clear();
        d.dosya_uyari = None;
    }
    let d2 = dur.clone();
    std::thread::spawn(move || {
        // Sohbet geçmişi yalnızca kurucuda, kalıcı sunucunun dosyasında tutulur.
        let sunucu = if rol == Rol::Sunucu { ortak.sunucu.lock().clone().filter(|s| s.kaydet) } else { None };
        ortak.paylasilacak.lock().clear();
        if let Some(s) = sunucu {
            let (g, eski) = crate::gecmis::Gecmis::ac_yol(s.gecmis_yolu(), Arc::new(s.gecmis_anahtari()));
            {
                let mut d = ortak.durum.lock();
                for m in eski.iter().cloned() {
                    d.mesaj_ekle(m);
                }
                d.okunmamis = 0;
            }
            // Geçmişteki sesli mesajların verisini yükle.
            {
                let mut d = ortak.durum.lock();
                for (deger, _) in eski.iter().filter_map(|m| m.ses) {
                    if let Some(v) = s.ses_oku(deger) {
                        d.avatarlar.insert(deger, Arc::new(v));
                    }
                }
            }
            if s.paylas {
                *ortak.paylasilacak.lock() = eski;
            }
            *ortak.gecmis.lock() = Some(g);
            ortak.mesaj_ekle(crate::gecmis::sistem_mesaji(format!("Oturum başladı · {}", crate::gecmis::tarih_saat())));
        } else {
            *ortak.gecmis.lock() = None;
        }
        let sonuc = calis(&ortak, rol, &kod, &ad, azami_kisi, &d2, rx);
        let sure = ortak.gecmis.lock().as_ref().map(|g| g.bas.elapsed().as_secs());
        if let Some(sn) = sure {
            ortak.mesaj_ekle(crate::gecmis::sistem_mesaji(format!("Oturum bitti · süre {}", crate::gecmis::sure_yazi(sn))));
        }
        *ortak.gecmis.lock() = None;
        *ortak.giden.lock() = None;
        ortak.karistirici.lock().temizle();
        let mut d = ortak.durum.lock();
        d.uyeler.clear();
        d.konusma.clear();
        match sonuc {
            Ok(()) => {
                if !matches!(d.asama, Asama::Hata(_)) {
                    d.asama = Asama::Bosta;
                }
            }
            Err(e) => {
                d.yaz(format!("Hata: {e}"));
                d.asama = Asama::Hata(e);
            }
        }
        d2.store(true, Ordering::Relaxed);
    });
    Oturum { dur }
}

struct Ag {
    sok: UdpSocket,
    /// Soket IPv6 + IPv4 birlikte (çift yığın): IPv4 hedefler "::ffff:a.b.c.d" biçimine çevrilir.
    cift: bool,
    anahtar: Arc<Anahtar>,
    ortak: Arc<Ortak>,
    /// Bozucu titreme uyguladığında bekletilen paketler (çıkış zamanına göre).
    bekleyen: BinaryHeap<Reverse<(Instant, u64, SocketAddr, Vec<u8>)>>,
    sayac: u64,
}

impl Ag {
    fn yolla(&self, hedef: SocketAddr, tur: u8, icerik: &[u8]) {
        let mut d = Vec::with_capacity(icerik.len() + 1);
        d.push(tur);
        d.extend_from_slice(icerik);
        let mut p = vec![SIHIR];
        p.extend(self.anahtar.kilitle(&d));
        self.ham(&p, hedef);
    }

    fn ham(&self, p: &[u8], hedef: SocketAddr) {
        let hedef = match hedef {
            SocketAddr::V4(a) if self.cift => SocketAddr::new(IpAddr::V6(a.ip().to_ipv6_mapped()), a.port()),
            SocketAddr::V6(_) if !self.cift => return,
            h => h,
        };
        let _ = self.sok.send_to(p, hedef);
    }

    fn ham_al(&self, buf: &mut [u8]) -> Option<(usize, SocketAddr)> {
        let (n, k) = self.sok.recv_from(buf).ok()?;
        Some((n, duz_adres(k)))
    }

    fn ac(&self, p: &[u8]) -> Option<(u8, Vec<u8>)> {
        if p.first() != Some(&SIHIR) {
            return None;
        }
        let mut d = self.anahtar.ac(&p[1..])?;
        if d.is_empty() {
            return None;
        }
        let tur = d.remove(0);
        Some((tur, d))
    }

    /// Bir paket alır (en fazla birkaç ms bekler). Testlerde bozucu kayıp/titreme/kesinti uygular.
    fn al(&mut self, buf: &mut [u8]) -> Option<(u8, Vec<u8>, SocketAddr)> {
        let simdi = Instant::now();
        if let Some(Reverse((t, _, _, _))) = self.bekleyen.peek() {
            if *t <= simdi {
                let Reverse((_, _, kimden, p)) = self.bekleyen.pop().unwrap();
                return self.ac(&p).map(|(t, i)| (t, i, kimden));
            }
        }
        let (n, kimden) = self.ham_al(buf)?;
        let b = self.ortak.bozucu.lock().clone();
        if b.kesik || (b.kayip > 0.0 && rand::thread_rng().gen_bool(b.kayip.min(1.0))) {
            return None;
        }
        if b.titreme_ms > 0 {
            let gec = Duration::from_millis(rand::thread_rng().gen_range(0..=b.titreme_ms));
            self.sayac += 1;
            self.bekleyen.push(Reverse((simdi + gec, self.sayac, kimden, buf[..n].to_vec())));
            return None;
        }
        self.ac(&buf[..n]).map(|(t, i)| (t, i, kimden))
    }
}

/// "::ffff:1.2.3.4" -> 1.2.3.4 (çift yığın soketten gelen IPv4 adresleri).
fn duz_adres(a: SocketAddr) -> SocketAddr {
    match a {
        SocketAddr::V6(v) => match v.ip().to_ipv4_mapped() {
            Some(ip) => SocketAddr::new(IpAddr::V4(ip), v.port()),
            None => a,
        },
        a => a,
    }
}

/// İnternete açık (küresel) IPv6 adresleri: IPv6'da NAT yok, doğrudan ulaşılabilir.
pub fn ipv6_adresleri(port: u16) -> Vec<SocketAddr> {
    let mut v = Vec::new();
    if let Ok(liste) = if_addrs::get_if_addrs() {
        for a in liste {
            if let IpAddr::V6(ip) = a.ip() {
                if ip.segments()[0] & 0xe000 == 0x2000 && !v.iter().any(|x: &SocketAddr| x.ip() == IpAddr::V6(ip)) {
                    v.push(SocketAddr::new(IpAddr::V6(ip), port));
                }
            }
        }
    }
    v.truncate(3);
    v
}

/// Varsayılan: hem IPv6 hem IPv4 dinleyen tek soket. Olmazsa yalnızca IPv4.
fn cift_soket(port: u16) -> Option<UdpSocket> {
    use socket2::{Domain, Protocol, Socket, Type};
    let s = Socket::new(Domain::IPV6, Type::DGRAM, Some(Protocol::UDP)).ok()?;
    s.set_only_v6(false).ok()?;
    if s.bind(&SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, port)).into()).is_err() {
        s.bind(&SocketAddr::from((std::net::Ipv6Addr::UNSPECIFIED, 0)).into()).ok()?;
    }
    Some(s.into())
}

/// Kurucu her açılışta aynı yerel portu kullanır (koddan türetilir): modem çoğu zaman aynı dış portu verir,
/// adres değişmezse yeniden duyuru gerekmez.
fn sabit_port(anahtar: &Anahtar) -> u16 {
    let h = anahtar.konu.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    20000 + (h % 40000) as u16
}

/// Oda kapanınca modemde açılan port yönlendirmesini siler.
struct PortKapat;
impl Drop for PortKapat {
    fn drop(&mut self) {
        crate::nat::port_kapat();
    }
}

fn yerel_adresler(port: u16) -> Vec<SocketAddr> {
    let mut v = Vec::new();
    if let Ok(liste) = if_addrs::get_if_addrs() {
        for a in liste {
            if let IpAddr::V4(ip) = a.ip() {
                if !ip.is_link_local() && !ip.is_unspecified() {
                    v.push(SocketAddr::new(IpAddr::V4(ip), port));
                }
            }
        }
    }
    // Döngü adresi en sona (aynı bilgisayarda deneme için).
    v.sort_by_key(|a| matches!(a.ip(), IpAddr::V4(ip) if ip.is_loopback()));
    v
}

fn adaylari_coz(liste: &[String]) -> Vec<SocketAddr> {
    liste.iter().filter_map(|s| s.parse().ok()).take(12).collect()
}

fn simdi_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn ses_paketi(no: u16, sira: u16, opus: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(opus.len() + 4);
    v.extend_from_slice(&no.to_be_bytes());
    v.extend_from_slice(&sira.to_be_bytes());
    v.extend_from_slice(opus);
    v
}

fn metni_temizle(s: &str) -> String {
    let s: String = s.chars().filter(|c| !c.is_control() || *c == '\n').take(AZAMI_METIN).collect();
    s.trim().to_string()
}

/// Onay gelene kadar 300 ms'de bir yeniden gönderilen paket (yazılı sohbet için).
struct Bekleyen {
    hedef: SocketAddr,
    tur: u8,
    veri: Vec<u8>,
    son: Instant,
    deneme: u32,
}

#[derive(Default)]
struct Guvenilir {
    bekleyen: HashMap<(SocketAddr, u32), Bekleyen>,
}

impl Guvenilir {
    fn gonder(&mut self, ag: &Ag, hedef: SocketAddr, tur: u8, id: u32, veri: Vec<u8>) {
        ag.yolla(hedef, tur, &veri);
        self.bekleyen.insert((hedef, id), Bekleyen { hedef, tur, veri, son: Instant::now(), deneme: 1 });
    }
    fn onay(&mut self, kimden: SocketAddr, id: u32) {
        self.bekleyen.remove(&(kimden, id));
    }
    fn yinele(&mut self, ag: &Ag) {
        let simdi = Instant::now();
        self.bekleyen.retain(|_, b| {
            if simdi.duration_since(b.son) > Duration::from_millis(300) {
                if b.deneme >= 15 {
                    return false;
                }
                ag.yolla(b.hedef, b.tur, &b.veri);
                b.son = simdi;
                b.deneme += 1;
            }
            true
        });
    }
    fn adres_degisti(&mut self, eski: SocketAddr, yeni: SocketAddr) {
        for b in self.bekleyen.values_mut() {
            if b.hedef == eski {
                b.hedef = yeni;
            }
        }
    }
}

/// Yeniden bağlanmalar arasında korunan katılan bilgisi.
#[derive(Default)]
struct IstemciHafiza {
    gorulen_mesaj: HashSet<u32>,
    sohbet_id: u32,
    bekleyen_sohbet: VecDeque<String>,
    /// Onaylanmış, bizde duran dosyalar (kurucu üzerinden başkalarına verilir).
    dosya_kaynak: HashMap<u32, Kaynak>,
    /// Kurucuya gönderilmiş, cevap bekleyen dosya istekleri: rid -> (yol, teklif, son gönderim, deneme)
    teklifler: HashMap<u32, (std::path::PathBuf, Teklif, Instant, u32)>,
    rid: u32,
    indirmeler: Vec<(Amac, Indirme)>,
}

// ---------- Dosya aktarımı: iki rol için ortak yardımcılar ----------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Amac {
    /// Kurucunun bekleyen resmi görmesi (yalnızca RAM).
    Onizleme,
    /// Onaylı resmi sohbette göstermek (yalnızca RAM).
    Resim,
    /// Kurucunun şifreli deposu.
    Depo,
    /// Kullanıcının "İndir" demesi (İndirilenler klasörü).
    Kullanici,
}

fn u32_al(b: &[u8], i: usize) -> u32 {
    u32::from_be_bytes(b[i..i + 4].try_into().unwrap())
}

/// Gelen parçayı aynı dosyayı bekleyen bütün indirmelere verir; bitenleri döner.
fn indirme_besle(indirmeler: &mut Vec<(Amac, Indirme)>, fno: u32, p: u32, veri: &[u8], anahtar: &Anahtar) -> Vec<(Amac, Indirme)> {
    let mut biten = Vec::new();
    let mut i = 0;
    while i < indirmeler.len() {
        if indirmeler[i].1.fno == fno && indirmeler[i].1.parca(p, veri, anahtar) {
            biten.push(indirmeler.remove(i));
        } else {
            i += 1;
        }
    }
    biten
}

/// Biten indirmeyi yerine koyar. Kurucunun deposu bittiyse (fno, yol, boyut) döner.
/// Sesli mesaj işareti: "\x01SES:<özet hex>:<ms>"
fn sesli_ref(s: &str) -> Option<(u32, u32)> {
    let r = s.strip_prefix("\u{1}SES:")?;
    let (a, b) = r.split_once(':')?;
    let deger = u32::from_str_radix(a, 16).ok()?;
    crate::avatar::ozel_mi(deger).then_some((deger, b.trim().parse::<u32>().ok()?.min(120_000)))
}

/// İndirilenler sekmesi için: dosya nereden, kimden geldi.
fn indirme_kaydet(d: &crate::ortak::Durum, fno: u32, yol: &std::path::Path) {
    let kimden = d.dosyalar.iter().find(|k| k.fno == fno).map(|k| k.gonderen_ad.clone()).unwrap_or_default();
    let kurucu = d.uyeler.iter().find(|u| u.no == 0).map(|u| u.ad.clone()).unwrap_or_default();
    let oda = crate::ortak::oda_adi(d, &kurucu);
    crate::indirilenler::ekle(crate::indirilenler::Kayit { yol: yol.to_path_buf(), kimden, oda, tarih: crate::gecmis::tarih_saat() });
}

fn indirme_bitir(ind: Indirme, ortak: &Ortak) -> Option<(u32, std::path::PathBuf, u64)> {
    let fno = ind.fno;
    let boyut = ind.boyut;
    let mut d = ortak.durum.lock();
    d.ilerleme.remove(&fno);
    match ind.hedef {
        Hedef::Bellek(b) => {
            if dosya::tur_bul(&b) == Some(Tur::Resim) {
                d.resimler.insert(fno, Arc::new(b));
            }
            None
        }
        Hedef::Dosya(f, yol) => {
            drop(f);
            match dosya::dosya_turu(&yol) {
                Ok(_) => {
                    indirme_kaydet(&d, fno, &yol);
                    d.indirilen.insert(fno, yol);
                }
                Err(_) => {
                    let _ = std::fs::remove_file(&yol);
                    d.dosya_uyari = Some("İnen dosyanın türü beklenenle uyuşmadı; güvenlik için silindi.".into());
                }
            }
            None
        }
        Hedef::Depo(f, yol) => {
            drop(f);
            Some((fno, yol, boyut))
        }
    }
}

/// Süren indirmeler için istenecek parçaları toplar, ilerlemeyi yazar, takılanları bırakır.
fn indirme_tik(indirmeler: &mut Vec<(Amac, Indirme)>, ortak: &Ortak) -> Vec<(u32, Vec<u32>)> {
    let mut istek = Vec::new();
    let mut i = 0;
    while i < indirmeler.len() {
        if indirmeler[i].1.son_ilerleme.elapsed() > Duration::from_secs(30) {
            let (amac, ind) = indirmeler.remove(i);
            let mut d = ortak.durum.lock();
            d.ilerleme.remove(&ind.fno);
            match ind.hedef {
                Hedef::Dosya(f, yol) | Hedef::Depo(f, yol) => {
                    drop(f);
                    let _ = std::fs::remove_file(yol);
                }
                Hedef::Bellek(_) => {}
            }
            if amac == Amac::Kullanici {
                d.dosya_uyari = Some("İndirme durdu: dosyanın sahibine ulaşılamıyor.".into());
            }
            continue;
        }
        let (amac, ind) = &mut indirmeler[i];
        if *amac == Amac::Kullanici {
            ortak.durum.lock().ilerleme.insert(ind.fno, (ind.alinan_bayt(), ind.boyut));
        }
        let p = ind.istenecekler();
        if !p.is_empty() {
            istek.push((ind.fno, p));
        }
        i += 1;
    }
    istek
}

/// Elimizdeki bir dosyayı İndirilenler klasörüne (şifresini çözerek) arka planda kopyalar.
fn yerel_kopyala(yol: std::path::PathBuf, boyut: u64, depo: bool, ad: String, fno: u32, anahtar: Arc<Anahtar>, ortak: Arc<Ortak>) {
    std::thread::spawn(move || {
        let hedef = dosya::bos_ad(&dosya::indirme_klasoru(), &ad);
        let sonuc = (|| -> Option<()> {
            let mut k = Kaynak::yeni(yol, boyut, depo);
            let mut f = std::fs::File::create(&hedef).ok()?;
            for p in 0..dosya::parca_sayisi(boyut) {
                std::io::Write::write_all(&mut f, &k.oku(p, &anahtar)?).ok()?;
            }
            Some(())
        })();
        let mut d = ortak.durum.lock();
        match sonuc {
            Some(()) => {
                indirme_kaydet(&d, fno, &hedef);
                d.indirilen.insert(fno, hedef);
            }
            None => {
                let _ = std::fs::remove_file(&hedef);
                d.dosya_uyari = Some("Dosya kaydedilemedi.".into());
            }
        }
    });
}

fn yeni_indirme(amac: Amac, k: &DosyaKaydi) -> Option<(Amac, Indirme)> {
    let hedef = match amac {
        Amac::Onizleme | Amac::Resim => Hedef::Bellek(Vec::new()),
        Amac::Kullanici => {
            let yol = dosya::bos_ad(&dosya::indirme_klasoru(), &k.ad);
            Hedef::Dosya(std::fs::File::create(&yol).ok()?, yol)
        }
        Amac::Depo => {
            let yol = dosya::depo_klasoru().join(format!("{:016x}.scd", rand::random::<u64>()));
            Hedef::Depo(std::fs::File::create(&yol).ok()?, yol)
        }
    };
    Some((amac, Indirme::yeni(k.fno, k.boyut, hedef)))
}

fn otomatik_resim(k: &DosyaKaydi) -> bool {
    k.tur == Tur::Resim && k.boyut <= dosya::OTOMATIK_RESIM
}

fn kayit_paketi(k: &DosyaKaydi) -> Vec<u8> {
    let mut v = vec![dosya::KAYIT];
    v.extend(serde_json::to_vec(k).unwrap_or_default());
    v
}

fn calis(ortak: &Arc<Ortak>, rol: Rol, kod: &str, ad: &str, azami_kisi: usize, dur: &Arc<AtomicBool>, rx: Receiver<Komut>) -> Result<(), String> {
    let anahtar = Arc::new(Anahtar::koddan(kod));
    let benim_id: u64 = rand::thread_rng().gen();
    let mut hafiza = IstemciHafiza::default();
    let mut hic_baglanmadi = true;
    let mut kopus: Option<Instant> = None;
    let mut deneme = 0u32;
    loop {
        let mut baglandi = false;
        let sonuc = baglan_ve_calis(ortak, rol, &anahtar, ad, azami_kisi, dur, &rx, benim_id, &mut hafiza, &mut baglandi, kopus.is_some());
        if baglandi {
            hic_baglanmadi = false;
            kopus = None;
            deneme = 0;
        }
        match sonuc {
            Ok(()) => return Ok(()),
            Err(Hata::Kalici(e)) => return Err(e),
            Err(Hata::Koptu(e)) => {
                if rol == Rol::Sunucu || hic_baglanmadi || dur.load(Ordering::Relaxed) {
                    return Err(e);
                }
                let bas = *kopus.get_or_insert_with(Instant::now);
                // Kurucu düşerse (interneti kopar, bilgisayarı kapanır) 20 dakika boyunca beklenir:
                // kurucu aynı kodla odayı yeniden açınca herkes kendiliğinden geri bağlanır.
                if bas.elapsed() > Duration::from_secs(20 * 60) {
                    return Err(format!("{e} 20 dakika boyunca yeniden bağlanılamadı."));
                }
                deneme += 1;
                let kalan = (20 * 60 - bas.elapsed().as_secs()) / 60;
                {
                    let mut d = ortak.durum.lock();
                    d.yaz(format!("{e} Yeniden bağlanılıyor (deneme {deneme})…"));
                    d.asama = Asama::Baglaniyor(format!("Kurucuyla bağlantı koptu. Kurucu aynı kodla geri gelince otomatik bağlanacaksın. (deneme {deneme}, {kalan} dk daha beklenecek)"));
                    d.konusma.clear();
                }
                ortak.karistirici.lock().temizle();
                // İlk 3 dakika sık, sonra panoyu yormamak için seyrek dene.
                let ara = if bas.elapsed() < Duration::from_secs(180) { 20 } else { 100 };
                for _ in 0..ara {
                    if dur.load(Ordering::Relaxed) {
                        return Ok(());
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn baglan_ve_calis(
    ortak: &Arc<Ortak>,
    rol: Rol,
    anahtar: &Arc<Anahtar>,
    ad: &str,
    azami_kisi: usize,
    dur: &Arc<AtomicBool>,
    rx: &Receiver<Komut>,
    benim_id: u64,
    hafiza: &mut IstemciHafiza,
    baglandi: &mut bool,
    yeniden: bool,
) -> Result<(), Hata> {
    // Deneme: SC_YEREL_IP(_SUNUCU/_ISTEMCI) ile soket belirli bir ağ bağdaştırıcısına bağlanır.
    let rol_ip = std::env::var(if rol == Rol::Sunucu { "SC_YEREL_IP_SUNUCU" } else { "SC_YEREL_IP_ISTEMCI" });
    let baglan = rol_ip.or_else(|_| std::env::var("SC_YEREL_IP")).map(|ip| format!("{ip}:0")).unwrap_or_else(|_| "0.0.0.0:0".into());
    let varsayilan = baglan.starts_with("0.0.0.0") && std::env::var_os("SC_SADECE_IPV4").is_none();
    let istenen = if rol == Rol::Sunucu { sabit_port(anahtar) } else { 0 };
    let (sok, cift) = match varsayilan.then(|| cift_soket(istenen)).flatten() {
        Some(s) => (s, true),
        None => (UdpSocket::bind(&baglan).map_err(|e| Hata::Kalici(format!("soket açılamadı: {e}")))?, false),
    };
    let port = sok.local_addr().map(|a| a.port()).unwrap_or(0);
    // Kurucu: modemde portu açmayı dene (UPnP), STUN ile aynı anda.
    let upnp = (rol == Rol::Sunucu && varsayilan && std::env::var_os("SC_UPNP_YOK").is_none()).then(|| std::thread::spawn(move || crate::nat::port_ac(port)));
    let mut ag = Ag { sok, cift, anahtar: anahtar.clone(), ortak: ortak.clone(), bekleyen: BinaryHeap::new(), sayac: 0 };

    // 1) Dış adres (STUN)
    let stunlar = stun::adresler();
    for s in &stunlar {
        ag.ham(&stun::istek(), *s);
    }
    ag.sok.set_read_timeout(Some(Duration::from_millis(100))).ok();
    let mut dis = None;
    let bas = Instant::now();
    let mut buf = vec![0u8; 2048];
    while bas.elapsed() < Duration::from_millis(2500) && dis.is_none() {
        if let Some((n, _)) = ag.ham_al(&mut buf) {
            dis = stun::coz(&buf[..n]);
        }
    }
    let mut adaylar: Vec<SocketAddr> = Vec::new();
    {
        let mut d = ortak.durum.lock();
        match dis {
            Some(a) => {
                d.yaz(format!("Dış adres bulundu (port {})", a.port()));
                adaylar.push(SocketAddr::V4(a));
            }
            None => d.yaz("Dış IPv4 adresi bulunamadı."),
        }
    }
    let mut _port_kapat = None;
    if let Some(h) = upnp {
        // UPnP en fazla ~3 sn daha beklenir; cevap vermeyen modem bağlantıyı geciktirmesin.
        let bas = Instant::now();
        while !h.is_finished() && bas.elapsed() < Duration::from_secs(3) {
            std::thread::sleep(Duration::from_millis(50));
        }
        if h.is_finished() {
            if let Ok(Some(a)) = h.join() {
                ortak.durum.lock().yaz(format!("Modemde port açıldı (UPnP): herkes doğrudan bağlanabilir (port {}).", a.port()));
                _port_kapat = Some(PortKapat);
                if !adaylar.contains(&a) {
                    adaylar.insert(0, a);
                }
            }
        }
    }
    if cift {
        let v6 = ipv6_adresleri(port);
        if !v6.is_empty() {
            ortak.durum.lock().yaz(format!("IPv6 adresi var ({} adet): NAT'sız doğrudan bağlantı da denenecek.", v6.len()));
        }
        let yer = adaylar.len().min(if dis.is_some() { 1 } else { 0 } + if _port_kapat.is_some() { 1 } else { 0 });
        for (i, a) in v6.into_iter().enumerate() {
            adaylar.insert(yer + i, a);
        }
    }
    if std::env::var_os("SC_SADECE_DIS").is_none() && baglan.starts_with("0.0.0.0") {
        adaylar.extend(yerel_adresler(port));
    }
    let aday_yazi: Vec<String> = adaylar.iter().map(|a| a.to_string()).collect();
    ag.sok.set_read_timeout(Some(Duration::from_millis(4))).ok();

    // 2) Pano
    let (olay_tx, olay_rx) = channel::<Olay>();
    let pano_dur = Arc::new(AtomicBool::new(false));
    match rol {
        Rol::Sunucu => {
            let a2 = anahtar.clone();
            let o2 = ortak.clone();
            let t = olay_tx.clone();
            let adaylar2 = aday_yazi.clone();
            let o3 = ortak.clone();
            // Oda açılınca bir kez duyuru: katılanlar adresimi buradan okur, her katılan için ayrı cevap gerekmez.
            let duyuruldu = Arc::new(AtomicBool::new(false));
            let a4 = anahtar.clone();
            let adaylar3 = aday_yazi.clone();
            let cevaplanan: Arc<parking_lot::Mutex<HashSet<u64>>> = Default::default();
            sinyal::surekli_dinle(
                anahtar.clone(),
                pano_dur.clone(),
                move || {
                    o2.durum.lock().yaz("Oda panoda açık, katılanlar bekleniyor.");
                    if !duyuruldu.swap(true, Ordering::Relaxed) {
                        let d = Davet { t: "acildi".into(), id: rand::random(), aday: adaylar3.clone(), duyuru_gordum: false };
                        let a5 = a4.clone();
                        let o4 = o2.clone();
                        std::thread::spawn(move || {
                            // Aynı kodla, aynı adreslerle yeniden açıldıysa panodaki eski duyuru hâlâ geçerli: gönderim yok.
                            let mut yeni: Vec<String> = d.aday.clone();
                            yeni.sort();
                            // Ama duyurudan sonra biri katıldıysa o kişi geri dönmek için yeni duyuruyu bekliyor olabilir: o zaman gönder.
                            let liste = sinyal::eski_mesajlar(&a5);
                            let son = liste.iter().rposition(|x| x.t == "acildi");
                            if let Some(i) = son {
                                let mut ea = liste[i].aday.clone();
                                ea.sort();
                                let bekleyen_var = liste[i + 1..].iter().any(|x| x.t == "katil");
                                if ea == yeni && !bekleyen_var {
                                    o4.durum.lock().yaz("Adresin değişmemiş: eski duyuru kullanılıyor (gönderim yok).");
                                    return;
                                }
                            }
                            if let Err(e) = sinyal::gonder(&a5, &d) {
                                o4.durum.lock().yaz(e);
                            }
                        });
                    }
                },
                move |d: Davet| {
                    if d.t != "katil" {
                        return;
                    }
                    let _ = t.send(Olay::Delik(adaylari_coz(&d.aday)));
                    // Duyuruyu görmediyse (eski sürüm ya da duyuru yok) bir kez cevap ver.
                    if !d.duyuru_gordum && cevaplanan.lock().insert(d.id) {
                        let cevap = Davet { t: "ev".into(), id: d.id, aday: adaylar2.clone(), duyuru_gordum: false };
                        let a3 = a2.clone();
                        std::thread::spawn(move || {
                            let _ = sinyal::gonder(&a3, &cevap);
                        });
                    }
                },
                move |e| o3.durum.lock().yaz(format!("Pano bağlantısı koptu, yeniden deneniyor ({e})")),
            );
        }
        Rol::Istemci => {
            // 1) Panodaki son kurucu duyurusunu oku (gönderim harcamaz).
            let eski = sinyal::eski_mesajlar(anahtar);
            let duyuru = eski.iter().rev().find(|d| d.t == "acildi").cloned();
            let denenen = *ortak.son_duyuru.lock();
            // Yeniden bağlanırken: kopan bizim internetimiz olabilir, eski duyuruyu bir kez daha deneriz (1 gönderim).
            // O da tutmadıysa kurucu düşmüştür: gönderim harcamadan yeni duyurusunu bekleriz.
            let kullan = duyuru.filter(|d| !yeniden || Some(d.id) != denenen || ortak.eski_denendi.lock().replace(d.id) != Some(d.id));
            let t = olay_tx.clone();
            let adaylar2 = aday_yazi.clone();
            let bulundu = Arc::new(AtomicBool::new(false));
            let b2 = bulundu.clone();
            let pd = pano_dur.clone();
            let o3 = ortak.clone();
            let o5 = ortak.clone();
            let (tetik_tx, tetik_rx) = channel::<u64>();
            let davet_id: u64 = rand::thread_rng().gen();
            if let Some(d) = &kullan {
                *ortak.son_duyuru.lock() = Some(d.id);
                let _ = olay_tx.send(Olay::SunucuAdaylari(adaylari_coz(&d.aday)));
            }
            let a2 = anahtar.clone();
            let t2 = olay_tx.clone();
            let gordu = kullan.is_some();
            let bekle_yeni = yeniden && !gordu;
            // Eski duyuruyu yeniden deniyoruz: tutmazsa ikinci gönderim yerine yeni duyuru beklenir.
            let eski_tekrar = yeniden && kullan.as_ref().is_some_and(|d| Some(d.id) == denenen);
            let o6 = ortak.clone();
            // 2) Katılma gönderimleri: en fazla 2 (duyuru varsa çoğu zaman 1).
            let baglandi_mi = move |o: &Ortak| matches!(o.durum.lock().asama, Asama::Odada);
            std::thread::spawn(move || {
                let iptal = |b: &AtomicBool, p: &AtomicBool| b.load(Ordering::Relaxed) || p.load(Ordering::Relaxed);
                let bekle = |sn: u64| -> bool {
                    for _ in 0..sn * 10 {
                        if iptal(&b2, &pd) || baglandi_mi(&o6) {
                            return true;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    false
                };
                // Kurucu düşmüş: yeni duyurusunu dinle (gönderim yok); 5 dakikada bir yedek deneme.
                let yeni_bekle = || -> Option<bool> {
                    for _ in 0..3000 {
                        if iptal(&b2, &pd) {
                            return None;
                        }
                        if tetik_rx.try_recv().is_ok() {
                            return Some(true);
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    Some(false)
                };
                let mut gordu = gordu;
                if bekle_yeni {
                    let Some(g) = yeni_bekle() else { return };
                    gordu = g;
                }
                let gonder = |gordum: bool| -> bool {
                    let d = Davet { t: "katil".into(), id: davet_id, aday: adaylar2.clone(), duyuru_gordum: gordum };
                    if let Err(e) = sinyal::gonder(&a2, &d) {
                        let _ = t2.send(Olay::Hata(e));
                        return false;
                    }
                    true
                };
                if !gonder(gordu) {
                    return;
                }
                if bekle(8) {
                    return;
                }
                if eski_tekrar {
                    let Some(g) = yeni_bekle() else { return };
                    if !gonder(g) || bekle(8) {
                        return;
                    }
                }
                // Cevap / bağlantı yok: bir kez daha, bu sefer kurucudan cevap isteyerek.
                if !gonder(false) || bekle(10) {
                    return;
                }
                let _ = t2.send(Olay::Hata("Oda bulunamadı. Kod doğru mu, sunucu açık mı?".into()));
            });
            sinyal::surekli_dinle(
                anahtar.clone(),
                pano_dur.clone(),
                || {},
                move |d: Davet| {
                    if d.t == "ev" && d.id == davet_id && !bulundu.swap(true, Ordering::Relaxed) {
                        let _ = t.send(Olay::SunucuAdaylari(adaylari_coz(&d.aday)));
                    } else if d.t == "acildi" && Some(d.id) != *o5.son_duyuru.lock() {
                        // Kurucu odayı (yeniden) açtı.
                        *o5.son_duyuru.lock() = Some(d.id);
                        let _ = t.send(Olay::SunucuAdaylari(adaylari_coz(&d.aday)));
                        let _ = tetik_tx.send(d.id);
                    }
                },
                move |e| o3.durum.lock().yaz(format!("Pano: {e}")),
            );
        }
    }
    let sonuc = match rol {
        Rol::Sunucu => sunucu(ortak, &mut ag, ad, azami_kisi, dur, rx, &olay_rx, &stunlar),
        Rol::Istemci => istemci(ortak, &mut ag, ad, benim_id, dur, rx, &olay_rx, &stunlar, hafiza, baglandi),
    };
    pano_dur.store(true, Ordering::Relaxed);
    sonuc
}

struct Uzak {
    id: u64,
    adres: SocketAddr,
    ad: String,
    sus: bool,
    sagir: bool,
    son: Instant,
    ping: Option<u32>,
    gorulen: HashSet<u32>,
    mesaj_zamanlari: VecDeque<Instant>,
    son_dosya: Option<Instant>,
    susturuldu: bool,
    avatar: u32,
    kanal: u8,
    yayinda: bool,
    renk: u32,
}

#[allow(clippy::too_many_arguments)]
fn sunucu(ortak: &Arc<Ortak>, ag: &mut Ag, ad: &str, azami_kisi: usize, dur: &AtomicBool, rx: &Receiver<Komut>, olay_rx: &Receiver<Olay>, stunlar: &[SocketAddr]) -> Result<(), Hata> {
    let mut uzaklar: HashMap<u16, Uzak> = HashMap::new();
    // Kara liste: (sıra, ad, kimlik, IP). Atılan kodla geri girebilir; yasaklanan giremez.
    let mut kara_liste: Vec<(u32, String, u64, IpAddr)> = Vec::new();
    let mut kara_sira: u32 = 1;
    // Kalıcı susturma listesi: (sıra, ad, kimlik, IP)
    let mut susturulan: Vec<(u32, String, u64, IpAddr)> = Vec::new();
    let mut sus_sira: u32 = 1;
    // Avatarlar: değer -> bayt (yalnızca tamamı gelmiş olanlar)
    let mut avatarlar: HashMap<u32, Arc<Vec<u8>>> = ortak.durum.lock().avatarlar.clone();
    let mut bekleyen_ses: HashSet<u32> = HashSet::new();
    let mut birlestirici = crate::avatar::Birlestirici::default();
    let mut benim_avatar: u32 = 0;
    // Ekran paylaşımı: yayıncı -> izleyenler
    let mut izleyiciler: HashMap<u16, HashSet<u16>> = HashMap::new();
    let mut pacer = Pacer::yeni(5_500_000.0);
    let mut kare_no: u32 = 0;
    let mut yayin_sira: u16 = 0;
    let mut sonraki_no: u16 = 1;
    let mut delikler: Vec<(SocketAddr, Instant)> = Vec::new();
    let mut guvenilir = Guvenilir::default();
    let mut gecmis: VecDeque<(u32, Vec<u8>)> = VecDeque::new(); // son mesajlar (yeni gelene gönderilir)
    let mut mid: u32 = 1;
    let (mut ben_sus, mut ben_sagir) = {
        let a = ortak.ayar.lock();
        (a.sus, a.sagir)
    };
    let mut sira: u16 = 0;
    let mut son_uye = Instant::now() - Duration::from_secs(10);
    let mut son_delik = Instant::now();
    let mut son_stun = Instant::now();
    let mut uyeler_degisti = true;
    {
        let mut d = ortak.durum.lock();
        d.asama = Asama::Odada;
        d.benim_no = 0;
        d.yaz("Sunucu kuruldu. Oda kodunu arkadaşlarına gönder.");
    }
    ortak.zil(true);
    let mut buf = vec![0u8; 2048];
    // Dosya paylaşımı (kurucu tarafı)
    let mut dosya_kayit: Vec<DosyaKaydi> = Vec::new();
    let mut kaynaklar: HashMap<u32, Kaynak> = HashMap::new();
    let mut indirmeler: Vec<(Amac, Indirme)> = Vec::new();
    let mut sonraki_fno: u32 = 1;
    let mut istek_gorulen: HashMap<(u16, u32), u32> = HashMap::new();
    let mut son_kayit_yayin = Instant::now();
    dosya::depoyu_temizle();

    // Mesajı herkese güvenilir biçimde yayınlar ve kendi ekranına ekler.
    let paylas = ortak.sunucu.lock().as_ref().is_some_and(|s| s.paylas);
    let sinir = if paylas { 300 } else { 50 };
    if paylas {
        for m in ortak.paylasilacak.lock().drain(..) {
            let mut v = mid.to_be_bytes().to_vec();
            v.extend(serde_json::to_vec(&m).unwrap());
            gecmis.push_back((mid, v));
            mid += 1;
        }
        while gecmis.len() > sinir {
            gecmis.pop_front();
        }
    }
    let yayinla = |mut m: Mesaj, uzaklar: &HashMap<u16, Uzak>, guvenilir: &mut Guvenilir, gecmis: &mut VecDeque<(u32, Vec<u8>)>, mid: &mut u32, ag: &Ag| {
        // Saat ve gün kurucuda konur: sonradan katılan da doğru zamanı görür.
        if m.saat.is_empty() {
            m.saat = crate::ortak::saat()[..5].to_string();
        }
        if m.tarih.is_empty() {
            m.tarih = crate::gecmis::tarih_saat()[..10].to_string();
        }
        let id = *mid;
        *mid += 1;
        let mut v = id.to_be_bytes().to_vec();
        v.extend(serde_json::to_vec(&m).unwrap());
        for u in uzaklar.values() {
            guvenilir.gonder(ag, u.adres, SOHBET_YAYIN, id, v.clone());
        }
        if m.no == crate::ortak::SILME_NO {
            gecmis.clear();
        }
        gecmis.push_back((id, v));
        while gecmis.len() > sinir {
            gecmis.pop_front();
        }
        let benim = m.no == 0;
        ortak.mesaj_ekle(m);
        if !benim {
            ortak.mesaj_sesi();
        }
    };

    let kayit_yay = |k: &DosyaKaydi, uzaklar: &HashMap<u16, Uzak>, ag: &Ag| {
        let v = kayit_paketi(k);
        for u in uzaklar.values() {
            ag.yolla(u.adres, DOSYA, &v);
        }
    };
    loop {
        if dur.load(Ordering::Relaxed) {
            if !ortak.sessiz_kapat.load(Ordering::Relaxed) {
                for u in uzaklar.values() {
                    for _ in 0..3 {
                        ag.yolla(u.adres, KAPANDI, &[]);
                    }
                }
            }
            drop(indirmeler);
            drop(kaynaklar);
            dosya::depoyu_temizle();
            return Ok(());
        }
        while let Ok(k) = rx.try_recv() {
            match k {
                Komut::Ses(p) => {
                    sira = sira.wrapping_add(1);
                    let paket = ses_paketi(0, sira, &p);
                    let benim_kanal = ortak.kanal.load(Ordering::Relaxed);
                    for u in uzaklar.values() {
                        if !u.sagir && u.kanal == benim_kanal && benim_kanal != KANAL_YOK {
                            ag.yolla(u.adres, SES, &paket);
                        }
                    }
                }
                Komut::Durum { sus, sagir } => {
                    ben_sus = sus;
                    ben_sagir = sagir;
                    uyeler_degisti = true;
                }
                Komut::Sohbet(metin) => {
                    let metin = metni_temizle(&metin);
                    if !metin.is_empty() {
                        yayinla(Mesaj { no: 0, ad: ad.to_string(), metin, saat: String::new(), dosya: None, tarih: String::new(), ses: None }, &uzaklar, &mut guvenilir, &mut gecmis, &mut mid, ag);
                    }
                }
                Komut::DosyaGonder(yol) => match dosya::dosya_turu(&yol) {
                    Err(e) => ortak.durum.lock().dosya_uyari = Some(e),
                    Ok((tur, boyut)) => {
                        let fno = sonraki_fno;
                        sonraki_fno += 1;
                        let dad = dosya::ad_temizle(&yol.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                        let k = DosyaKaydi { fno, gonderen: 0, gonderen_ad: ad.to_string(), ad: dad, boyut, tur, durum: DDurum::Onaylandi, depoda: false };
                        let mut kay = Kaynak::yeni(yol, boyut, false);
                        if otomatik_resim(&k) {
                            if let Some(b) = kay.hepsi(&ag.anahtar) {
                                ortak.durum.lock().resimler.insert(fno, Arc::new(b));
                            }
                        }
                        kaynaklar.insert(fno, kay);
                        kayit_yay(&k, &uzaklar, ag);
                        dosya_kayit.push(k);
                        ortak.durum.lock().dosyalar = dosya_kayit.clone();
                        yayinla(Mesaj { no: 0, ad: ad.to_string(), metin: String::new(), saat: String::new(), dosya: Some(fno), tarih: String::new(), ses: None }, &uzaklar, &mut guvenilir, &mut gecmis, &mut mid, ag);
                    }
                },
                Komut::DosyaKarar { fno, onay, sakla } => {
                    if let Some(k) = dosya_kayit.iter_mut().find(|k| k.fno == fno && k.durum == DDurum::Bekliyor) {
                        if onay {
                            k.durum = DDurum::Onaylandi;
                            if sakla && !kaynaklar.contains_key(&fno) {
                                if let Some(i) = yeni_indirme(Amac::Depo, k) {
                                    indirmeler.push(i);
                                }
                            }
                        } else {
                            k.durum = DDurum::Reddedildi;
                            ortak.durum.lock().resimler.remove(&fno);
                            indirmeler.retain(|(_, i)| i.fno != fno);
                        }
                        kayit_yay(k, &uzaklar, ag);
                        ortak.durum.lock().dosyalar = dosya_kayit.clone();
                    }
                }
                Komut::DosyaIndir(fno) => {
                    if let Some(k) = dosya_kayit.iter().find(|k| k.fno == fno && k.durum == DDurum::Onaylandi) {
                        if let Some(kay) = kaynaklar.get(&fno) {
                            yerel_kopyala(kay.yol.clone(), kay.boyut, kay.depo, k.ad.clone(), fno, ag.anahtar.clone(), ortak.clone());
                        } else if let Some(i) = yeni_indirme(Amac::Kullanici, k) {
                            indirmeler.push(i);
                        }
                    }
                }
                Komut::Tasi(no, kanal) => {
                    if let Some(u) = uzaklar.get_mut(&no) {
                        u.kanal = kanal;
                        ag.yolla(u.adres, TASI, &[kanal]);
                        let ad = u.ad.clone();
                        ortak.durum.lock().yaz(format!("{ad} → {} kanalına taşındı.", KANALLAR.get(kanal as usize).copied().unwrap_or("ses dışı")));
                        uyeler_degisti = true;
                    }
                }
                Komut::Sustur(no, evet) => {
                    if let Some(u) = uzaklar.get_mut(&no) {
                        u.susturuldu = evet;
                        if evet {
                            if !susturulan.iter().any(|y| y.2 == u.id) {
                                susturulan.push((sus_sira, u.ad.clone(), u.id, u.adres.ip()));
                                sus_sira += 1;
                            }
                        } else {
                            let id = u.id;
                            susturulan.retain(|y| y.2 != id);
                        }
                        let mut d = ortak.durum.lock();
                        d.yaz(format!("{} {}.", u.ad, if evet { "susturuldu (konuşamaz)" } else { "artık konuşabilir" }));
                        d.susturulanlar = susturulan.iter().map(|y| (y.0, y.1.clone())).collect();
                        uyeler_degisti = true;
                    }
                }
                Komut::YayinKare { anahtar, veri, kodlama_ms } => {
                    kare_no = kare_no.wrapping_add(1);
                    let izleyen: Vec<SocketAddr> = izleyiciler.get(&0).map(|s| s.iter().filter_map(|n| uzaklar.get(n).map(|u| u.adres)).collect()).unwrap_or_default();
                    if !izleyen.is_empty() {
                        for p in crate::ekran::parcala(kare_no, anahtar, kodlama_ms, &veri) {
                            let mut v = 0u16.to_be_bytes().to_vec();
                            v.extend(p);
                            for a in &izleyen {
                                pacer.ekle(*a, YAYIN, v.clone());
                            }
                        }
                    }
                }
                Komut::YayinSes(p) => {
                    yayin_sira = yayin_sira.wrapping_add(1);
                    let mut v = 0u16.to_be_bytes().to_vec();
                    v.extend_from_slice(&yayin_sira.to_be_bytes());
                    v.extend(p);
                    for n in izleyiciler.get(&0).into_iter().flatten() {
                        if let Some(u) = uzaklar.get(n) {
                            ag.yolla(u.adres, YAYIN_SES, &v);
                        }
                    }
                }
                Komut::Izle(yayinci, _) => {
                    // Kurucunun kendisi izliyor: yayıncıdan tam kare iste.
                    if let Some(u) = uzaklar.get(&yayinci) {
                        ag.yolla(u.adres, ANAHTAR, &[]);
                    }
                }
                Komut::ArkadasDavet { hedef, kod } => {
                    if let Some(u) = uzaklar.get(&hedef) {
                        let json = serde_json::json!({ "kod": kod, "ad": ad }).to_string();
                        for _ in 0..3 {
                            ag.yolla(u.adres, ARKADAS, json.as_bytes());
                        }
                    }
                }
                Komut::SesliMesaj(v) => {
                    let deger = crate::avatar::ozet(&v);
                    let ms = crate::ses::sesli_sure(&v);
                    if let Some(s) = ortak.sunucu.lock().clone().filter(|s| s.kaydet) {
                        s.ses_yaz(deger, &v);
                    }
                    let v = Arc::new(v);
                    avatarlar.insert(deger, v.clone());
                    ortak.durum.lock().avatarlar.insert(deger, v);
                    yayinla(Mesaj { no: 0, ad: ad.to_string(), metin: String::new(), saat: String::new(), dosya: None, tarih: String::new(), ses: Some((deger, ms)) }, &uzaklar, &mut guvenilir, &mut gecmis, &mut mid, ag);
                }
                Komut::SohbetSil => {
                    if let Some(s) = ortak.sunucu.lock().as_ref() {
                        s.gecmisi_sil();
                        if ortak.gecmis.lock().is_some() {
                            *ortak.gecmis.lock() = Some(crate::gecmis::Gecmis::ac_yol(s.gecmis_yolu(), Arc::new(s.gecmis_anahtari())).0);
                        }
                    }
                    yayinla(Mesaj { no: crate::ortak::SILME_NO, ad: String::new(), metin: String::new(), saat: String::new(), dosya: None, tarih: String::new(), ses: None }, &uzaklar, &mut guvenilir, &mut gecmis, &mut mid, ag);
                }
                Komut::SusturKaldir(sira) => {
                    if let Some(i) = susturulan.iter().position(|y| y.0 == sira) {
                        let y = susturulan.remove(i);
                        for u in uzaklar.values_mut().filter(|u| u.id == y.2) {
                            u.susturuldu = false;
                        }
                        let mut d = ortak.durum.lock();
                        d.yaz(format!("{} artık konuşabilir.", y.1));
                        d.susturulanlar = susturulan.iter().map(|y| (y.0, y.1.clone())).collect();
                        uyeler_degisti = true;
                    }
                }
                Komut::YasakKaldir(sira) => {
                    if let Some(i) = kara_liste.iter().position(|y| y.0 == sira) {
                        let y = kara_liste.remove(i);
                        let mut d = ortak.durum.lock();
                        d.yaz(format!("{} yasağı kaldırıldı.", y.1));
                        d.yasaklar = kara_liste.iter().map(|y| (y.0, y.1.clone())).collect();
                    }
                }
                Komut::At(no) | Komut::Yasakla(no) => {
                    let yasak = matches!(k, Komut::Yasakla(_));
                    if let Some(u) = uzaklar.remove(&no) {
                        for _ in 0..3 {
                            ag.yolla(u.adres, ATILDI, &[yasak as u8]);
                        }
                        sahip_gitti(no, &mut dosya_kayit, &uzaklar, ag, ortak);
                        if yasak {
                            kara_liste.push((kara_sira, u.ad.clone(), u.id, u.adres.ip()));
                            kara_sira += 1;
                            ortak.durum.lock().yasaklar = kara_liste.iter().map(|y| (y.0, y.1.clone())).collect();
                        }
                        ortak.durum.lock().yaz(format!("{} odadan {}.", u.ad, if yasak { "yasaklandı" } else { "atıldı (kodla geri girebilir)" }));
                        ortak.karistirici.lock().kaldir(no);
                        ortak.zil(false);
                        uyeler_degisti = true;
                    }
                }
            }
        }
        while let Ok(o) = olay_rx.try_recv() {
            if let Olay::Delik(adr) = o {
                let bitis = Instant::now() + Duration::from_secs(12);
                for a in adr {
                    delikler.push((a, bitis));
                }
            }
        }
        let simdi = Instant::now();
        if simdi.duration_since(son_delik) > Duration::from_millis(200) {
            son_delik = simdi;
            delikler.retain(|(_, b)| *b > simdi);
            for (a, _) in &delikler {
                ag.yolla(*a, DELIK, &[]);
            }
        }
        if simdi.duration_since(son_stun) > Duration::from_secs(20) {
            // Modemdeki kapı kapanmasın diye STUN'a ara ara uğra.
            son_stun = simdi;
            for s in stunlar.iter().take(1) {
                ag.ham(&stun::istek(), *s);
            }
        }
        guvenilir.yinele(ag);
        pacer.bosalt(ag);
        // İzlediğim yayında uzun süre kare yoksa tam kare iste.
        let iste = ortak.izleyici.lock().as_mut().and_then(|i| if i.tik() { Some(i.yayinci) } else { None });
        if let Some(y) = iste {
            if let Some(u) = uzaklar.get(&y) {
                ag.yolla(u.adres, ANAHTAR, &[]);
            }
        }
        // Dosyalar: kurucunun kendi indirmeleri (önizleme, depo, kullanıcı) sahibinden ister.
        for (fno, parcalar) in indirme_tik(&mut indirmeler, ortak) {
            let Some(k) = dosya_kayit.iter().find(|k| k.fno == fno) else { continue };
            let Some(u) = uzaklar.get(&k.gonderen) else { continue };
            let mut v = vec![dosya::ISTE, 0, 0];
            v.extend_from_slice(&fno.to_be_bytes());
            for p in parcalar {
                v.extend_from_slice(&p.to_be_bytes());
            }
            ag.yolla(u.adres, DOSYA, &v);
        }
        if simdi.duration_since(son_kayit_yayin) > Duration::from_secs(3) {
            son_kayit_yayin = simdi;
            while dosya_kayit.len() > 50 {
                let k = dosya_kayit.remove(0);
                kaynaklar.remove(&k.fno);
            }
            for k in &dosya_kayit {
                kayit_yay(k, &uzaklar, ag);
            }
        }
        let kopan: Vec<u16> = uzaklar.iter().filter(|(_, u)| simdi.duration_since(u.son) > Duration::from_secs(10)).map(|(n, _)| *n).collect();
        for n in kopan {
            if let Some(u) = uzaklar.remove(&n) {
                sahip_gitti(n, &mut dosya_kayit, &uzaklar, ag, ortak);
                { let mut d = ortak.durum.lock(); d.yaz(format!("{} bağlantısı koptu.", u.ad)); katilma_satiri(&mut d, &u.ad, false); }
                ortak.karistirici.lock().kaldir(n);
                ortak.zil(false);
                uyeler_degisti = true;
            }
        }
        {
            let (deger, bayt) = ortak.avatar.lock().clone();
            if deger != benim_avatar {
                benim_avatar = deger;
                if let Some(b) = bayt {
                    avatarlar.insert(deger, b.clone());
                    ortak.durum.lock().avatarlar.insert(deger, b);
                }
                uyeler_degisti = true;
            }
        }
        if uyeler_degisti || simdi.duration_since(son_uye) > Duration::from_secs(2) {
            let sunucu_adi = ortak.sunucu.lock().as_ref().map(|s| s.ad.clone()).unwrap_or_default();
            let mut liste = vec![Uye { no: 0, ad: ad.to_string(), sus: ben_sus, sagir: ben_sagir, ping: None, susturuldu: false, avatar: benim_avatar, kanal: ortak.kanal.load(Ordering::Relaxed), yayinda: ortak.yayinda.load(Ordering::Relaxed), renk: ortak.renk.load(Ordering::Relaxed), sunucu_adi }];
            let mut nolar: Vec<&u16> = uzaklar.keys().collect();
            nolar.sort();
            for n in nolar {
                let u = &uzaklar[n];
                let avatar = if !crate::avatar::ozel_mi(u.avatar) || avatarlar.contains_key(&u.avatar) { u.avatar } else { 0 };
                liste.push(Uye { no: *n, ad: u.ad.clone(), sus: u.sus, sagir: u.sagir, ping: u.ping, susturuldu: u.susturuldu, avatar, kanal: u.kanal, yayinda: u.yayinda, renk: u.renk, sunucu_adi: String::new() });
            }
            let json = serde_json::to_vec(&liste).unwrap();
            for u in uzaklar.values() {
                ag.yolla(u.adres, UYELER, &json);
            }
            // Ayrılanları izleyici listelerinden çıkar; yayını bitenlerin listesini sil.
            izleyiciler.retain(|y, s| {
                s.retain(|n| uzaklar.contains_key(n));
                *y == 0 || uzaklar.get(y).is_some_and(|u| u.yayinda)
            });
            ortak.durum.lock().uyeler = liste;
            uyeler_degisti = false;
            son_uye = simdi;
        }

        let Some((tur, icerik, kimden)) = ag.al(&mut buf) else { continue };
        // Gönderen paketteki numarasıyla tanınır (paket şifreli ve doğrulanmış olduğu için güvenilir).
        // Adresi son geldiği yol olarak güncellenir: aynı kişi farklı yollardan (yerel, Radmin, internet) gelebilir.
        let no_bul = |uzaklar: &mut HashMap<u16, Uzak>, b: Option<&[u8]>, guvenilir: &mut Guvenilir| -> Option<u16> {
            let b = b?;
            let no = u16::from_be_bytes([*b.first()?, *b.get(1)?]);
            let u = uzaklar.get_mut(&no)?;
            if u.adres != kimden {
                guvenilir.adres_degisti(u.adres, kimden);
                u.adres = kimden;
            }
            u.son = Instant::now();
            Some(no)
        };
        match tur {
            MERHABA if icerik.len() >= 12 => {
                let id = u64::from_be_bytes(icerik[0..8].try_into().unwrap());
                let surum = u32::from_be_bytes(icerik[8..12].try_into().unwrap());
                let isim: String = String::from_utf8_lossy(&icerik[12..]).chars().filter(|c| !c.is_control()).take(24).collect();
                // Yasaklı: aynı kimlik ya da aynı IP adresi (IP gizli aktarıcı kullanılıyorsa IP'ye bakılmaz).
                if kara_liste.iter().any(|y| y.2 == id || y.3 == kimden.ip()) {
                    ag.yolla(kimden, ATILDI, &[1]);
                    continue;
                }
                let mevcut = uzaklar.iter_mut().find(|(_, u)| u.id == id).map(|(n, u)| {
                    u.adres = kimden;
                    u.son = Instant::now();
                    *n
                });
                let no = match mevcut {
                    Some(n) => n,
                    None => {
                        if surum != SURUM {
                            continue;
                        }
                        if uzaklar.len() + 1 >= azami_kisi {
                            ag.yolla(kimden, DOLU, &[]);
                            continue;
                        }
                        while sonraki_no == 0 || uzaklar.contains_key(&sonraki_no) || sonraki_no >= 0xFFF0 {
                            sonraki_no = sonraki_no.wrapping_add(1);
                        }
                        let n = sonraki_no;
                        sonraki_no = sonraki_no.wrapping_add(1);
                        let isim = if isim.trim().is_empty() { format!("Misafir {n}") } else { isim };
                        // Kalıcı susturma çıkıp girince de sürer (kimlik ya da IP ile).
                        let susturuldu = susturulan.iter().any(|y| y.2 == id || y.3 == kimden.ip());
                        {
                            let mut d = ortak.durum.lock();
                            d.yaz(format!("{isim} katıldı."));
                            katilma_satiri(&mut d, &isim, true);
                        }
                        ortak.zil(true);
                        uzaklar.insert(n, Uzak { id, adres: kimden, ad: isim, sus: false, sagir: false, son: Instant::now(), ping: None, gorulen: HashSet::new(), mesaj_zamanlari: VecDeque::new(), son_dosya: None, susturuldu, avatar: 0, kanal: 0, yayinda: false, renk: 0 });
                        delikler.retain(|(a, _)| a.ip() != kimden.ip());
                        uyeler_degisti = true;
                        // Yeni gelene son mesajları gönder (yeniden bağlanan zaten gördüklerini atlar).
                        for (id, v) in &gecmis {
                            guvenilir.gonder(ag, kimden, SOHBET_YAYIN, *id, v.clone());
                        }
                        n
                    }
                };
                ag.yolla(kimden, HOSGELDIN, &no.to_be_bytes());
            }
            SES if icerik.len() > 4 => {
                let Some(no) = no_bul(&mut uzaklar, icerik.get(0..2), &mut guvenilir) else { continue };
                if uzaklar[&no].susturuldu {
                    continue; // kurucu susturdu: ses kimseye gitmez
                }
                let sira = u16::from_be_bytes([icerik[2], icerik[3]]);
                let paket = ses_paketi(no, sira, &icerik[4..]);
                let kanal = uzaklar[&no].kanal;
                if kanal == KANAL_YOK {
                    continue; // seste değil: sesi kimseye gitmez
                }
                for (n, u) in uzaklar.iter() {
                    if *n != no && !u.sagir && u.kanal == kanal {
                        ag.yolla(u.adres, SES, &paket);
                    }
                }
                ortak.durum.lock().konusma.insert(no, Instant::now());
                if !ben_sagir && kanal == ortak.kanal.load(Ordering::Relaxed) {
                    ortak.karistirici.lock().paket(no, sira, icerik[4..].to_vec());
                }
            }
            NABIZ => {
                if let Some(no) = no_bul(&mut uzaklar, icerik.get(12..14), &mut guvenilir) {
                    let u = uzaklar.get_mut(&no).unwrap();
                    if icerik.len() >= 12 {
                        u.ping = Some(u32::from_be_bytes(icerik[8..12].try_into().unwrap()));
                    }
                    ag.yolla(kimden, NABIZ_CEVAP, &icerik[..icerik.len().min(8)]);
                }
            }
            DURUM if icerik.len() >= 4 => {
                if let Some(no) = no_bul(&mut uzaklar, icerik.get(2..4), &mut guvenilir) {
                    let u = uzaklar.get_mut(&no).unwrap();
                    u.sus = icerik[0] != 0;
                    u.sagir = icerik[1] != 0;
                    if icerik.len() >= 8 {
                        u.avatar = u32_al(&icerik, 4);
                    }
                    if icerik.len() >= 9 {
                        u.kanal = if icerik[8] == KANAL_YOK { KANAL_YOK } else { icerik[8].min(KANALLAR.len() as u8 - 1) };
                    }
                    if icerik.len() >= 10 {
                        u.yayinda = icerik[9] != 0;
                    }
                    if icerik.len() >= 14 {
                        u.renk = u32_al(&icerik, 10);
                    }
                    uyeler_degisti = true;
                }
            }
            AVATAR if icerik.len() > 14 => {
                let Some(_) = no_bul(&mut uzaklar, icerik.get(0..2), &mut guvenilir) else { continue };
                ag.yolla(kimden, SOHBET_ONAY, &icerik[2..6]);
                let g = &icerik[6..];
                let deger = u32_al(g, 0);
                if avatarlar.contains_key(&deger) || !crate::avatar::ozel_mi(deger) {
                    continue;
                }
                if let Some(b) = birlestirici.ekle(deger, u16::from_be_bytes([g[4], g[5]]), u16::from_be_bytes([g[6], g[7]]), &g[8..]) {
                    let b = Arc::new(b);
                    if avatarlar.len() > 600 {
                        avatarlar.clear();
                    }
                    avatarlar.insert(deger, b.clone());
                    if bekleyen_ses.remove(&deger) {
                        if let Some(s) = ortak.sunucu.lock().clone().filter(|s| s.kaydet) {
                            s.ses_yaz(deger, &b);
                        }
                    }
                    ortak.durum.lock().avatarlar.insert(deger, b);
                    uyeler_degisti = true;
                }
            }
            YAYIN if icerik.len() > 12 => {
                let Some(no) = no_bul(&mut uzaklar, icerik.get(0..2), &mut guvenilir) else { continue };
                for n in izleyiciler.get(&no).into_iter().flatten() {
                    if *n != no {
                        if let Some(u) = uzaklar.get(n) {
                            pacer.ekle(u.adres, YAYIN, icerik.clone());
                        }
                    }
                }
                let iste = ortak.izleyici.lock().as_mut().filter(|i| i.yayinci == no).map(|i| i.parca(&icerik[2..])).unwrap_or(false);
                if iste {
                    ag.yolla(kimden, ANAHTAR, &[]);
                }
            }
            YAYIN_SES if icerik.len() > 4 => {
                let Some(no) = no_bul(&mut uzaklar, icerik.get(0..2), &mut guvenilir) else { continue };
                for n in izleyiciler.get(&no).into_iter().flatten() {
                    if let Some(u) = uzaklar.get(n) {
                        ag.yolla(u.adres, YAYIN_SES, &icerik);
                    }
                }
                if ortak.izleyici.lock().as_ref().is_some_and(|i| i.yayinci == no) && !ben_sagir {
                    let sira = u16::from_be_bytes([icerik[2], icerik[3]]);
                    ortak.karistirici.lock().paket(no + YAYIN_SES_NO, sira, icerik[4..].to_vec());
                }
            }
            IZLE if icerik.len() >= 5 => {
                let Some(no) = no_bul(&mut uzaklar, icerik.get(0..2), &mut guvenilir) else { continue };
                let yayinci = u16::from_be_bytes([icerik[2], icerik[3]]);
                if icerik[4] != 0 {
                    izleyiciler.entry(yayinci).or_default().insert(no);
                    if yayinci == 0 {
                        ortak.anahtar_iste.store(true, Ordering::Relaxed);
                    } else if let Some(u) = uzaklar.get(&yayinci) {
                        ag.yolla(u.adres, ANAHTAR, &[]);
                    }
                } else if let Some(s) = izleyiciler.get_mut(&yayinci) {
                    s.remove(&no);
                }
            }
            ANAHTAR if icerik.len() >= 4 => {
                let Some(_) = no_bul(&mut uzaklar, icerik.get(0..2), &mut guvenilir) else { continue };
                let yayinci = u16::from_be_bytes([icerik[2], icerik[3]]);
                if yayinci == 0 {
                    ortak.anahtar_iste.store(true, Ordering::Relaxed);
                } else if let Some(u) = uzaklar.get(&yayinci) {
                    ag.yolla(u.adres, ANAHTAR, &[]);
                }
            }
            ARKADAS if icerik.len() > 4 => {
                let Some(no) = no_bul(&mut uzaklar, icerik.get(0..2), &mut guvenilir) else { continue };
                let hedef = u16::from_be_bytes([icerik[2], icerik[3]]);
                let kod = String::from_utf8_lossy(&icerik[4..]).chars().take(19).collect::<String>();
                let gad = uzaklar[&no].ad.clone();
                if hedef == 0 {
                    let mut d = ortak.durum.lock();
                    if !d.oda_davetleri.iter().any(|x| x.0 == kod) {
                        d.oda_davetleri.push((kod, gad));
                    }
                } else if let Some(u) = uzaklar.get(&hedef) {
                    let json = serde_json::json!({ "kod": kod, "ad": gad }).to_string();
                    ag.yolla(u.adres, ARKADAS, json.as_bytes());
                }
            }
            AVATAR_ISTE if icerik.len() >= 6 => {
                if no_bul(&mut uzaklar, icerik.get(0..2), &mut guvenilir).is_none() {
                    continue;
                }
                if let Some(b) = avatarlar.get(&u32_al(&icerik, 2)) {
                    for p in crate::avatar::parcalar(b) {
                        let id = mid;
                        mid += 1;
                        let mut v = id.to_be_bytes().to_vec();
                        v.extend(p);
                        guvenilir.gonder(ag, kimden, AVATAR, id, v);
                    }
                }
            }
            SOHBET if icerik.len() > 6 => {
                let Some(no) = no_bul(&mut uzaklar, icerik.get(0..2), &mut guvenilir) else { continue };
                let id = u32::from_be_bytes(icerik[2..6].try_into().unwrap());
                ag.yolla(kimden, SOHBET_ONAY, &id.to_be_bytes());
                let u = uzaklar.get_mut(&no).unwrap();
                if !u.gorulen.insert(id) {
                    continue; // tekrar gelen (onay kaybolmuş)
                }
                // Sel koruması: 5 saniyede en fazla 8 mesaj.
                u.mesaj_zamanlari.push_back(simdi);
                while u.mesaj_zamanlari.front().is_some_and(|t| simdi.duration_since(*t) > Duration::from_secs(5)) {
                    u.mesaj_zamanlari.pop_front();
                }
                if u.mesaj_zamanlari.len() > 8 {
                    continue;
                }
                let ham = String::from_utf8_lossy(&icerik[6..]).to_string();
                let ses = sesli_ref(&ham);
                let metin = if ses.is_some() { String::new() } else { metni_temizle(&ham) };
                if metin.is_empty() && ses.is_none() {
                    continue;
                }
                if let Some((deger, _)) = ses {
                    let kayit = ortak.sunucu.lock().clone().filter(|s| s.kaydet);
                    match (avatarlar.get(&deger), kayit) {
                        (Some(v), Some(s)) => s.ses_yaz(deger, v),
                        (None, Some(_)) => {
                            bekleyen_ses.insert(deger);
                        }
                        _ => {}
                    }
                }
                let m = Mesaj { no, ad: u.ad.clone(), metin, saat: String::new(), dosya: None, tarih: String::new(), ses };
                yayinla(m, &uzaklar, &mut guvenilir, &mut gecmis, &mut mid, ag);
            }
            SOHBET_ONAY if icerik.len() >= 4 => {
                guvenilir.onay(kimden, u32::from_be_bytes(icerik[0..4].try_into().unwrap()));
            }
            DOSYA if icerik.len() > 3 => {
                let g = &icerik[1..];
                let Some(no) = no_bul(&mut uzaklar, g.get(0..2), &mut guvenilir) else { continue };
                match icerik[0] {
                    dosya::ISTEK if g.len() > 6 => {
                        let rid = u32_al(g, 2);
                        let (kod, fno) = if let Some(f) = istek_gorulen.get(&(no, rid)) {
                            (0u8, *f)
                        } else {
                            let Ok(t) = serde_json::from_slice::<Teklif>(&g[6..]) else { continue };
                            let (izin, azami) = {
                                let a = ortak.ayar.lock();
                                (a.dosya_izin, a.azami_dosya_mb)
                            };
                            let bekleyen_kisi = dosya_kayit.iter().filter(|k| k.gonderen == no && k.durum == DDurum::Bekliyor).count();
                            let bekleyen_top = dosya_kayit.iter().filter(|k| k.durum == DDurum::Bekliyor).count();
                            let u = uzaklar.get_mut(&no).unwrap();
                            if !izin {
                                (1, 0)
                            } else if t.boyut == 0 || t.boyut > azami.saturating_mul(1024 * 1024) {
                                (2, 0)
                            } else if u.son_dosya.is_some_and(|z| simdi.duration_since(z) < Duration::from_secs(20)) || bekleyen_kisi >= 3 || bekleyen_top >= 10 {
                                (3, 0)
                            } else {
                                u.son_dosya = Some(simdi);
                                let fno = sonraki_fno;
                                sonraki_fno += 1;
                                let k = DosyaKaydi { fno, gonderen: no, gonderen_ad: u.ad.clone(), ad: dosya::ad_temizle(&t.ad), boyut: t.boyut, tur: t.tur, durum: DDurum::Bekliyor, depoda: false };
                                let gad = u.ad.clone();
                                if otomatik_resim(&k) {
                                    if let Some(i) = yeni_indirme(Amac::Onizleme, &k) {
                                        indirmeler.push(i);
                                    }
                                }
                                kayit_yay(&k, &uzaklar, ag);
                                dosya_kayit.push(k);
                                ortak.durum.lock().dosyalar = dosya_kayit.clone();
                                istek_gorulen.insert((no, rid), fno);
                                yayinla(Mesaj { no, ad: gad, metin: String::new(), saat: String::new(), dosya: Some(fno), tarih: String::new(), ses: None }, &uzaklar, &mut guvenilir, &mut gecmis, &mut mid, ag);
                                (0, fno)
                            }
                        };
                        let mut v = vec![dosya::CEVAP];
                        v.extend_from_slice(&rid.to_be_bytes());
                        v.push(kod);
                        v.extend_from_slice(&fno.to_be_bytes());
                        ag.yolla(kimden, DOSYA, &v);
                    }
                    dosya::ISTE if g.len() >= 10 => {
                        let fno = u32_al(g, 2);
                        let Some(k) = dosya_kayit.iter().find(|k| k.fno == fno && k.durum == DDurum::Onaylandi) else { continue };
                        if let Some(kay) = kaynaklar.get_mut(&fno) {
                            for c in g[6..].chunks_exact(4).take(64) {
                                let p = u32::from_be_bytes(c.try_into().unwrap());
                                if let Some(veri) = kay.oku(p, &ag.anahtar) {
                                    let mut v = vec![dosya::VER];
                                    v.extend_from_slice(&fno.to_be_bytes());
                                    v.extend_from_slice(&p.to_be_bytes());
                                    v.extend(veri);
                                    ag.yolla(kimden, DOSYA, &v);
                                }
                            }
                        } else if let Some(sahip) = uzaklar.get(&k.gonderen) {
                            // Sahibine ilet: [ISTE][hedef=isteyen][fno][parçalar]
                            let mut v = vec![dosya::ISTE];
                            v.extend_from_slice(&no.to_be_bytes());
                            v.extend_from_slice(&g[2..]);
                            ag.yolla(sahip.adres, DOSYA, &v);
                        }
                    }
                    dosya::VER if g.len() > 12 => {
                        let hedef = u16::from_be_bytes([g[2], g[3]]);
                        let fno = u32_al(g, 4);
                        let p = u32_al(g, 8);
                        if hedef == 0 {
                            for (_, ind) in indirme_besle(&mut indirmeler, fno, p, &g[12..], &ag.anahtar) {
                                if let Some((fno, yol, boyut)) = indirme_bitir(ind, ortak) {
                                    kaynaklar.insert(fno, Kaynak::yeni(yol, boyut, true));
                                    if let Some(k) = dosya_kayit.iter_mut().find(|k| k.fno == fno) {
                                        k.depoda = true;
                                        kayit_yay(k, &uzaklar, ag);
                                    }
                                    ortak.durum.lock().dosyalar = dosya_kayit.clone();
                                }
                            }
                        } else if let Some(u) = uzaklar.get(&hedef) {
                            let mut v = vec![dosya::VER];
                            v.extend_from_slice(&g[4..]);
                            ag.yolla(u.adres, DOSYA, &v);
                        }
                    }
                    _ => {}
                }
            }
            AYRILDI => {
                if let Some(no) = no_bul(&mut uzaklar, icerik.get(0..2), &mut guvenilir) {
                    let u = uzaklar.remove(&no).unwrap();
                    sahip_gitti(no, &mut dosya_kayit, &uzaklar, ag, ortak);
                    { let mut d = ortak.durum.lock(); d.yaz(format!("{} ayrıldı.", u.ad)); katilma_satiri(&mut d, &u.ad, false); }
                    ortak.karistirici.lock().kaldir(no);
                    ortak.zil(false);
                    uyeler_degisti = true;
                }
            }
            _ => {}
        }
    }
}

/// Dosyaların sahibi odadan çıktı: kurucuda saklanmayanlar artık indirilemez.
fn sahip_gitti(no: u16, kayit: &mut [DosyaKaydi], uzaklar: &HashMap<u16, Uzak>, ag: &Ag, ortak: &Ortak) {
    let mut degisti = false;
    for k in kayit.iter_mut().filter(|k| k.gonderen == no && !k.depoda && matches!(k.durum, DDurum::Bekliyor | DDurum::Onaylandi)) {
        k.durum = DDurum::Ulasilamaz;
        let v = kayit_paketi(k);
        for u in uzaklar.values() {
            ag.yolla(u.adres, DOSYA, &v);
        }
        degisti = true;
    }
    if degisti {
        ortak.durum.lock().dosyalar = kayit.to_vec();
    }
}

#[allow(clippy::too_many_arguments)]
fn istemci(
    ortak: &Arc<Ortak>,
    ag: &mut Ag,
    ad: &str,
    benim_id: u64,
    dur: &AtomicBool,
    rx: &Receiver<Komut>,
    olay_rx: &Receiver<Olay>,
    stunlar: &[SocketAddr],
    hafiza: &mut IstemciHafiza,
    baglandi: &mut bool,
) -> Result<(), Hata> {
    let mut adaylar: Vec<SocketAddr> = Vec::new();
    let mut aday_zamani: Option<Instant> = None;
    let mut sunucu: Option<SocketAddr> = None;
    let mut benim_no: u16 = 0;
    let mut son_sunucu = Instant::now();
    let mut son_merhaba = Instant::now() - Duration::from_secs(1);
    let mut son_nabiz = Instant::now();
    let mut son_stun = Instant::now();
    let mut guvenilir = Guvenilir::default();
    let mut sira: u16 = 0;
    let mut ping: u32 = 0;
    let mut merhaba = benim_id.to_be_bytes().to_vec();
    merhaba.extend_from_slice(&SURUM.to_be_bytes());
    merhaba.extend_from_slice(ad.as_bytes());
    let mut buf = vec![0u8; 2048];
    let durum_paketi = |no: u16| {
        let a = ortak.ayar.lock();
        let n = no.to_be_bytes();
        let av = ortak.avatar.lock().0.to_be_bytes();
        let kanal = ortak.kanal.load(Ordering::Relaxed);
        let yayin = ortak.yayinda.load(Ordering::Relaxed) as u8;
        let r = ortak.renk.load(Ordering::Relaxed).to_be_bytes();
        [a.sus as u8, a.sagir as u8, n[0], n[1], av[0], av[1], av[2], av[3], kanal, yayin, r[0], r[1], r[2], r[3]]
    };
    let mut susturuldum = false;
    let mut pacer = Pacer::yeni(3_000_000.0);
    let mut kare_no: u32 = 0;
    let mut yayin_sira: u16 = 0;
    let mut son_yayinda = false;
    let mut yuklenen_avatar: Option<u32> = None;
    let mut istenen_avatar: HashMap<u32, Instant> = HashMap::new();
    let mut birlestirici = crate::avatar::Birlestirici::default();
    loop {
        if dur.load(Ordering::Relaxed) {
            if let Some(s) = sunucu {
                for _ in 0..3 {
                    ag.yolla(s, AYRILDI, &benim_no.to_be_bytes());
                }
            }
            return Ok(());
        }
        while let Ok(o) = olay_rx.try_recv() {
            match o {
                Olay::SunucuAdaylari(a) => {
                    let mut d = ortak.durum.lock();
                    if !*baglandi && matches!(d.asama, Asama::Baglaniyor(_)) && !matches!(&d.asama, Asama::Baglaniyor(m) if m.contains("yeniden")) {
                        d.asama = Asama::Baglaniyor("Oda bulundu, bağlanılıyor…".into());
                    }
                    d.yaz(format!("Oda bulundu ({} aday adres), doğrudan bağlantı deneniyor.", a.len()));
                    adaylar = a;
                    aday_zamani = Some(Instant::now());
                }
                Olay::Hata(e) if sunucu.is_none() => return Err(Hata::Koptu(e)),
                _ => {}
            }
        }
        while let Ok(k) = rx.try_recv() {
            match k {
                Komut::Sohbet(m) => hafiza.bekleyen_sohbet.push_back(m),
                Komut::SesliMesaj(v) => {
                    let deger = crate::avatar::ozet(&v);
                    let ms = crate::ses::sesli_sure(&v);
                    if let Some(s) = sunucu {
                        for p in crate::avatar::parcalar(&v) {
                            hafiza.sohbet_id += 1;
                            let mut b = benim_no.to_be_bytes().to_vec();
                            b.extend_from_slice(&hafiza.sohbet_id.to_be_bytes());
                            b.extend(p);
                            guvenilir.gonder(ag, s, AVATAR, hafiza.sohbet_id, b);
                        }
                    }
                    ortak.durum.lock().avatarlar.insert(deger, Arc::new(v));
                    hafiza.bekleyen_sohbet.push_back(format!("\u{1}SES:{deger:08x}:{ms}"));
                }
                Komut::DosyaGonder(yol) => match dosya::dosya_turu(&yol) {
                    Err(e) => ortak.durum.lock().dosya_uyari = Some(e),
                    Ok((tur, boyut)) => {
                        hafiza.rid += 1;
                        let dad = dosya::ad_temizle(&yol.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
                        let t = Teklif { ad: dad, boyut, tur };
                        hafiza.teklifler.insert(hafiza.rid, (yol, t, Instant::now() - Duration::from_secs(5), 0));
                    }
                },
                Komut::DosyaIndir(fno) => {
                    let k = ortak.durum.lock().dosyalar.iter().find(|k| k.fno == fno).cloned();
                    if let Some(k) = k {
                        if let Some(kay) = hafiza.dosya_kaynak.get(&fno) {
                            yerel_kopyala(kay.yol.clone(), kay.boyut, false, k.ad.clone(), fno, ag.anahtar.clone(), ortak.clone());
                        } else if !hafiza.indirmeler.iter().any(|(a, i)| *a == Amac::Kullanici && i.fno == fno) {
                            if let Some(i) = yeni_indirme(Amac::Kullanici, &k) {
                                hafiza.indirmeler.push(i);
                            }
                        }
                    }
                }
                k => {
                    let Some(s) = sunucu else { continue };
                    match k {
                        Komut::Ses(p) => {
                            if !susturuldum && ortak.kanal.load(Ordering::Relaxed) != KANAL_YOK {
                                sira = sira.wrapping_add(1);
                                ag.yolla(s, SES, &ses_paketi(benim_no, sira, &p));
                            }
                        }
                        Komut::Durum { .. } => ag.yolla(s, DURUM, &durum_paketi(benim_no)),
                        Komut::YayinKare { anahtar, veri, kodlama_ms } => {
                            kare_no = kare_no.wrapping_add(1);
                            for p in crate::ekran::parcala(kare_no, anahtar, kodlama_ms, &veri) {
                                let mut v = benim_no.to_be_bytes().to_vec();
                                v.extend(p);
                                pacer.ekle(s, YAYIN, v);
                            }
                        }
                        Komut::YayinSes(p) => {
                            yayin_sira = yayin_sira.wrapping_add(1);
                            let mut v = benim_no.to_be_bytes().to_vec();
                            v.extend_from_slice(&yayin_sira.to_be_bytes());
                            v.extend(p);
                            ag.yolla(s, YAYIN_SES, &v);
                        }
                        Komut::Izle(yayinci, acik) => {
                            let mut v = benim_no.to_be_bytes().to_vec();
                            v.extend_from_slice(&yayinci.to_be_bytes());
                            v.push(acik as u8);
                            for _ in 0..3 {
                                ag.yolla(s, IZLE, &v);
                            }
                        }
                        Komut::ArkadasDavet { hedef, kod } => {
                            let mut v = benim_no.to_be_bytes().to_vec();
                            v.extend_from_slice(&hedef.to_be_bytes());
                            v.extend_from_slice(kod.as_bytes());
                            for _ in 0..3 {
                                ag.yolla(s, ARKADAS, &v);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        // Bekleyen yazılı mesajları (bağlantı yokken yazılanlar dahil) bağlanınca gönder.
        if let Some(s) = sunucu {
            while let Some(m) = hafiza.bekleyen_sohbet.pop_front() {
                let metin = if sesli_ref(&m).is_some() { m } else { metni_temizle(&m) };
                if metin.is_empty() {
                    continue;
                }
                hafiza.sohbet_id += 1;
                let mut v = benim_no.to_be_bytes().to_vec();
                v.extend_from_slice(&hafiza.sohbet_id.to_be_bytes());
                v.extend_from_slice(metin.as_bytes());
                guvenilir.gonder(ag, s, SOHBET, hafiza.sohbet_id, v);
            }
        }
        // Avatarım değiştiyse (ya da yeni bağlandıysam) kurucuya gönder.
        if let Some(s) = sunucu {
            let (deger, bayt) = ortak.avatar.lock().clone();
            if yuklenen_avatar != Some(deger) {
                yuklenen_avatar = Some(deger);
                if let Some(b) = bayt {
                    for p in crate::avatar::parcalar(&b) {
                        hafiza.sohbet_id += 1;
                        let mut v = benim_no.to_be_bytes().to_vec();
                        v.extend_from_slice(&hafiza.sohbet_id.to_be_bytes());
                        v.extend(p);
                        guvenilir.gonder(ag, s, AVATAR, hafiza.sohbet_id, v);
                    }
                }
                ag.yolla(s, DURUM, &durum_paketi(benim_no));
            }
            // Sohbetteki sesli mesajların verisi bizde yoksa kurucudan iste.
            let eksik: Vec<u32> = {
                let d = ortak.durum.lock();
                d.sohbet.iter().filter_map(|m| m.ses.map(|x| x.0)).filter(|a| !d.avatarlar.contains_key(a)).collect()
            };
            for a in eksik {
                if istenen_avatar.get(&a).is_none_or(|t| t.elapsed() > Duration::from_secs(4)) {
                    istenen_avatar.insert(a, Instant::now());
                    let mut v = benim_no.to_be_bytes().to_vec();
                    v.extend_from_slice(&a.to_be_bytes());
                    ag.yolla(s, AVATAR_ISTE, &v);
                }
            }
        }
        guvenilir.yinele(ag);
        if let Some(s) = sunucu {
            pacer.bosalt(ag);
            let y = ortak.yayinda.load(Ordering::Relaxed);
            if y != son_yayinda {
                son_yayinda = y;
                ag.yolla(s, DURUM, &durum_paketi(benim_no));
            }
            let iste = ortak.izleyici.lock().as_mut().and_then(|i| if i.tik() { Some(i.yayinci) } else { None });
            if let Some(y) = iste {
                let mut v = benim_no.to_be_bytes().to_vec();
                v.extend_from_slice(&y.to_be_bytes());
                ag.yolla(s, ANAHTAR, &v);
            }
        }
        let simdi = Instant::now();
        if let Some(s) = sunucu {
            // Dosya istekleri (cevap gelene kadar saniyede bir, en fazla 10 kez)
            let mut vazgec = Vec::new();
            for (rid, (_, t, son, deneme)) in hafiza.teklifler.iter_mut() {
                if simdi.duration_since(*son) > Duration::from_secs(1) {
                    if *deneme >= 10 {
                        vazgec.push(*rid);
                        continue;
                    }
                    *son = simdi;
                    *deneme += 1;
                    let mut v = vec![dosya::ISTEK];
                    v.extend_from_slice(&benim_no.to_be_bytes());
                    v.extend_from_slice(&rid.to_be_bytes());
                    v.extend(serde_json::to_vec(t).unwrap_or_default());
                    ag.yolla(s, DOSYA, &v);
                }
            }
            for rid in vazgec {
                hafiza.teklifler.remove(&rid);
                ortak.durum.lock().dosya_uyari = Some("Dosya isteği kurucuya ulaşmadı.".into());
            }
            for (fno, parcalar) in indirme_tik(&mut hafiza.indirmeler, ortak) {
                let mut v = vec![dosya::ISTE];
                v.extend_from_slice(&benim_no.to_be_bytes());
                v.extend_from_slice(&fno.to_be_bytes());
                for p in parcalar {
                    v.extend_from_slice(&p.to_be_bytes());
                }
                ag.yolla(s, DOSYA, &v);
            }
        }
        match sunucu {
            None => {
                if let Some(t) = aday_zamani {
                    if simdi.duration_since(t) > Duration::from_secs(20) {
                        return Err(Hata::Koptu("Bağlantı kurulamadı: iki tarafın ağı da doğrudan bağlantıya izin vermiyor. Odayı, ana ekranda \"kurucu için uygun ✅\" yazan arkadaşın kursun ya da ikiniz de Radmin VPN'e girin.".into()));
                    }
                    if simdi.duration_since(son_merhaba) > Duration::from_millis(200) {
                        son_merhaba = simdi;
                        for a in &adaylar {
                            ag.yolla(*a, MERHABA, &merhaba);
                        }
                    }
                }
            }
            Some(s) => {
                if simdi.duration_since(son_nabiz) > Duration::from_secs(1) {
                    son_nabiz = simdi;
                    let mut v = simdi_ms().to_be_bytes().to_vec();
                    v.extend_from_slice(&ping.to_be_bytes());
                    v.extend_from_slice(&benim_no.to_be_bytes());
                    ag.yolla(s, NABIZ, &v);
                }
                if simdi.duration_since(son_sunucu) > Duration::from_secs(10) {
                    return Err(Hata::Koptu("Sunucuyla bağlantı koptu.".into()));
                }
            }
        }
        if simdi.duration_since(son_stun) > Duration::from_secs(20) {
            son_stun = simdi;
            for s in stunlar.iter().take(1) {
                ag.ham(&stun::istek(), *s);
            }
        }

        let Some((tur, icerik, kimden)) = ag.al(&mut buf) else { continue };
        if let Some(s) = sunucu {
            // Kurucu birden çok yoldan (yerel, Radmin, internet) erişilebilir; bağlandıktan hemen sonra
            // atma/kapatma eski bir yoldan gelebilir. Bu paketler de oda anahtarıyla doğrulanmıştır.
            if kimden != s && !matches!(tur, ATILDI | KAPANDI) {
                continue;
            }
        }
        match tur {
            HOSGELDIN if icerik.len() >= 2 => {
                benim_no = u16::from_be_bytes([icerik[0], icerik[1]]);
                if sunucu.is_none() {
                    sunucu = Some(kimden);
                    son_sunucu = Instant::now();
                    let ilk = !*baglandi;
                    *baglandi = true;
                    let yol = if kimden.ip().to_string().starts_with("26.") { " (Radmin üzerinden)" } else if kimden.is_ipv6() { " (IPv6 üzerinden)" } else { "" };
                    *ortak.eski_denendi.lock() = None;
                    let mut d = ortak.durum.lock();
                    d.uyeler.clear(); // yeniden bağlanınca kendini "ayrıldı/katıldı" diye görmesin
                    d.asama = Asama::Odada;
                    d.benim_no = benim_no;
                    d.yaz(format!("Odaya bağlanıldı{yol}."));
                    drop(d);
                    if ilk {
                        ortak.zil(true);
                    }
                    ag.yolla(kimden, DURUM, &durum_paketi(benim_no));
                }
            }
            UYELER => {
                son_sunucu = Instant::now();
                if let Ok(l) = serde_json::from_slice::<Vec<Uye>>(&icerik) {
                    let canli: Vec<u16> = l.iter().map(|u| u.no).collect();
                    let mut d = ortak.durum.lock();
                    let eski: Vec<u16> = d.uyeler.iter().map(|u| u.no).collect();
                    let gidenler: Vec<String> = d.uyeler.iter().filter(|u| !canli.contains(&u.no)).map(|u| u.ad.clone()).collect();
                    let gelenler: Vec<String> = if eski.is_empty() { Vec::new() } else { l.iter().filter(|u| !eski.contains(&u.no)).map(|u| u.ad.clone()).collect() };
                    for ad in &gidenler {
                        d.yaz(format!("{ad} ayrıldı."));
                        katilma_satiri(&mut d, ad, false);
                    }
                    for ad in &gelenler {
                        d.yaz(format!("{ad} katıldı."));
                        katilma_satiri(&mut d, ad, true);
                    }
                    susturuldum = l.iter().any(|u| u.no == benim_no && u.susturuldu);
                    // Henüz bizde olmayan özel avatarları kurucudan iste (5 saniyede bir).
                    let eksik: Vec<u32> = l.iter().map(|u| u.avatar).filter(|a| crate::avatar::ozel_mi(*a) && !d.avatarlar.contains_key(a)).collect();
                    d.uyeler = l;
                    drop(d);
                    for a in eksik {
                        if istenen_avatar.get(&a).is_none_or(|t| t.elapsed() > Duration::from_secs(5)) {
                            istenen_avatar.insert(a, Instant::now());
                            let mut v = benim_no.to_be_bytes().to_vec();
                            v.extend_from_slice(&a.to_be_bytes());
                            ag.yolla(kimden, AVATAR_ISTE, &v);
                        }
                    }
                    {
                        let mut k = ortak.karistirici.lock();
                        let olu: Vec<u16> = k.konusanlar.keys().filter(|n| !canli.contains(n)).copied().collect();
                        for n in olu {
                            k.kaldir(n);
                        }
                    }
                    if !gelenler.is_empty() {
                        ortak.zil(true);
                    }
                    if !gidenler.is_empty() {
                        ortak.zil(false);
                    }
                }
            }
            SES if icerik.len() > 4 => {
                son_sunucu = Instant::now();
                let no = u16::from_be_bytes([icerik[0], icerik[1]]);
                let sira = u16::from_be_bytes([icerik[2], icerik[3]]);
                ortak.durum.lock().konusma.insert(no, Instant::now());
                ortak.karistirici.lock().paket(no, sira, icerik[4..].to_vec());
            }
            NABIZ_CEVAP if icerik.len() >= 8 => {
                son_sunucu = Instant::now();
                let t = u64::from_be_bytes(icerik[0..8].try_into().unwrap());
                ping = simdi_ms().saturating_sub(t) as u32;
                ortak.durum.lock().ping_ms = Some(ping);
            }
            SOHBET_YAYIN if icerik.len() > 4 => {
                son_sunucu = Instant::now();
                let id = u32::from_be_bytes(icerik[0..4].try_into().unwrap());
                ag.yolla(kimden, SOHBET_ONAY, &id.to_be_bytes());
                if hafiza.gorulen_mesaj.insert(id) {
                    if let Ok(m) = serde_json::from_slice::<Mesaj>(&icerik[4..]) {
                        let baskasi = m.no != benim_no;
                        ortak.mesaj_ekle(m);
                        if baskasi {
                            ortak.mesaj_sesi();
                        }
                    }
                }
            }
            SOHBET_ONAY if icerik.len() >= 4 => {
                guvenilir.onay(kimden, u32::from_be_bytes(icerik[0..4].try_into().unwrap()));
            }
            YAYIN if icerik.len() > 12 => {
                son_sunucu = Instant::now();
                let no = u16::from_be_bytes([icerik[0], icerik[1]]);
                let iste = ortak.izleyici.lock().as_mut().filter(|i| i.yayinci == no).map(|i| i.parca(&icerik[2..])).unwrap_or(false);
                if iste {
                    let mut v = benim_no.to_be_bytes().to_vec();
                    v.extend_from_slice(&no.to_be_bytes());
                    ag.yolla(kimden, ANAHTAR, &v);
                }
            }
            YAYIN_SES if icerik.len() > 4 => {
                let no = u16::from_be_bytes([icerik[0], icerik[1]]);
                if ortak.izleyici.lock().as_ref().is_some_and(|i| i.yayinci == no) {
                    let sira = u16::from_be_bytes([icerik[2], icerik[3]]);
                    ortak.karistirici.lock().paket(no + YAYIN_SES_NO, sira, icerik[4..].to_vec());
                }
            }
            ANAHTAR => ortak.anahtar_iste.store(true, Ordering::Relaxed),
            TASI if !icerik.is_empty() => {
                let k = icerik[0];
                let k = if k == KANAL_YOK { KANAL_YOK } else { k.min(KANALLAR.len() as u8 - 1) };
                if ortak.kanal.swap(k, Ordering::Relaxed) != k {
                    ortak.karistirici.lock().temizle();
                    ortak.kanal_sesi();
                    ortak.durum.lock().yaz(format!("Kurucu seni {} kanalına taşıdı.", KANALLAR.get(k as usize).copied().unwrap_or("ses dışı")));
                }
                ag.yolla(kimden, DURUM, &durum_paketi(benim_no));
            }
            ARKADAS => {
                if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&icerik) {
                    if let (Some(kod), Some(ad)) = (v["kod"].as_str(), v["ad"].as_str()) {
                        let mut d = ortak.durum.lock();
                        if !d.oda_davetleri.iter().any(|x| x.0 == kod) {
                            d.oda_davetleri.push((kod.to_string(), ad.to_string()));
                        }
                    }
                }
            }
            AVATAR if icerik.len() > 12 => {
                ag.yolla(kimden, SOHBET_ONAY, &icerik[0..4]);
                let g = &icerik[4..];
                let deger = u32_al(g, 0);
                if crate::avatar::ozel_mi(deger) && !ortak.durum.lock().avatarlar.contains_key(&deger) {
                    if let Some(b) = birlestirici.ekle(deger, u16::from_be_bytes([g[4], g[5]]), u16::from_be_bytes([g[6], g[7]]), &g[8..]) {
                        let mut d = ortak.durum.lock();
                        if d.avatarlar.len() > 600 {
                            d.avatarlar.clear();
                        }
                        d.avatarlar.insert(deger, Arc::new(b));
                    }
                }
            }
            DOSYA if !icerik.is_empty() => {
                son_sunucu = Instant::now();
                let g = &icerik[1..];
                match icerik[0] {
                    dosya::CEVAP if g.len() >= 9 => {
                        let rid = u32_al(g, 0);
                        let fno = u32_al(g, 5);
                        if let Some((yol, t, _, _)) = hafiza.teklifler.remove(&rid) {
                            let uyari = match g[4] {
                                0 => {
                                    let mut kay = Kaynak::yeni(yol, t.boyut, false);
                                    if t.tur == Tur::Resim && t.boyut <= dosya::OTOMATIK_RESIM {
                                        if let Some(b) = kay.hepsi(&ag.anahtar) {
                                            ortak.durum.lock().resimler.insert(fno, Arc::new(b));
                                        }
                                    }
                                    hafiza.dosya_kaynak.insert(fno, kay);
                                    None
                                }
                                1 => Some("Kurucu bu odada dosya paylaşımını kapattı."),
                                2 => Some("Dosya, kurucunun izin verdiği boyuttan büyük."),
                                _ => Some("Yavaş mod: biraz bekleyip tekrar dene (kişi başı en fazla 3 bekleyen istek, 20 saniyede bir)."),
                            };
                            if let Some(u) = uyari {
                                ortak.durum.lock().dosya_uyari = Some(u.into());
                            }
                        }
                    }
                    dosya::KAYIT => {
                        if let Ok(k) = serde_json::from_slice::<DosyaKaydi>(g) {
                            let mut d = ortak.durum.lock();
                            if k.durum == DDurum::Reddedildi {
                                d.resimler.remove(&k.fno);
                            }
                            let resim_gerek = k.durum == DDurum::Onaylandi && otomatik_resim(&k) && !d.resimler.contains_key(&k.fno) && !hafiza.dosya_kaynak.contains_key(&k.fno);
                            match d.dosyalar.iter_mut().find(|x| x.fno == k.fno) {
                                Some(x) => *x = k.clone(),
                                None => d.dosyalar.push(k.clone()),
                            }
                            while d.dosyalar.len() > 60 {
                                d.dosyalar.remove(0);
                            }
                            drop(d);
                            if resim_gerek && !hafiza.indirmeler.iter().any(|(a, i)| *a == Amac::Resim && i.fno == k.fno) {
                                if let Some(i) = yeni_indirme(Amac::Resim, &k) {
                                    hafiza.indirmeler.push(i);
                                }
                            }
                        }
                    }
                    dosya::ISTE if g.len() >= 10 => {
                        let hedef = [g[0], g[1]];
                        let fno = u32_al(g, 2);
                        if let Some(kay) = hafiza.dosya_kaynak.get_mut(&fno) {
                            for c in g[6..].chunks_exact(4).take(64) {
                                let p = u32::from_be_bytes(c.try_into().unwrap());
                                if let Some(veri) = kay.oku(p, &ag.anahtar) {
                                    let mut v = vec![dosya::VER];
                                    v.extend_from_slice(&benim_no.to_be_bytes());
                                    v.extend_from_slice(&hedef);
                                    v.extend_from_slice(&fno.to_be_bytes());
                                    v.extend_from_slice(&p.to_be_bytes());
                                    v.extend(veri);
                                    ag.yolla(kimden, DOSYA, &v);
                                }
                            }
                        }
                    }
                    dosya::VER if g.len() > 8 => {
                        let fno = u32_al(g, 0);
                        let p = u32_al(g, 4);
                        for (_, ind) in indirme_besle(&mut hafiza.indirmeler, fno, p, &g[8..], &ag.anahtar) {
                            indirme_bitir(ind, ortak);
                        }
                    }
                    _ => {}
                }
            }
            KAPANDI => {
                ortak.zil(false);
                return Err(Hata::Kalici("Sunucu odayı kapattı.".into()));
            }
            DOLU => return Err(Hata::Kalici("Oda dolu.".into())),
            ATILDI => {
                ortak.zil(false);
                return Err(Hata::Kalici(if icerik.first() == Some(&1) {
                    "Bu sunucudan yasaklandın.".into()
                } else {
                    "Kurucu seni odadan attı. Kodla yeniden girebilirsin.".into()
                }));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::ortak::{CanliAyar, ISTATISTIK};
    use crate::ses::Kodlayici;

    fn ayar() -> CanliAyar {
        CanliAyar { sus: false, sagir: false, gurultu: true, yanki: true, esik_db: -50.0, giris_kazanc: 1.0, cikis_ses: 1.0, kendini_duy: false, bas_konus: false, bas_konus_tus: 0x56, kisi_ses: HashMap::new(), dosya_izin: true, azami_dosya_mb: 2048 }
    }

    fn ozet(o: &Ortak) -> String {
        let d = o.durum.lock();
        format!("{:?} {:?}", d.asama, d.gunluk)
    }

    fn bekle(sure: u64, mut f: impl FnMut() -> bool) -> bool {
        let b = Instant::now();
        while b.elapsed() < Duration::from_secs(sure) {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    fn oda(ad: &str) -> (Arc<Ortak>, Oturum, String) {
        let h = Arc::new(Ortak::yeni(ayar()));
        let kod = crate::sifre::yeni_kod();
        let s = baslat(h.clone(), Rol::Sunucu, kod.clone(), ad.into(), 16);
        assert!(bekle(10, || h.durum.lock().asama == Asama::Odada));
        assert!(bekle(15, || h.durum.lock().gunluk.iter().any(|s| s.contains("panoda açık"))), "pano açılmadı");
        (h, s, kod)
    }

    fn katil(kod: &str, ad: &str) -> (Arc<Ortak>, Oturum) {
        let c = Arc::new(Ortak::yeni(ayar()));
        let o = baslat(c.clone(), Rol::Istemci, kod.into(), ad.into(), 16);
        let ok = bekle(40, || c.durum.lock().asama == Asama::Odada);
        assert!(ok, "{ad} bağlanamadı: {:?} {:?}", c.durum.lock().asama, c.durum.lock().gunluk);
        (c, o)
    }

    /// Kulaklığın yaptığı gibi her 20 ms'de bir kare çeker; boş (sessiz) kare sayısını döndürür.
    fn dinle(o: &Ortak, sure_ms: u64) -> (usize, usize) {
        let a = ayar();
        let (mut dolu, mut bos) = (0, 0);
        let bas = Instant::now();
        let mut kare = 0u64;
        while bas.elapsed() < Duration::from_millis(sure_ms) {
            let mut k = o.karistirici.lock();
            let enerji: f32 = (0..960).map(|_| k.bir_ornek(&a).abs()).sum();
            drop(k);
            if enerji > 1.0 { dolu += 1 } else { bos += 1 }
            kare += 1;
            let hedef = bas + Duration::from_millis(kare * 20);
            if let Some(b) = hedef.checked_duration_since(Instant::now()) {
                std::thread::sleep(b);
            }
        }
        (dolu, bos)
    }

    fn konus(o: &Ortak, sure_ms: u64) {
        let mut k = Kodlayici::yeni();
        let bas = Instant::now();
        let mut n = 0u64;
        while bas.elapsed() < Duration::from_millis(sure_ms) {
            let kare: Vec<f32> = (0..960).map(|i| ((i as f32 + n as f32 * 960.0) * 0.05).sin() * 0.3).collect();
            o.gonder(Komut::Ses(k.kodla(&kare).unwrap()));
            n += 1;
            let hedef = bas + Duration::from_millis(n * 20);
            if let Some(b) = hedef.checked_duration_since(Instant::now()) {
                std::thread::sleep(b);
            }
        }
    }

    fn sayac() -> [u64; 6] {
        let s = &ISTATISTIK;
        [&s.normal, &s.fec, &s.plc, &s.bos, &s.gec, &s.atlanan].map(|a| a.load(Ordering::Relaxed))
    }

    /// Gerçek internet: ntfy panosu + STUN + aynı bilgisayarda iki uç; ses, sohbet, atma.
    /// Atılan kodla geri girer; yasaklanan (aynı IP'den yeni kimlikle bile) giremez; yasak kaldırılınca girer.
    #[test]
    #[ignore]
    fn canli_at_yasakla() {
        let (h, _s, kod) = oda("Kurucu");
        let (c, _i) = katil(&kod, "Yaramaz");
        h.gonder(Komut::At(1));
        assert!(bekle(5, || matches!(&c.durum.lock().asama, Asama::Hata(e) if e.contains("attı"))), "atılmadı: {} || {}", ozet(&c), ozet(&h));
        let (c2, _i2) = katil(&kod, "Yaramaz");
        let no = c2.durum.lock().benim_no;
        println!("atılan geri girdi (no {no})");
        h.gonder(Komut::Yasakla(no));
        assert!(bekle(5, || matches!(&c2.durum.lock().asama, Asama::Hata(e) if e.contains("yasaklandın"))), "yasaklanmadı: no {no} {} || {}", ozet(&c2), ozet(&h));
        assert_eq!(h.durum.lock().yasaklar.len(), 1);
        // Yeni kimlikle aynı IP'den dene: girememeli
        let c3 = Arc::new(Ortak::yeni(ayar()));
        let _o3 = baslat(c3.clone(), Rol::Istemci, kod.clone(), "Yaramaz2".into(), 16);
        assert!(bekle(40, || matches!(&c3.durum.lock().asama, Asama::Hata(_) | Asama::Odada)));
        assert!(matches!(&c3.durum.lock().asama, Asama::Hata(e) if e.contains("yasaklandın")), "IP yasağı çalışmadı: {:?}", c3.durum.lock().asama);
        println!("yasaklı yeni kimlikle giremedi");
        let sira = h.durum.lock().yasaklar[0].0;
        h.gonder(Komut::YasakKaldir(sira));
        assert!(bekle(3, || h.durum.lock().yasaklar.is_empty()));
        let (_c4, _i4) = katil(&kod, "Affedilen");
        println!("yasak kaldırılınca girdi");
    }

    /// Kurucu düşer (program kapanır), 20 sn sonra aynı kodla yeniden açar: katılan kendiliğinden geri gelir.
    #[test]
    #[ignore]
    fn canli_kurucu_dusup_geri_gelir() {
        let (h, s, kod) = oda("Kurucu");
        let (c, _i) = katil(&kod, "Bekleyen");
        let g0 = crate::sinyal::SUREC_GONDERIM.load(Ordering::Relaxed);
        println!("oda kurma + katılma: {g0} gönderim");
        h.sessiz_kapat.store(true, Ordering::Relaxed);
        drop(s); // kurucu "kapattım" demeden düştü
        assert!(bekle(15, || matches!(&c.durum.lock().asama, Asama::Baglaniyor(_) | Asama::Hata(_))), "kopuş görülmedi");
        println!("katılan durumu: {:?}", c.durum.lock().asama);
        std::thread::sleep(Duration::from_secs(20));
        let g1 = crate::sinyal::SUREC_GONDERIM.load(Ordering::Relaxed);
        println!("kurucu yokken 20 sn bekleme: {} gönderim", g1 - g0);
        assert!(g1 - g0 <= 1, "beklerken gönderim harcanıyor");
        let h2 = Arc::new(Ortak::yeni(ayar()));
        let _s2 = baslat(h2.clone(), Rol::Sunucu, kod.clone(), "Kurucu".into(), 16);
        let t = Instant::now();
        assert!(bekle(90, || c.durum.lock().asama == Asama::Odada && h2.durum.lock().uyeler.len() == 2), "geri bağlanmadı: {}", ozet(&c));
        println!("kurucu geri gelince {:?} içinde yeniden bağlandı", t.elapsed());
        println!("geri gelme: {} gönderim", crate::sinyal::SUREC_GONDERIM.load(Ordering::Relaxed) - g1);
        drop(h);
    }

    /// Kalıcı susturma, alt kanal ve avatar dağıtımı.
    #[test]
    #[ignore]
    fn canli_tasi_ve_renk() {
        let (h, _s, kod) = oda("Kurucu");
        let (a, _ia) = katil(&kod, "Ali");
        assert!(bekle(5, || h.durum.lock().uyeler.len() == 2));
        let no_a = a.durum.lock().benim_no;
        // İsim rengi kurucuya ulaşır; sunucu adı katılana ulaşır
        a.renk.store(0x01ff0000, Ordering::Relaxed);
        a.gonder(Komut::Durum { sus: false, sagir: false });
        assert!(bekle(5, || h.durum.lock().uyeler.iter().any(|u| u.no == no_a && u.renk == 0x01ff0000)), "renk ulaşmadı");
        // Kurucu taşır
        h.gonder(Komut::Tasi(no_a, 2));
        assert!(bekle(5, || a.kanal.load(Ordering::Relaxed) == 2), "taşınmadı");
        assert!(bekle(5, || h.durum.lock().uyeler.iter().any(|u| u.no == no_a && u.kanal == 2)));
        h.gonder(Komut::Tasi(no_a, KANAL_YOK));
        assert!(bekle(5, || a.kanal.load(Ordering::Relaxed) == KANAL_YOK), "sesten çıkarılmadı");
        assert!(bekle(5, || h.durum.lock().uyeler.iter().any(|u| u.no == no_a && u.kanal == KANAL_YOK)));
        println!("renk, taşıma, sesten çıkarma tamam");
    }

    #[test]
    #[ignore]
    fn canli_sustur_kanal_avatar() {
        let (h, _s, kod) = oda("Kurucu");
        let (a, _ia) = katil(&kod, "Ali");
        let (b, _ib) = katil(&kod, "Bora");
        assert!(bekle(5, || h.durum.lock().uyeler.len() == 3 && b.durum.lock().uyeler.len() == 3));
        let no_a = a.durum.lock().benim_no;
        // Avatar: Ali özel resim koyar, Bora kurucudan alır
        let resim: Vec<u8> = (0..20_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let deger = crate::avatar::ozet(&resim);
        *a.avatar.lock() = (deger, Some(Arc::new(resim.clone())));
        assert!(bekle(10, || b.durum.lock().avatarlar.get(&deger).map(|v| v.as_slice() == resim.as_slice()).unwrap_or(false)), "avatar Bora'ya ulaşmadı: {}", ozet(&b));
        assert!(b.durum.lock().uyeler.iter().any(|u| u.no == no_a && u.avatar == deger));
        println!("avatar ulaştı");
        // Kalıcı susturma: Ali'nin sesi Bora'ya gitmemeli
        h.gonder(Komut::Sustur(no_a, true));
        assert!(bekle(5, || a.durum.lock().uyeler.iter().any(|u| u.no == no_a && u.susturuldu)), "Ali susturulduğunu görmedi");
        b.karistirici.lock().temizle();
        konus(&a, 600);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!b.karistirici.lock().konusanlar.contains_key(&no_a), "susturulan kişinin sesi iletildi");
        println!("susturulan sesi iletilmedi");
        h.gonder(Komut::Sustur(no_a, false));
        assert!(bekle(5, || a.durum.lock().uyeler.iter().any(|u| u.no == no_a && !u.susturuldu)));
        konus(&a, 600);
        assert!(bekle(2, || b.karistirici.lock().konusanlar.contains_key(&no_a)), "susturma kaldırılınca ses gitmedi");
        println!("susturma kaldırılınca ses gitti");
        // Kanal: Bora kanal 2'ye geçer; Ali'nin sesi ona gitmemeli, kurucuya gitmeli
        b.kanal.store(2, Ordering::Relaxed);
        b.gonder(Komut::Durum { sus: false, sagir: false });
        let no_b = b.durum.lock().benim_no;
        assert!(bekle(5, || h.durum.lock().uyeler.iter().any(|u| u.no == no_b && u.kanal == 2)), "kanal değişikliği kurucuya ulaşmadı");
        b.karistirici.lock().temizle();
        h.karistirici.lock().temizle();
        konus(&a, 600);
        std::thread::sleep(Duration::from_millis(300));
        assert!(!b.karistirici.lock().konusanlar.contains_key(&no_a), "başka kanaldaki ses geldi");
        assert!(h.karistirici.lock().konusanlar.contains_key(&no_a), "aynı kanaldaki kurucu sesi almadı");
        println!("kanallar ayrı");
        // Susturma çıkıp girince sürer
        h.gonder(Komut::Sustur(no_a, true));
        assert!(bekle(3, || h.durum.lock().susturulanlar.len() == 1));
        drop(_ia);
        assert!(bekle(5, || h.durum.lock().uyeler.len() == 2));
        let (a2, _ia2) = katil(&kod, "Ali");
        let no_a2 = a2.durum.lock().benim_no;
        assert!(bekle(5, || a2.durum.lock().uyeler.iter().any(|u| u.no == no_a2 && u.susturuldu)), "yeniden girince susturma kalktı");
        println!("susturma yeniden girişte sürdü");
    }

    /// Kalıcı sunucu: geçmiş yalnızca kurucuda; yeniden (yeni kodla) açınca paylaşılır, silinince herkesten gider.
    #[test]
    #[ignore]
    fn canli_kalici_sunucu() {
        let kok = std::env::temp_dir().join(format!("sc-kalici-{}", rand::random::<u32>()));
        std::env::set_var("APPDATA", &kok);
        let metinler = |o: &Arc<Ortak>| o.durum.lock().sohbet.iter().filter(|m| m.no != crate::ortak::SISTEM_NO).map(|m| m.metin.clone()).collect::<Vec<_>>();
        let mut sv = crate::sunucular::Sunucu::yeni("Deneme".into());
        // 1. açılış
        let h = Arc::new(Ortak::yeni(ayar()));
        *h.sunucu.lock() = Some(sv.clone());
        let s1 = baslat(h.clone(), Rol::Sunucu, sv.kod.clone(), "Kurucu".into(), 16);
        assert!(bekle(10, || h.durum.lock().asama == Asama::Odada));
        let (a, ia) = katil(&sv.kod, "Ali");
        a.gonder(Komut::Sohbet("eski mesaj".into()));
        assert!(bekle(5, || metinler(&h).len() == 1));
        h.gonder(Komut::Sohbet("kurucudan".into()));
        assert!(bekle(5, || metinler(&a).len() == 2 && metinler(&h).len() == 2));
        assert!(!kok.join("SoundCarrier").join("gecmis").read_dir().unwrap().any(|e| !e.unwrap().file_name().to_string_lossy().starts_with("s-")), "katılan diske yazdı");
        drop(ia);
        drop(s1);
        std::thread::sleep(Duration::from_millis(800));
        assert!(sv.gecmis_boyutu() > 0, "kurucuda geçmiş yazılmadı");
        println!("geçmiş kurucuda: {} bayt", sv.gecmis_boyutu());
        // 2. açılış: yeni kod, paylaş açık
        sv.kod = crate::sifre::yeni_kod();
        sv.paylas = true;
        let h = Arc::new(Ortak::yeni(ayar()));
        *h.sunucu.lock() = Some(sv.clone());
        let s2 = baslat(h.clone(), Rol::Sunucu, sv.kod.clone(), "Kurucu".into(), 16);
        assert!(bekle(10, || h.durum.lock().asama == Asama::Odada));
        assert_eq!(metinler(&h), vec!["eski mesaj", "kurucudan"]);
        let (b, _ib) = katil(&sv.kod, "Bora");
        assert!(bekle(5, || metinler(&b) == vec!["eski mesaj", "kurucudan"]), "eski sohbet paylaşılmadı: {:?}", metinler(&b));
        assert!(b.durum.lock().sohbet.iter().all(|m| !m.tarih.is_empty()));
        println!("yeni kodla girene eski sohbet geldi");
        // Herkesten sil
        h.gonder(Komut::SohbetSil);
        assert!(bekle(5, || metinler(&b).is_empty() && metinler(&h).is_empty()), "silinmedi: {:?}", metinler(&b));
        drop(s2);
        std::thread::sleep(Duration::from_millis(800));
        // 3. açılış: paylaşma kapalı, geçmiş boş olmalı
        b.gonder(Komut::Sohbet("x".into()));
        sv.kod = crate::sifre::yeni_kod();
        sv.paylas = false;
        let h = Arc::new(Ortak::yeni(ayar()));
        *h.sunucu.lock() = Some(sv.clone());
        let _s3 = baslat(h.clone(), Rol::Sunucu, sv.kod.clone(), "Kurucu".into(), 16);
        assert!(bekle(10, || h.durum.lock().asama == Asama::Odada));
        assert!(metinler(&h).is_empty(), "silinen geçmiş geri geldi: {:?}", metinler(&h));
        println!("silme kalıcı");
        let _ = std::fs::remove_dir_all(&kok);
    }

    /// Sesli mesaj: Ali kaydeder, Bora sohbette görür ve verisini kurucudan alır; kurucu diske yazar.
    #[test]
    #[ignore]
    fn canli_sesli_mesaj() {
        let kok = std::env::temp_dir().join(format!("sc-sesli-{}", rand::random::<u32>()));
        std::env::set_var("APPDATA", &kok);
        let sv = crate::sunucular::Sunucu::yeni("Deneme".into());
        let h = Arc::new(Ortak::yeni(ayar()));
        *h.sunucu.lock() = Some(sv.clone());
        let _s = baslat(h.clone(), Rol::Sunucu, sv.kod.clone(), "Kurucu".into(), 16);
        assert!(bekle(10, || h.durum.lock().asama == Asama::Odada));
        let (a, _ia) = katil(&sv.kod, "Ali");
        let (b, _ib) = katil(&sv.kod, "Bora");
        assert!(bekle(5, || b.durum.lock().uyeler.len() == 3));
        let ornek: Vec<f32> = (0..48000 * 20).map(|i| (i as f32 * 0.03).sin() * 0.3 * ((i / 4800) % 2) as f32).collect();
        let v = crate::ses::sesli_kodla(&ornek);
        println!("20 sn sesli mesaj: {} KB", v.len() / 1024);
        let deger = crate::avatar::ozet(&v);
        a.gonder(Komut::SesliMesaj(v.clone()));
        assert!(bekle(10, || b.durum.lock().sohbet.iter().any(|m| m.ses == Some((deger, 20000)))), "mesaj gelmedi");
        assert!(bekle(15, || b.durum.lock().avatarlar.get(&deger).is_some_and(|x| **x == v)), "ses verisi Bora'ya ulaşmadı");
        println!("Bora sesi aldı");
        assert!(bekle(5, || sv.ses_oku(deger).is_some_and(|x| x == v)), "kurucu diske yazmadı");
        // Kurucunun gönderdiği
        let v2 = crate::ses::sesli_kodla(&ornek[..48000 * 3]);
        let d2 = crate::avatar::ozet(&v2);
        h.gonder(Komut::SesliMesaj(v2.clone()));
        assert!(bekle(15, || a.durum.lock().avatarlar.get(&d2).is_some_and(|x| **x == v2)), "kurucunun sesli mesajı ulaşmadı");
        println!("sesli mesaj testi tamam");
        let _ = std::fs::remove_dir_all(&kok);
    }

    /// Ekran paylaşımı: Ali yayın yapar; kurucu ve Bora (kurucu üzerinden) görüntüyü çözer.
    #[test]
    #[ignore]
    fn canli_yayin() {
        use openh264::encoder::{Encoder, EncoderConfig, UsageType};
        use openh264::formats::YUVSlices;
        use openh264::OpenH264API;
        let (h, _s, kod) = oda("Kurucu");
        let (a, _ia) = katil(&kod, "Ali");
        let (b, _ib) = katil(&kod, "Bora");
        assert!(bekle(5, || h.durum.lock().uyeler.len() == 3 && b.durum.lock().uyeler.len() == 3));
        let no_a = a.durum.lock().benim_no;
        a.yayinda.store(true, Ordering::Relaxed);
        assert!(bekle(5, || b.durum.lock().uyeler.iter().any(|u| u.no == no_a && u.yayinda)), "yayında bilgisi gelmedi");
        *h.izleyici.lock() = Some(crate::ekran::Izleyici::yeni(no_a));
        h.gonder(Komut::Izle(no_a, true));
        *b.izleyici.lock() = Some(crate::ekran::Izleyici::yeni(no_a));
        b.gonder(Komut::Izle(no_a, true));
        std::thread::sleep(Duration::from_millis(500));
        let (w, hh) = (1280usize, 720usize);
        let cfg = EncoderConfig::new().usage_type(UsageType::CameraVideoRealTime).bitrate(openh264::encoder::BitRate::from_bps(3_000_000));
        let mut enc = Encoder::with_api_config(OpenH264API::from_source(), cfg).unwrap();
        let mut ilk_anahtar = true;
        for f in 0..120usize {
            let y: Vec<u8> = (0..w * hh).map(|i| ((i % w + f * 4) ^ (i / w)) as u8).collect();
            let u = vec![128u8; w * hh / 4];
            let v = vec![(f * 2) as u8; w * hh / 4];
            if a.anahtar_iste.swap(false, Ordering::Relaxed) || ilk_anahtar {
                enc.force_intra_frame();
                ilk_anahtar = false;
            }
            let bs = enc.encode(&YUVSlices::new((&y, &u, &v), (w, hh), (w, w / 2, w / 2))).unwrap();
            let anahtar = matches!(bs.frame_type(), openh264::encoder::FrameType::IDR | openh264::encoder::FrameType::I);
            a.gonder(Komut::YayinKare { anahtar, veri: bs.to_vec(), kodlama_ms: 5 });
            std::thread::sleep(Duration::from_millis(33));
        }
        std::thread::sleep(Duration::from_millis(800));
        for (ad, o) in [("kurucu", &h), ("Bora", &b)] {
            let i = o.izleyici.lock();
            let i = i.as_ref().unwrap();
            let ist = i.ist.lock().clone();
            let sayac = i.goruntu.lock().as_ref().map(|g| (g.w, g.h, g.sayac));
            println!("{ad}: görüntü {sayac:?} · kayıp {} · çözme {:.1} ms · hatalar {:?}", ist.kayip, ist.cozme_ms, ist.hatalar);
            let (gw, gh, n) = sayac.expect("hiç kare çözülmedi");
            assert_eq!((gw, gh), (w, hh));
            assert!(n >= 100, "{ad}: yalnızca {n} kare çözüldü");
        }
        // Yayın biter: izleyici listesi temizlenir
        a.yayinda.store(false, Ordering::Relaxed);
        assert!(bekle(5, || b.durum.lock().uyeler.iter().any(|u| u.no == no_a && !u.yayinda)), "yayın bitti bilgisi gelmedi");
        println!("yayın testi tamam");
    }

    /// Dosya: A gönderir, kurucu onaylar (gönderende kalsın / bende saklansın), B indirir; baytlar aynı mı?
    #[test]
    #[ignore]
    fn canli_dosya() {
        let (h, _s, kod) = oda("Kurucu");
        let (a, _ia) = katil(&kod, "Gonderen");
        let (b, _ib) = katil(&kod, "Indiren");
        let mut veri = vec![0x89u8, b'P', b'N', b'G', 13, 10, 26, 10];
        veri.extend((0..3_000_000u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8));
        let yol = std::env::temp_dir().join(format!("sc-deneme-{}.png", rand::random::<u32>()));
        std::fs::write(&yol, &veri).unwrap();
        for (tur, sakla) in [("gönderende kalsın", false), ("bende saklansın", true)] {
            let onceki = h.durum.lock().dosyalar.len();
            a.gonder(Komut::DosyaGonder(yol.clone()));
            assert!(bekle(10, || h.durum.lock().dosyalar.len() == onceki + 1), "istek kurucuya ulaşmadı");
            let fno = h.durum.lock().dosyalar.last().unwrap().fno;
            assert!(bekle(5, || b.durum.lock().dosyalar.iter().any(|k| k.fno == fno && k.durum == DDurum::Bekliyor)), "istek herkese görünmedi");
            assert!(!b.durum.lock().resimler.contains_key(&fno), "onaysız resim indirildi");
            h.gonder(Komut::DosyaKarar { fno, onay: true, sakla });
            if sakla {
                assert!(bekle(60, || h.durum.lock().dosyalar.iter().any(|k| k.fno == fno && k.depoda)), "kurucu deposuna inmedi");
            }
            let t0 = Instant::now();
            assert!(bekle(10, || b.durum.lock().dosyalar.iter().any(|k| k.fno == fno && k.durum == DDurum::Onaylandi)));
            b.gonder(Komut::DosyaIndir(fno));
            assert!(bekle(90, || b.durum.lock().indirilen.contains_key(&fno)), "indirme bitmedi ({tur}): {:?} {:?}", b.durum.lock().ilerleme, b.durum.lock().dosya_uyari);
            let inen = b.durum.lock().indirilen[&fno].clone();
            let sure = t0.elapsed().as_secs_f32();
            assert_eq!(std::fs::read(&inen).unwrap(), veri, "inen dosya farklı ({tur})");
            println!("{tur}: 3 MB {sure:.1} sn ({:.1} Mbit/s)", 24.0 / sure);
            let _ = std::fs::remove_file(inen);
            std::thread::sleep(Duration::from_secs(21)); // yavaş mod
        }
        // Reddedilen: kimseye inmez
        a.gonder(Komut::DosyaGonder(yol.clone()));
        assert!(bekle(10, || h.durum.lock().dosyalar.iter().filter(|k| k.durum == DDurum::Bekliyor).count() == 1));
        let fno = h.durum.lock().dosyalar.last().unwrap().fno;
        h.gonder(Komut::DosyaKarar { fno, onay: false, sakla: false });
        assert!(bekle(5, || b.durum.lock().dosyalar.iter().any(|k| k.fno == fno && k.durum == DDurum::Reddedildi)));
        assert!(!h.durum.lock().resimler.contains_key(&fno) && !b.durum.lock().resimler.contains_key(&fno));
        // exe gönderilemez
        let exe = std::env::temp_dir().join("sc-deneme.png");
        std::fs::write(&exe, [b"MZ".as_slice(), &[0x90, 0], b"sahte"].concat()).unwrap();
        a.gonder(Komut::DosyaGonder(exe.clone()));
        assert!(bekle(3, || a.durum.lock().dosya_uyari.is_some()), "exe engellenmedi");
        let _ = std::fs::remove_file(exe);
        let _ = std::fs::remove_file(yol);
    }

    #[test]
    #[ignore]
    fn canli_iki_uc() {
        let (h, _s, kod) = oda("Ev");
        let t0 = Instant::now();
        let (c, _i) = katil(&kod, "Misafir");
        println!("bağlanma süresi: {:?}", t0.elapsed());
        assert!(bekle(5, || h.durum.lock().uyeler.len() == 2 && c.durum.lock().uyeler.len() == 2));
        // ses iki yönde
        let h2 = h.clone();
        let t = std::thread::spawn(move || konus(&h2, 1000));
        konus(&c, 1000);
        t.join().unwrap();
        assert!(bekle(2, || h.karistirici.lock().konusanlar.contains_key(&1)), "sunucu sesi almadı");
        assert!(bekle(2, || c.karistirici.lock().konusanlar.contains_key(&0)), "istemci sesi almadı");
        // sohbet iki yönde
        c.gonder(Komut::Sohbet("merhaba sunucu".into()));
        h.gonder(Komut::Sohbet("hoş geldin".into()));
        assert!(bekle(3, || h.durum.lock().sohbet.iter().filter(|m| m.no != crate::ortak::SISTEM_NO).count() == 2 && c.durum.lock().sohbet.iter().filter(|m| m.no != crate::ortak::SISTEM_NO).count() == 2), "sohbet ulaşmadı: {:?} / {:?}", h.durum.lock().sohbet, c.durum.lock().sohbet);
        // atma
        h.gonder(Komut::At(1));
        assert!(bekle(3, || matches!(&c.durum.lock().asama, Asama::Hata(m) if m.contains("attı"))), "atılma görülmedi: {:?}", c.durum.lock().asama);
        assert!(bekle(3, || h.durum.lock().uyeler.len() == 1));
        // atılan aynı kimlikle değil, yeni oturumla girebilir mi? (yeni kimlik = yeni kişi, girebilir)
        println!("sohbet: {:?}", h.durum.lock().sohbet.iter().map(|m| format!("{}: {}", m.ad, m.metin)).collect::<Vec<_>>());
    }

    /// Paket kaybı ve titreme altında ses: her durumda boş kare oranını ölçer.
    #[test]
    #[ignore]
    fn canli_kayip_titreme() {
        let (h, _s, kod) = oda("Ev");
        let (c, _i) = katil(&kod, "Misafir");
        assert!(bekle(5, || h.durum.lock().uyeler.len() == 2));
        for (kayip, titreme) in [(0.0, 0), (0.05, 0), (0.10, 0), (0.20, 0), (0.0, 40), (0.0, 80), (0.05, 60)] {
            *h.bozucu.lock() = crate::ortak::Bozucu { kayip, titreme_ms: titreme, kesik: false };
            let once = sayac();
            let c2 = c.clone();
            let t = std::thread::spawn(move || konus(&c2, 4000));
            std::thread::sleep(Duration::from_millis(300));
            let (dolu, bos) = dinle(&h, 3400);
            t.join().unwrap();
            let s = sayac();
            let fark: Vec<u64> = s.iter().zip(once).map(|(a, b)| a - b).collect();
            println!(
                "kayıp %{:>2} titreme {:>2} ms → duyulan kare {:>3}, sessiz {:>2} ({:.1}%) | normal {} fec {} plc {} boş {} geç {} atlanan {}",
                (kayip * 100.0) as u32, titreme, dolu, bos, bos as f64 * 100.0 / (dolu + bos) as f64, fark[0], fark[1], fark[2], fark[3], fark[4], fark[5]
            );
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// Bağlantı 15 s tamamen kesilir, sonra geri gelir: katılan kendiliğinden geri bağlanmalı, sohbet korunmalı.
    #[test]
    #[ignore]
    fn canli_yeniden_baglanma() {
        let (h, _s, kod) = oda("Ev");
        let (c, _i) = katil(&kod, "Misafir");
        c.gonder(Komut::Sohbet("kopmadan önce".into()));
        assert!(bekle(3, || h.durum.lock().sohbet.iter().filter(|m| m.no != crate::ortak::SISTEM_NO).count() == 1));
        h.bozucu.lock().kesik = true;
        c.bozucu.lock().kesik = true;
        assert!(bekle(15, || matches!(c.durum.lock().asama, Asama::Baglaniyor(_))), "kopma fark edilmedi");
        c.gonder(Komut::Sohbet("koptuktan sonra yazdım".into()));
        std::thread::sleep(Duration::from_secs(4));
        h.bozucu.lock().kesik = false;
        c.bozucu.lock().kesik = false;
        let t = Instant::now();
        assert!(bekle(60, || c.durum.lock().asama == Asama::Odada), "geri bağlanamadı: {:?}", c.durum.lock().gunluk);
        println!("geri bağlanma süresi: {:?}", t.elapsed());
        assert!(bekle(5, || h.durum.lock().sohbet.iter().filter(|m| m.no != crate::ortak::SISTEM_NO).count() == 2), "kopukken yazılan mesaj gitmedi");
        assert_eq!(c.durum.lock().sohbet.iter().filter(|m| m.no != crate::ortak::SISTEM_NO).count(), 2, "katılanda mesaj tekrarı/eksiği var");
        for s in c.durum.lock().gunluk.iter() {
            println!("istemci: {s}");
        }
    }

    /// 10 katılımcı aynı anda konuşur: sunucu dağıtabiliyor mu, herkes herkesi duyuyor mu?
    #[test]
    #[ignore]
    fn canli_on_kisi() {
        let (h, _s, kod) = oda("Ev");
        let mut uclar = Vec::new();
        for i in 0..10 {
            uclar.push(katil(&kod, &format!("Kisi{i}")));
        }
        assert!(bekle(10, || h.durum.lock().uyeler.len() == 11), "üye sayısı {}", h.durum.lock().uyeler.len());
        let bas = Instant::now();
        let t: Vec<_> = uclar.iter().map(|(c, _)| { let c = c.clone(); std::thread::spawn(move || konus(&c, 3000)) }).collect();
        for x in t {
            x.join().unwrap();
        }
        let sure = bas.elapsed();
        std::thread::sleep(Duration::from_millis(300));
        let duyulan: Vec<usize> = uclar.iter().map(|(c, _)| c.karistirici.lock().konusanlar.len()).collect();
        println!("10 kişi 3 sn konuştu ({sure:?}); her katılanın duyduğu kişi sayısı: {duyulan:?}; sunucu {}", h.karistirici.lock().konusanlar.len());
        assert!(duyulan.iter().all(|n| *n >= 9), "bazıları herkesi duymadı");
    }

    /// Uzun oturum: süre SC_SURE_DK (varsayılan 60) dakika; ses + sohbet sürekli akar.
    #[test]
    #[ignore]
    fn canli_uzun_oturum() {
        let dk: u64 = std::env::var("SC_SURE_DK").ok().and_then(|s| s.parse().ok()).unwrap_or(60);
        let (h, _s, kod) = oda("Ev");
        let (c, _i) = katil(&kod, "Misafir");
        let bas = Instant::now();
        let mut tur = 0;
        while bas.elapsed() < Duration::from_secs(dk * 60) {
            let c2 = c.clone();
            let t = std::thread::spawn(move || konus(&c2, 10_000));
            let (dolu, bos) = dinle(&h, 9_800);
            t.join().unwrap();
            c.gonder(Komut::Sohbet(format!("tur {tur}")));
            tur += 1;
            let asama_c = c.durum.lock().asama.clone();
            println!("{:>5.1} dk: duyulan {dolu} sessiz {bos} | katılan {:?} | ping {:?} | sohbet {}", bas.elapsed().as_secs_f32() / 60.0, asama_c, c.durum.lock().ping_ms, h.durum.lock().okunmamis);
            assert_eq!(asama_c, Asama::Odada, "oturum düştü");
            assert!(bos < 30, "çok fazla sessiz kare: {bos}");
        }
        assert!(bekle(5, || h.durum.lock().okunmamis == tur), "sohbet eksik: {} / {tur}", h.durum.lock().okunmamis);
    }
}

/// Sohbete "X katıldı / ayrıldı" satırı (yalnızca bu ekranda; kaydedilmez, okunmamış sayılmaz).
fn katilma_satiri(d: &mut crate::ortak::Durum, ad: &str, girdi: bool) {
    let simdi = crate::gecmis::tarih_saat();
    d.sohbet.push_back(Mesaj { no: crate::ortak::SISTEM_NO, ad: ad.to_string(), metin: if girdi { "katıldı" } else { "ayrıldı" }.into(), saat: simdi.get(11..16).unwrap_or("").to_string(), dosya: None, tarih: simdi.get(..10).unwrap_or("").to_string(), ses: None });
}
