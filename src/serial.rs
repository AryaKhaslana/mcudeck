use serde::Serialize;
use std::ffi::CStr;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct SerialCapture {
    pub port: String,
    pub baud: u32,
    pub lines: Vec<String>,
    pub timed_out: bool,
}

fn baud_to_speed(baud: u32) -> Result<libc::speed_t, String> {
    match baud {
        9600 => Ok(libc::B9600),
        19200 => Ok(libc::B19200),
        38400 => Ok(libc::B38400),
        57600 => Ok(libc::B57600),
        115200 => Ok(libc::B115200),
        230400 => Ok(libc::B230400),
        460800 => Ok(libc::B460800),
        921600 => Ok(libc::B921600),
        other => Err(format!(
            "Unsupported baud rate {other}. Supported: 9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600"
        )),
    }
}

fn configure_raw_serial(fd: libc::c_int, baud: u32) -> Result<(), String> {
    let speed = baud_to_speed(baud)?;
    let mut tio: libc::termios = unsafe { std::mem::zeroed() };
    if unsafe { libc::tcgetattr(fd, &mut tio) } != 0 {
        // Not a TTY (e.g. pipe or test file); skip termios silently.
        return Ok(());
    }
    unsafe {
        libc::cfmakeraw(&mut tio);
        libc::cfsetispeed(&mut tio, speed);
        libc::cfsetospeed(&mut tio, speed);
        tio.c_cflag |= libc::CLOCAL | libc::CREAD;
        tio.c_cc[libc::VMIN] = 0;
        tio.c_cc[libc::VTIME] = 1;
        if libc::tcsetattr(fd, libc::TCSANOW, &tio) != 0 {
            return Err("Failed to apply serial termios settings".to_string());
        }
    }
    Ok(())
}

fn poll_read_lines(
    fd: libc::c_int,
    max_lines: usize,
    timeout: Duration,
) -> Result<(Vec<String>, bool), String> {
    let deadline = Instant::now() + timeout;
    let mut lines = Vec::new();
    let mut buf = Vec::new();
    let mut chunk = [0u8; 512];

    while lines.len() < max_lines {
        let now = Instant::now();
        if now >= deadline {
            if !buf.is_empty() {
                let tail = String::from_utf8_lossy(&buf).trim_end_matches('\r').to_string();
                if !tail.is_empty() {
                    lines.push(tail);
                }
            }
            return Ok((lines, true));
        }

        let rem_ms = (deadline - now).as_millis().min(200) as libc::c_int;
        let mut pfd = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let rc = unsafe { libc::poll(&mut pfd, 1, rem_ms) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(format!("poll failed: {err}"));
        }
        if rc == 0 {
            continue;
        }
        if (pfd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL)) != 0
            && (pfd.revents & libc::POLLIN) == 0
        {
            break;
        }
        if (pfd.revents & libc::POLLIN) != 0 {
            let n = unsafe {
                libc::read(
                    fd,
                    chunk.as_mut_ptr().cast::<libc::c_void>(),
                    chunk.len(),
                )
            };
            if n < 0 {
                let err = std::io::Error::last_os_error();
                if err.kind() == std::io::ErrorKind::WouldBlock
                    || err.kind() == std::io::ErrorKind::Interrupted
                {
                    continue;
                }
                return Err(format!("serial read failed: {err}"));
            }
            if n == 0 {
                break;
            }
            for &b in &chunk[..n as usize] {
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
    }

    Ok((lines, false))
}

pub fn read_serial_lines(
    port: &str,
    baud: u32,
    max_lines: usize,
    timeout_secs: f64,
) -> Result<SerialCapture, String> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(port)
        .map_err(|e| format!("Cannot open {port}: {e}"))?;

    let fd = file.as_raw_fd();
    configure_raw_serial(fd, baud)?;

    let timeout = Duration::from_secs_f64(timeout_secs.clamp(0.1, 60.0));
    let (lines, timed_out) = poll_read_lines(fd, max_lines.max(1), timeout)?;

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
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(port)
        .map_err(|e| format!("Cannot open {port}: {e}"))?;

    let fd = file.as_raw_fd();
    configure_raw_serial(fd, baud)?;

    let mut out = payload.as_bytes().to_vec();
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    file.write_all(&out)
        .and_then(|_| file.flush())
        .map_err(|e| format!("Failed writing to {port}: {e}"))?;

    if wait_lines == 0 {
        return Ok(SerialCapture {
            port: port.to_string(),
            baud,
            lines: Vec::new(),
            timed_out: false,
        });
    }

    let timeout = Duration::from_secs_f64(timeout_secs.clamp(0.1, 60.0));
    let (lines, timed_out) = poll_read_lines(fd, wait_lines, timeout)?;
    Ok(SerialCapture {
        port: port.to_string(),
        baud,
        lines,
        timed_out,
    })
}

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
        // Wrap immediately so any early error closes the FD cleanly.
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

        configure_raw_serial(master.as_raw_fd(), 115200)?;

        Ok(Self { master, slave_path })
    }

    pub fn run_loop(&self, scenario: &str, interval_ms: u64, max_ticks: Option<u64>) -> Result<(), String> {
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
                            let cmd = String::from_utf8_lossy(&cmd_buf)
                                .trim()
                                .to_string();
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
                    let speed = 0.75 + ((tick % 7) as f64) * 0.04;
                    payout_m += speed * (interval.as_secs_f64());
                    let tension = 385.0 + ((tick % 11) as f64) * 4.2;
                    let line = format!(
                        "$MCUDECK,ENC={payout_m:.2}m,SPD={speed:.2}m/s,TENS={tension:.1}kgf,TICK={tick}\n"
                    );
                    write_fd_str(fd, &line);
                }
                next_emit = Instant::now() + interval;
            }
        }
    }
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

fn write_fd_str(fd: libc::c_int, text: &str) {
    let bytes = text.as_bytes();
    let _ = unsafe {
        libc::write(
            fd,
            bytes.as_ptr().cast::<libc::c_void>(),
            bytes.len(),
        )
    };
}

// Keep Read imported for potential streaming helpers without dead warnings.
#[allow(dead_code)]
fn _assert_read_trait<T: Read>() {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn virtual_pty_handles_ping_and_sensor_telemetry() {
        let mcu = VirtualMcu::spawn().expect("pty spawn");
        let slave = mcu.slave_path.clone();

        let worker = thread::spawn(move || {
            let _ = mcu.run_loop("sensor", 80, Some(6));
        });

        let cap = send_and_capture(&slave, 115200, "PING", 2, 2.0).expect("send/read");
        assert!(
            cap.lines.iter().any(|l| l == "PONG" || l.starts_with("$MCUDECK,")),
            "unexpected lines: {:?}",
            cap.lines
        );
        let _ = worker.join();
    }
}
