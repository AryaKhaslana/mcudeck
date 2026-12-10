use serde::Serialize;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct SerialCapture {
    pub port: String,
    pub baud: u32,
    pub lines: Vec<String>,
    pub timed_out: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ResetResult {
    pub port: String,
    pub method: String,
    pub pulse_ms: u64,
    pub ok: bool,
    pub reply_lines: Vec<String>,
}

fn read_bounded_lines<R: Read>(
    reader: &mut R,
    max_lines: usize,
    timeout: Duration,
) -> Result<(Vec<String>, bool), String> {
    let deadline = Instant::now() + timeout;
    let mut lines = Vec::new();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 512];

    while lines.len() < max_lines {
        if Instant::now() >= deadline {
            if !buf.is_empty() {
                let tail = String::from_utf8_lossy(&buf)
                    .trim_end_matches('\r')
                    .to_string();
                if !tail.is_empty() {
                    lines.push(tail);
                }
            }
            return Ok((lines, true));
        }

        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                for &b in &chunk[..n] {
                    if b == b'\n' {
                        let line = String::from_utf8_lossy(&buf)
                            .trim_end_matches('\r')
                            .to_string();
                        lines.push(line);
                        buf.clear();
                        if lines.len() >= max_lines {
                            break;
                        }
                    } else {
                        buf.push(b);
                    }
                }
            }
            Err(e)
                if e.kind() == ErrorKind::TimedOut
                    || e.kind() == ErrorKind::WouldBlock
                    || e.kind() == ErrorKind::Interrupted =>
            {
                continue;
            }
            Err(e) => return Err(format!("serial read failed: {e}")),
        }
    }

    Ok((lines, false))
}

fn open_tcp_port(target: &str) -> Result<TcpStream, String> {
    let addr = target
        .strip_prefix("tcp://")
        .ok_or_else(|| format!("Invalid tcp port address: {target}"))?;
    let stream = TcpStream::connect(addr).map_err(|e| format!("Cannot connect to {target}: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_millis(150)))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| e.to_string())?;
    Ok(stream)
}

#[cfg(unix)]
fn is_unix_pty_path(port: &str) -> bool {
    port.starts_with("/dev/pts/") || port.starts_with("/dev/ttys")
}

#[cfg(unix)]
struct UnixPtyStream {
    file: std::fs::File,
    poll_ms: libc::c_int,
}

#[cfg(unix)]
impl UnixPtyStream {
    fn open(path: &str, poll_ms: u64) -> Result<Self, String> {
        use std::os::fd::AsRawFd;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| format!("Cannot open PTY {path}: {e}"))?;

        let fd = file.as_raw_fd();
        let mut tio: libc::termios = unsafe { std::mem::zeroed() };
        if unsafe { libc::tcgetattr(fd, &mut tio) } == 0 {
            unsafe {
                libc::cfmakeraw(&mut tio);
                libc::tcsetattr(fd, libc::TCSANOW, &tio);
            }
        }

        Ok(Self {
            file,
            poll_ms: poll_ms.clamp(20, 1000) as libc::c_int,
        })
    }
}

#[cfg(unix)]
impl Read for UnixPtyStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        use std::os::fd::AsRawFd;
        let mut pfd = libc::pollfd {
            fd: self.file.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, self.poll_ms) };
        if rc == 0 {
            return Err(std::io::Error::new(ErrorKind::TimedOut, "pty read timeout"));
        }
        if rc < 0 {
            return Err(std::io::Error::last_os_error());
        }
        if (pfd.revents & libc::POLLHUP) != 0 && (pfd.revents & libc::POLLIN) == 0 {
            return Ok(0);
        }
        self.file.read(buf)
    }
}

#[cfg(unix)]
impl Write for UnixPtyStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.file.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

pub fn read_serial_lines(
    port: &str,
    baud: u32,
    max_lines: usize,
    timeout_secs: f64,
) -> Result<SerialCapture, String> {
    let timeout = Duration::from_secs_f64(timeout_secs.clamp(0.1, 60.0));
    let target_lines = max_lines.max(1);

    let (lines, timed_out) = if port.starts_with("tcp://") {
        let mut stream = open_tcp_port(port)?;
        read_bounded_lines(&mut stream, target_lines, timeout)?
    } else {
        #[cfg(unix)]
        if is_unix_pty_path(port) {
            let mut pty = UnixPtyStream::open(port, 150)?;
            let (l, t) = read_bounded_lines(&mut pty, target_lines, timeout)?;
            return Ok(SerialCapture {
                port: port.to_string(),
                baud,
                lines: l,
                timed_out: t,
            });
        }

        let mut sp = serialport::new(port, baud)
            .timeout(Duration::from_millis(150))
            .open()
            .map_err(|e| format!("Cannot open {port}: {e}"))?;
        read_bounded_lines(&mut sp, target_lines, timeout)?
    };

    Ok(SerialCapture {
        port: port.to_string(),
        baud,
        lines,
        timed_out,
    })
}

pub fn send_and_capture(
    port: &str,
    baud: u32,
    payload: &str,
    wait_lines: usize,
    timeout_secs: f64,
) -> Result<SerialCapture, String> {
    let mut out = payload.as_bytes().to_vec();
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    let timeout = Duration::from_secs_f64(timeout_secs.clamp(0.1, 60.0));

    let (lines, timed_out) = if port.starts_with("tcp://") {
        let mut stream = open_tcp_port(port)?;
        stream
            .write_all(&out)
            .and_then(|_| stream.flush())
            .map_err(|e| format!("Failed writing to {port}: {e}"))?;
        if wait_lines == 0 {
            (Vec::new(), false)
        } else {
            read_bounded_lines(&mut stream, wait_lines, timeout)?
        }
    } else {
        #[cfg(unix)]
        if is_unix_pty_path(port) {
            let mut pty = UnixPtyStream::open(port, 150)?;
            pty.write_all(&out)
                .and_then(|_| pty.flush())
                .map_err(|e| format!("Failed writing to {port}: {e}"))?;
            let (l, t) = if wait_lines == 0 {
                (Vec::new(), false)
            } else {
                read_bounded_lines(&mut pty, wait_lines, timeout)?
            };
            return Ok(SerialCapture {
                port: port.to_string(),
                baud,
                lines: l,
                timed_out: t,
            });
        }

        let mut sp = serialport::new(port, baud)
            .timeout(Duration::from_millis(150))
            .open()
            .map_err(|e| format!("Cannot open {port}: {e}"))?;
        sp.write_all(&out)
            .and_then(|_| sp.flush())
            .map_err(|e| format!("Failed writing to {port}: {e}"))?;
        if wait_lines == 0 {
            (Vec::new(), false)
        } else {
            read_bounded_lines(&mut sp, wait_lines, timeout)?
        }
    };

    Ok(SerialCapture {
        port: port.to_string(),
        baud,
        lines,
        timed_out,
    })
}

/// Reset a board via DTR/RTS pulse (hardware USB serial) or RESET command (virtual simulator).
pub fn reset_board(port: &str, baud: u32, pulse_ms: u64) -> Result<ResetResult, String> {
    let clamped = pulse_ms.clamp(20, 2000);

    if port.starts_with("tcp://") {
        let cap = send_and_capture(port, baud, "RESET", 1, 2.0)?;
        return Ok(ResetResult {
            port: port.to_string(),
            method: "tcp_reset".to_string(),
            pulse_ms: clamped,
            ok: true,
            reply_lines: cap.lines,
        });
    }

    #[cfg(unix)]
    if is_unix_pty_path(port) {
        let cap = send_and_capture(port, baud, "RESET", 1, 2.0)?;
        return Ok(ResetResult {
            port: port.to_string(),
            method: "pty_reset".to_string(),
            pulse_ms: clamped,
            ok: true,
            reply_lines: cap.lines,
        });
    }

    let mut sp = serialport::new(port, baud)
        .timeout(Duration::from_millis(150))
        .open()
        .map_err(|e| format!("Cannot open {port} for reset: {e}"))?;

    // Standard ESP32 (EN=RTS, IO0=DTR) and Arduino (DTR cap) reset pulse sequence.
    sp.write_data_terminal_ready(false)
        .map_err(|e| format!("Failed setting DTR on {port}: {e}"))?;
    sp.write_request_to_send(true)
        .map_err(|e| format!("Failed asserting RTS on {port}: {e}"))?;
    thread::sleep(Duration::from_millis(clamped));
    sp.write_request_to_send(false)
        .map_err(|e| format!("Failed releasing RTS on {port}: {e}"))?;
    let _ = sp.write_data_terminal_ready(true);
    thread::sleep(Duration::from_millis(40));
    let _ = sp.write_data_terminal_ready(false);

    Ok(ResetResult {
        port: port.to_string(),
        method: "dtr_rts_pulse".to_string(),
        pulse_ms: clamped,
        ok: true,
        reply_lines: Vec::new(),
    })
}

/// Live streaming Serial Monitor with automatic reconnect when cables or boards bounce.
pub fn monitor_serial(
    raw_port: &str,
    baud: u32,
    reconnect_ms: u64,
    timestamps: bool,
    resolve_fn: impl Fn(&str) -> Result<String, String>,
) -> Result<(), String> {
    let retry_wait = Duration::from_millis(reconnect_ms.clamp(200, 10_000));
    let started = Instant::now();
    let mut was_connected = false;

    loop {
        let port = match resolve_fn(raw_port) {
            Ok(p) => p,
            Err(err) => {
                eprintln!("[mcudeck] waiting for board ({err})...");
                thread::sleep(retry_wait);
                continue;
            }
        };

        let res = stream_until_disconnect(&port, baud, timestamps, started, &mut was_connected);
        if let Err(err) = res {
            eprintln!("[mcudeck] {port} disconnected ({err}); reconnecting in {}ms...", retry_wait.as_millis());
        } else {
            eprintln!("[mcudeck] {port} closed; reconnecting in {}ms...", retry_wait.as_millis());
        }
        was_connected = false;
        thread::sleep(retry_wait);
    }
}

fn stream_reader<R: Read>(
    reader: &mut R,
    port: &str,
    baud: u32,
    timestamps: bool,
    started: Instant,
    was_connected: &mut bool,
) -> Result<(), String> {
    if !*was_connected {
        eprintln!("[mcudeck] connected to {port} @ {baud} bps (Ctrl+C to exit)");
        *was_connected = true;
    }

    let mut buf = Vec::new();
    let mut chunk = [0u8; 512];
    let stdout = std::io::stdout();

    loop {
        match reader.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                let mut out = stdout.lock();
                for &b in &chunk[..n] {
                    if b == b'\n' {
                        let line = String::from_utf8_lossy(&buf).trim_end_matches('\r').to_string();
                        buf.clear();
                        if timestamps {
                            let _ = writeln!(out, "[+{:>6.2}s] {line}", started.elapsed().as_secs_f64());
                        } else {
                            let _ = writeln!(out, "{line}");
                        }
                        let _ = out.flush();
                    } else {
                        buf.push(b);
                    }
                }
            }
            Err(e)
                if e.kind() == ErrorKind::TimedOut
                    || e.kind() == ErrorKind::WouldBlock
                    || e.kind() == ErrorKind::Interrupted =>
            {
                continue;
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

fn stream_until_disconnect(
    port: &str,
    baud: u32,
    timestamps: bool,
    started: Instant,
    was_connected: &mut bool,
) -> Result<(), String> {
    if port.starts_with("tcp://") {
        let mut stream = open_tcp_port(port)?;
        return stream_reader(&mut stream, port, baud, timestamps, started, was_connected);
    }

    #[cfg(unix)]
    if is_unix_pty_path(port) {
        let mut pty = UnixPtyStream::open(port, 150)?;
        return stream_reader(&mut pty, port, baud, timestamps, started, was_connected);
    }

    let mut sp = serialport::new(port, baud)
        .timeout(Duration::from_millis(150))
        .open()
        .map_err(|e| format!("open failed: {e}"))?;
    stream_reader(&mut sp, port, baud, timestamps, started, was_connected)
}

fn handle_sim_command(cmd: &str, payout_m: &mut f64, tick: u64) -> String {
    match cmd.to_ascii_uppercase().as_str() {
        "PING" => "PONG\n".to_string(),
        "STATUS" => format!("OK,BOARD=MCUDECK-SIM,PAYOUT={payout_m:.2}m,TICKS={tick}\n"),
        "RESET" => {
            *payout_m = 0.0;
            "OK,PAYOUT=0.00m\n".to_string()
        }
        other => format!("ECHO:{other}\n"),
    }
}

fn format_sensor_frame(payout_m: &mut f64, tick: u64, interval_secs: f64) -> String {
    let speed = 0.75 + ((tick % 7) as f64) * 0.04;
    *payout_m += speed * interval_secs;
    let tension = 385.0 + ((tick % 11) as f64) * 4.2;
    format!("$MCUDECK,ENC={payout_m:.2}m,SPD={speed:.2}m/s,TENS={tension:.1}kgf,TICK={tick}\n")
}

/// Cross-platform TCP virtual microcontroller simulator (works on Windows, macOS, and Linux).
pub fn run_tcp_simulator(
    bind_addr: &str,
    scenario: &str,
    interval_ms: u64,
    max_clients: Option<usize>,
) -> Result<(), String> {
    let listener = TcpListener::bind(bind_addr)
        .map_err(|e| format!("Failed binding TCP simulator on {bind_addr}: {e}"))?;
    let actual_addr = listener.local_addr().map_err(|e| e.to_string())?;
    let port_url = format!("tcp://{actual_addr}");

    println!("MCUDeck Virtual Simulator running (TCP cross-platform, scenario: {scenario})");
    println!("Connect using: {port_url}");
    println!("Try: mcudeck send {port_url} PING");
    println!("Try: mcudeck read {port_url} --lines 5");

    let payout = Arc::new(Mutex::new(120.0_f64));
    let ticks = Arc::new(AtomicU64::new(0));
    let scenario_owned = scenario.to_string();
    let interval = Duration::from_millis(interval_ms.clamp(50, 10_000));

    let mut handled = 0usize;
    for conn in listener.incoming() {
        let Ok(mut stream) = conn else { continue };
        let _ = stream.set_read_timeout(Some(Duration::from_millis(80)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

        let p_ref = Arc::clone(&payout);
        let t_ref = Arc::clone(&ticks);
        let scen = scenario_owned.clone();

        let worker = thread::spawn(move || {
            let mut next_emit = Instant::now();
            let mut cmd_buf = Vec::new();
            let mut read_buf = [0u8; 256];

            loop {
                match stream.read(&mut read_buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        for &b in &read_buf[..n] {
                            if b == b'\n' {
                                let cmd = String::from_utf8_lossy(&cmd_buf).trim().to_string();
                                cmd_buf.clear();
                                let tick = t_ref.load(Ordering::Relaxed);
                                let reply = {
                                    let mut guard = p_ref.lock().unwrap();
                                    handle_sim_command(&cmd, &mut guard, tick)
                                };
                                if stream.write_all(reply.as_bytes()).is_err() {
                                    return;
                                }
                                let _ = stream.flush();
                            } else if b != b'\r' {
                                cmd_buf.push(b);
                            }
                        }
                    }
                    Err(e)
                        if e.kind() == ErrorKind::TimedOut
                            || e.kind() == ErrorKind::WouldBlock
                            || e.kind() == ErrorKind::Interrupted => {}
                    Err(_) => break,
                }

                if Instant::now() >= next_emit {
                    let tick = t_ref.fetch_add(1, Ordering::Relaxed) + 1;
                    if scen == "sensor" {
                        let line = {
                            let mut guard = p_ref.lock().unwrap();
                            format_sensor_frame(&mut guard, tick, interval.as_secs_f64())
                        };
                        if stream.write_all(line.as_bytes()).is_err() {
                            break;
                        }
                        let _ = stream.flush();
                    }
                    next_emit = Instant::now() + interval;
                }
            }
        });

        handled += 1;
        if let Some(limit) = max_clients
            && handled >= limit
        {
            let _ = worker.join();
            break;
        }
    }

    Ok(())
}

#[cfg(unix)]
pub mod unix_pty {
    use super::{format_sensor_frame, handle_sim_command};
    use std::ffi::CStr;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::time::{Duration, Instant};

    pub struct VirtualMcu {
        master: OwnedFd,
        pub slave_path: String,
    }

    impl VirtualMcu {
        pub fn spawn() -> Result<Self, String> {
            let master_fd = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY) };
            if master_fd < 0 {
                return Err(format!(
                    "posix_openpt failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let master = unsafe { OwnedFd::from_raw_fd(master_fd) };

            if unsafe { libc::grantpt(master.as_raw_fd()) } != 0 {
                return Err(format!("grantpt failed: {}", std::io::Error::last_os_error()));
            }
            if unsafe { libc::unlockpt(master.as_raw_fd()) } != 0 {
                return Err(format!(
                    "unlockpt failed: {}",
                    std::io::Error::last_os_error()
                ));
            }

            let name_ptr = unsafe { libc::ptsname(master.as_raw_fd()) };
            if name_ptr.is_null() {
                return Err("ptsname returned null".to_string());
            }
            let slave_path = unsafe { CStr::from_ptr(name_ptr) }
                .to_string_lossy()
                .into_owned();

            let mut tio: libc::termios = unsafe { std::mem::zeroed() };
            if unsafe { libc::tcgetattr(master.as_raw_fd(), &mut tio) } == 0 {
                unsafe {
                    libc::cfmakeraw(&mut tio);
                    libc::tcsetattr(master.as_raw_fd(), libc::TCSANOW, &tio);
                }
            }

            Ok(Self { master, slave_path })
        }

        pub fn run_loop(
            &self,
            scenario: &str,
            interval_ms: u64,
            max_ticks: Option<u64>,
        ) -> Result<(), String> {
            let fd = self.master.as_raw_fd();
            let interval = Duration::from_millis(interval_ms.clamp(50, 10_000));
            let mut next_emit = Instant::now();
            let mut tick: u64 = 0;
            let mut payout_m: f64 = 120.0;
            let mut cmd_buf = Vec::new();
            let mut read_buf = [0u8; 256];

            loop {
                if let Some(limit) = max_ticks
                    && tick >= limit
                {
                    return Ok(());
                }

                let now = Instant::now();
                let wait_ms = if now >= next_emit {
                    0
                } else {
                    (next_emit - now).as_millis().min(100) as libc::c_int
                };

                let mut pfd = libc::pollfd {
                    fd,
                    events: libc::POLLIN,
                    revents: 0,
                };
                let rc = unsafe { libc::poll(&mut pfd, 1, wait_ms) };
                if rc > 0 && (pfd.revents & libc::POLLIN) != 0 {
                    let n = unsafe {
                        libc::read(
                            fd,
                            read_buf.as_mut_ptr().cast::<libc::c_void>(),
                            read_buf.len(),
                        )
                    };
                    if n > 0 {
                        for &b in &read_buf[..n as usize] {
                            if b == b'\n' {
                                let cmd = String::from_utf8_lossy(&cmd_buf).trim().to_string();
                                cmd_buf.clear();
                                let reply = handle_sim_command(&cmd, &mut payout_m, tick);
                                write_fd_str(fd, &reply);
                            } else if b != b'\r' {
                                cmd_buf.push(b);
                            }
                        }
                    }
                }

                if Instant::now() >= next_emit {
                    tick += 1;
                    if scenario == "sensor" {
                        let line =
                            format_sensor_frame(&mut payout_m, tick, interval.as_secs_f64());
                        write_fd_str(fd, &line);
                    }
                    next_emit = Instant::now() + interval;
                }
            }
        }
    }

    fn write_fd_str(fd: libc::c_int, text: &str) {
        let bytes = text.as_bytes();
        let _ = unsafe { libc::write(fd, bytes.as_ptr().cast::<libc::c_void>(), bytes.len()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tcp_simulator_handles_ping_and_reset_cross_platform() {
        let probe = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
        let port = probe.local_addr().unwrap().port();
        drop(probe);

        let bind = format!("127.0.0.1:{port}");
        let url = format!("tcp://127.0.0.1:{port}");

        let worker = thread::spawn(move || {
            let _ = run_tcp_simulator(&bind, "sensor", 80, Some(2));
        });

        // Retry connect cleanly instead of racing a fixed sleep on slow CI VMs.
        let mut cap = None;
        for _ in 0..20 {
            if let Ok(c) = send_and_capture(&url, 115200, "PING", 2, 2.0) {
                cap = Some(c);
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        let cap = cap.expect("tcp send/read");
        assert!(
            cap.lines
                .iter()
                .any(|l| l == "PONG" || l.starts_with("$MCUDECK,")),
            "unexpected tcp lines: {:?}",
            cap.lines
        );

        let reset = reset_board(&url, 115200, 100).expect("tcp reset");
        assert!(reset.ok);
        assert_eq!(reset.method, "tcp_reset");
        let _ = worker.join();
    }

    #[cfg(unix)]
    #[test]
    fn virtual_pty_handles_ping_and_sensor_telemetry() {
        let mcu = unix_pty::VirtualMcu::spawn().expect("pty spawn");
        let slave = mcu.slave_path.clone();

        // Give plenty of ticks so slow CI VMs never exit the master before the slave reads.
        let worker = thread::spawn(move || {
            let _ = mcu.run_loop("sensor", 80, Some(30));
        });

        let cap = send_and_capture(&slave, 115200, "PING", 2, 3.0).expect("pty send/read");
        assert!(
            cap.lines
                .iter()
                .any(|l| l == "PONG" || l.starts_with("$MCUDECK,")),
            "unexpected pty lines: {:?}",
            cap.lines
        );
        let _ = worker.join();
    }
}
