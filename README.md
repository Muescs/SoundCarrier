# SoundCarrier

Arkadaşlar için şifreli, doğrudan (P2P) sesli sohbet programı. Windows 10/11.

## İndir ve kur

1. [Releases](https://github.com/Muescs/SoundCarrier/releases/latest) sayfasından **SoundCarrier Kurulum.exe** dosyasını indir.
2. Çift tıkla. Program kurulur, masaüstüne ve Başlat menüsüne kısayol eklenir. Yönetici izni gerekmez.
3. Açılınca kullanıcı adını yaz, **Yeni Sunucu Kur** ile oda aç ya da arkadaşının kodunu girip **Katıl**.

> Windows "bilinmeyen yayımcı" uyarısı verirse: **Ek bilgi → Yine de çalıştır**.

## Özellikler

- Uçtan uca şifreli ses ve mesaj (ChaCha20-Poly1305, oda kodundan Argon2id ile anahtar)
- Arada sunucu yok: doğrudan bağlantı (UDP delik açma). Port açmaya gerek yok.
- Gürültü engelleme (RNNoise), yankı engelleme, Opus ses
- Ses kanalları, kalıcı susturma, at / yasakla
- Kalıcı sunucular: sohbet geçmişi yalnızca kurucuda şifreli tutulur, yeni kodla da açılabilir; kurucu silerse herkesten silinir
- Ekran paylaşımı (1080p60'a kadar, 360p'ye kadar düşük kalite seçenekleri, sistem sesi, anlık fps / Mbps / gecikme, hata kodları E1–E5)
- Sesli mesaj, dosya / resim paylaşımı (kurucu onayıyla)
- Arkadaş ekleme ve arama (program açıksa çalar)
- Oyun içi kenar listesi, profil resmi / GIF, açık–koyu tema, vurgu rengi

## Gizlilik

- IP adresin yalnızca odanın kurucusuyla paylaşılır; diğer kişiler göremez.
- Program hiçbir sunucuya hesap, mesaj ya da ses göndermez. Bağlantı kurmak için yalnızca şifreli kısa bir "kapı zili" mesajı ntfy.sh üzerinden geçer; dış adresini öğrenmek için STUN (Google / Cloudflare) sorgusu yapılır.

---

Tüm hakları saklıdır. Kaynak kod incelemek için açıktır; izinsiz değiştirilip dağıtılamaz.
