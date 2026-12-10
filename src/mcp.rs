use crate::serial::{read_serial_lines, reset_board, send_and_capture};
use crate::toolchain::{compile_sketch, flash_sketch, run_doctor};
use crate::usb::{resolve_port, scan_usb_serial_devices};
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};

const PROTOCOL_VERSION: &str = "2024-11-05";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

fn tool_definitions() -> Value {
    json!({
        "tools": [
            {
                "name": "scan_devices",
                "description": "Scan connected USB serial microcontrollers (Arduino, ESP32, RP2040, CH340, CP2102, FTDI) and check read/write permissions.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            },
            {
                "name": "doctor",
                "description": "Check OS serial permissions (dialout/uucp on Linux, COM drivers on Windows/macOS), installed embedded toolchains (arduino-cli, esptool, pio), and connected devices.",
                "inputSchema": {
                    "type": "object",
                    "properties": {},
                    "additionalProperties": false
                }
            },
            {
                "name": "read_serial",
                "description": "Read bounded lines from a serial port (COM3, /dev/ttyUSB0, /dev/cu.usbserial-*), Unix PTY, or TCP simulator (tcp://127.0.0.1:9999). Use 'auto' for first detected USB board.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "port": { "type": "string", "description": "Serial device path (e.g. COM3, /dev/ttyUSB0, /dev/pts/4, tcp://127.0.0.1:9999) or 'auto'" },
                        "baud": { "type": "integer", "default": 115200 },
                        "lines": { "type": "integer", "default": 15 },
                        "timeout_secs": { "type": "number", "default": 3.0 }
                    },
                    "required": ["port"]
                }
            },
            {
                "name": "send_serial",
                "description": "Send a command line to a connected microcontroller or serial device and optionally read back response lines.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "port": { "type": "string", "description": "Serial device path (COM3, /dev/ttyUSB0, tcp://127.0.0.1:9999) or 'auto'" },
                        "data": { "type": "string", "description": "Command string to send (newline appended automatically)" },
                        "baud": { "type": "integer", "default": 115200 },
                        "wait_lines": { "type": "integer", "default": 5 },
                        "timeout_secs": { "type": "number", "default": 2.0 }
                    },
                    "required": ["port", "data"]
                }
            },
            {
                "name": "reset_board",
                "description": "Reset a connected microcontroller via DTR/RTS pulse (or send RESET to a virtual simulator) without pressing physical buttons.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "port": { "type": "string", "description": "Serial device path (COM3, /dev/ttyUSB0, tcp://127.0.0.1:9999) or 'auto'", "default": "auto" },
                        "baud": { "type": "integer", "default": 115200 },
                        "pulse_ms": { "type": "integer", "default": 120 }
                    },
                    "additionalProperties": false
                }
            },
            {
                "name": "compile_and_flash",
                "description": "Compile an Arduino/ESP32 sketch via arduino-cli and optionally flash it to a board.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "sketch_dir": { "type": "string", "description": "Path to sketch folder" },
                        "fqbn": { "type": "string", "description": "Fully Qualified Board Name (e.g. esp32:esp32:esp32 or arduino:avr:uno)" },
                        "flash": { "type": "boolean", "default": false },
                        "port": { "type": "string", "default": "auto" }
                    },
                    "required": ["sketch_dir", "fqbn"]
                }
            }
        ]
    })
}

fn call_tool(name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "scan_devices" => {
            let devices = scan_usb_serial_devices();
            Ok(json!({ "devices": devices }))
        }
        "doctor" => {
            let report = run_doctor();
            serde_json::to_value(report).map_err(|e| e.to_string())
        }
        "read_serial" => {
            let raw_port = args
                .get("port")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing required argument: port".to_string())?;
            let port = resolve_port(raw_port)?;
            let baud = args.get("baud").and_then(Value::as_u64).unwrap_or(115200) as u32;
            let lines = args.get("lines").and_then(Value::as_u64).unwrap_or(15) as usize;
            let timeout = args
                .get("timeout_secs")
                .and_then(Value::as_f64)
                .unwrap_or(3.0);
            let cap = read_serial_lines(&port, baud, lines, timeout)?;
            serde_json::to_value(cap).map_err(|e| e.to_string())
        }
        "send_serial" => {
            let raw_port = args
                .get("port")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing required argument: port".to_string())?;
            let data = args
                .get("data")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing required argument: data".to_string())?;
            let port = resolve_port(raw_port)?;
            let baud = args.get("baud").and_then(Value::as_u64).unwrap_or(115200) as u32;
            let wait_lines = args
                .get("wait_lines")
                .and_then(Value::as_u64)
                .unwrap_or(5) as usize;
            let timeout = args
                .get("timeout_secs")
                .and_then(Value::as_f64)
                .unwrap_or(2.0);
            let cap = send_and_capture(&port, baud, data, wait_lines, timeout)?;
            serde_json::to_value(cap).map_err(|e| e.to_string())
        }
        "reset_board" => {
            let raw_port = args.get("port").and_then(Value::as_str).unwrap_or("auto");
            let port = resolve_port(raw_port)?;
            let baud = args.get("baud").and_then(Value::as_u64).unwrap_or(115200) as u32;
            let pulse_ms = args.get("pulse_ms").and_then(Value::as_u64).unwrap_or(120);
            let res = reset_board(&port, baud, pulse_ms)?;
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        "compile_and_flash" => {
            let sketch_dir = args
                .get("sketch_dir")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing required argument: sketch_dir".to_string())?;
            let fqbn = args
                .get("fqbn")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing required argument: fqbn".to_string())?;
            let do_flash = args.get("flash").and_then(Value::as_bool).unwrap_or(false);
            let port = args.get("port").and_then(Value::as_str).unwrap_or("auto");
            let res = if do_flash {
                flash_sketch(sketch_dir, fqbn, port)?
            } else {
                compile_sketch(sketch_dir, fqbn)?
            };
            serde_json::to_value(res).map_err(|e| e.to_string())
        }
        other => Err(format!("Unknown tool: {other}")),
    }
}

pub fn handle_jsonrpc_message(req: &Value) -> Option<Value> {
    let method = req.get("method").and_then(Value::as_str)?;
    let id = req.get("id").cloned();

    // JSON-RPC notifications have no id and expect no response.
    let id = id?;

    let response = match method {
        "initialize" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "mcudeck",
                    "version": SERVER_VERSION
                }
            }
        }),
        "ping" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {}
        }),
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": tool_definitions()
        }),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match call_tool(name, &args) {
                Ok(data) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string_pretty(&data).unwrap_or_default()
                        }],
                        "isError": false
                    }
                }),
                Err(err) => json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "content": [{
                            "type": "text",
                            "text": err
                        }],
                        "isError": true
                    }
                }),
            }
        }
        other => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {other}")
            }
        }),
    };

    Some(response)
}

pub fn run_mcp_stdio() -> Result<(), String> {
    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line_res in stdin.lock().lines() {
        let line = line_res.map_err(|e| format!("MCP stdin read error: {e}"))?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(req) = serde_json::from_str::<Value>(trimmed) else {
            let err = json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": "Parse error" }
            });
            writeln!(stdout, "{err}").map_err(|e| e.to_string())?;
            stdout.flush().map_err(|e| e.to_string())?;
            continue;
        };

        if let Some(resp) = handle_jsonrpc_message(&req) {
            writeln!(stdout, "{resp}").map_err(|e| e.to_string())?;
            stdout.flush().map_err(|e| e.to_string())?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_and_tools_list() {
        let init = handle_jsonrpc_message(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {}
        }))
        .expect("init response");
        assert_eq!(init["result"]["serverInfo"]["name"], "mcudeck");

        let list = handle_jsonrpc_message(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        }))
        .expect("tools/list response");
        let tools = list["result"]["tools"].as_array().expect("tools array");
        assert_eq!(tools.len(), 6);
    }

    #[test]
    fn mcp_doctor_tool_returns_valid_json() {
        let resp = handle_jsonrpc_message(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "doctor", "arguments": {} }
        }))
        .expect("doctor response");
        assert_eq!(resp["result"]["isError"], false);
        let text = resp["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("has_serial_group"));
    }
}
