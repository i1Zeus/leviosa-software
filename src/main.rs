//! Leviosa Software: everything for one microphone.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod audio;
mod look;
mod overlay;
mod settings;
mod shortcut;
mod stream;
mod uninstall;

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::w;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Run by "Installed apps" in Windows Settings.
    if std::env::args().any(|a| a == "--uninstall") {
        uninstall::run();
        return Ok(());
    }
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    let _instance = unsafe { CreateMutexW(None, false, w!("LeviosaSoftwareSingleInstance")) }?;
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        overlay::ask_running_copy_to_show();
        return Ok(());
    }
    // `--tray` starts without a window (used at Windows start-up).
    app::run(std::env::args().any(|a| a == "--tray"))
}
