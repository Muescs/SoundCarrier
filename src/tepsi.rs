//! Saatin yanındaki simge: sol tık pencereyi açar, sağ tık menü (mikrofon, ses, çıkış).
//! Pencerenin X'ine basınca program kapanmaz, buraya iner; sohbet arka planda sürer.

use crate::ortak::{Asama, Ortak};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentProcessId;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TEPSI_MESAJI: u32 = WM_APP + 1;
const M_GOSTER: usize = 1;
const M_MIKROFON: usize = 2;
const M_SES: usize = 3;
const M_CIKIS: usize = 9;
const M_BASLANGIC: usize = 4;

const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

fn reg(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new("reg.exe").args(args).creation_flags(0x0800_0000).output().map(|c| c.status.success()).unwrap_or(false)
}

/// "Windows açılınca başlat" açık mı? (HKCU Run kaydı)
pub fn baslangicta() -> bool {
    reg(&["query", RUN, "/v", "SoundCarrier"])
}

pub fn baslangic_ayarla(acik: bool) {
    if acik {
        if let Ok(exe) = std::env::current_exe() {
            let deger = format!("\"{}\" --tepsi", exe.display());
            reg(&["add", RUN, "/v", "SoundCarrier", "/t", "REG_SZ", "/d", &deger, "/f"]);
        }
    } else {
        reg(&["delete", RUN, "/v", "SoundCarrier", "/f"]);
    }
}

static TEPSI: AtomicIsize = AtomicIsize::new(0);
static ANA: AtomicIsize = AtomicIsize::new(0);
static IKONLAR: [AtomicIsize; 3] = [AtomicIsize::new(0), AtomicIsize::new(0), AtomicIsize::new(0)];
static SON_IKON: AtomicU8 = AtomicU8::new(255);
static GOREV_CUBUGU_MESAJI: AtomicIsize = AtomicIsize::new(0);
pub static CIKIS_ISTENDI: AtomicBool = AtomicBool::new(false);
static ORTAK: OnceLock<Arc<Ortak>> = OnceLock::new();
pub static CTX: OnceLock<eframe::egui::Context> = OnceLock::new();

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn yeniden_ciz() {
    if let Some(c) = CTX.get() {
        c.request_repaint();
    }
}

fn ana_pencere() -> HWND {
    let kayitli = ANA.load(Ordering::Relaxed) as HWND;
    unsafe {
        if !kayitli.is_null() && IsWindow(kayitli) != 0 {
            return kayitli;
        }
        let baslik = w("SoundCarrier");
        let mut h: HWND = std::ptr::null_mut();
        loop {
            h = FindWindowExW(std::ptr::null_mut(), h, std::ptr::null(), baslik.as_ptr());
            if h.is_null() {
                return h;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, &mut pid);
            if pid == GetCurrentProcessId() && h != TEPSI.load(Ordering::Relaxed) as HWND {
                ANA.store(h as isize, Ordering::Relaxed);
                return h;
            }
        }
    }
}

pub fn pencereyi_goster() {
    let h = ana_pencere();
    if h.is_null() {
        return;
    }
    unsafe {
        ShowWindow(h, if IsIconic(h) != 0 { SW_RESTORE } else { SW_SHOW });
        SetForegroundWindow(h);
    }
    yeniden_ciz();
}

/// Odağı çalmadan pencereyi gösterir ve görev çubuğunda yanıp söndürür (oyundayken oyunu alta atmaz).
pub fn dikkat_cek() {
    let h = ana_pencere();
    if h.is_null() {
        return;
    }
    unsafe {
        if IsWindowVisible(h) == 0 || IsIconic(h) != 0 {
            ShowWindow(h, SW_SHOWNOACTIVATE);
        }
        FlashWindow(h, 1);
    }
    yeniden_ciz();
}

pub fn pencereyi_gizle() {
    let h = ana_pencere();
    if !h.is_null() {
        unsafe { ShowWindow(h, SW_HIDE) };
    }
}

fn nid(h: HWND) -> NOTIFYICONDATAW {
    let mut n: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    n.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = h;
    n.uID = 1;
    n
}

/// 0 = hazır (mor), 1 = odada (yeşil), 2 = mikrofon kapalı (kırmızı)
fn durum() -> (u8, String) {
    let Some(o) = ORTAK.get() else { return (0, "SoundCarrier".into()) };
    let (asama, kisi) = {
        let d = o.durum.lock();
        (d.asama.clone(), d.uyeler.len())
    };
    let sus = o.ayar.lock().sus;
    match asama {
        Asama::Odada if sus => (2, format!("SoundCarrier — odada ({kisi} kişi), mikrofon kapalı")),
        Asama::Odada => (1, format!("SoundCarrier — odada ({kisi} kişi)")),
        Asama::Baglaniyor(_) => (0, "SoundCarrier — bağlanıyor".into()),
        _ => (0, "SoundCarrier — odada değil".into()),
    }
}

fn simge(ekle: bool) {
    let h = TEPSI.load(Ordering::Relaxed) as HWND;
    if h.is_null() {
        return;
    }
    let (tur, ipucu) = durum();
    SON_IKON.store(tur, Ordering::Relaxed);
    let mut n = nid(h);
    n.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    n.uCallbackMessage = TEPSI_MESAJI;
    n.hIcon = IKONLAR[tur as usize].load(Ordering::Relaxed) as HICON;
    let ip = w(&ipucu);
    let uz = ip.len().min(n.szTip.len());
    n.szTip[..uz].copy_from_slice(&ip[..uz]);
    n.szTip[uz - 1] = 0;
    unsafe { Shell_NotifyIconW(if ekle { NIM_ADD } else { NIM_MODIFY }, &n) };
}

/// Arayüz her karede çağırır; yalnızca değişiklik olunca simgeyi günceller.
pub fn guncelle() {
    let (tur, _) = durum();
    if tur != SON_IKON.load(Ordering::Relaxed) {
        simge(false);
    }
}

#[allow(dead_code)]
pub fn balon(mesaj: &str) {
    let h = TEPSI.load(Ordering::Relaxed) as HWND;
    if h.is_null() {
        return;
    }
    let mut n = nid(h);
    n.uFlags = NIF_INFO;
    let (b, m) = (w("SoundCarrier"), w(mesaj));
    n.szInfoTitle[..b.len()].copy_from_slice(&b);
    let uz = m.len().min(n.szInfo.len());
    n.szInfo[..uz].copy_from_slice(&m[..uz]);
    n.szInfo[uz - 1] = 0;
    n.dwInfoFlags = NIIF_INFO;
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &n) };
}

pub fn kaldir() {
    let h = TEPSI.load(Ordering::Relaxed) as HWND;
    if !h.is_null() {
        unsafe { Shell_NotifyIconW(NIM_DELETE, &nid(h)) };
    }
}

fn menu(h: HWND) {
    let Some(o) = ORTAK.get() else { return };
    let (sus, sagir) = {
        let a = o.ayar.lock();
        (a.sus, a.sagir)
    };
    let odada = o.durum.lock().asama == Asama::Odada;
    let secim = unsafe {
        let m = CreatePopupMenu();
        AppendMenuW(m, MF_STRING, M_GOSTER, w("SoundCarrier'ı aç").as_ptr());
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        let gri = if odada { 0 } else { MF_GRAYED };
        AppendMenuW(m, MF_STRING | gri, M_MIKROFON, w(if sus { "Mikrofonu aç" } else { "Mikrofonu kapat" }).as_ptr());
        AppendMenuW(m, MF_STRING | gri, M_SES, w(if sagir { "Sesi aç" } else { "Sesi kapat (kimseyi duyma)" }).as_ptr());
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        let tik = if baslangicta() { MF_CHECKED } else { MF_UNCHECKED };
        AppendMenuW(m, MF_STRING | tik, M_BASLANGIC, w("Windows açılınca başlat").as_ptr());
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(m, MF_STRING, M_CIKIS, w("Çıkış (bütün bağlantıları kapatır)").as_ptr());
        SetMenuDefaultItem(m, M_GOSTER as u32, 0);
        let mut nokta = POINT { x: 0, y: 0 };
        GetCursorPos(&mut nokta);
        SetForegroundWindow(h);
        let s = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, nokta.x, nokta.y, 0, h, std::ptr::null());
        PostMessageW(h, WM_NULL, 0, 0);
        DestroyMenu(m);
        s as usize
    };
    match secim {
        M_GOSTER => pencereyi_goster(),
        M_MIKROFON => o.sus_ayarla(Some(!sus), None),
        M_SES => o.sus_ayarla(None, Some(!sagir)),
        M_BASLANGIC => baslangic_ayarla(!baslangicta()),
        M_CIKIS => {
            CIKIS_ISTENDI.store(true, Ordering::Relaxed);
            pencereyi_goster();
        }
        _ => {}
    }
    simge(false);
    yeniden_ciz();
}

unsafe extern "system" fn islev(h: HWND, mesaj: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match mesaj {
        TEPSI_MESAJI => {
            match lp as u32 {
                WM_LBUTTONUP => pencereyi_goster(),
                WM_RBUTTONUP => menu(h),
                _ => {}
            }
            0
        }
        _ => {
            if mesaj as isize == GOREV_CUBUGU_MESAJI.load(Ordering::Relaxed) && mesaj != 0 {
                simge(true);
                return 0;
            }
            DefWindowProcW(h, mesaj, wp, lp)
        }
    }
}

fn ikon_olustur(renk: [u8; 3]) -> isize {
    unsafe {
        let n = GetSystemMetrics(SM_CXSMICON).max(16) as usize;
        let rgba = crate::ikon_rgba(n, renk);
        let mut bgra = rgba.clone();
        for p in bgra.chunks_exact_mut(4) {
            p.swap(0, 2);
        }
        let maske = vec![0u8; n * n];
        CreateIcon(std::ptr::null_mut(), n as i32, n as i32, 1, 32, maske.as_ptr(), bgra.as_ptr()) as isize
    }
}

/// Ana iş parçacığında çağrılmalı (pencere mesajlarını eframe'in döngüsü dağıtır).
pub fn olustur(ortak: Arc<Ortak>) {
    let _ = ORTAK.set(ortak);
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let sinif = w("SoundCarrierTepsi");
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(islev);
        wc.hInstance = hinst;
        wc.lpszClassName = sinif.as_ptr();
        RegisterClassW(&wc);
        GOREV_CUBUGU_MESAJI.store(RegisterWindowMessageW(w("TaskbarCreated").as_ptr()) as isize, Ordering::Relaxed);
        for (i, r) in [[99u8, 102, 241], [34, 197, 94], [239, 68, 68]].iter().enumerate() {
            IKONLAR[i].store(ikon_olustur(*r), Ordering::Relaxed);
        }
        let h = CreateWindowExW(0, sinif.as_ptr(), w("SoundCarrier tepsi").as_ptr(), WS_OVERLAPPED, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), hinst, std::ptr::null());
        TEPSI.store(h as isize, Ordering::Relaxed);
    }
    simge(true);
}
