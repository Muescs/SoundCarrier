//! Oda kodu ve şifreleme.
//!
//! Oda kodu 80 bit rastgele sayıdır (16 karakter, 4'erli gruplar). Koddan iki şey türetilir:
//! - Anahtar (Argon2id): ses ve kontrol paketleri ile davet mesajları ChaCha20-Poly1305 ile şifrelenir.
//! - Konu adı (SHA-256): ntfy panosundaki buluşma yeri. Konu adından anahtar hesaplanamaz.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand::RngCore;
use sha2::{Digest, Sha256};

/// Karışması kolay harfler (I, L, O, U) yok.
const ALFABE: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

pub fn yeni_kod() -> String {
    let mut b = [0u8; 10];
    rand::thread_rng().fill_bytes(&mut b);
    let mut bit: u128 = 0;
    for x in b {
        bit = (bit << 8) | x as u128;
    }
    let mut s = String::new();
    for i in 0..16 {
        let v = (bit >> (75 - i * 5)) & 31;
        s.push(ALFABE[v as usize] as char);
        if i % 4 == 3 && i != 15 {
            s.push('-');
        }
    }
    s
}

/// Kullanıcının yazdığı kodu düzeltir: küçük harf, boşluk, O/0 ve I/1 karışıklığı.
pub fn duzelt(k: &str) -> Option<String> {
    let mut s = String::new();
    for c in k.chars() {
        if c == '-' || c.is_whitespace() {
            continue;
        }
        let c = match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        };
        if !c.is_ascii() || !ALFABE.contains(&(c as u8)) {
            return None;
        }
        s.push(c);
    }
    if s.len() != 16 {
        return None;
    }
    let p: Vec<char> = s.chars().collect();
    Some(p.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
}

pub struct Anahtar {
    sifre: ChaCha20Poly1305,
    pub konu: String,
}

impl Anahtar {
    pub fn koddan(kod: &str) -> Anahtar {
        let mut a = [0u8; 32];
        let params = Params::new(19 * 1024, 2, 1, Some(32)).expect("argon2 ayarı");
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(kod.as_bytes(), b"soundcarrier-tuz-v1", &mut a)
            .expect("argon2");
        let h = Sha256::digest(format!("soundcarrier-konu-v1:{kod}").as_bytes());
        let konu: String = h.iter().take(12).map(|b| format!("{b:02x}")).collect();
        Anahtar { sifre: ChaCha20Poly1305::new(Key::from_slice(&a)), konu: format!("sc{konu}") }
    }

    /// Çıktı: 12 bayt rastgele nonce + şifreli veri + 16 bayt doğrulama etiketi.
    pub fn kilitle(&self, veri: &[u8]) -> Vec<u8> {
        let mut n = [0u8; 12];
        rand::thread_rng().fill_bytes(&mut n);
        let mut cikti = n.to_vec();
        cikti.extend(self.sifre.encrypt(Nonce::from_slice(&n), veri).expect("şifreleme"));
        cikti
    }

    pub fn ac(&self, p: &[u8]) -> Option<Vec<u8>> {
        if p.len() < 12 + 16 {
            return None;
        }
        self.sifre.decrypt(Nonce::from_slice(&p[..12]), &p[12..]).ok()
    }
}

#[cfg(test)]
mod test {
    use super::*;

    #[test]
    fn kod_ve_sifre() {
        let k = yeni_kod();
        assert_eq!(k.len(), 19);
        assert_eq!(duzelt(&k.to_lowercase().replace('-', " ")).as_deref(), Some(k.as_str()));
        assert!(duzelt("ABC").is_none());
        let a = Anahtar::koddan(&k);
        let b = Anahtar::koddan(&k);
        assert_eq!(a.konu, b.konu);
        let p = a.kilitle(b"merhaba");
        assert_eq!(b.ac(&p).as_deref(), Some(&b"merhaba"[..]));
        let baska = Anahtar::koddan(&yeni_kod());
        assert!(baska.ac(&p).is_none());
        let mut bozuk = p.clone();
        bozuk[15] ^= 1;
        assert!(b.ac(&bozuk).is_none());
    }
}
