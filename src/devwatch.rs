//! Tells the device thread when a Razer device comes or goes, or the PC resumes from sleep:
//! a late or re-plugged dongle, a mouse switching between cable and wireless, a slow boot.
//! Its own thread with a hidden window, so it works in any process.

use crate::device as d;
use crate::state::Shared;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::GUID;

const KB: u8 = 1;
const MOUSE: u8 = 2;
const TIMER: usize = 1;
/// Events come in bursts (one per HID interface): act once they stop.
const DEBOUNCE_MS: u32 = 1000;
/// Devices take a moment to come back after sleep.
const RESUME_MS: u32 = 3000;
const HID_INTERFACE: GUID = GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
/// Devices to reconnect when the timer fires.
static PENDING: AtomicU8 = AtomicU8::new(0);

pub fn spawn(shared: Arc<Shared>) {
    if SHARED.set(shared).is_ok() {
        std::thread::Builder::new().name("devwatch".into()).spawn(run).ok();
    }
}

fn run() {
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    unsafe {
        // A hidden top-level window: message-only windows don't get the resume broadcast.
        let hwnd = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
        if hwnd.is_null() {
            return;
        }
        SetWindowLongPtrW(hwnd, GWLP_WNDPROC, wndproc as *const () as isize);
        let mut filter: DEV_BROADCAST_DEVICEINTERFACE_W = std::mem::zeroed();
        filter.dbcc_size = std::mem::size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32;
        filter.dbcc_devicetype = DBT_DEVTYP_DEVICEINTERFACE;
        filter.dbcc_classguid = HID_INTERFACE;
        if RegisterDeviceNotificationW(hwnd, &filter as *const _ as *const _, DEVICE_NOTIFY_WINDOW_HANDLE).is_null() {
            crate::tray::dlog("devwatch: no device notifications");
        }
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_DEVICECHANGE if wp as u32 == DBT_DEVICEARRIVAL || wp as u32 == DBT_DEVICEREMOVECOMPLETE => {
                if let Some(path) = interface_path(lp) {
                    schedule(hwnd, affected(&path), DEBOUNCE_MS);
                }
            }
            WM_POWERBROADCAST if wp as u32 == PBT_APMRESUMEAUTOMATIC => schedule(hwnd, KB | MOUSE, RESUME_MS),
            WM_TIMER if wp == TIMER => {
                KillTimer(hwnd, TIMER);
                let bits = PENDING.swap(0, Ordering::Relaxed);
                crate::tray::dlog(format!("devices changed ({bits})"));
                if let Some(s) = SHARED.get() {
                    s.reconnect(bits & KB != 0, bits & MOUSE != 0);
                }
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

/// (Re)start the debounce timer.
fn schedule(hwnd: HWND, devices: u8, ms: u32) {
    if devices != 0 {
        PENDING.fetch_or(devices, Ordering::Relaxed);
        unsafe { SetTimer(hwnd, TIMER, ms, None) };
    }
}

/// Device path out of a `WM_DEVICECHANGE` for a device interface.
unsafe fn interface_path(lp: LPARAM) -> Option<String> {
    unsafe {
        let hdr = lp as *const DEV_BROADCAST_HDR;
        if hdr.is_null() || (*hdr).dbch_devicetype != DBT_DEVTYP_DEVICEINTERFACE {
            return None;
        }
        let dev = lp as *const DEV_BROADCAST_DEVICEINTERFACE_W;
        let chars = ((*hdr).dbch_size as usize).saturating_sub(std::mem::offset_of!(DEV_BROADCAST_DEVICEINTERFACE_W, dbcc_name)) / 2;
        let name = std::slice::from_raw_parts((&raw const (*dev).dbcc_name).cast::<u16>(), chars);
        let len = name.iter().position(|&c| c == 0).unwrap_or(chars);
        Some(String::from_utf16_lossy(&name[..len]))
    }
}

/// Which of our devices a path like `\\?\HID#VID_1532&PID_00C1&MI_00#…` belongs to.
fn affected(path: &str) -> u8 {
    let path = path.to_ascii_uppercase();
    let is = |pid: u16| path.contains(&format!("VID_{:04X}&PID_{pid:04X}", d::RAZER_VID));
    if is(d::KB_PID) {
        KB
    } else if d::MOUSE_PIDS.iter().any(|&p| is(p)) {
        MOUSE
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_path_from_a_notification() {
        let name: Vec<u16> = "HID#VID_1532&PID_0266\0".encode_utf16().collect();
        let offset = std::mem::offset_of!(DEV_BROADCAST_DEVICEINTERFACE_W, dbcc_name);
        // u32 storage keeps the header aligned.
        let mut buf = vec![0u32; (offset + name.len() * 2).div_ceil(4)];
        unsafe {
            let dev = buf.as_mut_ptr().cast::<DEV_BROADCAST_DEVICEINTERFACE_W>();
            (&raw mut (*dev).dbcc_size).write((offset + name.len() * 2) as u32);
            (&raw mut (*dev).dbcc_devicetype).write(DBT_DEVTYP_DEVICEINTERFACE);
            std::ptr::copy_nonoverlapping(name.as_ptr(), buf.as_mut_ptr().cast::<u8>().add(offset).cast::<u16>(), name.len());
            assert_eq!(interface_path(buf.as_ptr() as LPARAM).as_deref(), Some("HID#VID_1532&PID_0266"));
        }
    }

    #[test]
    fn only_our_devices_count() {
        let path = |ids: &str| format!(r"\\?\hid#{ids}&mi_00#8&1&0&0000#{{4d1e55b2-f16f-11cf-88cb-001111000030}}");
        assert_eq!(affected(&path("vid_1532&pid_0266")), KB);
        assert_eq!(affected(&path("vid_1532&pid_00c1")), MOUSE);
        assert_eq!(affected(&path("VID_1532&PID_00C0")), MOUSE);
        assert_eq!(affected(&path("vid_1532&pid_0084")), 0);
        assert_eq!(affected(&path("vid_046d&pid_0266")), 0);
    }
}
