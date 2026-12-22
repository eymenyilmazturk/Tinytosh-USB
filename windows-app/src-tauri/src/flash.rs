//! Writes the Tinytosh firmware that ships inside the app to the ESP32-C3, so nobody needs other tools.
//!
//! `firmware/tinytosh-firmware.bin` is the start of the flash image as the Arduino IDE builds it:
//! bootloader at 0x0, partition table at 0x8000, boot data at 0xE000 and the program at 0x10000.
//! The settings live in between (0x9000 to 0xE000) and are not written, so they survive updates,
//! unless the user asks to erase the whole chip first.

use crate::state::AppState;
use espflash::connection::{Connection, ResetAfterOperation, ResetBeforeOperation};
use espflash::flasher::Flasher;
use espflash::image_format::Segment;
use espflash::target::{Chip, ProgressCallbacks};
use serde::Serialize;
use serialport::{FlowControl, SerialPortType};
use std::thread;
use std::time::{Duration, Instant};
use tauri::Manager;

pub const FIRMWARE_VERSION: &str = env!("CARGO_PKG_VERSION");
const IMAGE: &[u8] = include_bytes!("../firmware/tinytosh-firmware.bin");

const SETTINGS_START: usize = 0x9000;
const SETTINGS_END: usize = 0xE000;
const PORT_RELEASE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Default, Serialize)]
pub struct Progress {
    /// idle, running, done or failed
    pub state: &'static str,
    pub percent: u8,
    pub message: String,
}

/// Starts writing the firmware in the background; `state.flash` reports how it goes.
pub fn start(app: tauri::AppHandle, port_name: String, erase: bool) -> Result<(), String> {
    {
        let state = app.state::<AppState>();
        let mut progress = state.flash.lock().unwrap();
        if progress.state == "running" { return Err("Already installing".into()); }
        *progress = Progress { state: "running", percent: 0, message: "Getting Tinytosh ready...".into() };
    }
    thread::spawn(move || {
        let state = app.state::<AppState>();
        let result = run(&state, &port_name, erase);
        // What was on the board before says nothing anymore, the next handshake finds out
        *state.firmware.lock().unwrap() = Default::default();
        // Connect afterwards even if the user had disconnected before
        if result.is_ok() { *state.manual_disconnect.lock().unwrap() = false; }
        *state.flashing.lock().unwrap() = false;
        let mut progress = state.flash.lock().unwrap();
        *progress = match result {
            Ok(()) => Progress { state: "done", percent: 100, message: "Firmware installed. Tinytosh is restarting.".into() },
            Err(error) => Progress { state: "failed", percent: progress.percent, message: error },
        };
    });
    Ok(())
}

fn run(state: &AppState, port_name: &str, erase: bool) -> Result<(), String> {
    // The USB thread lets go of the port when it sees this
    *state.flashing.lock().unwrap() = true;
    let started = Instant::now();
    while crate::usb::holds_port(state) {
        if started.elapsed() > PORT_RELEASE_TIMEOUT { return Err("The USB port is still busy. Try again.".into()); }
        thread::sleep(Duration::from_millis(50));
    }

    let info = serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
        .find(|p| p.port_name == port_name)
        .and_then(|p| match p.port_type { SerialPortType::UsbPort(info) => Some(info), _ => None })
        .ok_or_else(|| format!("{} is not there anymore. Plug Tinytosh in and try again.", port_name))?;

    // Windows can take a moment to free the port after the USB thread closed it
    let serial = loop {
        match serialport::new(port_name, 115_200).flow_control(FlowControl::None).open_native() {
            Ok(serial) => break serial,
            Err(_) if started.elapsed() < PORT_RELEASE_TIMEOUT => thread::sleep(Duration::from_millis(200)),
            Err(e) => return Err(format!("Can't open {}: {}. Close other programs that use it.", port_name, e)),
        }
    };

    set_message(state, "Connecting to the ESP32-C3...");
    let connection = Connection::new(serial, info, ResetAfterOperation::HardReset, ResetBeforeOperation::DefaultReset, 115_200);
    let mut flasher = Flasher::connect(connection, true, true, true, Some(Chip::Esp32c3), None)
        .map_err(|e| format!("Tinytosh did not answer: {}. Hold BOOT while plugging it in, then try again.", e))?;

    if erase {
        set_message(state, "Erasing Tinytosh...");
        flasher.erase_flash().map_err(|e| format!("Erasing failed: {}", e))?;
    }

    let segments = [
        Segment::new(0, &IMAGE[..SETTINGS_START]),
        Segment::new(SETTINGS_END as u32, &IMAGE[SETTINGS_END..]),
    ];
    let mut progress = Reporter::new(state, segments.iter().map(|s| s.data.len()).collect());
    flasher.write_bins_to_flash(&segments, &mut progress).map_err(|e| format!("Writing failed: {}", e))?;

    set_message(state, "Restarting Tinytosh...");
    flasher.connection().reset_after(true, Chip::Esp32c3).map_err(|e| format!("Installed, but the restart failed: {}. Unplug Tinytosh and plug it back in.", e))?;
    Ok(())
}

fn set_message(state: &AppState, message: &str) {
    state.flash.lock().unwrap().message = message.to_string();
}

/// Turns the per-part progress espflash reports into one percentage for both parts.
struct Reporter<'a> {
    state: &'a AppState,
    sizes: Vec<usize>,
    total: usize,
    done_before: usize,
    part: usize,
    chunks: usize,
}

impl<'a> Reporter<'a> {
    fn new(state: &'a AppState, sizes: Vec<usize>) -> Self {
        let total = sizes.iter().sum::<usize>().max(1);
        Reporter { state, sizes, total, done_before: 0, part: 0, chunks: 1 }
    }

    fn report(&self, bytes_in_part: usize) {
        let percent = ((self.done_before + bytes_in_part) * 100 / self.total).min(99) as u8;
        let mut progress = self.state.flash.lock().unwrap();
        progress.percent = percent;
        progress.message = format!("Installing firmware... {}%", percent);
    }

    fn part_size(&self) -> usize {
        self.sizes.get(self.part).copied().unwrap_or(0)
    }
}

impl ProgressCallbacks for Reporter<'_> {
    fn init(&mut self, _addr: u32, chunks: usize) {
        self.chunks = chunks.max(1);
        self.report(0);
    }

    fn update(&mut self, chunks_done: usize) {
        self.report(self.part_size() * chunks_done.min(self.chunks) / self.chunks);
    }

    fn verifying(&mut self) {
        self.report(self.part_size());
    }

    // Called on its own for a part that is already on the chip
    fn finish(&mut self, _skipped: bool) {
        self.done_before += self.part_size();
        self.part += 1;
        self.report(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_has_a_bootloader_and_a_program() {
        assert_eq!(IMAGE[0], 0xE9, "bootloader header");
        assert_eq!(IMAGE[0x10000], 0xE9, "program header");
        assert!(IMAGE[SETTINGS_START..SETTINGS_END].iter().all(|b| *b == 0xFF), "no settings in the image");
    }
}
