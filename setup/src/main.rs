//! Installs Leviosa Software for the current user. No administrator rights needed.
//! `/S` installs without asking.
#![windows_subsystem = "windows"]
use std::error::Error;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, IPersistFile};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, FOLDERID_Programs, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IDOK, MB_ICONERROR, MB_ICONINFORMATION, MB_OKCANCEL, MessageBoxW, PostMessageW, WM_APP,
};
use windows::core::{GUID, HSTRING, Interface, PCWSTR, w};

const APP: &[u8] = include_bytes!(env!("LEVIOSA_EXE"));
const NAME: &str = "Leviosa Software";

fn known_folder(id: &GUID) -> windows::core::Result<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None)?;
        let path = raw.to_string().unwrap_or_default();
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(path.into())
    }
}

fn shortcut(folder: &GUID, target: &Path) -> windows::core::Result<()> {
    let file = known_folder(folder)?.join(format!("{NAME}.lnk"));
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_ALL)?;
        link.SetPath(&HSTRING::from(target.as_os_str()))?;
        if let Some(dir) = target.parent() {
            link.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        link.cast::<IPersistFile>()?.Save(&HSTRING::from(file.as_os_str()), true)
    }
}

/// The app's always-present hidden window, if a copy is running.
fn running() -> Option<HWND> {
    unsafe { FindWindowW(w!("LeviosaBadge"), PCWSTR::null()) }.ok()
}

/// Asks the running copy to quit properly, which older versions ignore.
fn ask_to_quit() {
    let Some(window) = running() else { return };
    // The command message and the number for "quit", as the app knows them.
    let _ = unsafe { PostMessageW(Some(window), WM_APP + 2, WPARAM(4), LPARAM(0)) };
    for _ in 0..20 {
        std::thread::sleep(std::time::Duration::from_millis(150));
        if running().is_none() {
            return;
        }
    }
}

fn install() -> Result<(), Box<dyn Error>> {
    let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("no LOCALAPPDATA")?).join("Programs").join(NAME);
    let exe = folder.join(format!("{NAME}.exe"));
    std::fs::create_dir_all(&folder)?;
    let quiet = |program: &str, args: &[&str]| Command::new(program).args(args).creation_flags(0x0800_0000).output();
    // An older copy has to be closed before its file can be replaced.
    ask_to_quit();
    quiet("taskkill", &["/F", "/IM", "Leviosa Software.exe"])?;
    let mut written = std::fs::write(&exe, APP);
    for _ in 0..10 {
        if written.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        written = std::fs::write(&exe, APP);
    }
    written?;
    shortcut(&FOLDERID_Desktop, &exe)?;
    shortcut(&FOLDERID_Programs, &exe)?;

    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\LeviosaSoftware";
    let location = folder.display().to_string();
    let icon = exe.display().to_string();
    let remove = format!("\"{}\" --uninstall", exe.display());
    let size = (APP.len() / 1024).to_string();
    for (name, kind, value) in [
        ("DisplayName", "REG_SZ", NAME),
        ("DisplayVersion", "REG_SZ", env!("CARGO_PKG_VERSION")),
        ("Publisher", "REG_SZ", NAME),
        ("DisplayIcon", "REG_SZ", &icon),
        ("InstallLocation", "REG_SZ", &location),
        ("UninstallString", "REG_SZ", &remove),
        ("EstimatedSize", "REG_DWORD", &size),
        ("NoModify", "REG_DWORD", "1"),
        ("NoRepair", "REG_DWORD", "1"),
    ] {
        quiet("reg", &["add", key, "/v", name, "/t", kind, "/d", value, "/f"])?;
    }
    Command::new(&exe).current_dir(&folder).spawn()?;
    Ok(())
}

fn main() {
    let silent = std::env::args().any(|a| a.eq_ignore_ascii_case("/S"));
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if !silent {
        let question = if running().is_some() {
            w!("Leviosa Software is running.\n\nSetup will close it, install this version and open it again.")
        } else {
            w!("Install Leviosa Software for your account?\n\nIt adds a Desktop and Start menu shortcut, can be removed from Installed apps, and opens when setup finishes.")
        };
        let answer = unsafe {
            MessageBoxW(
                None,
                question,
                w!("Leviosa Software Setup"),
                MB_OKCANCEL | MB_ICONINFORMATION,
            )
        };
        if answer != IDOK {
            return;
        }
    }
    if let Err(e) = install() {
        unsafe { MessageBoxW(None, &HSTRING::from(format!("Installation failed: {e}")), w!("Leviosa Software Setup"), MB_ICONERROR) };
        std::process::exit(1);
    }
}
