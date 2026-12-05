#![windows_subsystem = "windows"]
//! SoundCarrier kurulum / kaldırma programı. Yönetici izni istemez:
//! %LOCALAPPDATA%\Programs\SoundCarrier klasörüne kurar, masaüstü + Başlat menüsü kısayolu ekler,
//! Ayarlar > Uygulamalar listesine (HKCU) kaydeder. `--kaldir` ile kaldırır.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const PROGRAM: &[u8] = include_bytes!("../../SoundCarrier.exe");
const SURUM: &str = env!("CARGO_PKG_VERSION");
const KAYIT: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\SoundCarrier";
const PENCERESIZ: u32 = 0x0800_0000; // CREATE_NO_WINDOW

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

static SESSIZ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Deneme modu (--sessiz): soru sormadan hep "Evet" der, program açılmaz.
fn kutu(mesaj: &str, stil: u32) -> i32 {
    if SESSIZ.load(std::sync::atomic::Ordering::Relaxed) {
        return if stil & MB_YESNO != 0 { IDYES } else { IDOK };
    }
    unsafe { MessageBoxW(std::ptr::null_mut(), w(mesaj).as_ptr(), w("SoundCarrier Kurulum").as_ptr(), stil | MB_SETFOREGROUND) }
}

fn klasor() -> PathBuf {
    let yerel = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    yerel.join("Programs").join("SoundCarrier")
}

fn ps_metin(s: &Path) -> String {
    s.display().to_string().replace('\'', "''")
}

fn powershell(komut: &str) -> Result<(), String> {
    let c = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", komut])
        .creation_flags(PENCERESIZ)
        .output()
        .map_err(|e| format!("PowerShell çalıştırılamadı: {e}"))?;
    if c.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&c.stderr).trim().to_string())
    }
}

fn reg(args: &[&str]) -> Result<(), String> {
    let c = Command::new("reg.exe").args(args).creation_flags(PENCERESIZ).output().map_err(|e| e.to_string())?;
    if c.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&c.stderr).trim().to_string()) }
}

/// Bu klasörden çalışan SoundCarrier'ı kapatır (başka yerdeki kopyalara dokunmaz).
fn calisani_kapat(k: &Path) {
    let _ = powershell(&format!(
        "Get-Process soundcarrier -ErrorAction SilentlyContinue | Where-Object {{ $_.Path -and $_.Path.StartsWith('{}', 'OrdinalIgnoreCase') }} | Stop-Process -Force; Start-Sleep -Milliseconds 400",
        ps_metin(k)
    ));
}

fn kisayol_yollari() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(p) = std::env::var_os("USERPROFILE") {
        v.push(PathBuf::from(p).join("Desktop").join("SoundCarrier.lnk"));
    }
    if let Some(a) = std::env::var_os("APPDATA") {
        v.push(PathBuf::from(a).join(r"Microsoft\Windows\Start Menu\Programs\SoundCarrier.lnk"));
    }
    v
}

fn kur() -> Result<PathBuf, String> {
    let k = klasor();
    calisani_kapat(&k);
    std::fs::create_dir_all(&k).map_err(|e| format!("Klasör oluşturulamadı: {e}"))?;
    let exe = k.join("SoundCarrier.exe");
    std::fs::write(&exe, PROGRAM).map_err(|e| format!("Program yazılamadı: {e}"))?;
    let kaldir = k.join("Kaldir.exe");
    let ben = std::env::current_exe().map_err(|e| e.to_string())?;
    if ben != kaldir {
        std::fs::copy(&ben, &kaldir).map_err(|e| format!("Kaldırıcı kopyalanamadı: {e}"))?;
    }
    // Kısayollar (masaüstü + Başlat menüsü). Masaüstü OneDrive'a taşınmışsa onu kullan.
    powershell(&format!(
        "$w=New-Object -ComObject WScript.Shell; \
         $yerler=@([Environment]::GetFolderPath('Desktop'), (Join-Path $env:APPDATA 'Microsoft\\Windows\\Start Menu\\Programs')); \
         foreach($y in $yerler){{ $s=$w.CreateShortcut((Join-Path $y 'SoundCarrier.lnk')); $s.TargetPath='{0}'; $s.WorkingDirectory='{1}'; $s.Description='SoundCarrier - şifreli sesli sohbet'; $s.Save() }}",
        ps_metin(&exe),
        ps_metin(&k)
    ))
    .map_err(|e| format!("Kısayol oluşturulamadı: {e}"))?;
    let kaldir_komut = format!("\"{}\" --kaldir", kaldir.display());
    let simge = exe.display().to_string();
    let konum = k.display().to_string();
    for (ad, deger) in [
        ("DisplayName", "SoundCarrier"),
        ("DisplayVersion", SURUM),
        ("Publisher", "SoundCarrier"),
        ("DisplayIcon", simge.as_str()),
        ("InstallLocation", konum.as_str()),
        ("UninstallString", kaldir_komut.as_str()),
    ] {
        reg(&["add", KAYIT, "/v", ad, "/t", "REG_SZ", "/d", deger, "/f"])?;
    }
    reg(&["add", KAYIT, "/v", "NoModify", "/t", "REG_DWORD", "/d", "1", "/f"])?;
    reg(&["add", KAYIT, "/v", "EstimatedSize", "/t", "REG_DWORD", "/d", &((PROGRAM.len() / 1024) as u32).to_string(), "/f"])?;
    Ok(exe)
}

fn kaldir() {
    if kutu("SoundCarrier bilgisayardan kaldırılsın mı?", MB_YESNO | MB_ICONQUESTION) != IDYES {
        return;
    }
    let k = klasor();
    calisani_kapat(&k);
    let _ = powershell(&format!(
        "foreach($y in @([Environment]::GetFolderPath('Desktop'), (Join-Path $env:APPDATA 'Microsoft\\Windows\\Start Menu\\Programs'))){{ Remove-Item -LiteralPath (Join-Path $y 'SoundCarrier.lnk') -ErrorAction SilentlyContinue }}"
    ));
    for p in kisayol_yollari() {
        let _ = std::fs::remove_file(p);
    }
    let _ = reg(&["delete", KAYIT, "/f"]);
    // "Windows açılınca başlat" kaydı
    let _ = reg(&["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "SoundCarrier", "/f"]);
    let _ = std::fs::remove_file(k.join("SoundCarrier.exe"));
    if kutu("Ayarların da (adın, seçtiğin cihazlar, son oda kodu) silinsin mi?", MB_YESNO | MB_ICONQUESTION) == IDYES {
        if let Some(a) = std::env::var_os("APPDATA") {
            let _ = std::fs::remove_dir_all(PathBuf::from(a).join("SoundCarrier"));
        }
    }
    kutu("SoundCarrier kaldırıldı.", MB_OK | MB_ICONINFORMATION);
    // Kaldir.exe kendini silemez: kapandıktan sonra klasörü silecek küçük bir komut bırak.
    let _ = Command::new("cmd.exe")
        .raw_arg(format!("/c ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"", k.display()))
        .creation_flags(PENCERESIZ)
        .spawn();
}

fn main() {
    SESSIZ.store(std::env::args().any(|a| a == "--sessiz"), std::sync::atomic::Ordering::Relaxed);
    if std::env::args().any(|a| a == "--kaldir") {
        kaldir();
        return;
    }
    let k = klasor();
    let soru = format!(
        "SoundCarrier {SURUM} kurulsun mu?\n\nKonum: {}\nMasaüstüne ve Başlat menüsüne kısayol eklenir.\nYönetici izni gerekmez.",
        k.display()
    );
    if kutu(&soru, MB_YESNO | MB_ICONQUESTION) != IDYES {
        return;
    }
    match kur() {
        Ok(exe) => {
            if !SESSIZ.load(std::sync::atomic::Ordering::Relaxed) && kutu("SoundCarrier kuruldu.\n\nŞimdi açılsın mı?\n\n(İlk açılışta Windows Güvenlik Duvarı izin isterse \"İzin ver\" de.)", MB_YESNO | MB_ICONINFORMATION) == IDYES {
                let _ = Command::new(&exe).current_dir(&k).spawn();
            }
        }
        Err(e) => {
            kutu(&format!("Kurulum tamamlanamadı:\n\n{e}"), MB_OK | MB_ICONERROR);
        }
    }
}
