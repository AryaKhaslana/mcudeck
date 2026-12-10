use crate::serial::reset_board;
use crate::toolchain::{DoctorReport, run_doctor};
use crate::usb::{UsbDevice, scan_usb_serial_devices};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Sparkline, Wrap},
};
use std::collections::VecDeque;
use std::fs;
use std::io::{self, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender},
};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const BAUDS: [u32; 4] = [115200, 9600, 57600, 921600];
const MAX_LOGS: usize = 300;
const MAX_SAMPLES: usize = 64;
const HOTPLUG_POLL_SECS: u64 = 2;
const VIRTUAL_PORT: &str = "virtual://sensor";

// Warm Obsidian + Gold palette matching mcudeck.vercel.app
const GOLD: Color = Color::Rgb(201, 164, 90);
const MUTED: Color = Color::Rgb(143, 138, 132);
const SURFACE: Color = Color::Rgb(24, 21, 18);
const OK_GREEN: Color = Color::Rgb(118, 210, 152);
const ERR_RED: Color = Color::Rgb(235, 112, 102);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LogKind {
    Rx,
    Tx,
    Sys,
    Err,
}

#[derive(Debug, Clone)]
struct LogEntry {
    elapsed: String,
    kind: LogKind,
    text: String,
}

#[derive(Debug, Clone)]
struct BoardItem {
    port: String,
    label: String,
    sub: String,
    is_virtual: bool,
    rw_ok: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputMode {
    Normal,
    Insert,
}

enum WorkerEvent {
    Line(String),
    Status(String),
    Error(String),
    Disconnected,
}

struct ActiveLink {
    port: String,
    stop: Arc<AtomicBool>,
    tx_cmd: Sender<String>,
    rx_evt: Receiver<WorkerEvent>,
}

struct App {
    started: Instant,
    last_hotplug_scan: Instant,
    boards: Vec<BoardItem>,
    list_state: ListState,
    baud_idx: usize,
    input_mode: InputMode,
    input_buf: String,
    logs: VecDeque<LogEntry>,
    samples: VecDeque<u64>,
    last_metric: String,
    tx_count: u64,
    rx_count: u64,
    paused: bool,
    scroll_up: usize,
    status_line: String,
    show_doctor: bool,
    doctor_cache: DoctorReport,
    link: Option<ActiveLink>,
}

impl App {
    fn new(initial_port: Option<String>, baud: u32) -> Self {
        let baud_idx = BAUDS.iter().position(|&b| b == baud).unwrap_or(0);
        let doctor_cache = run_doctor();
        let now = Instant::now();
        let mut app = Self {
            started: now,
            last_hotplug_scan: now,
            boards: Vec::new(),
            list_state: ListState::default(),
            baud_idx,
            input_mode: InputMode::Normal,
            input_buf: String::new(),
            logs: VecDeque::with_capacity(MAX_LOGS),
            samples: VecDeque::with_capacity(MAX_SAMPLES),
            last_metric: "--".to_string(),
            tx_count: 0,
            rx_count: 0,
            paused: false,
            scroll_up: 0,
            status_line: "Ready · auto-hotplug active · press Enter to connect".to_string(),
            show_doctor: false,
            doctor_cache,
            link: None,
        };

        app.rescan_boards(initial_port.as_deref());
        app.push_log(
            LogKind::Sys,
            format!(
                "MCUDeck TUI v{VERSION} ({}) · select a board and press Enter",
                app.doctor_cache.os
            ),
        );

        if let Some(target) = initial_port {
            app.connect_port(&target);
        }

        app
    }

    fn current_baud(&self) -> u32 {
        BAUDS[self.baud_idx]
    }

    fn rescan_boards(&mut self, extra_port: Option<&str>) {
        let prev_selected = self.selected_board().map(|b| b.port.clone());
        let prev_hw: Vec<String> = self
            .boards
            .iter()
            .filter(|b| !b.is_virtual)
            .map(|b| b.port.clone())
            .collect();

        let mut items: Vec<BoardItem> = scan_usb_serial_devices()
            .into_iter()
            .map(board_from_usb)
            .collect();

        if let Some(extra) = extra_port
            && !items.iter().any(|i| i.port == extra)
            && extra != VIRTUAL_PORT
        {
            items.insert(
                0,
                BoardItem {
                    port: extra.to_string(),
                    label: extra.to_string(),
                    sub: "Explicit target port".to_string(),
                    is_virtual: false,
                    rw_ok: true,
                },
            );
        }

        items.push(BoardItem {
            port: VIRTUAL_PORT.to_string(),
            label: "Virtual MCU (Built-in)".to_string(),
            sub: "Sensor telemetry + PING/STATUS/RESET".to_string(),
            is_virtual: true,
            rw_ok: true,
        });

        let new_hw: Vec<String> = items
            .iter()
            .filter(|b| !b.is_virtual)
            .map(|b| b.port.clone())
            .collect();

        // Log hotplug attach/detach events cleanly after initial scan
        if !self.boards.is_empty() {
            for p in &new_hw {
                if !prev_hw.contains(p) {
                    self.push_log(LogKind::Sys, format!("[HOTPLUG] Board attached: {p}"));
                    self.status_line = format!("USB detected: {p}");
                }
            }
            for p in &prev_hw {
                if !new_hw.contains(p) {
                    self.push_log(LogKind::Sys, format!("[HOTPLUG] Board detached: {p}"));
                    self.status_line = format!("USB removed: {p}");
                }
            }
        }

        self.boards = items;
        let next_idx = prev_selected
            .and_then(|port| self.boards.iter().position(|b| b.port == port))
            .unwrap_or(0)
            .min(self.boards.len().saturating_sub(1));
        self.list_state.select(Some(next_idx));
    }

    fn poll_hotplug(&mut self) {
        if self.last_hotplug_scan.elapsed() >= Duration::from_secs(HOTPLUG_POLL_SECS) {
            self.last_hotplug_scan = Instant::now();
            self.rescan_boards(None);
        }
    }

    fn export_logs(&mut self) {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let filename = format!("mcudeck-log-{ts}.txt");
        let mut out = String::new();
        for e in &self.logs {
            let tag = match e.kind {
                LogKind::Tx => "TX",
                LogKind::Rx => "RX",
                LogKind::Sys => "SYS",
                LogKind::Err => "ERR",
            };
            out.push_str(&format!("[{}] {:<3} {}\n", e.elapsed.trim(), tag, e.text));
        }
        match fs::write(&filename, out) {
            Ok(_) => {
                self.status_line = format!("Saved {} lines -> {filename}", self.logs.len());
                self.push_log(LogKind::Sys, format!("Exported serial log to {filename}"));
            }
            Err(err) => {
                self.status_line = format!("Export failed: {err}");
                self.push_log(LogKind::Err, format!("Export failed: {err}"));
            }
        }
    }

    fn selected_board(&self) -> Option<&BoardItem> {
        self.list_state.selected().and_then(|i| self.boards.get(i))
    }

    fn push_log(&mut self, kind: LogKind, text: impl Into<String>) {
        if self.logs.len() >= MAX_LOGS {
            self.logs.pop_front();
        }
        let secs = self.started.elapsed().as_secs_f64();
        self.logs.push_back(LogEntry {
            elapsed: format!("{secs:>6.1}s"),
            kind,
            text: text.into(),
        });
        if self.paused {
            self.scroll_up = (self.scroll_up + 1).min(self.logs.len());
        }
    }

    fn record_sample(&mut self, line: &str) {
        if let Some((val, label)) = extract_metric_sample(line) {
            if self.samples.len() >= MAX_SAMPLES {
                self.samples.pop_front();
            }
            self.samples.push_back(val);
            self.last_metric = label;
        }
    }

    fn disconnect(&mut self) {
        if let Some(link) = self.link.take() {
            link.stop.store(true, Ordering::Relaxed);
            self.push_log(LogKind::Sys, format!("Disconnected from {}", link.port));
            self.status_line = "Disconnected".to_string();
        }
    }

    fn connect_port(&mut self, port: &str) {
        self.disconnect();
        let baud = self.current_baud();
        let stop = Arc::new(AtomicBool::new(false));
        let (tx_cmd, rx_cmd) = mpsc::channel::<String>();
        let (tx_evt, rx_evt) = mpsc::channel::<WorkerEvent>();

        let stop_w = Arc::clone(&stop);
        let port_owned = port.to_string();

        if port == VIRTUAL_PORT {
            thread::spawn(move || run_virtual_worker(stop_w, rx_cmd, tx_evt));
        } else if port.starts_with("tcp://") {
            thread::spawn(move || run_tcp_worker(port_owned, stop_w, rx_cmd, tx_evt));
        } else {
            thread::spawn(move || run_serial_worker(port_owned, baud, stop_w, rx_cmd, tx_evt));
        }

        self.link = Some(ActiveLink {
            port: port.to_string(),
            stop,
            tx_cmd,
            rx_evt,
        });
        self.status_line = format!("Connected: {port} @ {baud} bps");
    }

    fn toggle_connect_selected(&mut self) {
        let Some(target) = self.selected_board().map(|b| b.port.clone()) else {
            return;
        };
        if self
            .link
            .as_ref()
            .is_some_and(|active| active.port == target)
        {
            self.disconnect();
        } else {
            self.connect_port(&target);
        }
    }

    fn send_command(&mut self, cmd: &str) {
        let trimmed = cmd.trim();
        if trimmed.is_empty() {
            return;
        }
        if self.link.is_none() {
            if let Some(target) = self.selected_board().map(|b| b.port.clone()) {
                self.connect_port(&target);
            } else {
                self.push_log(LogKind::Err, "No board selected.");
                return;
            }
        }
        if let Some(link) = &self.link {
            if link.tx_cmd.send(trimmed.to_string()).is_ok() {
                self.tx_count += 1;
                self.push_log(LogKind::Tx, format!("> {trimmed}"));
            } else {
                self.push_log(LogKind::Err, "Active link closed; press Enter to reconnect.");
            }
        }
    }

    fn trigger_reset(&mut self) {
        let active_port = self
            .link
            .as_ref()
            .map(|l| l.port.clone())
            .or_else(|| self.selected_board().map(|b| b.port.clone()));

        let Some(port) = active_port else {
            self.push_log(LogKind::Err, "No board selected to reset.");
            return;
        };

        if port == VIRTUAL_PORT {
            self.send_command("RESET");
            return;
        }

        // Release active handle briefly before DTR/RTS pulse so OS lock doesn't block reset.
        let was_connected = self.link.as_ref().is_some_and(|l| l.port == port);
        if was_connected {
            self.disconnect();
            thread::sleep(Duration::from_millis(60));
        }

        match reset_board(&port, self.current_baud(), 120) {
            Ok(res) => {
                self.push_log(
                    LogKind::Sys,
                    format!("Reset OK on {} ({}, {}ms)", res.port, res.method, res.pulse_ms),
                );
                for l in res.reply_lines {
                    self.push_log(LogKind::Rx, l);
                }
            }
            Err(err) => self.push_log(LogKind::Err, format!("Reset failed: {err}")),
        }

        if was_connected {
            self.connect_port(&port);
        }
    }

    fn poll_worker(&mut self) {
        let mut events = Vec::new();
        if let Some(link) = &self.link {
            while let Ok(evt) = link.rx_evt.try_recv() {
                events.push(evt);
            }
        }
        let mut disconnected = false;
        for evt in events {
            match evt {
                WorkerEvent::Line(line) => {
                    self.rx_count += 1;
                    self.record_sample(&line);
                    self.push_log(LogKind::Rx, line);
                }
                WorkerEvent::Status(msg) => {
                    self.status_line = msg.clone();
                    self.push_log(LogKind::Sys, msg);
                }
                WorkerEvent::Error(err) => {
                    self.status_line = format!("Error: {err}");
                    self.push_log(LogKind::Err, err);
                }
                WorkerEvent::Disconnected => {
                    disconnected = true;
                }
            }
        }
        if disconnected {
            self.link = None;
            self.status_line = "Link closed · press Enter to reconnect".to_string();
        }
    }

    fn next_board(&mut self) {
        if self.boards.is_empty() {
            return;
        }
        let i = self.list_state.selected().unwrap_or(0);
        self.list_state.select(Some((i + 1) % self.boards.len()));
    }

    fn prev_board(&mut self) {
        if self.boards.is_empty() {
            return;
        }
        let i = self.list_state.selected().unwrap_or(0);
        let prev = if i == 0 { self.boards.len() - 1 } else { i - 1 };
        self.list_state.select(Some(prev));
    }

    fn cycle_baud(&mut self) {
        self.baud_idx = (self.baud_idx + 1) % BAUDS.len();
        let baud = self.current_baud();
        self.push_log(LogKind::Sys, format!("Baud rate -> {baud} bps (8N1)"));
        if let Some(port) = self.link.as_ref().map(|l| l.port.clone())
            && port != VIRTUAL_PORT
            && !port.starts_with("tcp://")
        {
            self.connect_port(&port);
        }
    }
}

fn board_from_usb(dev: UsbDevice) -> BoardItem {
    let vp = match (&dev.vid, &dev.pid) {
        (Some(v), Some(p)) => format!("{v}:{p}"),
        _ => "serial".to_string(),
    };
    let rw_ok = dev.readable && dev.writable;
    let perm = if rw_ok { "rw" } else { "no-perm" };
    BoardItem {
        port: dev.port.clone(),
        label: format!("{}  [{}]", dev.port, vp),
        sub: format!("{} ({perm})", dev.chip_hint),
        is_virtual: false,
        rw_ok,
    }
}

fn run_virtual_worker(
    stop: Arc<AtomicBool>,
    rx_cmd: Receiver<String>,
    tx_evt: Sender<WorkerEvent>,
) {
    let _ = tx_evt.send(WorkerEvent::Status(
        "Connected: Virtual MCU (built-in sensor simulator)".to_string(),
    ));
    let mut tick: u64 = 0;
    let mut payout: f64 = 120.0;
    let mut next_emit = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        while let Ok(cmd) = rx_cmd.try_recv() {
            let reply = match cmd.to_ascii_uppercase().as_str() {
                "PING" => "PONG".to_string(),
                "STATUS" => format!("OK,BOARD=MCUDECK-TUI,PAYOUT={payout:.2}m,TICKS={tick}"),
                "RESET" => {
                    payout = 0.0;
                    "OK,PAYOUT=0.00m".to_string()
                }
                other => format!("ECHO:{other}"),
            };
            if tx_evt.send(WorkerEvent::Line(reply)).is_err() {
                return;
            }
        }

        if Instant::now() >= next_emit {
            tick += 1;
            let speed = 0.75 + ((tick % 7) as f64) * 0.04;
            payout += speed * 0.5;
            let tension = 385.0 + ((tick % 11) as f64) * 4.2;
            let frame = format!(
                "$MCUDECK,ENC={payout:.2}m,SPD={speed:.2}m/s,TENS={tension:.1}kgf,TICK={tick}"
            );
            if tx_evt.send(WorkerEvent::Line(frame)).is_err() {
                return;
            }
            next_emit = Instant::now() + Duration::from_millis(500);
        }

        thread::sleep(Duration::from_millis(30));
    }
}

fn run_tcp_worker(
    target: String,
    stop: Arc<AtomicBool>,
    rx_cmd: Receiver<String>,
    tx_evt: Sender<WorkerEvent>,
) {
    let addr = target.strip_prefix("tcp://").unwrap_or(&target);
    let mut stream = match TcpStream::connect(addr) {
        Ok(s) => s,
        Err(e) => {
            let _ = tx_evt.send(WorkerEvent::Error(format!("Cannot connect {target}: {e}")));
            let _ = tx_evt.send(WorkerEvent::Disconnected);
            return;
        }
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(80)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = tx_evt.send(WorkerEvent::Status(format!("Connected: {target}")));

    pump_rw(&mut stream, stop, rx_cmd, tx_evt);
}

fn run_serial_worker(
    port: String,
    baud: u32,
    stop: Arc<AtomicBool>,
    rx_cmd: Receiver<String>,
    tx_evt: Sender<WorkerEvent>,
) {
    let mut sp = match serialport::new(&port, baud)
        .timeout(Duration::from_millis(80))
        .open()
    {
        Ok(p) => p,
        Err(e) => {
            let _ = tx_evt.send(WorkerEvent::Error(format!("Cannot open {port}: {e}")));
            let _ = tx_evt.send(WorkerEvent::Disconnected);
            return;
        }
    };
    let _ = tx_evt.send(WorkerEvent::Status(format!("Connected: {port} @ {baud} bps")));
    pump_rw(&mut sp, stop, rx_cmd, tx_evt);
}

fn pump_rw<T: Read + Write>(
    io_port: &mut T,
    stop: Arc<AtomicBool>,
    rx_cmd: Receiver<String>,
    tx_evt: Sender<WorkerEvent>,
) {
    let mut line_buf = Vec::new();
    let mut chunk = [0u8; 512];

    while !stop.load(Ordering::Relaxed) {
        while let Ok(cmd) = rx_cmd.try_recv() {
            let mut out = cmd.into_bytes();
            if !out.ends_with(b"\n") {
                out.push(b'\n');
            }
            if let Err(e) = io_port.write_all(&out).and_then(|_| io_port.flush()) {
                let _ = tx_evt.send(WorkerEvent::Error(format!("Write failed: {e}")));
                let _ = tx_evt.send(WorkerEvent::Disconnected);
                return;
            }
        }

        match io_port.read(&mut chunk) {
            Ok(0) => {
                let _ = tx_evt.send(WorkerEvent::Disconnected);
                return;
            }
            Ok(n) => {
                for &b in &chunk[..n] {
                    if b == b'\n' {
                        let text = String::from_utf8_lossy(&line_buf)
                            .trim_end_matches('\r')
                            .to_string();
                        line_buf.clear();
                        if tx_evt.send(WorkerEvent::Line(text)).is_err() {
                            return;
                        }
                    } else {
                        line_buf.push(b);
                    }
                }
            }
            Err(e)
                if e.kind() == ErrorKind::TimedOut
                    || e.kind() == ErrorKind::WouldBlock
                    || e.kind() == ErrorKind::Interrupted => {}
            Err(e) => {
                let _ = tx_evt.send(WorkerEvent::Error(format!("Read error: {e}")));
                let _ = tx_evt.send(WorkerEvent::Disconnected);
                return;
            }
        }
    }
}

/// Extract a scaled unsigned integer sample for the live telemetry sparkline.
pub fn extract_metric_sample(line: &str) -> Option<(u64, String)> {
    if let Some(pos) = line.find("TENS=") {
        let rest = &line[pos + 5..];
        let num_str: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if let Ok(v) = num_str.parse::<f64>() {
            let scaled = ((v - 375.0).max(1.0) * 10.0) as u64;
            return Some((scaled, format!("TENS {v:.1} kgf")));
        }
    }

    // Fallback: pick the last numeric value in any arbitrary serial telemetry line.
    let mut last_num: Option<f64> = None;
    let mut cur = String::new();
    for ch in line.chars() {
        if ch.is_ascii_digit() || (ch == '.' && !cur.is_empty() && !cur.contains('.')) {
            cur.push(ch);
        } else {
            if let Ok(v) = cur.parse::<f64>() {
                last_num = Some(v);
            }
            cur.clear();
        }
    }
    if let Ok(v) = cur.parse::<f64>() {
        last_num = Some(v);
    }

    last_num.map(|v| (((v.abs() * 10.0) as u64).clamp(1, 1000), format!("{v:.2}")))
}

fn draw_ui(f: &mut Frame<'_>, app: &mut App) {
    let area = f.area();

    let root = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(3),
        ])
        .split(area);

    // 1. Header Bar
    let active_tag = match &app.link {
        Some(l) if l.port == VIRTUAL_PORT => Span::styled(
            " ● VIRTUAL SIM ",
            Style::default().fg(Color::Black).bg(GOLD).add_modifier(Modifier::BOLD),
        ),
        Some(l) => Span::styled(
            format!(" ● {} ", l.port),
            Style::default()
                .fg(Color::Black)
                .bg(OK_GREEN)
                .add_modifier(Modifier::BOLD),
        ),
        None => Span::styled(" ○ IDLE ", Style::default().fg(MUTED)),
    };

    let header_line = Line::from(vec![
        Span::styled(
            format!(" MCUDECK v{VERSION} "),
            Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
        ),
        Span::styled("│ ", Style::default().fg(MUTED)),
        active_tag,
        Span::styled(" │ ", Style::default().fg(MUTED)),
        Span::styled(
            format!("{} bps 8N1", app.current_baud()),
            Style::default().fg(Color::White),
        ),
        Span::styled(" │ ", Style::default().fg(MUTED)),
        Span::styled(
            format!("TX {}  RX {}", app.tx_count, app.rx_count),
            Style::default().fg(GOLD),
        ),
        Span::styled(" │ ", Style::default().fg(MUTED)),
        Span::styled(&app.status_line, Style::default().fg(MUTED)),
    ]);

    let header = Paragraph::new(header_line).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(GOLD)),
    );
    f.render_widget(header, root[0]);

    // 2. Main Body (Left Boards | Right Sparkline + Serial Feed)
    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(34), Constraint::Percentage(66)])
        .split(root[1]);

    // Left: Boards list
    let items: Vec<ListItem> = app
        .boards
        .iter()
        .map(|b| {
            let is_active = app.link.as_ref().is_some_and(|l| l.port == b.port);
            let marker = if is_active {
                "● "
            } else if b.is_virtual {
                "◆ "
            } else {
                "○ "
            };
            let title_color = if is_active {
                OK_GREEN
            } else if !b.rw_ok {
                ERR_RED
            } else {
                Color::White
            };
            ListItem::new(vec![
                Line::from(vec![
                    Span::styled(marker, Style::default().fg(if is_active { OK_GREEN } else { GOLD })),
                    Span::styled(&b.label, Style::default().fg(title_color).add_modifier(Modifier::BOLD)),
                ]),
                Line::from(Span::styled(format!("  {}", b.sub), Style::default().fg(MUTED))),
            ])
        })
        .collect();

    let boards_list = List::new(items)
        .block(
            Block::default()
                .title(Span::styled(
                    format!(" Boards ({}) · [↑↓] [Enter] [s] Scan ", app.boards.len()),
                    Style::default().fg(GOLD),
                ))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(if app.input_mode == InputMode::Normal {
                    GOLD
                } else {
                    MUTED
                })),
        )
        .highlight_style(Style::default().bg(SURFACE).add_modifier(Modifier::BOLD));

    f.render_stateful_widget(boards_list, body[0], &mut app.list_state);

    // Right: Sparkline (top) + Serial Log (bottom)
    let right = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(6), Constraint::Min(6)])
        .split(body[1]);

    let spark_data: Vec<u64> = if app.samples.is_empty() {
        vec![1, 1, 1, 1, 1, 1, 1, 1]
    } else {
        app.samples.iter().copied().collect()
    };

    let spark = Sparkline::default()
        .block(
            Block::default()
                .title(Span::styled(
                    format!(" Live Telemetry Waveform · {} ", app.last_metric),
                    Style::default().fg(GOLD),
                ))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(MUTED)),
        )
        .data(&spark_data)
        .style(Style::default().fg(GOLD));
    f.render_widget(spark, right[0]);

    // Serial Feed (supports pause + PgUp/PgDn scrollback)
    let visible_rows = right[1].height.saturating_sub(2) as usize;
    let max_skip = app.logs.len().saturating_sub(visible_rows);
    let clamped_up = app.scroll_up.min(max_skip);
    let skip = max_skip.saturating_sub(clamped_up);
    let log_lines: Vec<Line> = app
        .logs
        .iter()
        .skip(skip)
        .take(visible_rows.max(1))
        .map(|entry| {
            let (tag, color) = match entry.kind {
                LogKind::Tx => ("TX", GOLD),
                LogKind::Rx => ("RX", Color::White),
                LogKind::Sys => ("SYS", MUTED),
                LogKind::Err => ("ERR", ERR_RED),
            };
            Line::from(vec![
                Span::styled(format!("{} ", entry.elapsed), Style::default().fg(MUTED)),
                Span::styled(
                    format!("{tag:<3} "),
                    Style::default().fg(color).add_modifier(Modifier::BOLD),
                ),
                Span::styled(&entry.text, Style::default().fg(color)),
            ])
        })
        .collect();

    let feed_title = if app.paused {
        format!(
            " Serial Monitor [PAUSED ↑{}] · [Space] Resume  [PgUp/Dn] Scroll  [e] Export ",
            clamped_up
        )
    } else {
        " Serial Monitor · [1] PING  [2] STATUS  [3] RESET  [Space] Pause  [e] Export ".to_string()
    };

    let serial_box = Paragraph::new(log_lines)
        .block(
            Block::default()
                .title(Span::styled(feed_title, Style::default().fg(GOLD)))
                .borders(Borders::ALL)
                .border_style(Style::default().fg(if app.paused { GOLD } else { MUTED })),
        )
        .wrap(Wrap { trim: false });
    f.render_widget(serial_box, right[1]);

    // 3. Bottom Command Input & Hotkeys
    let (prompt_title, border_color, content) = match app.input_mode {
        InputMode::Insert => (
            " Command [INSERT] · Enter to send · Esc normal ",
            GOLD,
            Line::from(vec![
                Span::styled("> ", Style::default().fg(GOLD).add_modifier(Modifier::BOLD)),
                Span::styled(&app.input_buf, Style::default().fg(Color::White)),
                Span::styled("█", Style::default().fg(GOLD)),
            ]),
        ),
        InputMode::Normal => (
            " Hotkeys · [i] Cmd  [Space] Pause  [PgUp/Dn] Scroll  [e] Export  [b] Baud  [r] Reset  [d] Doctor  [q] Quit ",
            MUTED,
            Line::from(vec![
                Span::styled("Press ", Style::default().fg(MUTED)),
                Span::styled("[i]", Style::default().fg(GOLD).add_modifier(Modifier::BOLD)),
                Span::styled(" type command · ", Style::default().fg(MUTED)),
                Span::styled("[Enter]", Style::default().fg(GOLD).add_modifier(Modifier::BOLD)),
                Span::styled(" connect board · ", Style::default().fg(MUTED)),
                Span::styled("[e]", Style::default().fg(GOLD).add_modifier(Modifier::BOLD)),
                Span::styled(" save log to .txt", Style::default().fg(MUTED)),
            ]),
        ),
    };

    let footer = Paragraph::new(content).block(
        Block::default()
            .title(Span::styled(prompt_title, Style::default().fg(border_color)))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border_color)),
    );
    f.render_widget(footer, root[2]);

    // Optional Doctor Overlay Popup
    if app.show_doctor {
        let popup = centered_rect(72, 62, area);
        f.render_widget(Clear, popup);

        let d = &app.doctor_cache;
        let perm_style = if d.has_serial_group { OK_GREEN } else { ERR_RED };
        let mut lines = vec![
            Line::from(vec![
                Span::styled("OS               : ", Style::default().fg(MUTED)),
                Span::styled(&d.os, Style::default().fg(Color::White)),
            ]),
            Line::from(vec![
                Span::styled("Serial access    : ", Style::default().fg(MUTED)),
                Span::styled(
                    if d.has_serial_group { "OK" } else { "MISSING" },
                    Style::default().fg(perm_style).add_modifier(Modifier::BOLD),
                ),
                Span::styled(format!(" ({})", d.user_groups.join(", ")), Style::default().fg(MUTED)),
            ]),
        ];

        if let Some(hint) = &d.platform_hint {
            lines.push(Line::from(vec![
                Span::styled("Hint             : ", Style::default().fg(GOLD)),
                Span::styled(hint, Style::default().fg(Color::White)),
            ]));
        }

        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Embedded Toolchains:",
            Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
        )));
        for t in &d.tools {
            let (st, col) = if t.available {
                (t.version.as_deref().unwrap_or("ready"), OK_GREEN)
            } else {
                ("not found", MUTED)
            };
            lines.push(Line::from(vec![
                Span::styled(format!("  - {:<14} ", t.name), Style::default().fg(Color::White)),
                Span::styled(st, Style::default().fg(col)),
            ]));
        }

        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Press [d] or [Esc] to close",
            Style::default().fg(MUTED),
        )));

        let modal = Paragraph::new(lines)
            .block(
                Block::default()
                    .title(Span::styled(
                        " MCUDeck Doctor ",
                        Style::default().fg(GOLD).add_modifier(Modifier::BOLD),
                    ))
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(GOLD)),
            )
            .wrap(Wrap { trim: true });
        f.render_widget(modal, popup);
    }
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}

struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
    }
}

pub fn run_tui(initial_port: Option<String>, baud: u32) -> Result<(), String> {
    enable_raw_mode().map_err(|e| format!("Failed entering raw terminal mode: {e}"))?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)
        .map_err(|e| format!("Failed opening alternate screen: {e}"))?;
    let _guard = TerminalGuard;

    let backend = CrosstermBackend::new(stdout);
    let mut terminal =
        Terminal::new(backend).map_err(|e| format!("Failed initializing TUI backend: {e}"))?;
    let _ = terminal.clear();

    let mut app = App::new(initial_port, baud);

    loop {
        app.poll_worker();
        app.poll_hotplug();
        terminal
            .draw(|f| draw_ui(f, &mut app))
            .map_err(|e| format!("TUI render failed: {e}"))?;

        if event::poll(Duration::from_millis(60)).map_err(|e| e.to_string())?
            && let Event::Key(key) = event::read().map_err(|e| e.to_string())?
        {
            if key.kind != KeyEventKind::Press {
                continue;
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                break;
            }

            if app.show_doctor {
                if matches!(key.code, KeyCode::Char('d') | KeyCode::Esc | KeyCode::Char('q')) {
                    app.show_doctor = false;
                }
                continue;
            }

            match app.input_mode {
                InputMode::Insert => match key.code {
                    KeyCode::Esc => app.input_mode = InputMode::Normal,
                    KeyCode::Enter => {
                        let cmd = std::mem::take(&mut app.input_buf);
                        app.send_command(&cmd);
                    }
                    KeyCode::Backspace => {
                        app.input_buf.pop();
                    }
                    KeyCode::Char(c) => app.input_buf.push(c),
                    _ => {}
                },
                InputMode::Normal => match key.code {
                    KeyCode::Char('q') => break,
                    KeyCode::Down | KeyCode::Char('j') => app.next_board(),
                    KeyCode::Up | KeyCode::Char('k') => app.prev_board(),
                    KeyCode::Enter => app.toggle_connect_selected(),
                    KeyCode::Char('i') | KeyCode::Char('/') => app.input_mode = InputMode::Insert,
                    KeyCode::Char('1') => app.send_command("PING"),
                    KeyCode::Char('2') => app.send_command("STATUS"),
                    KeyCode::Char('3') => app.send_command("RESET"),
                    KeyCode::Char('s') => {
                        app.rescan_boards(None);
                        app.push_log(LogKind::Sys, "Rescanned USB serial boards.");
                    }
                    KeyCode::Char('b') => app.cycle_baud(),
                    KeyCode::Char('r') => app.trigger_reset(),
                    KeyCode::Char('d') => {
                        app.doctor_cache = run_doctor();
                        app.show_doctor = true;
                    }
                    KeyCode::Char('c') => {
                        app.logs.clear();
                        app.samples.clear();
                        app.scroll_up = 0;
                        app.paused = false;
                        app.push_log(LogKind::Sys, "Cleared serial feed.");
                    }
                    KeyCode::Char(' ') => {
                        app.paused = !app.paused;
                        if !app.paused {
                            app.scroll_up = 0;
                        }
                    }
                    KeyCode::PageUp => {
                        app.paused = true;
                        app.scroll_up = (app.scroll_up + 8).min(app.logs.len());
                    }
                    KeyCode::PageDown => {
                        app.scroll_up = app.scroll_up.saturating_sub(8);
                        if app.scroll_up == 0 {
                            app.paused = false;
                        }
                    }
                    KeyCode::End => {
                        app.scroll_up = 0;
                        app.paused = false;
                    }
                    KeyCode::Char('e') => app.export_logs(),
                    _ => {}
                },
            }
        }
    }

    app.disconnect();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;

    #[test]
    fn extracts_telemetry_sparkline_samples() {
        let (v1, lbl1) =
            extract_metric_sample("$MCUDECK,ENC=124.80m,SPD=0.83m/s,TENS=393.4kgf,TICK=14")
                .expect("sensor metric");
        assert!(v1 > 100);
        assert!(lbl1.contains("393.4"));

        let (v2, lbl2) = extract_metric_sample("temp=28.5C").expect("fallback metric");
        assert_eq!(v2, 285);
        assert_eq!(lbl2, "28.50");
    }

    #[test]
    fn renders_tui_dashboard_and_doctor_modal_cleanly() {
        let backend = TestBackend::new(110, 32);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(None, 115200);
        app.record_sample("$MCUDECK,ENC=121.0m,SPD=0.80m/s,TENS=395.0kgf,TICK=5");
        app.push_log(LogKind::Rx, "PONG");

        terminal.draw(|f| draw_ui(f, &mut app)).unwrap();
        app.show_doctor = true;
        terminal.draw(|f| draw_ui(f, &mut app)).unwrap();
    }
}
