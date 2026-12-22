//! Keeps the USB connection to the device: finds it, shakes hands, and then moves lines both ways.
//! One thread owns the port. Other threads queue lines in `AppState::outgoing`.

use crate::proxy;
use crate::state::{AppState, DeviceScreen, FirmwareKind, FirmwareSeen};
use crate::visualizer;
use serialport::{SerialPort, SerialPortType};
use std::io::ErrorKind;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

const ESPRESSIF_USB_VID: u16 = 0x303A;
const PROTOCOL_VERSION: &str = "3";

const BAUD_RATE: u32 = 115_200; // ignored by the ESP32-C3's native USB, required by the API
const IO_TIMEOUT: Duration = Duration::from_millis(5);
const WRITE_STALL_LIMIT: Duration = Duration::from_secs(3);
const WRITE_CHUNK_BYTES: usize = 512;
const MAX_LINE_BYTES: usize = 65_536;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(6); // the device may be booting
const PING_INTERVAL: Duration = Duration::from_millis(500);
const SCAN_INTERVAL: Duration = Duration::from_secs(1);
const STATS_INTERVAL: Duration = Duration::from_secs(1);
const TIME_INTERVAL: Duration = Duration::from_secs(600);

#[derive(Clone, Default, PartialEq)]
pub enum LinkStatus {
    #[default]
    Disconnected,
    Connecting(String),
    Connected(String),
}

enum Handshake {
    Ok(String),
    OldFirmware,
    NoAnswer,
}

pub fn run(state: &AppState) {
    loop {
        if *state.flashing.lock().unwrap() {
            set_status(state, LinkStatus::Disconnected, "🛠️ Installing firmware...");
            thread::sleep(Duration::from_millis(200));
            continue;
        }
        if *state.manual_disconnect.lock().unwrap() {
            set_status(state, LinkStatus::Disconnected, "⏸️ Disconnected");
            thread::sleep(SCAN_INTERVAL);
            continue;
        }

        let requested = std::mem::take(&mut *state.requested_port.lock().unwrap());
        let candidates = if requested.is_empty() { find_devices() } else { vec![requested] };
        if candidates.is_empty() {
            *state.firmware.lock().unwrap() = FirmwareSeen::default(); // unplugged
            set_status(state, LinkStatus::Disconnected, "🔍 Waiting for Tinytosh on USB...");
        }

        for port_name in candidates {
            if interrupted(state) { break; }
            connect(state, &port_name);
            *state.port_open.lock().unwrap() = false; // the port closes when connect returns
        }
        thread::sleep(SCAN_INTERVAL);
    }
}

/// Only Espressif devices are tried automatically. Opening a port can reset other boards, so those
/// are used only when picked by hand.
fn find_devices() -> Vec<String> {
    serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .filter(|p| matches!(&p.port_type, SerialPortType::UsbPort(info) if info.vid == ESPRESSIF_USB_VID))
        .map(|p| p.port_name)
        .collect()
}

fn interrupted(state: &AppState) -> bool {
    *state.manual_disconnect.lock().unwrap() || *state.flashing.lock().unwrap() || !state.requested_port.lock().unwrap().is_empty()
}

/// Whether the USB thread has the port open; the firmware installer waits for it to let go.
pub fn holds_port(state: &AppState) -> bool {
    *state.port_open.lock().unwrap()
}

fn seen(state: &AppState, port_name: &str, kind: FirmwareKind) {
    *state.firmware.lock().unwrap() = FirmwareSeen { port: port_name.to_string(), kind };
}

fn set_status(state: &AppState, link: LinkStatus, text: &str) {
    *state.link.lock().unwrap() = link;
    *state.status_msg.lock().unwrap() = text.to_string();
}

fn connect(state: &AppState, port_name: &str) {
    // Keep a "firmware needs updating" style message visible while retrying in the background
    let retrying = state.status_msg.lock().unwrap().starts_with('❌');
    if !retrying {
        set_status(state, LinkStatus::Connecting(port_name.to_string()), &format!("⚪ Connecting to USB ({})...", port_name));
    }

    let mut port = match serialport::new(port_name, BAUD_RATE).timeout(IO_TIMEOUT).open() {
        Ok(port) => port,
        Err(error) => {
            let text = match error.kind() {
                serialport::ErrorKind::NoDevice => format!("❌ {} is busy or unplugged. Close Arduino Serial Monitor.", port_name),
                _ => format!("❌ Can't open {}: {}", port_name, error),
            };
            set_status(state, LinkStatus::Disconnected, &text);
            return;
        }
    };

    *state.port_open.lock().unwrap() = true;

    let mut reader = LineReader::default();
    let answer = match handshake(state, port.as_mut(), &mut reader) {
        // An empty board doesn't even take what is sent to it
        Err(error) if error.kind() == ErrorKind::TimedOut => Ok(Handshake::NoAnswer),
        answer => answer,
    };
    match answer {
        Ok(Handshake::Ok(version)) => seen(state, port_name, FirmwareKind::Tinytosh(version)),
        Ok(Handshake::OldFirmware) => {
            seen(state, port_name, FirmwareKind::Other);
            return set_status(state, LinkStatus::Disconnected, "❌ This Tinytosh has different firmware. Install the Tinytosh USB firmware.");
        }
        Ok(Handshake::NoAnswer) => {
            if !interrupted(state) {
                seen(state, port_name, FirmwareKind::Other);
                set_status(state, LinkStatus::Disconnected, &format!("❌ No answer from Tinytosh on {}. Install the Tinytosh USB firmware.", port_name));
            }
            return;
        }
        Err(_) => return set_status(state, LinkStatus::Disconnected, "🔍 Waiting for Tinytosh on USB..."),
    }

    let (sender, receiver) = channel::<String>();
    *state.outgoing.lock().unwrap() = Some(sender.clone());
    set_status(state, LinkStatus::Connected(port_name.to_string()), "🔌 Connected via USB");

    let _ = serve(state, port.as_mut(), &mut reader, &sender, &receiver);

    *state.outgoing.lock().unwrap() = None;
    *state.visualizer.lock().unwrap() = None;
    {
        let mut screen = state.screen.lock().unwrap();
        *screen = DeviceScreen { revision: screen.revision, ..Default::default() };
        screen.set_frame(None);
    }
    set_status(state, LinkStatus::Disconnected, "⏳ USB connection lost, reconnecting...");
}

fn handshake(state: &AppState, port: &mut dyn SerialPort, reader: &mut LineReader) -> std::io::Result<Handshake> {
    let started = Instant::now();
    let mut last_ping: Option<Instant> = None;
    let mut old_firmware = false;

    while started.elapsed() < HANDSHAKE_TIMEOUT {
        if interrupted(state) { return Ok(Handshake::NoAnswer); }
        if last_ping.map_or(true, |t| t.elapsed() >= PING_INTERVAL) {
            // GET_UPDATE is what the original Wi-Fi firmware understands, it tells the two apart.
            // The leading newline ends whatever half line an earlier session left behind.
            let ping: &[u8] = if last_ping.is_none() { b"\nPING\nGET_UPDATE\n" } else { b"PING\n" };
            write_all(port, ping)?;
            last_ping = Some(Instant::now());
        }
        for line in reader.read(port)? {
            if let Some(answer) = line.strip_prefix("PONG:") {
                // <protocol>:<device id>:<firmware version>, the version came with 3.3.0
                let mut fields = answer.split(':');
                let protocol = fields.next().unwrap_or("");
                let firmware = fields.nth(1).unwrap_or("").to_string();
                return Ok(if protocol == PROTOCOL_VERSION { Handshake::Ok(firmware) } else { Handshake::OldFirmware });
            }
            if line.starts_with("SYS_UPDATE:") { old_firmware = true; }
            state.push_log(line);
        }
    }
    Ok(if old_firmware { Handshake::OldFirmware } else { Handshake::NoAnswer })
}

fn serve(state: &AppState, port: &mut dyn SerialPort, reader: &mut LineReader, sender: &Sender<String>, receiver: &Receiver<String>) -> std::io::Result<()> {
    let agent = ureq::agent();
    let mut last_stats: Option<Instant> = None;
    let mut last_time = Instant::now();
    write_all(port, time_line().as_bytes())?;

    // Sent once in any case, the device answers with the screen it is on
    let mut mirror = *state.mirror.lock().unwrap();
    write_all(port, mirror_line(mirror).as_bytes())?;

    loop {
        if interrupted(state) { return Ok(()); }

        while let Ok(line) = receiver.try_recv() {
            write_all(port, line.as_bytes())?;
        }
        if last_time.elapsed() >= TIME_INTERVAL {
            write_all(port, time_line().as_bytes())?;
            last_time = Instant::now();
        }
        let wanted = *state.mirror.lock().unwrap();
        if wanted != mirror {
            mirror = wanted;
            write_all(port, mirror_line(mirror).as_bytes())?;
        }
        // The stats double as the heartbeat that tells the device the PC is there
        if last_stats.map_or(true, |t| t.elapsed() >= STATS_INTERVAL) {
            let stats = state.stats.lock().unwrap().clone();
            write_all(port, format!("{}\n", stats).as_bytes())?;
            last_stats = Some(Instant::now());
        }

        for line in reader.read(port)? {
            if let Some(json) = line.strip_prefix("HTTP_REQ:") {
                let (agent, sender, json) = (agent.clone(), sender.clone(), json.to_string());
                thread::spawn(move || {
                    if let Some(answer) = proxy::handle(&agent, &json) { let _ = sender.send(answer); }
                });
            } else if let Some(picture) = line.strip_prefix("FRAME:") {
                state.screen.lock().unwrap().set_frame(Some(picture.to_string()));
            } else if let Some((id, picture)) = line.strip_prefix("PREVIEW:").and_then(|l| l.split_once(':')) {
                if let Ok(id) = id.parse() { state.screen.lock().unwrap().previews.insert(id, picture.to_string()); }
            } else if let Some(id) = line.strip_prefix("SCREEN:") {
                state.screen.lock().unwrap().id = id.parse().ok();
            } else if let Some(request) = line.strip_prefix("VIZ_ON:") {
                *state.visualizer.lock().unwrap() = visualizer::Request::parse(request);
            } else if line == "VIZ_OFF" {
                *state.visualizer.lock().unwrap() = None;
            } else if line == "TIME_REQ" {
                write_all(port, time_line().as_bytes())?;
            } else if let Some(json) = line.strip_prefix("SYS_UPDATE:") {
                state.config.put(json.to_string());
            } else if line == "SAVE_OK" || line == "SAVE_ERR" {
                state.save_result.put(line);
            } else if !line.starts_with("PONG:") {
                state.push_log(line);
            }
        }
    }
}

fn mirror_line(enabled: bool) -> String {
    format!("MIRROR:{}\n", enabled as u8)
}

fn time_line() -> String {
    let now = chrono::Local::now();
    format!("TIME:{}:{}\n", now.timestamp(), now.offset().local_minus_utc() / 60)
}

fn write_all(port: &mut dyn SerialPort, mut data: &[u8]) -> std::io::Result<()> {
    let mut last_progress = Instant::now();
    while !data.is_empty() {
        match port.write(&data[..data.len().min(WRITE_CHUNK_BYTES)]) {
            Ok(written) if written > 0 => {
                data = &data[written..];
                last_progress = Instant::now();
            }
            Ok(_) => {}
            Err(error) if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(error) => return Err(error),
        }
        if last_progress.elapsed() > WRITE_STALL_LIMIT { return Err(ErrorKind::TimedOut.into()); }
    }
    Ok(())
}

#[derive(Default)]
struct LineReader {
    pending: Vec<u8>,
}

impl LineReader {
    /// Returns the complete lines received so far, waiting for at most one port timeout.
    fn read(&mut self, port: &mut dyn SerialPort) -> std::io::Result<Vec<String>> {
        let mut buffer = [0u8; 4096];
        match port.read(&mut buffer) {
            Ok(count) => Ok(self.push(&buffer[..count])),
            Err(error) if matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::Interrupted) => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    fn push(&mut self, data: &[u8]) -> Vec<String> {
        // Split on bytes, decode afterwards: a UTF-8 character may span two reads
        self.pending.extend_from_slice(data);
        let mut lines = Vec::new();
        while let Some(end) = self.pending.iter().position(|b| *b == b'\n') {
            let raw: Vec<u8> = self.pending.drain(..=end).collect();
            let line = String::from_utf8_lossy(&raw).trim().to_string();
            if !line.is_empty() { lines.push(line); }
        }
        if self.pending.len() > MAX_LINE_BYTES { self.pending.clear(); }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_survive_split_reads_and_split_characters() {
        let mut reader = LineReader::default();
        let data = "SYS_UPDATE:{\"city\":\"São Paulo\"}\r\nTIME_REQ\npart".as_bytes();
        let mut lines = Vec::new();
        for byte in data { lines.extend(reader.push(&[*byte])); }
        assert_eq!(lines, ["SYS_UPDATE:{\"city\":\"São Paulo\"}", "TIME_REQ"]);
        assert_eq!(reader.push(b"ial\n"), ["partial"]);
    }
}
