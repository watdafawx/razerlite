//! Self-update from GitHub releases (same scheme as qalam): check, download razerlite.exe, verify its
//! SHA-256 against the release's SHA256SUMS.txt and its signature (razerlite.exe.sig, made by
//! tools/sign-release.ps1) against the built-in public key, then swap the running exe
//! (rename old -> razerlite.old.exe, write new, start it with --after-update).

use std::path::PathBuf;
use std::sync::Mutex;
use windows_sys::Win32::Networking::WinHttp::*;
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PUBLIC_P256_MAGIC, BCRYPT_SHA256_ALG_HANDLE, BCryptDestroyKey, BCryptHash, BCryptImportKeyPair, BCryptVerifySignature,
};

const API: &str = "https://api.github.com/repos/watdafawx/razerlite/releases/latest";
const EXE: &str = "razerlite.exe";
const SIG: &str = "razerlite.exe.sig";
/// ECDSA P-256 public key (X then Y, hex) that release signatures must match.
const PUBLIC_KEY: &str = include_str!("../assets/update-key.pub");

#[derive(Clone, Debug)]
pub struct Update {
    pub version: String,
    exe_url: String,
    sums_url: String,
    sig_url: String,
}

/// Latest update found by the checker, for the tray to install.
pub static FOUND: Mutex<Option<Update>> = Mutex::new(None);

fn parse_ver(s: &str) -> Vec<u32> {
    s.trim_start_matches('v').split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

pub fn newer(remote: &str, local: &str) -> bool {
    parse_ver(remote) > parse_ver(local)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// HTTPS GET with WinHTTP (system proxy, follows redirects).
fn get(url: &str) -> Result<Vec<u8>, String> {
    let rest = url.strip_prefix("https://").ok_or("not https")?;
    let (host, path) = rest.split_once('/').map(|(h, p)| (h, format!("/{p}"))).unwrap_or((rest, "/".into()));
    unsafe {
        let session = WinHttpOpen(wide("razerlite-updater").as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, std::ptr::null(), std::ptr::null(), 0);
        if session.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let close = |h: *mut core::ffi::c_void| {
            if !h.is_null() {
                WinHttpCloseHandle(h);
            }
        };
        let conn = WinHttpConnect(session, wide(host).as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0);
        let req = if conn.is_null() {
            std::ptr::null_mut()
        } else {
            WinHttpOpenRequest(conn, wide("GET").as_ptr(), wide(&path).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_SECURE)
        };
        let result = (|| {
            if req.is_null() {
                return Err("connect failed".to_string());
            }
            let headers: Vec<u16> = "Accept: application/vnd.github+json\r\n".encode_utf16().collect();
            if WinHttpSendRequest(req, headers.as_ptr(), headers.len() as u32, std::ptr::null(), 0, 0, 0) == 0 {
                return Err("send failed".into());
            }
            if WinHttpReceiveResponse(req, std::ptr::null_mut()) == 0 {
                return Err("no response".into());
            }
            let mut status = 0u32;
            let mut size = 4u32;
            WinHttpQueryHeaders(req, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), &mut status as *mut u32 as *mut _, &mut size, std::ptr::null_mut());
            if status != 200 {
                return Err(format!("HTTP {status}"));
            }
            let mut body = Vec::new();
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let mut n = 0u32;
                if WinHttpReadData(req, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut n) == 0 {
                    return Err("read failed".into());
                }
                if n == 0 {
                    break;
                }
                body.extend_from_slice(&buf[..n as usize]);
                if body.len() > 64 * 1024 * 1024 {
                    return Err("response too big".into());
                }
            }
            Ok(body)
        })();
        close(req);
        close(conn);
        close(session);
        result
    }
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0, data.as_ptr(), data.len() as u32, out.as_mut_ptr(), 32) };
    out
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}

/// Is `sig` (r then s, 64 bytes) a valid ECDSA P-256 / SHA-256 signature of `message`?
fn signature_ok(public_key: &str, message: &[u8], sig: &[u8]) -> bool {
    let Some(xy) = unhex(public_key.trim()).filter(|k| k.len() == 64) else { return false };
    // BCRYPT_ECCKEY_BLOB: magic, coordinate length, X, Y.
    let blob = [&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes()[..], &32u32.to_le_bytes(), &xy].concat();
    let hash = sha256(message);
    unsafe {
        let mut key = std::ptr::null_mut();
        if BCryptImportKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, std::ptr::null_mut(), BCRYPT_ECCPUBLIC_BLOB, &mut key, blob.as_ptr(), blob.len() as u32, 0) != 0 {
            return false;
        }
        let ok = BCryptVerifySignature(key, std::ptr::null(), hash.as_ptr(), hash.len() as u32, sig.as_ptr(), sig.len() as u32, 0) == 0;
        BCryptDestroyKey(key);
        ok
    }
}

/// Check a downloaded exe against the release's checksum, then its signature. The signed text
/// includes the version, so an old signed exe can't be passed off as a newer release.
fn verify(exe: &[u8], sums: &str, sig: &[u8], version: &str, public_key: &str) -> Result<(), String> {
    let want = sums.lines().find_map(|l| l.split_once("  ").filter(|(_, n)| n.trim() == EXE).map(|(h, _)| h.trim().to_lowercase())).ok_or("razerlite.exe missing from SHA256SUMS.txt")?;
    let got = hex(&sha256(exe));
    if got != want {
        return Err(format!("checksum mismatch (got {got})"));
    }
    if !signature_ok(public_key, format!("razerlite {version} {got}").as_bytes(), sig) {
        return Err(format!("{version} has a bad signature, so it was not installed"));
    }
    Ok(())
}

/// Ask GitHub for the latest release; Some if it's newer than this build.
pub fn check() -> Result<Option<Update>, String> {
    let body = get(API)?;
    let v: serde_json::Value = serde_json::from_slice(&body).map_err(|e| e.to_string())?;
    let tag = v["tag_name"].as_str().ok_or("no tag")?.to_string();
    if !newer(&tag, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    let asset = |name: &str| v["assets"].as_array().and_then(|a| a.iter().find(|x| x["name"] == name).and_then(|x| x["browser_download_url"].as_str()).map(str::to_string));
    let exe_url = asset(EXE).ok_or("release has no razerlite.exe")?;
    let sums_url = asset("SHA256SUMS.txt").ok_or("release has no SHA256SUMS.txt")?;
    let sig_url = asset(SIG).ok_or_else(|| format!("{tag} isn't signed (no {SIG}), so it won't be installed"))?;
    Ok(Some(Update { version: tag, exe_url, sums_url, sig_url }))
}

fn old_path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("razerlite.old.exe"))
}

/// Remove the previous exe left behind by an update.
pub fn cleanup() {
    if let Some(p) = old_path() {
        let _ = std::fs::remove_file(p);
    }
}

/// Dev builds (running from cargo's target folder) never replace themselves.
pub fn is_dev_build() -> bool {
    std::env::current_exe().is_ok_and(|p| p.to_string_lossy().to_lowercase().contains("\\target\\"))
}

/// Download, verify and swap in the new exe, then start it. Caller quits afterwards.
pub fn apply(u: &Update) -> Result<(), String> {
    if is_dev_build() {
        return Err("dev build: not replacing it (install RazerLite first)".into());
    }
    let exe = get(&u.exe_url)?;
    let sums = String::from_utf8_lossy(&get(&u.sums_url)?).to_string();
    let sig = get(&u.sig_url).map_err(|e| format!("can't download the signature, so {} was not installed: {e}", u.version))?;
    verify(&exe, &sums, &sig, &u.version, PUBLIC_KEY)?;
    if exe.len() < 100_000 || &exe[..2] != b"MZ" {
        return Err("download isn't an exe".into());
    }
    let cur = std::env::current_exe().map_err(|e| e.to_string())?;
    let old = old_path().ok_or("no exe path")?;
    let _ = std::fs::remove_file(&old);
    // A running exe can't be overwritten, but it can be renamed.
    std::fs::rename(&cur, &old).map_err(|e| format!("rename: {e}"))?;
    if let Err(e) = std::fs::write(&cur, &exe) {
        let _ = std::fs::rename(&old, &cur);
        return Err(format!("write: {e}"));
    }
    std::process::Command::new(&cur).args(["--tray", "--after-update"]).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// Background checker: shortly after start, then every 12 hours.
pub fn spawn() {
    std::thread::Builder::new()
        .name("update".into())
        .spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(20));
            loop {
                check_now(false);
                std::thread::sleep(std::time::Duration::from_secs(12 * 3600));
            }
        })
        .ok();
}

/// Check and tell the tray. `manual` = from the tray menu (also report "up to date" and errors).
pub fn check_now(manual: bool) {
    let r = check();
    crate::tray::dlog(format!("update check: {r:?}"));
    match r {
        Ok(Some(u)) => {
            *FOUND.lock().unwrap() = Some(u);
            crate::tray::post(crate::tray::TrayMsg::UpdateFound);
        }
        Ok(None) if manual => crate::state::toast("RazerLite is up to date", &format!("You're on v{}.", env!("CARGO_PKG_VERSION"))),
        Err(e) if manual => crate::state::toast("Couldn't check for updates", &e),
        _ => {}
    }
}

/// Install in the background; the tray quits once the new exe has started.
pub fn install(u: Update) {
    std::thread::spawn(move || match apply(&u) {
        Ok(()) => crate::tray::post(crate::tray::TrayMsg::Quit),
        Err(e) => {
            crate::tray::dlog(format!("update failed: {e}"));
            crate::state::toast("RazerLite update failed", &e);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Throwaway key (its private half was never saved) and its signature of TEST_EXE as v9.9.9,
    /// both produced by tools/sign-release.ps1.
    const TEST_KEY: &str = "ef1c8be0f19c33d892c8fe373ece29c8f0cf7acf13a90d8cd12854a201e6e932e68522cd656e6e8ef66e89fb40840d79d844553e70772a4c45b5c7d94f769315";
    const TEST_SIG: &str = "5f781f8ff40132352909041157bd33d11e93d7a51047f7adb0a5c13c704c711a5bdd2ca79c0cdd492623f5e0675f2470f82f908d6e3887b2483e138993a3296a";
    const TEST_EXE: &[u8] = b"MZ razerlite test exe";

    fn sums(exe: &[u8]) -> String {
        format!("{}  razerlite.exe", hex(&sha256(exe)))
    }

    #[test]
    fn valid_signature() {
        verify(TEST_EXE, &sums(TEST_EXE), &unhex(TEST_SIG).unwrap(), "v9.9.9", TEST_KEY).unwrap();
    }

    #[test]
    fn tampered_releases_are_rejected() {
        let sig = unhex(TEST_SIG).unwrap();
        // A swapped exe with a matching checksum: only the signature catches it.
        let evil = b"MZ razerlite evil exe";
        assert!(verify(evil, &sums(evil), &sig, "v9.9.9", TEST_KEY).unwrap_err().contains("bad signature"));
        assert!(verify(evil, &sums(TEST_EXE), &sig, "v9.9.9", TEST_KEY).unwrap_err().contains("checksum mismatch"));
        // An old signed exe re-published under a newer tag.
        assert!(verify(TEST_EXE, &sums(TEST_EXE), &sig, "v10.0.0", TEST_KEY).is_err());
        let mut flipped = sig.clone();
        flipped[10] ^= 1;
        assert!(verify(TEST_EXE, &sums(TEST_EXE), &flipped, "v9.9.9", TEST_KEY).is_err());
        // Signed with a key other than ours.
        assert!(verify(TEST_EXE, &sums(TEST_EXE), &sig, "v9.9.9", PUBLIC_KEY).is_err());
    }

    #[test]
    fn missing_signature_is_rejected() {
        let sig = unhex(TEST_SIG).unwrap();
        for bad in [&[][..], &sig[..63], b"<html>Not Found</html>"] {
            assert!(verify(TEST_EXE, &sums(TEST_EXE), bad, "v9.9.9", TEST_KEY).unwrap_err().contains("bad signature"));
        }
    }

    #[test]
    fn built_in_key_is_well_formed() {
        assert_eq!(unhex(PUBLIC_KEY.trim()).unwrap().len(), 64);
    }

    #[test]
    fn versions() {
        assert!(newer("v0.1.10", "0.1.9"));
        assert!(!newer("v0.1.4", "0.1.4"));
        assert!(newer("v1.0.0", "0.9.9"));
    }

    #[test]
    fn sha() {
        assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
