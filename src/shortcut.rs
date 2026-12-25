//! Start menu shortcut, rewritten at every tray start: first run, after an update, or after the exe moved.

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows_sys::core::{GUID, HRESULT};

const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
const IID_SHELL_LINK_W: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const IID_PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);

// Method slots in the COM vtables (windows-sys has no interface wrappers).
const QUERY_INTERFACE: usize = 0;
const RELEASE: usize = 2;
const SET_DESCRIPTION: usize = 7;
const SET_WORKING_DIRECTORY: usize = 9;
const SET_ICON_LOCATION: usize = 17;
const SET_PATH: usize = 20;
const PERSIST_SAVE: usize = 6;

/// The function in `slot` of a COM object's vtable, as type `F`.
unsafe fn method<F: Copy>(obj: *mut c_void, slot: usize) -> F {
    unsafe {
        let vtable = *(obj as *const *const *const c_void);
        std::mem::transmute_copy(&*vtable.add(slot))
    }
}

type SetStr = unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT;

fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().to_string_lossy().encode_utf16().chain(Some(0)).collect()
}

fn check(hr: HRESULT, what: &str) -> Result<(), String> {
    if hr >= 0 { Ok(()) } else { Err(format!("{what}: 0x{hr:08x}")) }
}

/// A .ico holding one 256 px PNG of the tray icon (the exe has no icon resource).
fn ico() -> Result<Vec<u8>, String> {
    let mut img = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut img, 256, 256);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut w = enc.write_header().map_err(|e| e.to_string())?;
        w.write_image_data(&crate::tray::icon_rgba(0, 256)).map_err(|e| e.to_string())?;
    }
    // header (reserved, type 1, 1 image), then the entry: 0 x 0 means 256, 1 plane, 32 bpp, size, offset
    let mut out = vec![0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 32, 0];
    out.extend((img.len() as u32).to_le_bytes());
    out.extend(22u32.to_le_bytes());
    out.extend(img);
    Ok(out)
}

fn save_link(link: &Path, target: &Path, icon: &Path) -> Result<(), String> {
    unsafe {
        let init = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        check(init, "CoInitializeEx")?;
        let result = (|| {
            let mut shell: *mut c_void = std::ptr::null_mut();
            check(CoCreateInstance(&CLSID_SHELL_LINK, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_SHELL_LINK_W, &mut shell), "CoCreateInstance")?;
            let set = |slot: usize, v: &[u16]| check(method::<SetStr>(shell, slot)(shell, v.as_ptr()), "shell link");
            let saved = (|| {
                set(SET_PATH, &wide(target))?;
                set(SET_WORKING_DIRECTORY, &wide(target.parent().unwrap_or(target)))?;
                set(SET_DESCRIPTION, &wide(Path::new("Razer keyboard and mouse settings")))?;
                let set_icon: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT = method(shell, SET_ICON_LOCATION);
                check(set_icon(shell, wide(icon).as_ptr(), 0), "icon")?;
                let query: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT = method(shell, QUERY_INTERFACE);
                let mut file: *mut c_void = std::ptr::null_mut();
                check(query(shell, &IID_PERSIST_FILE, &mut file), "IPersistFile")?;
                let save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT = method(file, PERSIST_SAVE);
                let r = check(save(file, wide(link).as_ptr(), 1), "save shortcut");
                method::<unsafe extern "system" fn(*mut c_void) -> u32>(file, RELEASE)(file);
                r
            })();
            method::<unsafe extern "system" fn(*mut c_void) -> u32>(shell, RELEASE)(shell);
            saved
        })();
        CoUninitialize();
        result
    }
}

fn start_menu_link() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Start Menu\Programs\RazerLite.lnk"))
}

/// Create or refresh the Start menu entry for this exe, in the background.
pub fn ensure() {
    std::thread::spawn(|| {
        let run = || -> Result<(), String> {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let link = start_menu_link().ok_or("no APPDATA")?;
            let icon = crate::config::path().with_file_name("razerlite.ico");
            if let Some(dir) = icon.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            std::fs::write(&icon, ico()?).map_err(|e| e.to_string())?;
            save_link(&link, &exe, &icon)
        };
        if let Err(e) = run() {
            crate::tray::dlog(format!("start menu shortcut: {e}"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_shortcut_and_icon() {
        let dir = std::env::temp_dir().join(format!("razerlite-lnk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (link, icon) = (dir.join("t.lnk"), dir.join("t.ico"));
        std::fs::write(&icon, ico().unwrap()).unwrap();
        save_link(&link, &std::env::current_exe().unwrap(), &icon).unwrap();
        // .lnk files start with the header size, 0x4c.
        assert_eq!(std::fs::read(&link).unwrap()[..4], [0x4c, 0, 0, 0]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
