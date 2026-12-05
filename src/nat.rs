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
                let metin = String::from_utf8_lossy(&buf[..n]);
                for satir in metin.lines() {
                    if let Some((ad, deger)) = satir.split_once(':') {
                        if ad.trim().eq_ignore_ascii_case("location") {
                            return Some(deger.trim().to_string());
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
    }
}
