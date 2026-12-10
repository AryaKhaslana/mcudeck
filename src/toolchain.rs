use crate::usb::{UsbDevice, resolve_port, scan_usb_serial_devices};
use serde::Serialize;
use std::process::Command;

#[derive(Debug, Clone, Serialize)]
pub struct ToolStatus {
    pub name: String,
    pub available: bool,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DoctorReport {
    pub os: String,
    pub user_groups: Vec<String>,
    pub has_serial_group: bool,
    pub platform_hint: Option<String>,
    pub tools: Vec<ToolStatus>,
    pub devices: Vec<UsbDevice>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CommandResult {
    pub ok: bool,
    pub exit_code: i32,
    pub command: String,
    pub stdout: String,
    pub stderr: String,
}

fn check_tool(name: &str, version_arg: &str) -> ToolStatus {
    match Command::new(name).arg(version_arg).output() {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            let first = text
                .lines()
                .next()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            ToolStatus {
                name: name.to_string(),
                available: out.status.success(),
                version: first,
            }
        }
        Err(_) => ToolStatus {
            name: name.to_string(),
            available: false,
            version: None,
        },
    }
}

#[cfg(target_os = "linux")]
fn check_platform_permissions() -> (Vec<String>, bool, Option<String>) {
    let groups = Command::new("id")
        .arg("-Gn")
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .map(|s| s.to_string())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let has_group = groups
        .iter()
        .any(|g| g == "dialout" || g == "uucp" || g == "plugdev");

    let hint = (!has_group).then(|| {
        "Add your user to dialout (NixOS: users.users.<name>.extraGroups = [ \"dialout\" ]; Ubuntu: sudo usermod -aG dialout $USER; Arch: uucp)."
            .to_string()
    });
    (groups, has_group, hint)
}

#[cfg(target_os = "windows")]
fn check_platform_permissions() -> (Vec<String>, bool, Option<String>) {
    (
        vec!["windows-com".to_string()],
        true,
        Some(
            "Windows uses COM ports (COM3, COM4). If your ESP32/Arduino does not appear in `mcudeck scan`, install the CH340 or Silicon Labs CP210x USB driver."
                .to_string(),
        ),
    )
}

#[cfg(all(not(target_os = "linux"), not(target_os = "windows")))]
fn check_platform_permissions() -> (Vec<String>, bool, Option<String>) {
    (vec!["macos-cu".to_string()], true, None)
}

pub fn run_doctor() -> DoctorReport {
    let (user_groups, has_serial_group, platform_hint) = check_platform_permissions();

    let esptool_bin = if cfg!(windows) {
        "esptool"
    } else {
        "esptool.py"
    };

    let tools = vec![
        check_tool("arduino-cli", "version"),
        check_tool(esptool_bin, "version"),
        check_tool("pio", "--version"),
        check_tool("espflash", "--version"),
    ];
    let devices = scan_usb_serial_devices();

    DoctorReport {
        os: std::env::consts::OS.to_string(),
        user_groups,
        has_serial_group,
        platform_hint,
        tools,
        devices,
    }
}

pub fn compile_sketch(sketch_dir: &str, fqbn: &str) -> Result<CommandResult, String> {
    let out = Command::new("arduino-cli")
        .args(["compile", "--fqbn", fqbn, sketch_dir])
        .output()
        .map_err(|_| {
            "arduino-cli not found in PATH. Install it (NixOS: pkgs.arduino-cli, Windows: winget install ArduinoSA.CLI) before compiling sketches."
                .to_string()
        })?;

    Ok(CommandResult {
        ok: out.status.success(),
        exit_code: out.status.code().unwrap_or(-1),
        command: format!("arduino-cli compile --fqbn {fqbn} {sketch_dir}"),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}

pub fn flash_sketch(sketch_dir: &str, fqbn: &str, port_arg: &str) -> Result<CommandResult, String> {
    let port = resolve_port(port_arg)?;
    let compile = compile_sketch(sketch_dir, fqbn)?;
    if !compile.ok {
        return Ok(compile);
    }

    let out = Command::new("arduino-cli")
        .args(["upload", "-p", &port, "--fqbn", fqbn, sketch_dir])
        .output()
        .map_err(|_| "arduino-cli not found in PATH.".to_string())?;

    Ok(CommandResult {
        ok: out.status.success(),
        exit_code: out.status.code().unwrap_or(-1),
        command: format!("arduino-cli upload -p {port} --fqbn {fqbn} {sketch_dir}"),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    })
}
