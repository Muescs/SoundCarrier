//! CGNAT tespiti: modeme (UPnP ile) "senin internet adresin ne?" diye sorar ve bunu
//! STUN'un dışarıdan gördüğü adresle karşılaştırır.
//!  - Modemin adresi 100.64.0.0/10 ya da özel bir adresse, veya STUN adresinden farklıysa: CGNAT var.
//!  - Aynıysa: IP adresi doğrudan modeme ait.
//!  - Modem UPnP'ye cevap vermezse: bilinmiyor (ekranda hiçbir şey gösterilmez).

use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NatDurum {
    Cgnat,
    Dogrudan,
    Bilinmiyor,
}

fn ozel_mi(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_private() || (o[0] == 100 && (o[1] & 0xC0) == 64) || ip.is_loopback() || ip.is_link_local()
}

/// Modemin bulunduğu ağlardaki yerel adresler (Radmin, iPhone vb. hariç tutulmaz; hepsine sorulur).
fn yerel_ipler() -> Vec<Ipv4Addr> {
    let mut v = Vec::new();
    if let Ok(liste) = if_addrs::get_if_addrs() {
        for a in liste {
            if let IpAddr::V4(ip) = a.ip() {
                if ip.is_private() {
                    v.push(ip);
                }
            }
        }
    }
    v
}

/// SSDP ile internet ağ geçidini (modem) bulur, açıklama dosyasının adresini döner.
fn modem_bul() -> Option<String> {
    modem_bul_ip().map(|x| x.0)
}

fn modem_bul_ip() -> Option<(String, Ipv4Addr)> {
    let istek = "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: urn:schemas-upnp-org:device:InternetGatewayDevice:1\r\n\r\n";
    let mut soketler = Vec::new();
    for ip in yerel_ipler() {
        if let Ok(s) = UdpSocket::bind(SocketAddr::new(IpAddr::V4(ip), 0)) {
            let _ = s.set_read_timeout(Some(Duration::from_millis(50)));
            let _ = s.send_to(istek.as_bytes(), "239.255.255.250:1900");
            soketler.push(s);
        }
    }
    let bas = Instant::now();
    let mut buf = [0u8; 2048];
    while bas.elapsed() < Duration::from_millis(2500) {
        for s in &soketler {
            if let Ok((n, _)) = s.recv_from(&mut buf) {
                let yerel = match s.local_addr() {
                    Ok(SocketAddr::V4(a)) => *a.ip(),
                    _ => continue,
                };
                let metin = String::from_utf8_lossy(&buf[..n]);
                for satir in metin.lines() {
                    if let Some((ad, deger)) = satir.split_once(':') {
                        if ad.trim().eq_ignore_ascii_case("location") {
                            return Some((deger.trim().to_string(), yerel));
                        }
                    }
                }
            }
        }
    }
    None
}

fn etiket<'a>(xml: &'a str, ad: &str) -> Option<&'a str> {
    let bas = xml.find(&format!("<{ad}>"))? + ad.len() + 2;
    let son = xml[bas..].find(&format!("</{ad}>"))? + bas;
    Some(xml[bas..son].trim())
}

/// Modemden WAN (internet) adresini ister.
fn modem_wan_adresi() -> Option<Ipv4Addr> {
    let konum = modem_bul()?;
    let xml = ureq::get(&konum).timeout(Duration::from_secs(3)).call().ok()?.into_string().ok()?;
    // "http://192.168.1.1:5000/rootDesc.xml" -> "http://192.168.1.1:5000"
    let kok = {
        let sema = konum.find("://")? + 3;
        let yol = konum[sema..].find('/').map(|i| i + sema).unwrap_or(konum.len());
        konum[..yol].to_string()
    };
    for hizmet in ["urn:schemas-upnp-org:service:WANIPConnection:1", "urn:schemas-upnp-org:service:WANIPConnection:2", "urn:schemas-upnp-org:service:WANPPPConnection:1"] {
        let Some(i) = xml.find(hizmet) else { continue };
        let Some(kontrol) = etiket(&xml[i..], "controlURL") else { continue };
        let url = if kontrol.starts_with("http") { kontrol.to_string() } else { format!("{kok}{}{kontrol}", if kontrol.starts_with('/') { "" } else { "/" }) };
        let govde = format!(
            "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:GetExternalIPAddress xmlns:u=\"{hizmet}\"></u:GetExternalIPAddress></s:Body></s:Envelope>"
        );
        let cevap = ureq::post(&url)
            .timeout(Duration::from_secs(3))
            .set("Content-Type", "text/xml; charset=\"utf-8\"")
            .set("SOAPAction", &format!("\"{hizmet}#GetExternalIPAddress\""))
            .send_string(&govde);
        if let Ok(c) = cevap {
            if let Ok(m) = c.into_string() {
                if let Some(ip) = etiket(&m, "NewExternalIPAddress").and_then(|s| s.parse().ok()) {
                    return Some(ip);
                }
            }
        }
    }
    None
}

/// Modemin port yönlendirme servisi: (kontrol adresi, servis adı, bu bilgisayarın yerel IP'si).
fn modem_servisi() -> Option<(String, &'static str, Ipv4Addr)> {
    let (konum, yerel) = modem_bul_ip()?;
    let xml = ureq::get(&konum).timeout(Duration::from_secs(3)).call().ok()?.into_string().ok()?;
    let kok = {
        let sema = konum.find("://")? + 3;
        let yol = konum[sema..].find('/').map(|i| i + sema).unwrap_or(konum.len());
        konum[..yol].to_string()
    };
    for hizmet in ["urn:schemas-upnp-org:service:WANIPConnection:1", "urn:schemas-upnp-org:service:WANIPConnection:2", "urn:schemas-upnp-org:service:WANPPPConnection:1"] {
        let Some(i) = xml.find(hizmet) else { continue };
        let Some(kontrol) = etiket(&xml[i..], "controlURL") else { continue };
        let url = if kontrol.starts_with("http") { kontrol.to_string() } else { format!("{kok}{}{kontrol}", if kontrol.starts_with('/') { "" } else { "/" }) };
        return Some((url, hizmet, yerel));
    }
    None
}

fn soap(url: &str, hizmet: &str, islem: &str, govde: &str) -> Result<String, String> {
    let zarf = format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{islem} xmlns:u=\"{hizmet}\">{govde}</u:{islem}></s:Body></s:Envelope>"
    );
    match ureq::post(url)
        .timeout(Duration::from_secs(3))
        .set("Content-Type", "text/xml; charset=\"utf-8\"")
        .set("SOAPAction", &format!("\"{hizmet}#{islem}\""))
        .send_string(&zarf)
    {
        Ok(c) => c.into_string().map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    }
}

/// Kurucu için: modemde UDP portunu bu bilgisayara yönlendirir (UPnP). Oda kapanınca `port_kapat`.
/// Başarılıysa dışarıdan ulaşılabilen adresi döner. CGNAT'ta işe yaramayacağı için açılan port geri kapatılır.
pub fn port_ac(port: u16) -> Option<SocketAddr> {
    let (url, hizmet, yerel) = modem_servisi()?;
    let wan: Ipv4Addr = soap(&url, hizmet, "GetExternalIPAddress", "").ok().and_then(|m| etiket(&m, "NewExternalIPAddress").and_then(|s| s.parse().ok()))?;
    if ozel_mi(wan) {
        return None; // CGNAT: modemde port açmak dışarıdan ulaşılabilir yapmaz
    }
    for sure in [7200u32, 0] {
        let govde = format!(
            "<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort><NewProtocol>UDP</NewProtocol><NewInternalPort>{port}</NewInternalPort><NewInternalClient>{yerel}</NewInternalClient><NewEnabled>1</NewEnabled><NewPortMappingDescription>SoundCarrier</NewPortMappingDescription><NewLeaseDuration>{sure}</NewLeaseDuration>"
        );
        if soap(&url, hizmet, "AddPortMapping", &govde).is_ok() {
            *ACIK_PORT.lock().unwrap() = Some((url.clone(), hizmet, port));
            if sure > 0 {
                // Süreli yönlendirme: oda açık kaldıkça yenile.
                std::thread::spawn(move || loop {
                    std::thread::sleep(Duration::from_secs(50 * 60));
                    if ACIK_PORT.lock().unwrap().as_ref().map(|x| x.2) != Some(port) {
                        return;
                    }
                    let _ = soap(&url, hizmet, "AddPortMapping", &govde);
                });
            }
            return Some(SocketAddr::new(IpAddr::V4(wan), port));
        }
    }
    None
}

static ACIK_PORT: std::sync::Mutex<Option<(String, &'static str, u16)>> = std::sync::Mutex::new(None);

/// `port_ac` ile açılan yönlendirmeyi siler.
pub fn port_kapat() {
    let Some((url, hizmet, port)) = ACIK_PORT.lock().unwrap().take() else { return };
    std::thread::spawn(move || {
        let govde = format!("<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort><NewProtocol>UDP</NewProtocol>");
        let _ = soap(&url, hizmet, "DeletePortMapping", &govde);
    });
}

/// Modem gerçekten port açıyor mu: 60 sn'lik deneme yönlendirmesi açılıp hemen silinir.
fn upnp_dene() -> Option<bool> {
    let (url, hizmet, yerel) = modem_servisi()?;
    let wan: Ipv4Addr = soap(&url, hizmet, "GetExternalIPAddress", "").ok().and_then(|m| etiket(&m, "NewExternalIPAddress").and_then(|s| s.parse().ok()))?;
    if ozel_mi(wan) {
        return Some(false); // CGNAT: açılsa da dışarıdan ulaşılamaz
    }
    let port = 45000 + (std::process::id() % 2000) as u16;
    let govde = format!(
        "<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort><NewProtocol>UDP</NewProtocol><NewInternalPort>{port}</NewInternalPort><NewInternalClient>{yerel}</NewInternalClient><NewEnabled>1</NewEnabled><NewPortMappingDescription>SoundCarrier deneme</NewPortMappingDescription><NewLeaseDuration>60</NewLeaseDuration>"
    );
    let ok = soap(&url, hizmet, "AddPortMapping", &govde).is_ok();
    if ok {
        let sil = format!("<NewRemoteHost></NewRemoteHost><NewExternalPort>{port}</NewExternalPort><NewProtocol>UDP</NewProtocol>");
        let _ = soap(&url, hizmet, "DeletePortMapping", &sil);
    }
    Some(ok)
}

/// Bağlantı kalitesi raporu: kurucu olmaya ne kadar uygun?
#[derive(Clone, Copy, Debug, Default)]
pub struct AgRaporu {
    /// Farklı sunuculara farklı port görünüyor: delik açma iki simetrik NAT arasında tutmaz.
    pub simetrik: Option<bool>,
    /// İnternete IPv6 ile çıkabiliyor (NAT yok, doğrudan bağlantı kolay).
    pub ipv6: bool,
    /// Modem UPnP ile port açmaya izin veriyor (ve IP doğrudan modemde).
    pub upnp: Option<bool>,
    pub olculdu: bool,
}

pub static RAPOR: std::sync::Mutex<AgRaporu> = std::sync::Mutex::new(AgRaporu { simetrik: None, ipv6: false, upnp: None, olculdu: false });

pub fn rapor() -> AgRaporu {
    *RAPOR.lock().unwrap()
}

/// Aynı soketten iki farklı STUN sunucusuna sorar: dış port aynıysa NAT "kolay", farklıysa simetrik.
fn simetrik_mi() -> Option<bool> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.set_read_timeout(Some(Duration::from_millis(200))).ok()?;
    let sunucular = crate::stun::adresler();
    let mut gorulen: std::collections::HashMap<IpAddr, u16> = std::collections::HashMap::new();
    let mut buf = [0u8; 512];
    let bas = Instant::now();
    let mut son = Instant::now() - Duration::from_secs(1);
    while bas.elapsed() < Duration::from_millis(2500) {
        if son.elapsed() > Duration::from_millis(500) {
            son = Instant::now();
            for a in &sunucular {
                if !gorulen.contains_key(&a.ip()) {
                    let _ = s.send_to(&crate::stun::istek(), a);
                }
            }
        }
        if let Ok((n, kimden)) = s.recv_from(&mut buf) {
            if let Some(a) = crate::stun::coz(&buf[..n]) {
                gorulen.insert(kimden.ip(), a.port());
            }
        }
        if gorulen.len() >= 2 {
            break;
        }
    }
    if gorulen.len() < 2 {
        return None;
    }
    let mut portlar: Vec<u16> = gorulen.values().copied().collect();
    portlar.dedup();
    Some(portlar.len() > 1)
}

/// IPv6 ile internete çıkılabiliyor mu (Google STUN'a IPv6 üzerinden sorulur).
fn ipv6_var() -> bool {
    use std::net::ToSocketAddrs;
    if crate::ag::ipv6_adresleri(0).is_empty() {
        return false;
    }
    let Ok(s) = UdpSocket::bind("[::]:0") else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_millis(300)));
    let hedefler: Vec<SocketAddr> = crate::stun::SUNUCULAR.iter().filter_map(|h| h.to_socket_addrs().ok()?.find(|a| a.is_ipv6())).collect();
    let mut buf = [0u8; 512];
    for _ in 0..4 {
        for h in &hedefler {
            let _ = s.send_to(&crate::stun::istek(), h);
        }
        if let Ok((n, _)) = s.recv_from(&mut buf) {
            if crate::stun::stun_mu(&buf[..n]) {
                return true;
            }
        }
    }
    false
}

/// Dışarıdan görünen adres (STUN).
fn dis_adres() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.set_read_timeout(Some(Duration::from_millis(300))).ok()?;
    let sunucular = crate::stun::adresler();
    let mut buf = [0u8; 512];
    for _ in 0..3 {
        for a in &sunucular {
            let _ = s.send_to(&crate::stun::istek(), a);
        }
        if let Ok((n, _)) = s.recv_from(&mut buf) {
            if let Some(a) = crate::stun::coz(&buf[..n]) {
                return Some(*a.ip());
            }
        }
    }
    None
}

/// Program açılınca bir kez arka planda ölçülür.
pub static SONUC: std::sync::OnceLock<NatDurum> = std::sync::OnceLock::new();

pub fn arka_planda_olc() {
    std::thread::spawn(|| {
        let _ = SONUC.set(olc());
        let upnp = upnp_dene();
        RAPOR.lock().unwrap().upnp = upnp;
        crate::tepsi::yeniden_ciz();
    });
    std::thread::spawn(|| {
        let simetrik = simetrik_mi();
        let ipv6 = ipv6_var();
        let mut r = RAPOR.lock().unwrap();
        r.simetrik = simetrik;
        r.ipv6 = ipv6;
        r.olculdu = true;
        drop(r);
        crate::tepsi::yeniden_ciz();
    });
}

pub fn olc() -> NatDurum {
    let Some(wan) = modem_wan_adresi() else { return NatDurum::Bilinmiyor };
    if ozel_mi(wan) {
        return NatDurum::Cgnat;
    }
    match dis_adres() {
        Some(d) if d == wan => NatDurum::Dogrudan,
        Some(_) => NatDurum::Cgnat,
        None => NatDurum::Bilinmiyor,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore]
    fn canli_nat_olc() {
        println!("modem WAN: {:?}", super::modem_wan_adresi());
        println!("STUN: {:?}", super::dis_adres());
        println!("sonuç: {:?}", super::olc());
        println!("simetrik: {:?}", super::simetrik_mi());
        println!("ipv6: {:?}", super::ipv6_var());
        println!("upnp: {:?}", super::upnp_dene());
    }
}
