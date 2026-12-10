mod mcp;
mod serial;
mod setup;
mod toolchain;
mod tui;
mod usb;

use std::process;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn flag_value<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == name)
        .map(|w| w[1].as_str())
}

fn has_flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn print_help() {
    println!(
        "mcudeck {VERSION} — Cross-platform Rust CLI & MCP server for Arduino, ESP32, and serial hardware\n\n\
         USAGE:\n  \
           mcudeck <COMMAND> [OPTIONS]\n\n\
         COMMANDS:\n  \
           tui [PORT] [--baud 115200]                     Launch interactive TUI dashboard (boards, live waveform, serial console)\n  \
           setup [--dry-run] [--bin <PATH>]               Auto-register MCUDeck MCP in Claude Code, Hermes, and Antigravity\n  \
           scan [--json]                                  Detect connected USB serial boards (COM* / ttyUSB* / cu.*)\n  \
           doctor [--json]                                Check OS permissions, toolchains, and connected devices\n  \
           read <PORT|auto> [--baud 115200] [--lines 15] [--timeout 3] [--json]\n                                                 Read bounded lines from hardware serial, PTY, or tcp://\n  \
           send <PORT|auto> <DATA> [--baud 115200] [--wait-lines 5] [--timeout 2] [--json]\n                                                 Send a line and capture response lines\n  \
           monitor [PORT|auto] [--baud 115200] [--reconnect-ms 1000] [--timestamps]\n                                                 Live Serial Monitor with auto-reconnect\n  \
           reset [PORT|auto] [--baud 115200] [--pulse-ms 120] [--json]\n                                                 Reset ESP32/Arduino via DTR/RTS pulse (or simulator RESET)\n  \
           sim [--scenario sensor|echo] [--interval-ms 500] [--tcp [127.0.0.1:9999]]\n                                                 Spawn a virtual microcontroller simulator (PTY on Unix, TCP on Windows/--tcp)\n  \
           build <SKETCH_DIR> --fqbn <FQBN>               Compile sketch via arduino-cli\n  \
           flash <SKETCH_DIR> --fqbn <FQBN> [--port auto] Compile & upload sketch via arduino-cli\n  \
           mcp                                            Start MCP stdio server for AI coding agents\n\n\
         OPTIONS:\n  \
           -V, --version                                  Print version\n  \
           -h, --help                                     Print help"
    );
}

fn cmd_scan(args: &[String]) {
    let devices = usb::scan_usb_serial_devices();
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&devices).unwrap());
        return;
    }
    if devices.is_empty() {
        println!("No USB serial devices detected (COM* / /dev/ttyUSB* / /dev/ttyACM*).");
        println!("Tip: plug in an ESP32/Arduino, or run `mcudeck sim` to test with a virtual simulator.");
        return;
    }
    println!("MCUDeck — Connected USB Serial Devices");
    println!("{}", "-".repeat(72));
    for d in &devices {
        let vid_pid = match (&d.vid, &d.pid) {
            (Some(v), Some(p)) => format!("{v}:{p}"),
            _ => "unknown".to_string(),
        };
        let perm = match (d.readable, d.writable) {
            (true, true) => "rw ok",
            (true, false) => "ro only",
            _ => "NO ACCESS (check dialout group)",
        };
        println!("{:<14} [{}]  {}  ({})", d.port, vid_pid, d.chip_hint, perm);
    }
}

fn cmd_doctor(args: &[String]) {
    let report = toolchain::run_doctor();
    if has_flag(args, "--json") {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
        return;
    }
    println!("MCUDeck Doctor (v{VERSION} · {})", report.os);
    println!("{}", "-".repeat(60));
    println!(
        "Serial permission check : {} ({})",
        if report.has_serial_group { "OK" } else { "MISSING" },
        report.user_groups.join(", ")
    );
    if let Some(hint) = &report.platform_hint {
        println!("  Hint: {hint}");
    }
    println!("Toolchains:");
    for t in &report.tools {
        let state = if t.available {
            t.version.as_deref().unwrap_or("installed")
        } else {
            "not found"
        };
        println!("  - {:<14} {}", t.name, state);
    }
    println!("USB serial boards       : {}", report.devices.len());
    for d in &report.devices {
        println!("  - {} ({})", d.port, d.chip_hint);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        print_help();
        return Ok(());
    };
    let rest = &args[1..];

    match cmd {
        "-h" | "--help" => {
            print_help();
            Ok(())
        }
        "-V" | "--version" => {
            println!("mcudeck {VERSION}");
            Ok(())
        }
        "tui" => {
            let port = rest
                .first()
                .filter(|a| !a.starts_with('-'))
                .cloned();
            let baud = flag_value(rest, "--baud")
                .and_then(|v| v.parse().ok())
                .unwrap_or(115200);
            tui::run_tui(port, baud)
        }
        "setup" => {
            let dry_run = has_flag(rest, "--dry-run");
            let custom_bin = flag_value(rest, "--bin");
            let outcomes = setup::run_auto_setup(custom_bin, dry_run)?;
            println!(
                "MCUDeck Auto-Setup (v{VERSION}{})",
                if dry_run { " · dry-run" } else { "" }
            );
            println!("{}", "-".repeat(64));
            for item in outcomes {
                let status = match item.action {
                    setup::SetupAction::Configured => "CONFIGURED",
                    setup::SetupAction::AlreadyConfigured => "ALREADY OK",
                    setup::SetupAction::WouldConfigure => "WOULD CONFIGURE",
                    setup::SetupAction::SkippedNotInstalled => "not installed",
                };
                println!("{:<18} {:<16} {}", item.agent, status, item.path.display());
            }
            println!("\nTip: Restart your AI agent session to load the 6 mcudeck MCP tools.");
            Ok(())
        }
        "scan" => {
            cmd_scan(rest);
            Ok(())
        }
        "doctor" => {
            cmd_doctor(rest);
            Ok(())
        }
        "read" => {
            let raw_port = rest.first().map(String::as_str).unwrap_or("auto");
            let port = usb::resolve_port(raw_port)?;
            let baud = flag_value(rest, "--baud")
                .and_then(|v| v.parse().ok())
                .unwrap_or(115200);
            let lines = flag_value(rest, "--lines")
                .and_then(|v| v.parse().ok())
                .unwrap_or(15);
            let timeout = flag_value(rest, "--timeout")
                .and_then(|v| v.parse().ok())
                .unwrap_or(3.0);
            let cap = serial::read_serial_lines(&port, baud, lines, timeout)?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&cap).unwrap());
            } else {
                for line in &cap.lines {
                    println!("{line}");
                }
            }
            Ok(())
        }
        "send" => {
            let raw_port = rest
                .first()
                .map(String::as_str)
                .ok_or_else(|| "Usage: mcudeck send <PORT|auto> <DATA>".to_string())?;
            let data = rest
                .get(1)
                .map(String::as_str)
                .ok_or_else(|| "Usage: mcudeck send <PORT|auto> <DATA>".to_string())?;
            let port = usb::resolve_port(raw_port)?;
            let baud = flag_value(rest, "--baud")
                .and_then(|v| v.parse().ok())
                .unwrap_or(115200);
            let wait_lines = flag_value(rest, "--wait-lines")
                .and_then(|v| v.parse().ok())
                .unwrap_or(5);
            let timeout = flag_value(rest, "--timeout")
                .and_then(|v| v.parse().ok())
                .unwrap_or(2.0);
            let cap = serial::send_and_capture(&port, baud, data, wait_lines, timeout)?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&cap).unwrap());
            } else {
                for line in &cap.lines {
                    println!("{line}");
                }
            }
            Ok(())
        }
        "monitor" => {
            let raw_port = rest
                .first()
                .filter(|a| !a.starts_with('-'))
                .map(String::as_str)
                .unwrap_or("auto");
            let baud = flag_value(rest, "--baud")
                .and_then(|v| v.parse().ok())
                .unwrap_or(115200);
            let reconnect_ms = flag_value(rest, "--reconnect-ms")
                .and_then(|v| v.parse().ok())
                .unwrap_or(1000);
            let timestamps = has_flag(rest, "--timestamps");
            serial::monitor_serial(raw_port, baud, reconnect_ms, timestamps, usb::resolve_port)
        }
        "reset" => {
            let raw_port = rest
                .first()
                .filter(|a| !a.starts_with('-'))
                .map(String::as_str)
                .unwrap_or("auto");
            let port = usb::resolve_port(raw_port)?;
            let baud = flag_value(rest, "--baud")
                .and_then(|v| v.parse().ok())
                .unwrap_or(115200);
            let pulse_ms = flag_value(rest, "--pulse-ms")
                .and_then(|v| v.parse().ok())
                .unwrap_or(120);
            let res = serial::reset_board(&port, baud, pulse_ms)?;
            if has_flag(rest, "--json") {
                println!("{}", serde_json::to_string_pretty(&res).unwrap());
            } else {
                println!("Reset OK on {} ({}, {}ms)", res.port, res.method, res.pulse_ms);
                for line in &res.reply_lines {
                    println!("{line}");
                }
            }
            Ok(())
        }
        "sim" => {
            let scenario = flag_value(rest, "--scenario").unwrap_or("sensor");
            let interval_ms = flag_value(rest, "--interval-ms")
                .and_then(|v| v.parse().ok())
                .unwrap_or(500);
            let force_tcp = has_flag(rest, "--tcp") || cfg!(windows);
            if force_tcp {
                let addr = flag_value(rest, "--tcp")
                    .filter(|v| !v.starts_with('-'))
                    .unwrap_or("127.0.0.1:9999");
                return serial::run_tcp_simulator(addr, scenario, interval_ms, None);
            }
            #[cfg(unix)]
            {
                let mcu = serial::unix_pty::VirtualMcu::spawn()?;
                println!("MCUDeck Virtual Simulator running (PTY, scenario: {scenario})");
                println!("Connect using: {}", mcu.slave_path);
                println!("Try: mcudeck read {} --lines 5", mcu.slave_path);
                println!("Try: mcudeck send {} PING", mcu.slave_path);
                mcu.run_loop(scenario, interval_ms, None)
            }
            #[cfg(not(unix))]
            {
                serial::run_tcp_simulator("127.0.0.1:9999", scenario, interval_ms, None)
            }
        }
        "build" => {
            let sketch = rest
                .first()
                .map(String::as_str)
                .ok_or_else(|| "Usage: mcudeck build <SKETCH_DIR> --fqbn <FQBN>".to_string())?;
            let fqbn = flag_value(rest, "--fqbn")
                .ok_or_else(|| "Missing required flag: --fqbn".to_string())?;
            let res = toolchain::compile_sketch(sketch, fqbn)?;
            if !res.stdout.is_empty() {
                print!("{}", res.stdout);
            }
            if !res.stderr.is_empty() {
                eprint!("{}", res.stderr);
            }
            if res.ok {
                Ok(())
            } else {
                Err(format!("compile failed (exit {})", res.exit_code))
            }
        }
        "flash" => {
            let sketch = rest
                .first()
                .map(String::as_str)
                .ok_or_else(|| "Usage: mcudeck flash <SKETCH_DIR> --fqbn <FQBN> [--port auto]".to_string())?;
            let fqbn = flag_value(rest, "--fqbn")
                .ok_or_else(|| "Missing required flag: --fqbn".to_string())?;
            let port = flag_value(rest, "--port").unwrap_or("auto");
            let res = toolchain::flash_sketch(sketch, fqbn, port)?;
            if !res.stdout.is_empty() {
                print!("{}", res.stdout);
            }
            if !res.stderr.is_empty() {
                eprint!("{}", res.stderr);
            }
            if res.ok {
                Ok(())
            } else {
                Err(format!("flash failed (exit {})", res.exit_code))
            }
        }
        "mcp" => mcp::run_mcp_stdio(),
        other => Err(format!(
            "Unknown command '{other}'. Run `mcudeck --help` for usage."
        )),
    }
}

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err}");
        process::exit(1);
    }
}
