//! Which programs are running, for the per-app profiles.
use std::collections::HashMap;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible};
use windows::core::BOOL;

fn processes() -> HashMap<u32, String> {
    let mut found = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return found };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            found.insert(entry.th32ProcessID, String::from_utf16_lossy(&entry.szExeFile[..end]));
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    found
}

/// Every running program's file name.
pub fn running() -> Vec<String> {
    processes().into_values().collect()
}

unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
    unsafe {
        if IsWindowVisible(window).as_bool() && GetWindowTextLengthW(window) > 0 {
            let mut id = 0;
            GetWindowThreadProcessId(window, Some(&mut id));
            (*(list.0 as *mut Vec<u32>)).push(id);
        }
        true.into()
    }
}

/// Programs that have a window open, to choose a profile from.
pub fn windowed() -> Vec<String> {
    let mut ids: Vec<u32> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut ids as isize)) };
    let names = processes();
    let own = std::process::id();
    let mut list: Vec<String> = ids
        .iter()
        .filter(|&&id| id != own)
        .filter_map(|id| names.get(id).cloned())
        .filter(|name| !name.eq_ignore_ascii_case("explorer.exe"))
        .collect();
    list.sort_by_key(|name| name.to_lowercase());
    list.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    list
}
