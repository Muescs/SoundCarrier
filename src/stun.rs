//! STUN: "internetten bakınca adresim ne?" sorusu (Google ve Cloudflare'in ücretsiz sunucuları).
//! Aynı UDP soketinden sorulur, böylece modemin/sağlayıcının açtığı kapı ses için de kullanılır.

use rand::RngCore;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, ToSocketAddrs};

pub const SUNUCULAR: [&str; 3] = ["stun.l.google.com:19302", "stun.cloudflare.com:3478", "stun1.l.google.com:19302"];
const COOKIE: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];

pub fn adresler() -> Vec<SocketAddr> {
    let mut v = Vec::new();
    for s in SUNUCULAR {
        if let Ok(it) = s.to_socket_addrs() {
            if let Some(a) = it.into_iter().find(|a| a.is_ipv4()) {
                v.push(a);
            }
        }
    }
    v
}

pub fn istek() -> [u8; 20] {
    let mut p = [0u8; 20];
    p[1] = 1; // Binding Request
    p[4..8].copy_from_slice(&COOKIE);
    rand::thread_rng().fill_bytes(&mut p[8..20]);
    p
}

pub fn stun_mu(p: &[u8]) -> bool {
    p.len() >= 20 && p[0] == 0x01 && p[1] == 0x01 && p[4..8] == COOKIE
}

pub fn coz(p: &[u8]) -> Option<SocketAddrV4> {
    if !stun_mu(p) {
        return None;
    }
    let mut i = 20;
    let mut duz = None;
    while i + 4 <= p.len() {
        let tur = u16::from_be_bytes([p[i], p[i + 1]]);
        let uz = u16::from_be_bytes([p[i + 2], p[i + 3]]) as usize;
        let d = p.get(i + 4..i + 4 + uz)?;
        if d.len() >= 8 && d[1] == 1 {
            let port = u16::from_be_bytes([d[2], d[3]]);
            let ip = [d[4], d[5], d[6], d[7]];
            if tur == 0x0020 {
                let port = port ^ 0x2112;
                let ip = [ip[0] ^ COOKIE[0], ip[1] ^ COOKIE[1], ip[2] ^ COOKIE[2], ip[3] ^ COOKIE[3]];
                return Some(SocketAddrV4::new(Ipv4Addr::from(ip), port));
            }
            if tur == 0x0001 {
                duz = Some(SocketAddrV4::new(Ipv4Addr::from(ip), port));
            }
        }
        i += 4 + uz.div_ceil(4) * 4;
    }
    duz
}
