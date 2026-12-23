//! Removes everything the setup program and the app added for this user.
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use windows::Win32::UI::WindowsAndMessaging::{IDYES, MB_ICONQUESTION, MB_YESNO, MessageBoxW};
use windows::core::w;

const NO_WINDOW: u32 = 0x0800_0000;

fn quiet(program: &str, args: &[&str]) {
    let _ = Command::new(program).args(args).creation_flags(NO_WINDOW).output();
}

pub fn run() {
    let answer = unsafe {
        MessageBoxW(None, w!("Remove Leviosa Software from this PC?"), w!("Leviosa Software"), MB_YESNO | MB_ICONQUESTION)
    };
    if answer != IDYES {
        return;
    }
    let others = format!("PID ne {}", std::process::id());
    quiet("taskkill", &["/F", "/IM", "Leviosa Software.exe", "/FI", &others]);
    quiet("reg", &["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "LeviosaSoftware", "/f"]);
    quiet("reg", &["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\LeviosaSoftware", "/f"]);
    let path = |variable: &str, rest: &str| PathBuf::from(std::env::var_os(variable).unwrap_or_default()).join(rest);
    for file in [
        path("USERPROFILE", r"Desktop\Leviosa Software.lnk"),
        path("APPDATA", r"Microsoft\Windows\Start Menu\Programs\Leviosa Software.lnk"),
    ] {
        let _ = std::fs::remove_file(file);
    }
    let _ = std::fs::remove_dir_all(path("APPDATA", "LeviosaSoftware"));
    let _ = std::fs::remove_dir_all(path("LOCALAPPDATA", "LeviosaSoftware"));
    // A running program cannot delete itself, so a short-lived helper does it after we exit.
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(folder) = exe.parent().filter(|f| f.ends_with("Leviosa Software")) else { return };
    let _ = Command::new("cmd")
        .raw_arg(format!(
            r#"/C "ping 127.0.0.1 -n 3 >nul & del /q "{}" & rmdir "{}"""#,
            exe.display(),
            folder.display()
        ))
        .current_dir(std::env::temp_dir())
        .creation_flags(NO_WINDOW)
        .spawn();
}
