use serde::Serialize;
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct UsbDevice {
    pub port: String,
    pub vid: Option<String>,
    pub pid: Option<String>,
    pub chip_hint: String,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial_number: Option<String>,
    pub readable: bool,
    pub writable: bool,
}

pub fn identify_chip(vid: Option<&str>, pid: Option<&str>) -> &'static str {
    let v = vid.unwrap_or("").to_ascii_lowercase();
    let p = pid.unwrap_or("").to_ascii_lowercase();
    match (v.as_str(), p.as_str()) {
        ("1a86", "7523") => "WCH CH340 (ESP32 / Arduino clone)",
        ("1a86", "55d4") => "WCH CH9102 (ESP32 / ESP32-C3)",
        ("1a86", _) => "WCH USB-Serial bridge",
        ("10c4", "ea60") => "Silicon Labs CP2102/CP2104 (ESP32 / NodeMCU)",
        ("10c4", _) => "Silicon Labs USB-UART bridge",
        ("0403", "6001") => "FTDI FT232R USB-UART",
        ("0403", "6015") => "FTDI FT231X USB-UART",
        ("0403", _) => "FTDI USB-Serial adapter",
        ("303a", "1001") => "Espressif ESP32-S3/C3/C6 Native USB JTAG/Serial",
        ("303a", "0002") => "Espressif ESP32-S2 Native USB",
        ("303a", _) => "Espressif Native USB MCU",
        ("2341", "0043") | ("2341", "0001") => "Arduino Uno",
        ("2341", "0042") => "Arduino Mega 2560",
        ("2341", "8036") => "Arduino Leonardo",
        ("2341", _) => "Arduino Official Board",
        ("2e8a", "0005") | ("2e8a", "000a") => "Raspberry Pi Pico (RP2040)",
        ("2e8a", _) => "Raspberry Pi MCU",
        ("0483", "374b") | ("0483", "374e") => "STMicroelectronics ST-Link VCP",
        ("0483", _) => "STMicroelectronics USB Serial",
        ("067b", "2303") => "Prolific PL2303 USB-Serial",
        _ => "Generic USB Serial device",
    }
}

fn read_trimmed(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn find_usb_parent(start: &Path) -> Option<PathBuf> {
    let mut cur = fs::canonicalize(start).ok()?;
    for _ in 0..6 {
        if cur.join("idVendor").is_file() && cur.join("idProduct").is_file() {
            return Some(cur);
        }
        cur = cur.parent()?.to_path_buf();
    }
    None
}

fn check_access(dev_path: &str) -> (bool, bool) {
    let Ok(cpath) = CString::new(dev_path) else {
        return (false, false);
    };
    // SAFETY: cpath is a valid NUL-terminated string passed to POSIX access(2).
    let readable = unsafe { libc::access(cpath.as_ptr(), libc::R_OK) == 0 };
    let writable = unsafe { libc::access(cpath.as_ptr(), libc::W_OK) == 0 };
    (readable, writable)
}

pub fn scan_usb_serial_devices() -> Vec<UsbDevice> {
    let sys_tty = Path::new("/sys/class/tty");
    let Ok(entries) = fs::read_dir(sys_tty) else {
        return Vec::new();
    };

    let mut devices = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !(name.starts_with("ttyUSB") || name.starts_with("ttyACM")) {
            continue;
        }
        let dev_path = format!("/dev/{name}");
        if !Path::new(&dev_path).exists() {
            continue;
        }

        let usb_dir = find_usb_parent(&entry.path().join("device"));
        let vid = usb_dir.as_ref().and_then(|d| read_trimmed(&d.join("idVendor")));
        let pid = usb_dir.as_ref().and_then(|d| read_trimmed(&d.join("idProduct")));
        let manufacturer = usb_dir
            .as_ref()
            .and_then(|d| read_trimmed(&d.join("manufacturer")));
        let product = usb_dir
            .as_ref()
            .and_then(|d| read_trimmed(&d.join("product")));
        let serial_number = usb_dir
            .as_ref()
            .and_then(|d| read_trimmed(&d.join("serial")));

        let chip_hint = identify_chip(vid.as_deref(), pid.as_deref()).to_string();
        let (readable, writable) = check_access(&dev_path);

        devices.push(UsbDevice {
            port: dev_path,
            vid,
            pid,
            chip_hint,
            manufacturer,
            product,
            serial_number,
            readable,
            writable,
        });
    }

    devices.sort_by(|a, b| a.port.cmp(&b.port));
    devices
}

pub fn resolve_port(requested: &str) -> Result<String, String> {
    if requested != "auto" {
        return Ok(requested.to_string());
    }
    let devices = scan_usb_serial_devices();
    match devices.first() {
        Some(dev) => Ok(dev.port.clone()),
        None => Err(
            "No USB serial device found (/dev/ttyUSB* or /dev/ttyACM*). Plug in a board or run `mcudeck sim`."
                .to_string(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifies_common_mcu_chips() {
        assert!(identify_chip(Some("1a86"), Some("7523")).contains("CH340"));
        assert!(identify_chip(Some("10C4"), Some("EA60")).contains("CP2102"));
        assert!(identify_chip(Some("303a"), Some("1001")).contains("ESP32-S3"));
        assert!(identify_chip(Some("2341"), Some("0043")).contains("Arduino Uno"));
        assert!(identify_chip(Some("2e8a"), Some("0005")).contains("RP2040"));
        assert_eq!(identify_chip(None, None), "Generic USB Serial device");
    }
}
