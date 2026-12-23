//! Leviosa Software: everything for one microphone.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod apps;
mod audio;
mod fonts;
mod keys;
mod lang;
mod look;
mod overlay;
mod settings;
mod shortcut;
mod sound;
mod stream;
mod uninstall;
mod update;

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
    // For Stream Deck buttons and scripts.
    let command = std::env::args().find_map(|a| match a.as_str() {
        "--toggle" => Some(app::TOGGLE),
        "--mute" => Some(app::MUTE),
        "--unmute" => Some(app::UNMUTE),
        "--quit" => Some(app::QUIT),
        _ => None,
    });
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
    let _instance = unsafe { CreateMutexW(None, false, w!("LeviosaSoftwareSingleInstance")) }?;
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        match command {
            Some(command) => overlay::send_to_running_copy(command),
            None => overlay::ask_running_copy_to_show(),
        }
        return Ok(());
    }
    // `--tray` starts without a window (used at Windows start-up).
    // Nothing to quit.
    if command == Some(app::QUIT) {
        return Ok(());
    }
    app::run(command.is_some() || std::env::args().any(|a| a == "--tray"), command)
}
