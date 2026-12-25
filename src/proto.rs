//! Razer 90-byte feature-report protocol.
//!
//! Layout (same as Synapse 4 and OpenRazer):
//!   [0] status   [1] transaction id   [2..4] remaining packets (u16 BE)
//!   [4] protocol type   [5] data size   [6] command class   [7] command id
//!   [8..88] arguments   [88] xor checksum of bytes 2..88   [89] reserved

use anyhow::{Context, Result};
use hidapi::HidDevice;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

pub const REPORT_LEN: usize = 90;

#[derive(Debug, Clone, Copy)]
pub struct Cmd {
    pub size: u8,
    pub class: u8,
    pub id: u8,
}

pub const fn cmd(size: u8, class: u8, id: u8) -> Cmd {
    Cmd { size, class, id }
}

static TXN: AtomicU8 = AtomicU8::new(0);

fn next_txn() -> u8 {
    // Synapse cycles 0..=31. Each process starts elsewhere (pids are multiples of 4), so one
    // can't mistake a reply left over from another for its own.
    TXN.fetch_add(1, Ordering::Relaxed).wrapping_add((std::process::id() / 4) as u8) % 32
}

/// Longer than any healthy transaction. Past it we go ahead unlocked: the reply checks still apply.
const LOCK_WAIT: Duration = Duration::from_millis(1500);

/// A named mutex, as a plain integer so it can sit in a static.
fn named_mutex(name: &str) -> usize {
    let name: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
    unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) as usize }
}

/// Held for one transaction. Must be dropped on the thread that took it.
struct BusGuard(HANDLE);

impl Drop for BusGuard {
    fn drop(&mut self) {
        unsafe { ReleaseMutex(self.0) };
    }
}

fn lock(mutex: usize, timeout: Duration) -> Option<BusGuard> {
    let h = mutex as HANDLE;
    // Abandoned (the owner exited mid-transaction) still makes us the owner.
    matches!(unsafe { WaitForSingleObject(h, timeout.as_millis() as u32) }, WAIT_OBJECT_0 | WAIT_ABANDONED).then(|| BusGuard(h))
}

/// One transaction at a time across every thread and RazerLite process (tray, window, lighting
/// stream, --mcp): a device has a single reply buffer.
fn lock_bus() -> Option<BusGuard> {
    static BUS: OnceLock<usize> = OnceLock::new();
    lock(*BUS.get_or_init(|| named_mutex("Local\\RazerLite.Hid")), LOCK_WAIT)
}

pub fn build(c: Cmd, args: &[u8], size_override: Option<u8>) -> [u8; REPORT_LEN] {
    let mut r = [0u8; REPORT_LEN];
    r[1] = next_txn();
    r[5] = size_override.unwrap_or(c.size);
    r[6] = c.class;
    r[7] = c.id;
    let n = args.len().min(80);
    r[8..8 + n].copy_from_slice(&args[..n]);
    r[88] = r[2..88].iter().fold(0, |a, b| a ^ b);
    r
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    New,
    Busy,
    Ok,
    Fail,
    Timeout,
    NotSupported,
    Unknown(u8),
}

impl From<u8> for Status {
    fn from(v: u8) -> Self {
        match v {
            0 => Status::New,
            1 => Status::Busy,
            2 => Status::Ok,
            3 => Status::Fail,
            4 => Status::Timeout,
            5 => Status::NotSupported,
            x => Status::Unknown(x),
        }
    }
}

pub struct Response {
    pub raw: [u8; REPORT_LEN],
}

impl Response {
    pub fn status(&self) -> Status {
        self.raw[0].into()
    }
    pub fn args(&self) -> &[u8] {
        &self.raw[8..88]
    }
}

/// Send one command and read the reply.
/// Retries while the device is busy, and resends if another program (e.g. Synapse)
/// grabbed the shared reply buffer first.
pub fn transact(dev: &HidDevice, c: Cmd, args: &[u8], size_override: Option<u8>) -> Result<Response> {
    let mut last_err = None;
    for attempt in 0..8u64 {
        match transact_once(dev, c, args, size_override) {
            Ok(r) => return Ok(r),
            Err(Attempt::Retry(e)) => {
                last_err = Some(e);
                // Vary the timing so we land between another program's packets.
                std::thread::sleep(Duration::from_millis(1 + (attempt * 7) % 13));
            }
            Err(Attempt::Fatal(e)) => return Err(e),
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow::anyhow!("no reply")))
}

enum Attempt {
    Retry(anyhow::Error),
    Fatal(anyhow::Error),
}

fn transact_once(dev: &HidDevice, c: Cmd, args: &[u8], size_override: Option<u8>) -> Result<Response, Attempt> {
    // Released on return, so never held across a retry back-off.
    let _bus = lock_bus();
    let req = build(c, args, size_override);
    let mut out = [0u8; REPORT_LEN + 1]; // report id 0 prefix
    out[1..].copy_from_slice(&req);
    dev.send_feature_report(&out).context("send_feature_report").map_err(Attempt::Fatal)?;
    await_reply(&req, || {
        std::thread::sleep(Duration::from_millis(3));
        let mut inb = [0u8; REPORT_LEN + 1];
        let n = dev.get_feature_report(&mut inb).context("get_feature_report")?;
        anyhow::ensure!(n >= REPORT_LEN, "short reply ({n} bytes)");
        // hidapi on Windows keeps the report id byte at [0].
        let mut raw = [0u8; REPORT_LEN];
        raw.copy_from_slice(&inb[n - REPORT_LEN..n]);
        Ok(raw)
    })
}

/// How long the buffer may hold something else before we send the request again.
const RESEND_AFTER: Duration = Duration::from_millis(150);
/// How long the device may stay busy with our request (the dongle relays it over the air).
const BUSY_LIMIT: Duration = Duration::from_secs(1);

/// Poll the reply buffer until it holds the answer to `req`. Right after another command it
/// can still show that one's reply, so a mismatch means "not yet" until `RESEND_AFTER`:
/// resending at once only restarts the wait, and the next attempt then sees our own old reply.
fn await_reply(req: &[u8; REPORT_LEN], mut read: impl FnMut() -> Result<[u8; REPORT_LEN]>) -> Result<Response, Attempt> {
    let start = Instant::now();
    let mut taken = false;
    loop {
        let resp = Response { raw: read().map_err(Attempt::Fatal)? };
        let raw = &resp.raw;
        let ours = raw[1] == req[1] && raw[6..8] == req[6..8];
        match resp.status() {
            Status::Busy | Status::New => taken |= ours,
            Status::Ok if ours => return Ok(resp),
            s if ours => {
                return Err(Attempt::Fatal(anyhow::anyhow!("device returned {s:?} for {:02x}:{:02x}", req[6], req[7])));
            }
            _ => {}
        }
        if start.elapsed() < if taken { BUSY_LIMIT } else { RESEND_AFTER } {
            continue;
        }
        // Resending while the device is working on the request would only queue another.
        return Err(match resp.status() {
            _ if taken => Attempt::Fatal(anyhow::anyhow!("device stayed busy with {:02x}:{:02x}", req[6], req[7])),
            Status::Busy | Status::New => Attempt::Retry(anyhow::anyhow!("device stayed busy")),
            _ => Attempt::Retry(anyhow::anyhow!("no reply to {:02x}:{:02x}, only one for {:02x}:{:02x} (is another program using the device?)", req[6], req[7], raw[6], raw[7])),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_layout_and_checksum() {
        let r = build(cmd(80, 0x02, 0x12), &[1, 18, 0, 142, 113], None);
        assert_eq!(r.len(), REPORT_LEN);
        assert_eq!((r[5], r[6], r[7]), (80, 0x02, 0x12));
        assert_eq!(&r[8..13], &[1, 18, 0, 142, 113]);
        let xor = r[2..88].iter().fold(0u8, |a, b| a ^ b);
        assert_eq!(r[88], xor);
        assert!(r[1] < 32, "transaction id cycles 0..=31");
    }

    #[test]
    fn mutex_excludes_and_survives_an_abandoned_owner() {
        let m = named_mutex(&format!("Local\\RazerLite.Test.{}", std::process::id()));
        let held = lock(m, Duration::ZERO).expect("free mutex");
        assert!(std::thread::spawn(move || lock(m, Duration::ZERO).is_none()).join().unwrap(), "second thread got in");
        drop(held);
        // A thread that ends while owning it leaves it abandoned, like a killed process.
        std::thread::spawn(move || std::mem::forget(lock(m, Duration::from_secs(1)).expect("free again"))).join().unwrap();
        assert!(lock(m, Duration::from_secs(1)).is_some());
    }

    fn reply(req: &[u8; REPORT_LEN], status: u8) -> [u8; REPORT_LEN] {
        let mut r = *req;
        r[0] = status;
        r
    }

    #[test]
    fn a_leftover_reply_is_waited_out() {
        let req = build(cmd(7, 0x04, 0x05), &[1], None);
        let old = reply(&build(cmd(80, 0x04, 0x06), &[1], None), 2);
        let mut reads = [old, old, old, reply(&req, 1), reply(&req, 2)].into_iter();
        assert!(await_reply(&req, || Ok(reads.next().unwrap())).is_ok());
    }

    #[test]
    fn only_an_unanswered_request_is_sent_again() {
        let req = build(cmd(7, 0x04, 0x05), &[1], None);
        let old = reply(&build(cmd(80, 0x04, 0x06), &[1], None), 2);
        let after = |r: [u8; REPORT_LEN]| {
            await_reply(&req, move || {
                std::thread::sleep(Duration::from_millis(3));
                Ok(r)
            })
        };
        assert!(matches!(after(old), Err(Attempt::Retry(e)) if e.to_string().contains("04:06")));
        assert!(matches!(after(reply(&req, 1)), Err(Attempt::Fatal(_))), "busy with ours");
        assert!(matches!(after(reply(&req, 3)), Err(Attempt::Fatal(_))), "refused");
    }

    #[test]
    fn size_override_and_arg_cap() {
        let r = build(cmd(80, 0x0f, 0x02), &[0xaa; 100], Some(12));
        assert_eq!(r[5], 12);
        assert!(r[8..88].iter().all(|&b| b == 0xaa));
        assert_eq!(r[89], 0);
    }
}
