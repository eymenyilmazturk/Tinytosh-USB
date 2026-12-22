//! State shared between the window, the stats loop and the USB thread.

use crate::usb::LinkStatus;
use crate::visualizer;
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

const MAX_PENDING_LOG_LINES: usize = 500; // kept for the window until it reads them

/// Hands the device's answer from the USB thread to the command waiting for it.
#[derive(Default)]
pub struct Reply {
    value: Mutex<Option<String>>,
    arrived: Condvar,
}

impl Reply {
    pub fn clear(&self) { *self.value.lock().unwrap() = None; }

    pub fn put(&self, value: String) {
        *self.value.lock().unwrap() = Some(value);
        self.arrived.notify_all();
    }

    pub fn wait(&self, timeout: Duration) -> Option<String> {
        let guard = self.value.lock().unwrap();
        let (guard, _) = self.arrived.wait_timeout_while(guard, timeout, |v| v.is_none()).unwrap();
        guard.clone()
    }
}

#[derive(Clone, Default, PartialEq)]
pub enum FirmwareKind {
    #[default]
    Unknown,
    /// Tinytosh USB answered, with its version ("" before 3.3.0)
    Tinytosh(String),
    /// Something else is on the board: the Wi-Fi Tinytosh, another program, or nothing
    Other,
}

#[derive(Clone, Default)]
pub struct FirmwareSeen {
    pub port: String,
    pub kind: FirmwareKind,
}

#[derive(Default)]
pub struct AppState {
    pub stats: Mutex<String>,
    pub media_info: Mutex<MediaStats>,
    pub link: Mutex<LinkStatus>,
    pub status_msg: Mutex<String>,
    pub manual_disconnect: Mutex<bool>,
    pub requested_port: Mutex<String>,
    pub outgoing: Mutex<Option<Sender<String>>>,
    pub config: Reply,
    pub save_result: Reply,
    /// The device's screen as last received. Pictures are base64 in the OLED's own byte layout.
    pub screen: Mutex<DeviceScreen>,
    /// Whether the window is open and wants the live picture
    pub mirror: Mutex<bool>,
    /// What the visualizer screen asked for, None while it isn't shown
    pub visualizer: Mutex<Option<visualizer::Request>>,
    pub audio_playing: Mutex<bool>,
    #[cfg(windows)]
    pub game: Mutex<Option<crate::game::GameStats>>,
    pub device_logs: Mutex<Vec<String>>,
    /// What the last handshake found on the port, for offering to install the firmware
    pub firmware: Mutex<FirmwareSeen>,
    /// Set while the firmware is being written, the USB thread keeps off the port meanwhile
    pub flashing: Mutex<bool>,
    pub port_open: Mutex<bool>,
    pub flash: Mutex<crate::flash::Progress>,
    pub log_reading_enabled: Mutex<bool>,
}

impl AppState {
    pub fn send(&self, line: String) -> Result<(), String> {
        match self.outgoing.lock().unwrap().as_ref() {
            Some(sender) => sender.send(line).map_err(|_| "Not connected".to_string()),
            None => Err("Not connected".into()),
        }
    }

    pub fn push_log(&self, line: String) {
        if !*self.log_reading_enabled.lock().unwrap() { return; }
        let mut logs = self.device_logs.lock().unwrap();
        logs.push(line);
        if logs.len() > MAX_PENDING_LOG_LINES {
            let excess = logs.len() - MAX_PENDING_LOG_LINES;
            logs.drain(..excess);
        }
    }
}

#[derive(serde::Serialize, Clone, Default)]
pub struct DeviceScreen {
    pub id: Option<u8>,
    pub frame: Option<String>,
    /// Counts the frames, so the window only gets the ones it hasn't seen
    pub revision: u64,
    pub previews: HashMap<u8, String>,
}

impl DeviceScreen {
    pub fn set_frame(&mut self, frame: Option<String>) {
        self.frame = frame;
        self.revision += 1;
    }

    /// What is new for a window that has seen the frames up to `seen`
    pub fn news(&mut self, seen: u64) -> DeviceScreen {
        DeviceScreen {
            id: self.id,
            frame: if self.revision != seen { self.frame.clone() } else { None },
            revision: self.revision,
            previews: std::mem::take(&mut self.previews),
        }
    }
}

#[derive(serde::Serialize, Clone, Default)]
pub struct MediaStats {
    pub media_status: String,
    pub media_name: String,
    pub media_author: String,
    pub media_album: String,
    /// A film or video rather than music. Position and length are in seconds, 0 if the app doesn't tell.
    pub media_video: bool,
    pub media_position: i64,
    pub media_length: i64,
}
