use serde::Serialize;
use serialport::SerialPortType;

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

#[cfg(unix)]
fn check_access(dev_path: &str) -> (bool, bool) {
    use std::ffi::CString;
    let Ok(cpath) = CString::new(dev_path) else {
        return (false, false);
    };
    let readable = unsafe { libc::access(cpath.as_ptr(), libc::R_OK) == 0 };
    let writable = unsafe { libc::access(cpath.as_ptr(), libc::W_OK) == 0 };
    (readable, writable)
}

#[cfg(not(unix))]
fn check_access(_dev_path: &str) -> (bool, bool) {
    (true, true)
}

pub fn scan_usb_serial_devices() -> Vec<UsbDevice> {
    let Ok(ports) = serialport::available_ports() else {
        return Vec::new();
    };

    let mut devices = Vec::new();
    for info in ports {
        let port_name = info.port_name;

        // Filter out non-USB legacy platform ttyS* noise on Linux unless it is USB/ACM.
        let (vid, pid, manufacturer, product, serial_number) = match info.port_type {
            SerialPortType::UsbPort(u) => (
                Some(format!("{:04x}", u.vid)),
                Some(format!("{:04x}", u.pid)),
                u.manufacturer,
                u.product,
                u.serial_number,
            ),
            _ => {
                let keep = port_name.contains("ttyUSB")
                    || port_name.contains("ttyACM")
                    || port_name.starts_with("COM")
                    || port_name.contains("usbmodem")
                    || port_name.contains("usbserial");
                if !keep {
                    continue;
                }
                (None, None, None, None, None)
            }
        };

        let chip_hint = identify_chip(vid.as_deref(), pid.as_deref()).to_string();
        let (readable, writable) = check_access(&port_name);

        devices.push(UsbDevice {
            port: port_name,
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
            "No USB serial device found (COM* / /dev/ttyUSB* / /dev/ttyACM*). Plug in a board or run `mcudeck sim`."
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
