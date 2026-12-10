# MCUDeck

[![CI](https://github.com/AryaKhaslana/mcudeck/actions/workflows/ci.yml/badge.svg)](https://github.com/AryaKhaslana/mcudeck/actions/workflows/ci.yml)
![License: MIT](https://img.shields.io/badge/license-MIT-white?style=flat)
![Stack: Rust + MCP](https://img.shields.io/badge/stack-Rust%20%2B%20MCP-121316?style=flat)

Lightweight Rust CLI and **Model Context Protocol (MCP)** server for **Arduino**, **ESP32**, **RP2040**, and serial hardware — built so terminal workflows and AI coding agents (**Claude Code**, **Hermes**, **Antigravity**) can detect boards, read Serial Monitor output, send debug commands, and compile/flash firmware without opening Arduino IDE.

## Why MCUDeck?

- **Zero heavy C dependencies:** Pure Linux `/sys/class/tty` USB VID:PID detection + POSIX `termios` serial I/O + built-in POSIX PTY simulator in a single small Rust binary.
- **Board & chip auto-identification:** Recognizes common USB-serial bridges and native USB boards (`CH340`, `CH9102`, `CP2102`, `FT232R`, `ESP32-S3/C3/C6`, `Arduino Uno/Mega/Leonardo`, `RP2040`, `ST-Link`) and checks read/write permissions (`dialout` group + NixOS fix hint).
- **AI-agent native (`mcudeck mcp`):** Exposes hardware tools directly over JSON-RPC 2.0 stdio so AI coding agents can inspect connected boards, capture serial logs/crash backtraces, send commands, and iterate on firmware.
- **Built-in Virtual MCU Simulator (`mcudeck sim`):** Creates a real Linux `/dev/pts/N` virtual serial device streaming sensor telemetry and answering interactive commands (`PING`, `STATUS`, `RESET`) so you can test serial pipelines and MCP integrations even without physical hardware plugged in.

## Quick Start

### Run with Nix Flakes
```bash
nix run github:AryaKhaslana/mcudeck -- doctor
nix run github:AryaKhaslana/mcudeck -- scan
```

### Build from source
```bash
git clone https://github.com/AryaKhaslana/mcudeck.git
cd mcudeck
nix develop --command cargo build --release
ln -sf "$PWD/target/release/mcudeck" ~/.local/bin/mcudeck
```

## CLI Commands
```bash
mcudeck doctor                                    # Check dialout group, toolchains, and USB boards
mcudeck scan [--json]                             # List connected USB serial boards + VID:PID hints
mcudeck sim [--scenario sensor|echo]              # Spawn a virtual PTY microcontroller (/dev/pts/N)
mcudeck read <PORT|auto> --baud 115200 --lines 15 # Capture bounded lines from serial or PTY
mcudeck send <PORT|auto> PING --wait-lines 3      # Send command line and capture reply
mcudeck build <SKETCH_DIR> --fqbn <FQBN>          # Compile sketch via arduino-cli
mcudeck flash <SKETCH_DIR> --fqbn <FQBN>          # Compile and upload sketch via arduino-cli
mcudeck mcp                                       # Run MCP stdio server
```

### Try Without Hardware (Virtual Simulator)
Terminal 1:
```bash
mcudeck sim --scenario sensor
# Connect using: /dev/pts/4
```
Terminal 2:
```bash
mcudeck read /dev/pts/4 --lines 3
mcudeck send /dev/pts/4 PING
mcudeck send /dev/pts/4 STATUS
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
| `scan_devices` | List connected USB serial devices, VID:PID chip hints, and read/write permissions |
| `doctor` | Check `dialout` group membership, NixOS hints, and installed toolchains (`arduino-cli`, `esptool.py`, `pio`, `espflash`) |
| `read_serial` | Read bounded lines with timeout from a port (`auto` or explicit path) |
| `send_serial` | Send a command string and capture response lines |
| `compile_and_flash` | Compile (and optionally upload) an Arduino/ESP32 sketch via `arduino-cli` |

## NixOS Serial Permissions Note
If `mcudeck doctor` reports `Serial permission group: MISSING`, add your user to `dialout` in `/etc/nixos/configuration.nix`:
```nix
users.users.<your-username>.extraGroups = [ "dialout" ];
```

## Architecture
```text
mcudeck/
├── src/
│   ├── main.rs        # CLI commands and argument routing
│   ├── usb.rs         # /sys/class/tty scanner, VID:PID database, permission checks
│   ├── serial.rs      # POSIX termios serial I/O + virtual PTY simulator
│   ├── toolchain.rs   # Environment doctor + arduino-cli build/flash wrapper
│   └── mcp.rs         # JSON-RPC 2.0 MCP stdio server
├── .github/workflows/ci.yml
└── flake.nix          # Reproducible Nix package + devShell
```

## Documentation Site (`docs/`)
A multi-page static documentation site lives in [`docs/`](./docs) (`index.html`, `setup.html`, `agents.html`, `commands.html`) with an interactive virtual serial workbench and MCP config builder. Enable **GitHub Pages** (`Settings -> Pages -> Branch: main /docs`) to publish it directly.

## Development & Verification
```bash
nix develop --command cargo test
nix develop --command cargo clippy -- -D warnings
nix develop --command cargo build --release
```

## License
MIT
