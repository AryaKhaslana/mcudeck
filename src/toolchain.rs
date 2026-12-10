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
    pub user_groups: Vec<String>,
    pub has_serial_group: bool,
    pub nixos_hint: Option<String>,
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

fn current_user_groups() -> Vec<String> {
    Command::new("id")
        .arg("-Gn")
        .output()
        .ok()
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split_whitespace()
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default()
}

pub fn run_doctor() -> DoctorReport {
    let user_groups = current_user_groups();
    let has_serial_group = user_groups
        .iter()
        .any(|g| g == "dialout" || g == "uucp" || g == "plugdev");

    let nixos_hint = (!has_serial_group).then(|| {
        "Add your user to dialout in /etc/nixos/configuration.nix: users.users.<name>.extraGroups = [ \"dialout\" ];"
            .to_string()
    });

    let tools = vec![
        check_tool("arduino-cli", "version"),
        check_tool("esptool.py", "version"),
        check_tool("pio", "--version"),
        check_tool("espflash", "--version"),
    ];
    let devices = scan_usb_serial_devices();

    DoctorReport {
        user_groups,
        has_serial_group,
        nixos_hint,
        tools,
        devices,
    }
}

pub fn compile_sketch(sketch_dir: &str, fqbn: &str) -> Result<CommandResult, String> {
    let out = Command::new("arduino-cli")
        .args(["compile", "--fqbn", fqbn, sketch_dir])
        .output()
        .map_err(|_| {
            "arduino-cli not found in PATH. Install it (NixOS: pkgs.arduino-cli) before compiling sketches."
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
