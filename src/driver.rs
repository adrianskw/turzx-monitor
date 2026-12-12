//! Output sinks: the Turzx 5" serial display (rev C protocol) and a PNG preview.
//!
//! Protocol reference: turing-smart-screen-python, library/lcd/lcd_comm_rev_c.py.
//! The 5" panel's native framebuffer is 800x480 landscape, row-major.

use std::ffi::CString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::img::Image;
use crate::log;

pub const WIDTH: i32 = 800;
pub const HEIGHT: i32 = 480;
const PACKET: usize = 250; // every message is padded to a multiple of this

const HELLO: &[u8] = &[
    0x01, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xC5, 0xD3,
];
const OPTIONS: &[u8] = &[
    0x7D, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00, 0x2D,
];
const SET_BRIGHTNESS: &[u8] = &[0x7B, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00];
const STOP_VIDEO: &[u8] = &[0x79, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01];
const STOP_MEDIA: &[u8] = &[0x96, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01];
const QUERY_STATUS: &[u8] = &[0xCF, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01];
const PRE_UPDATE_BITMAP: &[u8] = &[0x86, 0xEF, 0x69, 0x00, 0x00, 0x00, 0x01];
const START_DISPLAY_BITMAP: &[u8] = &[0x2C];
const DISPLAY_BITMAP_5INCH: &[u8] = &[0xC8, 0xEF, 0x69, 0x00, 0x17, 0x70];
const UPDATE_BITMAP: &[u8] = &[0xCC, 0xEF, 0x69, 0x00];

const AWAKE_SERIAL: &str = "20080411";
const AWAKE_IDS: [(u16, u16); 3] = [(0x1D6B, 0x0106), (0x1D6B, 0x0121), (0x0525, 0xA4A7)];
const SLEEP_SERIAL: &str = "CT21INCH";
const SLEEP_IDS: [(u16, u16); 1] = [(0x1A86, 0xCA21)];
/// How long a newly enumerated display gets before the first HELLO. Its serial gadget shows up
/// before the firmware's app has opened it, and for that moment the far end is a plain tty that
/// echoes what it is sent. A HELLO sent then wedged the screen until it was replugged
/// (2026-12-01, 1.5 s after the monitor's hub powered up; 2 s had worked before).
const SETTLE: Duration = Duration::from_secs(5);
/// The awake device last seen (port and USB bus/device number) and when it was first seen.
static AWAKE_SINCE: Mutex<Option<(String, Instant)>> = Mutex::new(None);

pub trait Display {
    fn show_full(&mut self, image: &Image) -> io::Result<()>;
    fn show_region(&mut self, image: &Image, x: i32, y: i32) -> io::Result<()>;
    fn set_brightness(&mut self, percent: i64) -> io::Result<()>;
    /// Set when the screen dropped a partial update: the caller must push a full frame.
    fn needs_full(&self) -> bool {
        false
    }
}

/// Insert a 0x00 after every 249 bytes, as the firmware expects, reusing `out`.
fn chunk_join_into(data: &[u8], out: &mut Vec<u8>) {
    out.clear();
    let needed = data.len() + data.len() / 249 + 1;
    out.reserve(needed);
    for (i, chunk) in data.chunks(249).enumerate() {
        if i > 0 {
            out.push(0);
        }
        out.extend_from_slice(chunk);
    }
}

fn pixels_into(image: &Image, bgra: bool, out: &mut Vec<u8>) {
    out.clear();
    if image.ch < 3 || image.w <= 0 || image.h <= 0 {
        return;
    }
    let needed = (image.w * image.h) as usize * if bgra { 4 } else { 3 };
    out.reserve(needed);
    for p in image.data.chunks_exact(image.ch) {
        out.extend_from_slice(&[p[2], p[1], p[0]]);
        if bgra {
            out.push(if image.ch == 4 { p[3] } else { 255 });
        }
    }
}

// ---- port discovery (what pyserial's comports() reads from sysfs) ----

struct Port {
    device: String,
    serial: Option<String>,
    ids: Option<(u16, u16)>,
    /// "bus-device": new on every enumeration, unlike the ttyACM number.
    usb_id: Option<String>,
}

fn read_trim(p: &Path) -> Option<String> {
    std::fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_string())
}

fn comports() -> Vec<Port> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir("/sys/class/tty") else {
        return out;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    for name in names {
        if !(name.starts_with("ttyACM") || name.starts_with("ttyUSB")) {
            continue;
        }
        let Ok(dev) = std::fs::canonicalize(format!("/sys/class/tty/{name}/device")) else {
            continue;
        };
        // the USB device is the nearest ancestor with an idVendor
        let mut usb: Option<PathBuf> = None;
        let mut p = dev.as_path();
        for _ in 0..4 {
            if p.join("idVendor").exists() {
                usb = Some(p.to_path_buf());
                break;
            }
            match p.parent() {
                Some(parent) => p = parent,
                None => break,
            }
        }
        let (serial, ids, usb_id) = match &usb {
            Some(u) => {
                let hex =
                    |f: &str| read_trim(&u.join(f)).and_then(|s| u16::from_str_radix(&s, 16).ok());
                let ids = match (hex("idVendor"), hex("idProduct")) {
                    (Some(v), Some(p)) => Some((v, p)),
                    _ => None,
                };
                let usb_id = match (read_trim(&u.join("busnum")), read_trim(&u.join("devnum"))) {
                    (Some(b), Some(d)) => Some(format!("{b}-{d}")),
                    _ => None,
                };
                (read_trim(&u.join("serial")), ids, usb_id)
            }
            None => (None, None, None),
        };
        out.push(Port {
            device: format!("/dev/{name}"),
            serial,
            ids,
            usb_id,
        });
    }
    out
}

fn find_awake() -> Option<Port> {
    comports().into_iter().find(|p| {
        p.serial.as_deref() == Some(AWAKE_SERIAL) || p.ids.is_some_and(|i| AWAKE_IDS.contains(&i))
    })
}

/// True if the awake display is enumerated, answering or not.
pub fn display_present() -> bool {
    find_awake().is_some()
}

fn find_port() -> Option<String> {
    find_awake().map(|p| p.device)
}

/// Wait until the awake device on `port` has been enumerated for `SETTLE`. A port that isn't
/// the auto-detected display (an explicit path) is opened straight away.
fn settle(port: &str) {
    let Some(awake) = find_awake().filter(|p| p.device == port) else {
        return;
    };
    let key = format!("{port} {}", awake.usb_id.unwrap_or_default());
    let since = {
        let mut seen = AWAKE_SINCE.lock().unwrap_or_else(|e| e.into_inner());
        match &*seen {
            Some((k, t)) if *k == key => *t,
            _ => {
                let now = Instant::now();
                *seen = Some((key, now));
                now
            }
        }
    };
    let left = SETTLE.saturating_sub(since.elapsed());
    if !left.is_zero() {
        log::info(&format!(
            "display on {port} just appeared; waiting {:.0} s",
            left.as_secs_f64()
        ));
        let deadline = Instant::now() + left;
        while crate::app::RUNNING.load(std::sync::atomic::Ordering::Relaxed) {
            let rem = deadline.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                break;
            }
            std::thread::sleep(rem.min(Duration::from_millis(100)));
        }
    }
}

/// The far end echoed our HELLO, so the firmware isn't listening yet: start the wait again.
fn unsettle() {
    if let Some((_, since)) = AWAKE_SINCE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        *since = Instant::now();
    }
}

fn find_sleep_port() -> Option<String> {
    comports()
        .into_iter()
        .find(|p| {
            p.serial.as_deref() == Some(SLEEP_SERIAL)
                || p.ids.is_some_and(|i| SLEEP_IDS.contains(&i))
        })
        .map(|p| p.device)
}

/// Opening a sleeping device's port makes it re-enumerate as the awake device.
fn wake(port: &str, retries: u32) -> Option<String> {
    for _ in 0..retries {
        if !crate::app::RUNNING.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        let _ = Serial::open(port);
        if let Some(awake) = find_port() {
            return Some(awake); // `settle` gives it time before the first HELLO
        }
        std::thread::sleep(Duration::from_secs(1));
    }
    None
}

// ---- a raw serial port: 115200 8N1, RTS/CTS, 1 s read timeout, 10 s write timeout ----

struct Serial {
    fd: libc::c_int,
}

impl Drop for Serial {
    fn drop(&mut self) {
        unsafe { libc::close(self.fd) };
    }
}

impl Serial {
    fn open(path: &str) -> io::Result<Serial> {
        let c = CString::new(path).map_err(io::Error::other)?;
        let fd = unsafe {
            libc::open(
                c.as_ptr(),
                libc::O_RDWR | libc::O_NOCTTY | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let s = Serial { fd };
        unsafe {
            let mut tio: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut tio) != 0 {
                return Err(io::Error::last_os_error());
            }
            libc::cfmakeraw(&mut tio);
            tio.c_cflag |= libc::CLOCAL | libc::CREAD | libc::CRTSCTS;
            tio.c_cflag &= !(libc::CSTOPB | libc::PARENB);
            tio.c_iflag &= !(libc::IXON | libc::IXOFF | libc::IXANY);
            tio.c_cc[libc::VMIN] = 0;
            tio.c_cc[libc::VTIME] = 0;
            libc::cfsetispeed(&mut tio, libc::B115200);
            libc::cfsetospeed(&mut tio, libc::B115200);
            if libc::tcsetattr(fd, libc::TCSANOW, &tio) != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(s)
    }

    fn wait(&self, events: libc::c_short, deadline: Instant) -> io::Result<bool> {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(false);
            }
            let mut pfd = libc::pollfd {
                fd: self.fd,
                events,
                revents: 0,
            };
            let r = unsafe {
                libc::poll(
                    &mut pfd,
                    1,
                    left.as_millis().max(1).min(i32::MAX as u128) as i32,
                )
            };
            if r < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            if r == 0 {
                return Ok(false);
            }
            if pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
                && pfd.revents & events == 0
            {
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "serial device disconnected",
                ));
            }
            return Ok(true);
        }
    }

    fn write_all(&self, mut data: &[u8]) -> io::Result<()> {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !data.is_empty() {
            if !self.wait(libc::POLLOUT, deadline)? {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "write timeout"));
            }
            let n = unsafe { libc::write(self.fd, data.as_ptr().cast(), data.len()) };
            if n < 0 {
                let e = io::Error::last_os_error();
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) {
                    if e.kind() == io::ErrorKind::WouldBlock {
                        let nap = deadline
                            .saturating_duration_since(Instant::now())
                            .min(Duration::from_millis(1));
                        if !nap.is_zero() {
                            std::thread::sleep(nap);
                        }
                    }
                    continue;
                }
                return Err(e);
            }
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "serial write returned 0 bytes",
                ));
            }
            data = &data[n as usize..];
        }
        Ok(())
    }

    /// Up to n bytes, waiting at most a second in all (pyserial read with timeout=1).
    fn read(&self, n: usize) -> io::Result<Vec<u8>> {
        let deadline = Instant::now() + Duration::from_secs(1);
        let mut out = Vec::with_capacity(n);
        let mut buf = vec![0u8; n];
        while out.len() < n {
            if !self.wait(libc::POLLIN, deadline)? {
                break;
            }
            let r = unsafe { libc::read(self.fd, buf.as_mut_ptr().cast(), n - out.len()) };
            if r < 0 {
                let e = io::Error::last_os_error();
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) {
                    if e.kind() == io::ErrorKind::WouldBlock {
                        let nap = deadline
                            .saturating_duration_since(Instant::now())
                            .min(Duration::from_millis(1));
                        if !nap.is_zero() {
                            std::thread::sleep(nap);
                        }
                    }
                    continue;
                }
                return Err(e);
            }
            if r == 0 {
                // readable but nothing to read: the device went away
                return Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "device reports readiness to read but returned no data",
                ));
            }
            out.extend_from_slice(&buf[..r as usize]);
        }
        Ok(out)
    }

    fn reset_input(&self) {
        unsafe { libc::tcflush(self.fd, libc::TCIFLUSH) };
    }
}

pub struct TurzxDisplay {
    serial: Serial,
    flip: bool,
    count: u32,
    rom: i64,
    needs_full: bool,
    // Reusable scratch buffers (bounded by one 800x480 frame) to avoid per-update heap churn.
    pixel_buf: Vec<u8>,
    body_buf: Vec<u8>,
    chunk_buf: Vec<u8>,
    msg_buf: Vec<u8>,
}

impl TurzxDisplay {
    pub fn open(port: &str, brightness: i64, flip: bool) -> io::Result<TurzxDisplay> {
        let mut port = port.to_string();
        if port == "auto" {
            let mut found = find_port();
            if found.is_none()
                && let Some(sleep_port) = find_sleep_port()
            {
                log::info(&format!("waking sleeping display on {sleep_port}"));
                found = wake(&sleep_port, 15);
            }
            port = found.ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "Turzx display not found (is it plugged in?)",
                )
            })?;
        }
        settle(&port);
        if !crate::app::RUNNING.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "shutting down"));
        }
        let serial = Serial::open(&port)?;
        log::info(&format!("opened {port}"));
        let mut d = TurzxDisplay {
            serial,
            flip,
            count: 0,
            rom: 87,
            needs_full: false,
            pixel_buf: Vec::new(),
            body_buf: Vec::new(),
            chunk_buf: Vec::new(),
            msg_buf: Vec::new(),
        };
        d.hello()?;
        d.send(STOP_VIDEO, &[], 0, None)?;
        d.send(STOP_MEDIA, &[], 0, Some(1024))?;
        d.set_brightness(brightness)?;
        // start mode default, no hardware flip (we rotate in software), sleep interval off
        d.send(OPTIONS, &[0, 0, 0, 0], 0, None)?;
        Ok(d)
    }

    fn send_buf(
        serial: &Serial,
        msg: &mut Vec<u8>,
        cmd: &[u8],
        payload: &[u8],
        pad: u8,
        read: Option<usize>,
    ) -> io::Result<Vec<u8>> {
        msg.clear();
        msg.extend_from_slice(cmd);
        msg.extend_from_slice(payload);
        if !msg.len().is_multiple_of(PACKET) {
            msg.resize(msg.len().div_ceil(PACKET) * PACKET, pad);
        }
        serial.write_all(msg)?;
        match read {
            Some(n) => serial.read(n),
            None => Ok(Vec::new()),
        }
    }

    fn send(
        &mut self,
        cmd: &[u8],
        payload: &[u8],
        pad: u8,
        read: Option<usize>,
    ) -> io::Result<Vec<u8>> {
        Self::send_buf(&self.serial, &mut self.msg_buf, cmd, payload, pad, read)
    }

    fn hello(&mut self) -> io::Result<()> {
        self.serial.reset_input();
        let mut ident = None;
        for _ in 0..10 {
            if !crate::app::RUNNING.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "shutting down"));
            }
            let raw = self.send(HELLO, &[], 0, Some(23))?;
            let text: String = String::from_utf8_lossy(&raw)
                .chars()
                .filter(|c| {
                    c.is_ascii() && (c.is_ascii_graphic() || " \t\n\r\x0b\x0c".contains(*c))
                })
                .collect();
            self.serial.reset_input();
            if text.starts_with("chs_") {
                ident = Some(text);
                break;
            }
            if raw.starts_with(&HELLO[..7]) {
                // Sending more now only queues bytes for the firmware to misread later.
                unsettle();
                return Err(io::Error::other("display echoed HELLO; it is still starting"));
            }
            log::warning(&format!("unexpected hello response {text:?}, retrying"));
            std::thread::sleep(Duration::from_secs(1));
        }
        let ident = ident.ok_or_else(|| io::Error::other("display did not answer HELLO"))?;
        self.rom = ident
            .split('.')
            .nth(2)
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(87);
        if !(80..=100).contains(&self.rom) {
            self.rom = 87;
        }
        log::info(&format!("display id {ident:?}, rom {}", self.rom));
        Ok(())
    }
}

impl Display for TurzxDisplay {
    fn set_brightness(&mut self, percent: i64) -> io::Result<()> {
        let percent = percent.clamp(0, 100);
        self.send(
            SET_BRIGHTNESS,
            &[(percent as f64 / 100.0 * 255.0) as u8],
            0,
            None,
        )?;
        Ok(())
    }

    fn show_full(&mut self, image: &Image) -> io::Result<()> {
        if image.w != WIDTH || image.h != HEIGHT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("full frame must be {WIDTH}x{HEIGHT}, got {}x{}", image.w, image.h),
            ));
        }
        let rotated;
        let image = if self.flip {
            rotated = image.rotate180();
            &rotated
        } else {
            image
        };
        pixels_into(image, true, &mut self.pixel_buf);
        self.send(PRE_UPDATE_BITMAP, &[], 0, None)?;
        self.send(START_DISPLAY_BITMAP, &[], 0x2C, None)?;
        self.send(
            DISPLAY_BITMAP_5INCH,
            &((480 * 480 / 64) as u16).to_be_bytes(),
            0,
            None,
        )?;
        chunk_join_into(&self.pixel_buf, &mut self.chunk_buf);
        Self::send_buf(
            &self.serial,
            &mut self.msg_buf,
            &[],
            &self.chunk_buf,
            0,
            Some(1024),
        )?;
        self.send(QUERY_STATUS, &[], 0, Some(1024))?;
        self.count = 0;
        self.needs_full = false;
        Ok(())
    }

    fn show_region(&mut self, image: &Image, x: i32, y: i32) -> io::Result<()> {
        let (w, h) = (image.w, image.h);
        if w <= 0 || h <= 0 || x < 0 || y < 0 || x + w > WIDTH || y + h > HEIGHT {
            return Ok(());
        }
        let rotated;
        let (image, x, y) = if self.flip {
            rotated = image.rotate180();
            (&rotated, WIDTH - x - w, HEIGHT - y - h)
        } else {
            (image, x, y)
        };
        let bgra = self.rom > 88;
        pixels_into(image, bgra, &mut self.pixel_buf);
        let stride = w as usize * if bgra { 4 } else { 3 };
        if self.pixel_buf.len() < h as usize * stride {
            return Ok(());
        }
        self.body_buf.clear();
        for row in 0..h {
            let at = ((y + row) * WIDTH + x) as u32;
            self.body_buf.extend_from_slice(&at.to_be_bytes()[1..]);
            self.body_buf.extend_from_slice(&(w as u16).to_be_bytes());
            self.body_buf
                .extend_from_slice(&self.pixel_buf[row as usize * stride..(row as usize + 1) * stride]);
        }
        self.body_buf.extend_from_slice(&[0xEF, 0x69]);
        let mut header = [0u8; 14];
        header[..4].copy_from_slice(UPDATE_BITMAP);
        header[4..7].copy_from_slice(&(self.body_buf.len() as u32).to_be_bytes()[1..]);
        header[10..14].copy_from_slice(&self.count.to_be_bytes());
        let payload = if self.body_buf.len() > 249 {
            chunk_join_into(&self.body_buf, &mut self.chunk_buf);
            &self.chunk_buf
        } else {
            &self.body_buf
        };
        Self::send_buf(&self.serial, &mut self.msg_buf, &[], &header, 0, None)?;
        Self::send_buf(&self.serial, &mut self.msg_buf, &[], payload, 0, None)?;
        let raw = self.send(QUERY_STATUS, &[], 0, Some(1024))?;
        let end = raw.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
        let status = String::from_utf8_lossy(&raw[..end]).to_string();
        log::debug(&format!(
            "region {w}x{h}@{x},{y} count={} status={status:?}",
            self.count
        ));
        self.count = self.count.wrapping_add(1);
        if !status.starts_with("needReSend:0") {
            log::warning(&format!(
                "screen dropped an update (status {status:?}); will resend full frame"
            ));
            self.needs_full = true;
        }
        Ok(())
    }

    fn needs_full(&self) -> bool {
        self.needs_full
    }
}

/// Renders to a PNG instead of hardware, for designing layouts.
pub struct PreviewDisplay {
    path: PathBuf,
    frame: Image,
}

impl PreviewDisplay {
    pub fn new(path: &str) -> PreviewDisplay {
        PreviewDisplay {
            path: PathBuf::from(path),
            frame: Image::rgb(WIDTH, HEIGHT, [0, 0, 0]),
        }
    }

    fn save(&self) -> io::Result<()> {
        let name = self
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("preview.png");
        let tmp = self
            .path
            .with_file_name(format!(".{name}.{}.tmp", std::process::id()));
        let res = self.frame.save_png(&tmp);
        if res.is_err() {
            let _ = std::fs::remove_file(&tmp);
            return res;
        }
        if let Err(e) = std::fs::rename(&tmp, &self.path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e);
        }
        Ok(())
    }
}

impl Display for PreviewDisplay {
    fn show_full(&mut self, image: &Image) -> io::Result<()> {
        self.frame = image.clone();
        self.save()
    }

    fn show_region(&mut self, image: &Image, x: i32, y: i32) -> io::Result<()> {
        self.frame.paste(image, x, y);
        self.save()
    }

    fn set_brightness(&mut self, _percent: i64) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::io::{Read, Write};
    use std::os::fd::FromRawFd;

    fn fake_display() -> (TurzxDisplay, File) {
        // Set CLOEXEC when opening both ends so parallel subprocess tests cannot
        // inherit the peer and hold the disconnect test open.
        let flags = libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC;
        let master = unsafe { libc::posix_openpt(flags) };
        assert!(master >= 0);
        assert_eq!(unsafe { libc::grantpt(master) }, 0);
        assert_eq!(unsafe { libc::unlockpt(master) }, 0);
        let slave = unsafe { libc::ioctl(master, libc::TIOCGPTPEER, flags) };
        assert!(slave >= 0);
        unsafe {
            let mut settings: libc::termios = std::mem::zeroed();
            assert_eq!(libc::tcgetattr(slave, &mut settings), 0);
            libc::cfmakeraw(&mut settings);
            assert_eq!(libc::tcsetattr(slave, libc::TCSANOW, &settings), 0);
        }
        (
            TurzxDisplay {
                serial: Serial { fd: slave },
                flip: false,
                count: 0,
                rom: 88,
                needs_full: false,
                pixel_buf: Vec::new(),
                body_buf: Vec::new(),
                chunk_buf: Vec::new(),
                msg_buf: Vec::new(),
            },
            unsafe { File::from_raw_fd(master) },
        )
    }

    #[test]
    fn disconnected_read_reports_error_without_waiting_for_timeout() {
        let (display, peer) = fake_display();
        drop(peer);
        assert_eq!(
            display.serial.read(23).unwrap_err().kind(),
            io::ErrorKind::BrokenPipe
        );
    }

    #[test]
    fn dropped_partial_update_requests_full_frame() {
        let (mut display, mut peer) = fake_display();
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let responder = std::thread::spawn(move || {
            let mut packet = [0u8; PACKET];
            for _ in 0..3 {
                peer.read_exact(&mut packet).unwrap();
            }
            let mut response = [0u8; 1024];
            response[..24].copy_from_slice(b"needReSend:1|renderCnt:0");
            peer.write_all(&response).unwrap();
            wait.recv().unwrap();
        });
        let result = display.show_region(&Image::rgb(2, 1, [20, 30, 40]), 0, 0);
        done.send(()).unwrap();
        responder.join().unwrap();
        result.unwrap();
        assert!(display.needs_full());
    }

    #[test]
    fn accepted_partial_update_does_not_request_full_frame() {
        let (mut display, mut peer) = fake_display();
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let responder = std::thread::spawn(move || {
            let mut packet = [0u8; PACKET];
            for _ in 0..3 {
                peer.read_exact(&mut packet).unwrap();
            }
            let mut response = [0u8; 1024];
            response[..24].copy_from_slice(b"needReSend:0|renderCnt:1");
            peer.write_all(&response).unwrap();
            wait.recv().unwrap();
        });
        let result = display.show_region(&Image::rgb(2, 1, [20, 30, 40]), 0, 0);
        done.send(()).unwrap();
        responder.join().unwrap();
        result.unwrap();
        assert!(!display.needs_full());
    }

    #[test]
    fn successful_full_frame_clears_resend_request() {
        let (mut display, mut peer) = fake_display();
        display.needs_full = true;
        let image = Image::rgb(WIDTH, HEIGHT, [20, 30, 40]);
        let bytes = (WIDTH * HEIGHT * 4) as usize;
        let joined = bytes + (bytes - 1) / 249;
        let payload_len = joined.div_ceil(PACKET) * PACKET;
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let responder = std::thread::spawn(move || {
            let mut data = vec![0u8; 3 * PACKET + payload_len];
            peer.read_exact(&mut data).unwrap();
            peer.write_all(&[0; 1024]).unwrap();
            let mut status = [0u8; PACKET];
            peer.read_exact(&mut status).unwrap();
            peer.write_all(&[0; 1024]).unwrap();
            wait.recv().unwrap();
        });
        let result = display.show_full(&image);
        done.send(()).unwrap();
        responder.join().unwrap();
        result.unwrap();
        assert!(!display.needs_full());
        assert_eq!(display.count, 0);
    }

    #[test]
    fn partial_update_inserts_zero_delimiter_at_every_250th_byte_boundary() {
        // Test widths/heights whose raw pre-trailer body lengths land on 248, 249, 250, 496, 498.
        // Per row: 5 bytes header + 3 * w bytes BGR -> body_len = h * (5 + 3*w).
        for (w, h, raw_body_len) in [
            (81, 1, 248), // 5 + 243 = 248 -> +2 trailer = 250 (> 249, needs delimiter)
            (26, 3, 249), // 3*(5+78) = 249 -> +2 = 251
            (40, 2, 250), // 2*(5+120) = 250 -> +2 = 252
            (81, 2, 496), // 2*(5+243) = 496 -> +2 = 498
            (81, 3, 744),
        ] {
            let (mut display, mut peer) = fake_display();
            let image = Image::rgb(w, h, [10, 20, 30]);
            let total_body = (raw_body_len + 2) as usize;
            let expected_joined = total_body + (total_body - 1) / 249;
            let expected_packets = expected_joined.div_ceil(PACKET);
            let (done, wait) = std::sync::mpsc::channel::<()>();
            let (tx, rx) = std::sync::mpsc::channel();
            let responder = std::thread::spawn(move || {
                let mut hdr = [0u8; PACKET];
                peer.read_exact(&mut hdr).unwrap();
                let mut payload = vec![0u8; expected_packets * PACKET];
                peer.read_exact(&mut payload).unwrap();
                let mut status = [0u8; PACKET];
                peer.read_exact(&mut status).unwrap();
                let mut ok = [0u8; 1024];
                ok[..24].copy_from_slice(b"needReSend:0|renderCnt:1");
                peer.write_all(&ok).unwrap();
                let _ = tx.send((hdr, payload));
                let _ = wait.recv();
            });
            let result = display.show_region(&image, 0, 0);
            let (hdr, payload) = rx.recv().unwrap();
            let _ = done.send(());
            responder.join().unwrap();
            result.unwrap();
            let len = ((hdr[4] as usize) << 16) | ((hdr[5] as usize) << 8) | (hdr[6] as usize);
            assert_eq!(len, total_body);
            for p_idx in 0..expected_packets - 1 {
                assert_eq!(
                    payload[p_idx * PACKET + 249],
                    0,
                    "missing 0x00 delimiter at packet {p_idx} for raw_body_len={raw_body_len}"
                );
            }
        }
    }

    #[test]
    fn hello_parses_rom_version_and_aborts_immediately_on_echo() {
        let (mut display, mut peer) = fake_display();
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let echo_responder = std::thread::spawn(move || {
            let mut pkt = [0u8; PACKET];
            peer.read_exact(&mut pkt).unwrap();
            let mut rsp = [0u8; 23];
            rsp[..12].copy_from_slice(HELLO);
            peer.write_all(&rsp).unwrap();
            let _ = wait.recv();
        });
        assert!(display.hello().is_err());
        let _ = done.send(());
        echo_responder.join().unwrap();
        *AWAKE_SINCE.lock().unwrap_or_else(|e| e.into_inner()) = None;

        let (mut display, mut peer) = fake_display();
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let ok_responder = std::thread::spawn(move || {
            let mut pkt = [0u8; PACKET];
            peer.read_exact(&mut pkt).unwrap();
            let mut rsp = [0u8; 23];
            let id = b"chs_5inch.dev1_rom1.89\0";
            rsp[..id.len()].copy_from_slice(id);
            peer.write_all(&rsp).unwrap();
            let _ = wait.recv();
        });
        display.hello().unwrap();
        let _ = done.send(());
        ok_responder.join().unwrap();
        assert_eq!(display.rom, 89);
    }

    #[test]
    fn flipped_partial_update_rotates_pixels_and_mirrors_coordinates() {
        let (mut display, mut peer) = fake_display();
        display.flip = true;
        let mut im = Image::rgb(2, 2, [0, 0, 0]);
        im.fill_rect(&[10, 20, 30], 0, 0, 1, 1);
        im.fill_rect(&[40, 50, 60], 1, 1, 2, 2);
        let (done, wait) = std::sync::mpsc::channel::<()>();
        let (tx, rx) = std::sync::mpsc::channel();
        let responder = std::thread::spawn(move || {
            let mut hdr = [0u8; PACKET];
            let mut body = [0u8; PACKET];
            let mut status = [0u8; PACKET];
            peer.read_exact(&mut hdr).unwrap();
            peer.read_exact(&mut body).unwrap();
            peer.read_exact(&mut status).unwrap();
            let mut ok = [0u8; 1024];
            ok[..24].copy_from_slice(b"needReSend:0|renderCnt:1");
            peer.write_all(&ok).unwrap();
            let _ = tx.send(body);
            let _ = wait.recv();
        });
        display.show_region(&im, 10, 20).unwrap();
        let body = rx.recv().unwrap();
        let _ = done.send(());
        responder.join().unwrap();
        let expected_at = ((HEIGHT - 20 - 2) * WIDTH + (WIDTH - 10 - 2)) as u32;
        assert_eq!(&body[..3], &expected_at.to_be_bytes()[1..]);
        // Top-left pixel after rotate180 comes from original (1,1)=[40,50,60], in BGR order:
        assert_eq!(&body[5..8], &[60, 50, 40]);
    }

    #[test]
    fn preview_display_composes_full_and_regional_updates_to_png() {
        let dir = std::env::temp_dir().join(format!("turzx_preview_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("preview.png");
        let mut pd = PreviewDisplay::new(out.to_str().unwrap());
        pd.set_brightness(50).unwrap();
        pd.show_full(&Image::rgb(WIDTH, HEIGHT, [1, 2, 3])).unwrap();
        pd.show_region(&Image::rgb(4, 3, [200, 100, 50]), 10, 20).unwrap();
        let raw = std::fs::read(&out).unwrap();
        let decoded = Image::from_png_bytes(&raw).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!((decoded.w, decoded.h), (WIDTH, HEIGHT));
        assert_eq!(&decoded.data[decoded.idx(10, 20)..decoded.idx(10, 20) + 3], &[200, 100, 50]);
        assert_eq!(&decoded.data[0..3], &[1, 2, 3]);
    }
}
