//! Probe: send one custom frame (rows coloured red..purple) and switch to custom-frame mode.
//! Volatile (NOSTORE): nothing is written to onboard memory. Replug or set an effect to undo.
use razerlite_probe::*;
mod razerlite_probe {
    pub use hidapi::HidApi;
}
fn main() {
    let api = HidApi::new().unwrap();
    let info = api.device_list().find(|d| d.vendor_id() == 0x1532 && d.product_id() == 0x0266 && d.interface_number() == 3).expect("keyboard");
    let dev = info.open_device(&api).unwrap();
    let cols: u8 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(22);
    let colors = [[255, 0, 0], [255, 128, 0], [255, 255, 0], [0, 255, 0], [0, 80, 255], [180, 0, 255], [255, 255, 255], [255, 255, 255], [255, 255, 255]];
    for row in 0..9u8 {
        let mut a = vec![0, 0, row, 0, cols - 1];
        for _ in 0..cols {
            a.extend(colors[row as usize]);
        }
        let st = send(&dev, 0x0f, 0x03, (5 + cols as usize * 3) as u8, &a);
        println!("row {row}: status {st}");
    }
    println!("custom mode: status {}", send(&dev, 0x0f, 0x02, 0x0c, &[0, 0, 0x08]));
}
fn send(dev: &hidapi::HidDevice, class: u8, id: u8, size: u8, args: &[u8]) -> u8 {
    let mut r = [0u8; 91];
    r[2] = 0x1f;
    r[6] = size;
    r[7] = class;
    r[8] = id;
    r[9..9 + args.len()].copy_from_slice(args);
    r[89] = r[3..89].iter().fold(0, |a, b| a ^ b);
    dev.send_feature_report(&r).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(8));
    let mut b = [0u8; 91];
    let n = dev.get_feature_report(&mut b).unwrap();
    b[n - 90]
}
