# MCUDeck

[![CI](https://github.com/AryaKhaslana/mcudeck/actions/workflows/ci.yml/badge.svg)](https://github.com/AryaKhaslana/mcudeck/actions/workflows/ci.yml)
![License: MIT](https://img.shields.io/badge/license-MIT-white?style=flat)
![Platforms: Windows | Linux | macOS](https://img.shields.io/badge/platforms-Windows%20%7C%20Linux%20%7C%20macOS-121316?style=flat)
![Stack: Rust + MCP](https://img.shields.io/badge/stack-Rust%20%2B%20MCP-121316?style=flat)

Cross-platform Rust CLI and **Model Context Protocol (MCP)** server for **Arduino**, **ESP32**, **RP2040**, and serial hardware. Built so terminal workflows and AI coding agents (**Claude Code**, **Hermes**, **Antigravity**) can detect boards, read Serial Monitor output, send debug commands, and compile/flash firmware on **Windows, Linux, and macOS** without opening Arduino IDE.

Live bilingual docs (EN / ID) and interactive workbench: **[mcudeck.vercel.app](https://mcudeck.vercel.app)**

## Why MCUDeck?

- **Cross-platform single binary:** Runs natively on Windows (`COM*`), Linux (`/dev/ttyUSB*`, `/dev/ttyACM*`), and macOS (`/dev/cu.usb*`) with zero C/libudev dependencies on Linux.
- **Board & chip auto-identification:** Recognizes common USB-serial bridges and native USB boards (`CH340`, `CH9102`, `CP2102`, `FT232R`, `ESP32-S3/C3/C6`, `Arduino Uno/Mega/Leonardo`, `RP2040`, `ST-Link`) and gives OS-aware diagnostics (`mcudeck doctor`).
- **AI-agent native (`mcudeck mcp`):** Exposes 5 hardware tools over JSON-RPC 2.0 stdio so AI coding agents can inspect connected boards, capture serial logs and crash backtraces, send commands, and iterate on firmware.
- **Interactive Terminal Dashboard (`mcudeck tui`):** Lightweight `ratatui` workbench with auto-hotplug USB detection, built-in Virtual MCU simulator, real-time telemetry sparkline, pause/scrollback (`Space`/`PgUp`/`PgDn`), log export (`e`), and Doctor popup.
- **One-Command AI Auto-Setup (`mcudeck setup`):** Automatically detects Claude Code, Hermes Agent, and Antigravity CLI across Windows, Linux, and macOS and registers the `mcudeck` MCP server safely with backup.
- **Built-in Virtual MCU Simulator (`mcudeck sim`):** Streams sensor telemetry and answers `PING`, `STATUS`, `RESET` over local TCP (`tcp://127.0.0.1:9999`, works on Windows, macOS, and Linux) or Unix PTY (`/dev/pts/N`) so you can test pipelines without physical hardware.

## Quick Start

### Windows (PowerShell, 1-line installer)
```powershell
irm https://mcudeck.vercel.app/install.ps1 | iex
# Optional: install arduino-cli for build/flash
winget install ArduinoSA.CLI
```

### Linux / NixOS
```bash
# Run directly with Nix Flakes
nix run github:AryaKhaslana/mcudeck -- doctor
nix run github:AryaKhaslana/mcudeck -- scan

# Or build from source
git clone https://github.com/AryaKhaslana/mcudeck.git
cd mcudeck
cargo build --release
ln -sf "$PWD/target/release/mcudeck" ~/.local/bin/mcudeck
```

### macOS (Apple Silicon)
```bash
mkdir -p ~/.local/bin
curl -fsSL https://github.com/AryaKhaslana/mcudeck/releases/latest/download/mcudeck-macos-aarch64 -o ~/.local/bin/mcudeck
chmod +x ~/.local/bin/mcudeck
mcudeck doctor
```

## CLI Commands
```bash
mcudeck tui [PORT] [--baud 115200]                # Interactive TUI dashboard (auto-hotplug, waveform, pause/export)
mcudeck setup [--dry-run] [--bin <PATH>]          # Auto-register MCP in Claude Code, Hermes, and Antigravity
mcudeck doctor                                    # Check OS permissions, toolchains, and USB boards
mcudeck scan [--json]                             # List connected USB serial boards + VID:PID hints
mcudeck sim [--tcp 127.0.0.1:9999]                # Virtual MCU (TCP on Windows/all OS, PTY default on Unix)
mcudeck read <PORT|auto> --baud 115200 --lines 15 # Capture bounded lines from COM*, /dev/tty*, PTY, or tcp://
mcudeck send <PORT|auto> PING --wait-lines 3      # Send command line and capture reply
mcudeck monitor [PORT|auto] --timestamps          # Live Serial Monitor with auto-reconnect
mcudeck reset [PORT|auto] [--pulse-ms 120]        # Reset board via DTR/RTS pulse (or simulator RESET)
mcudeck build <SKETCH_DIR> --fqbn <FQBN>          # Compile sketch via arduino-cli
mcudeck flash <SKETCH_DIR> --fqbn <FQBN>          # Compile and upload sketch via arduino-cli
mcudeck mcp                                       # Run MCP stdio server
```

### Try Without Hardware (Two Terminals)
Terminal 1 (works on Windows, macOS, and Linux):
```bash
mcudeck sim --tcp
# Connect using: tcp://127.0.0.1:9999
```
Terminal 2 (leave Terminal 1 running):
```bash
mcudeck read tcp://127.0.0.1:9999 --lines 3
mcudeck send tcp://127.0.0.1:9999 PING
mcudeck send tcp://127.0.0.1:9999 STATUS
```

## Connect to AI Coding Agents (MCP)

Register `mcudeck mcp` as a stdio MCP server:

```json
{
  "mcpServers": {
    "mcudeck": {
      "command": "mcudeck",
      "args": ["mcp"]
    }
  }
}
```

### Exposed MCP Tools
| Tool | Description |
| :--- | :--- |
| `scan_devices` | List connected USB serial devices (`COM*`, `/dev/tty*`, `/dev/cu.*`), VID:PID chip hints, and permissions |
| `doctor` | Check OS serial permissions/drivers, installed toolchains (`arduino-cli`, `esptool.py`, `pio`, `espflash`), and boards |
| `read_serial` | Read bounded lines with timeout from a port (`auto`, `COM3`, `/dev/ttyUSB0`, or `tcp://127.0.0.1:9999`) |
| `send_serial` | Send a command string and capture response lines |
| `reset_board` | Reset ESP32/Arduino via DTR/RTS pulse (or simulator RESET) without touching the board |
| `compile_and_flash` | Compile (and optionally upload) an Arduino/ESP32 sketch via `arduino-cli` |

## OS Permissions & Drivers
- **Windows:** No extra serial group needed. If your ESP32/Arduino clone does not appear as a `COM` port in Device Manager, install the **CH340** or **CP2102** USB-UART driver.
- **Linux / NixOS:** Add your user to `dialout` (or `uucp` on Arch), then log out and back in. On NixOS:
  ```nix
  users.users.<your-username>.extraGroups = [ "dialout" ];
  ```
- **macOS:** Built-in CDC/FTDI works out of the box; install Silicon Labs CP210x or WCH CH34x drivers if needed.

## Architecture
```text
mcudeck/
├── src/
│   ├── main.rs        # CLI commands and argument routing
│   ├── usb.rs         # Cross-platform serialport USB VID:PID scanner + permission checks
│   ├── serial.rs      # Cross-platform serialport + TCP/Unix PTY simulator I/O
│   ├── toolchain.rs   # OS-aware doctor + arduino-cli build/flash wrapper
│   ├── setup.rs       # Auto-register MCP in Claude Code, Hermes, and Antigravity
│   ├── tui.rs         # Interactive ratatui terminal dashboard + live telemetry sparkline
│   └── mcp.rs         # JSON-RPC 2.0 MCP stdio server
├── docs/              # Bilingual static docs site (deployed to mcudeck.vercel.app)
├── .github/workflows/ # 3-OS CI matrix + automated binary releases
└── flake.nix          # Reproducible Nix package + devShell
```

## Development & Verification
```bash
cargo test
cargo clippy -- -D warnings
cargo build --release
```

## License
MIT
