//! Looks for a newer release on GitHub and installs it after checking the download.
//!
//! The checksum comes from the same release, so it catches a broken or altered download,
//! not a release that was itself tampered with.
use crate::settings::folder;
use std::ffi::c_void;
use std::path::PathBuf;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::core::{HSTRING, PCWSTR, w};

const REPOSITORY: &str = "i1Zeus/leviosa-software";
const SETUP: &str = "Leviosa-Software-Setup.exe";
const LARGEST: usize = 40 * 1024 * 1024;

/// Closes a WinHTTP handle when dropped.
struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Option<Self> {
        (!raw.is_null()).then_some(Self(raw))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// An HTTPS request, up to the answer's status code. The other handles must outlive the last.
fn open(host: &str, path: &str, follow: bool) -> Option<([Handle; 3], u32)> {
    unsafe {
        let session = Handle::new(WinHttpOpen(w!("LeviosaSoftware"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(session.0, 15_000, 15_000, 30_000, 30_000).ok()?;
        let connection = Handle::new(WinHttpConnect(session.0, &HSTRING::from(host), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0, w!("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE,
        ))?;
        if !follow {
            let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_le_bytes();
            WinHttpSetOption(Some(request.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&never)).ok()?;
        }
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;
        let (mut status, mut length) = (0u32, size_of::<u32>() as u32);
        WinHttpQueryHeaders(
            request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(),
            Some((&raw mut status).cast()), &mut length, std::ptr::null_mut(),
        )
        .ok()?;
        Some(([request, connection, session], status))
    }
}

/// An HTTPS GET. Redirects are followed, and never to plain HTTP.
fn get(host: &str, path: &str) -> Option<Vec<u8>> {
    let ([request, _connection, _session], status) = open(host, path, true)?;
    if status != 200 {
        return None;
    }
    unsafe {
        let (mut body, mut chunk) = (Vec::new(), vec![0u8; 64 * 1024]);
        loop {
            let mut got = 0u32;
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut got).ok()?;
            if got == 0 {
                return Some(body);
            }
            body.extend_from_slice(&chunk[..got as usize]);
            if body.len() > LARGEST {
                return None;
            }
        }
    }
}

/// "1.2.3" (with or without a leading v) as numbers; anything else is refused.
fn parse(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.strip_prefix('v').unwrap_or(version).split('.');
    let mut number = || {
        let part = parts.next()?;
        part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok())?
    };
    let result = [number()?, number()?, number()?];
    parts.next().is_none().then_some(result)
}

pub enum Check {
    Latest,
    Newer(String),
    Failed,
}

fn compare(tag: &str, current: &str) -> Check {
    match (parse(tag), parse(current)) {
        (Some(new), Some(now)) if new > now => Check::Newer(format!("{}.{}.{}", new[0], new[1], new[2])),
        (Some(_), Some(_)) => Check::Latest,
        _ => Check::Failed,
    }
}

/// The newest release's tag, read from where the "latest release" page redirects to.
/// GitHub's API would say it too, but allows only 60 anonymous requests an hour for each
/// internet address, which many people can share.
fn latest_tag() -> Option<String> {
    let ([request, _connection, _session], status) = open("github.com", &format!("/{REPOSITORY}/releases/latest"), false)?;
    if status != 302 {
        return None;
    }
    let mut address = [0u16; 512];
    let mut length = size_of_val(&address) as u32;
    unsafe {
        WinHttpQueryHeaders(
            request.0, WINHTTP_QUERY_LOCATION, PCWSTR::null(),
            Some(address.as_mut_ptr().cast()), &mut length, std::ptr::null_mut(),
        )
    }
    .ok()?;
    let address = String::from_utf16(address.get(..length as usize / 2)?).ok()?;
    address.rsplit_once("/releases/tag/").map(|(_, tag)| tag.to_owned())
}

pub fn check() -> Check {
    latest_tag().map_or(Check::Failed, |tag| compare(&tag, env!("CARGO_PKG_VERSION")))
}

/// The checksum listed for a file in a SHA256SUMS file.
fn listed<'a>(sums: &'a str, file: &str) -> Option<&'a str> {
    sums.lines().find_map(|line| {
        let (hash, name) = line.trim().split_once(char::is_whitespace)?;
        (name.trim() == file && hash.len() == 64).then_some(hash)
    })
}

fn sha256(data: &[u8]) -> Option<String> {
    let mut digest = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut digest) }.ok().ok()?;
    Some(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Downloads that version's setup program and returns it once its checksum matches.
pub fn download(version: &str) -> Result<PathBuf, &'static str> {
    const NO_DOWNLOAD: &str = "The update could not be downloaded. Try again later.";
    parse(version).ok_or(NO_DOWNLOAD)?;
    let path = |file: &str| format!("/{REPOSITORY}/releases/download/v{version}/{file}");
    let sums = get("github.com", &path("SHA256SUMS.txt")).ok_or(NO_DOWNLOAD)?;
    let setup = get("github.com", &path(SETUP)).ok_or(NO_DOWNLOAD)?;
    let expected = listed(std::str::from_utf8(&sums).map_err(|_| NO_DOWNLOAD)?, SETUP).map(str::to_lowercase);
    if expected.is_none() || sha256(&setup) != expected {
        return Err("The downloaded update did not match its checksum, so it was not run.");
    }
    let directory = folder("LOCALAPPDATA").join("update");
    let file = directory.join(SETUP);
    std::fs::create_dir_all(&directory).and_then(|()| std::fs::write(&file, setup)).map_err(|_| NO_DOWNLOAD)?;
    Ok(file)
}

/// Only an installed copy can replace itself; a portable one is downloaded by hand.
pub fn installed() -> bool {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else { return false };
    let home = PathBuf::from(local).join("Programs").join("Leviosa Software");
    std::env::current_exe().is_ok_and(|exe| {
        exe.parent().is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(home.as_os_str()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(matches!(compare("v1.10.0", "1.9.3"), Check::Newer(v) if v == "1.10.0"));
        assert!(matches!(compare("v1.4.0", "1.4.0"), Check::Latest));
        assert!(matches!(compare("v1.3.9", "1.4.0"), Check::Latest));
        for bad in ["", "v2", "1.2.3.4", "1.2.x", "1.2.+3", "../../evil", "1.2.3-rc1"] {
            assert!(matches!(compare(bad, "1.0.0"), Check::Failed), "{bad}");
        }
    }

    #[test]
    #[ignore = "asks github.com"]
    fn the_latest_release_is_found() {
        let tag = latest_tag().expect("no answer");
        assert!(parse(&tag).is_some(), "{tag}");
        println!("latest release: {tag}");
    }

    #[test]
    fn the_checksum_of_the_right_file_is_picked() {
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let sums = format!("{a}  Leviosa-Software-portable.exe\r\n{b}  {SETUP}\r\n");
        assert_eq!(listed(&sums, SETUP), Some(b.as_str()));
        assert_eq!(listed("abc  Leviosa-Software-Setup.exe", SETUP), None);
    }

    #[test]
    fn sha256_matches_a_known_value() {
        assert_eq!(sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
